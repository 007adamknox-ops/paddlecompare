use std::collections::HashMap;
use std::path::Path;

use rayon::prelude::*;

use super::{DecodeError, DecodeOptions, FrameDecoder, RgbaFrame, open_decoder, straighten};
use crate::model::{Lens, SourceId};

/// Which consumer owns a decoder. Each comparison layer gets its own lane, so
/// two clips cut from the *same* source don't thrash one decoder with seeks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lane {
    Editor,
    Layer(usize),
    /// Separate decoder for a layer's stabilisation reference frame, so
    /// capturing the template doesn't recentre the layer's playback cache.
    Reference(usize),
    /// A zoomed layer's playback decoder: always full resolution (never the
    /// small preview), so the enlarged crop stays sharp.
    Sharp(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DecoderKey {
    pub source: SourceId,
    pub lane: Lane,
}

pub struct DecoderPool {
    options: DecodeOptions,
    decoders: HashMap<DecoderKey, Box<dyn FrameDecoder>>,
    /// Decoders the view on screen reads from; they get most of the memory.
    active: Vec<DecoderKey>,
}

/// One layer's frames for one output frame.
pub struct FrameRequest<'a> {
    pub key: DecoderKey,
    pub path: &'a Path,
    /// Whose bend is taken out of the pictures.
    pub lens: Option<Lens>,
    pub index: u64,
    /// Further frames of the same video shown with it (strobe ghosts).
    pub extras: Vec<u64>,
}

/// The requested frame and its extras (`None` where one could not be decoded).
pub type FrameSet = (RgbaFrame, Vec<Option<RgbaFrame>>);

impl DecoderPool {
    pub fn new(options: DecodeOptions) -> Self {
        Self {
            options,
            decoders: HashMap::new(),
            active: Vec::new(),
        }
    }

    pub fn options(&self) -> DecodeOptions {
        self.options
    }

    /// Changing options (e.g. proxy size) closes every decoder.
    pub fn set_options(&mut self, options: DecodeOptions) {
        if options != self.options {
            self.options = options;
            self.decoders.clear();
        }
    }

    fn open(
        options: DecodeOptions,
        key: DecoderKey,
        path: &Path,
    ) -> Result<Box<dyn FrameDecoder>, DecodeError> {
        if matches!(key.lane, Lane::Sharp(_)) {
            // Full frames are 4–16× bigger: the same memory holds fewer of them.
            return open_decoder(
                path,
                DecodeOptions {
                    max_width: None,
                    ..options
                },
            );
        }
        // Small live views read the saved short-GOP proxy when there is one.
        let proxy = options
            .max_width
            .filter(|&w| w <= super::proxy_cache::PROXY_WIDTH)
            .and_then(|_| super::proxy_cache::lookup(path));
        match proxy.map(|p| open_decoder(&p, options)) {
            Some(Ok(d)) => Ok(d),
            _ => open_decoder(path, options),
        }
    }

    /// Says which decoders the current view reads from.
    pub fn focus(&mut self, keys: impl IntoIterator<Item = DecoderKey>) {
        let keys: Vec<DecoderKey> = keys.into_iter().collect();
        if keys != self.active {
            self.active = keys;
            self.share_memory();
        }
    }

    /// Splits the pool's memory: decoders in view share it equally, the
    /// others keep an eighth, and reference frames are not kept at all.
    fn share_memory(&mut self) {
        let total = self.options.cache_budget_bytes;
        let active = &self.active;
        let is_active = |k: &DecoderKey| active.is_empty() || active.contains(k);
        let kept = |k: &&DecoderKey| !matches!(k.lane, Lane::Reference(_));
        let shown = self
            .decoders
            .keys()
            .filter(kept)
            .filter(|k| is_active(k))
            .count();
        let hidden = self.decoders.keys().filter(kept).count() - shown;
        let spare = if hidden > 0 { total / 8 } else { 0 };
        for (key, decoder) in &mut self.decoders {
            decoder.set_cache_budget(match key.lane {
                Lane::Reference(_) => 0,
                _ if is_active(key) => (total - spare) / shown.max(1),
                _ => spare / hidden.max(1),
            });
        }
    }

    pub fn frame(
        &mut self,
        key: DecoderKey,
        path: &Path,
        lens: Option<Lens>,
        index: u64,
    ) -> Result<RgbaFrame, DecodeError> {
        let request = FrameRequest {
            key,
            path,
            lens,
            index,
            extras: Vec::new(),
        };
        self.frames(vec![request])
            .pop()
            .unwrap_or(Err(DecodeError::FrameUnavailable(index)))
            .map(|(frame, _)| frame)
    }

    /// Decodes several layers' frames at once, one per decoder, in request order.
    pub fn frames(
        &mut self,
        requests: Vec<FrameRequest<'_>>,
    ) -> Vec<Result<FrameSet, DecodeError>> {
        let options = self.options;
        // Each decoder leaves the map while a thread works with it.
        let jobs: Vec<_> = requests
            .into_iter()
            .map(|r| (self.decoders.remove(&r.key), r))
            .collect();
        let opened = jobs.iter().any(|(d, _)| d.is_none());
        let run = |(decoder, r): (Option<Box<dyn FrameDecoder>>, FrameRequest<'_>)| {
            let mut decoder = match decoder.map_or_else(|| Self::open(options, r.key, r.path), Ok) {
                Ok(d) => d,
                Err(e) => return (r.key, None, Err(e)),
            };
            let mut frame = decoder.frame(r.index);
            // The graphics card can stop answering, as after the computer
            // slept: this video carries on with the processor.
            if frame.is_err()
                && options.hardware
                && let Ok(mut plain) = Self::open(
                    DecodeOptions {
                        hardware: false,
                        ..options
                    },
                    r.key,
                    r.path,
                )
                && let Ok(f) = plain.frame(r.index)
            {
                super::decoder::reopen_hardware();
                (decoder, frame) = (plain, Ok(f));
            }
            let result = frame.map(|frame| {
                let extras = r
                    .extras
                    .iter()
                    .map(|&i| Some(straighten(decoder.extra_frame(i).ok()?, r.lens)))
                    .collect();
                (straighten(frame, r.lens), extras)
            });
            (r.key, Some(decoder), result)
        };
        let done: Vec<_> = if jobs.len() > 1 {
            jobs.into_par_iter().map(run).collect()
        } else {
            jobs.into_iter().map(run).collect()
        };
        let results = done
            .into_iter()
            .map(|(key, decoder, result)| {
                if let Some(d) = decoder {
                    self.decoders.insert(key, d);
                }
                result
            })
            .collect();
        if opened {
            self.share_memory();
        }
        results
    }

    /// One prefetch step for an already-open decoder; `false` if idle or absent.
    pub fn prefetch(&mut self, key: DecoderKey, forward: bool) -> bool {
        self.decoders
            .get_mut(&key)
            .is_some_and(|d| d.prefetch(forward).unwrap_or(false))
    }

    /// Closes decoders whose key no longer passes `keep` (e.g. removed layers).
    pub fn retain(&mut self, mut keep: impl FnMut(&DecoderKey) -> bool) {
        let before = self.decoders.len();
        self.decoders.retain(|k, _| keep(k));
        if self.decoders.len() != before {
            self.share_memory();
        }
    }
}

#[cfg(all(test, feature = "ffmpeg"))]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// Jumps about in several videos at once on the graphics card; every
    /// picture must be the one the processor gives. For a card or driver that
    /// is new to the app:
    /// `RVC_VIDEOS=a.mp4:b.mp4 cargo test --release on_the_graphics_card -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a graphics card and RVC_VIDEOS"]
    fn frames_on_the_graphics_card_match_the_processor() {
        crate::video::init_backend().expect("video");
        assert!(
            crate::video::hardware_available(),
            "no graphics card decodes video here"
        );
        let videos: Vec<PathBuf> =
            std::env::split_paths(&std::env::var_os("RVC_VIDEOS").expect("RVC_VIDEOS")).collect();
        let options = |hardware| DecodeOptions {
            max_width: Some(640),
            cache_radius: 0,
            cache_budget_bytes: 64 << 20,
            hardware,
            proxy_epoch: 0,
        };
        let requests = |step: u64| -> Vec<FrameRequest<'_>> {
            let mut all = Vec::new();
            for (i, path) in videos.iter().enumerate() {
                // Mostly jumps, sometimes the next frame.
                let index = if step % 5 == 4 {
                    (step - 1) * 37 % 100 + 1
                } else {
                    (step * 37 + i as u64 * 13) % 100
                };
                all.push(FrameRequest {
                    key: DecoderKey {
                        source: SourceId(i as u64),
                        lane: Lane::Layer(i),
                    },
                    path,
                    lens: None,
                    index,
                    extras: Vec::new(),
                });
            }
            all
        };
        let (mut card, mut plain) = (
            DecoderPool::new(options(true)),
            DecoderPool::new(options(false)),
        );
        let (mut wrong, mut asked) = (Vec::new(), 0);
        for step in 0..60 {
            let (a, b) = (card.frames(requests(step)), plain.frames(requests(step)));
            for ((r, a), b) in requests(step).iter().zip(a).zip(b) {
                asked += 1;
                if a.expect("card").0.pixels() != b.expect("processor").0.pixels() {
                    wrong.push((r.path.to_path_buf(), r.index));
                }
            }
        }
        println!("{} of {asked} pictures wrong", wrong.len());
        assert!(wrong.is_empty(), "{wrong:?}");
    }
}
