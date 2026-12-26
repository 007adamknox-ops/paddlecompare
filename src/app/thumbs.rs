//! Small preview images for the source and clip bins, decoded on a background
//! thread and cached by `(file, frame)`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use crossbeam_channel::{Sender, unbounded};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

use super::{Controller, with_controller};
use crate::model::{Lens, SourceVideo};
use crate::video::{DecodeOptions, FrameDecoder, open_decoder, proxy_cache, straighten};

const THUMB_WIDTH: u32 = 112;
/// Pictures along the editor timeline.
const FILMSTRIP: u64 = 12;

/// The video, the lens whose bend is taken out, and the frame.
type Key = (PathBuf, Option<Lens>, u64);

pub(super) struct Thumbs {
    images: HashMap<Key, Image>,
    requested: HashSet<Key>,
    /// New pictures are waiting to be shown together.
    refresh_due: bool,
    tx: Sender<Key>,
}

impl Thumbs {
    pub(super) fn spawn() -> Self {
        let (tx, rx) = unbounded::<Key>();
        let _ = thread::Builder::new()
            .name("thumbnails".into())
            .spawn(move || {
                let options = DecodeOptions {
                    max_width: Some(THUMB_WIDTH),
                    cache_radius: 1,
                    cache_budget_bytes: 8 << 20,
                    hardware: false,
                    proxy_epoch: 0,
                };
                crate::sys::run_in_background();
                // Pictures of one video usually come together: keep it open.
                let mut open: Option<(PathBuf, Box<dyn FrameDecoder>)> = None;
                while let Ok((path, lens, frame)) = rx.recv() {
                    if open.as_ref().is_none_or(|(p, _)| *p != path) {
                        // The saved proxy seeks faster when there is one.
                        let file = proxy_cache::lookup(&path).unwrap_or_else(|| path.clone());
                        open = open_decoder(&file, options).ok().map(|d| (path.clone(), d));
                    }
                    let Some(Ok(f)) = open.as_mut().map(|(_, d)| d.frame(frame)) else {
                        continue;
                    };
                    let f = straighten(f, lens);
                    let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                        f.pixels(),
                        f.width,
                        f.height,
                    );
                    let _ = slint::invoke_from_event_loop(move || {
                        with_controller(|c| {
                            c.thumb_ready((path, lens, frame), Image::from_rgba8(buffer))
                        });
                    });
                    if rx.is_empty() {
                        open = None;
                    }
                }
            });
        Self {
            images: HashMap::new(),
            requested: HashSet::new(),
            refresh_due: false,
            tx,
        }
    }
}

impl Controller {
    /// Cached thumbnail, or an empty image while it is being decoded.
    pub(super) fn thumb(&self, video: &SourceVideo, frame: u64) -> Image {
        self.thumb_of((video.file_path.clone(), video.lens, frame))
    }

    fn thumb_of(&self, key: Key) -> Image {
        let mut t = self.thumbs.borrow_mut();
        if let Some(img) = t.images.get(&key) {
            return img.clone();
        }
        if t.requested.insert(key.clone()) {
            let _ = t.tx.send(key);
        }
        Image::default()
    }

    /// Evenly spaced thumbnails of the editor's video for the filmstrip.
    pub(super) fn refresh_filmstrip(&self) {
        let picks: Vec<Key> = {
            let st = self.state.borrow();
            match st.editor.active.and_then(|id| st.project.source(id)) {
                Some(src) if src.total_frames > 1 => {
                    let last = src.total_frames - 1;
                    (0..FILMSTRIP)
                        .map(|k| (src.file_path.clone(), src.lens, last * k / (FILMSTRIP - 1)))
                        .collect()
                }
                _ => Vec::new(),
            }
        };
        let images: Vec<Image> = picks.into_iter().map(|k| self.thumb_of(k)).collect();
        self.with_ui(|ui| {
            use slint::ComponentHandle;
            ui.global::<crate::EditorBridge>()
                .set_filmstrip(slint::ModelRc::new(slint::VecModel::from(images)));
        });
    }

    /// Pictures arrive one by one; the bins are redrawn for several at once.
    fn thumb_ready(&self, key: Key, image: Image) {
        let first = {
            let mut t = self.thumbs.borrow_mut();
            t.images.insert(key, image);
            !std::mem::replace(&mut t.refresh_due, true)
        };
        if first {
            slint::Timer::single_shot(Duration::from_millis(120), || {
                with_controller(|c| {
                    c.thumbs.borrow_mut().refresh_due = false;
                    c.refresh_filmstrip();
                    c.refresh_source_rows();
                    c.refresh_clips();
                });
            });
        }
    }
}
