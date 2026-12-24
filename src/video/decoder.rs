use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{DecodeError, RgbaFrame};
use crate::model::FrameRate;

#[derive(Debug, Clone, Copy)]
pub struct VideoInfo {
    /// Resolution of the picture as shown (after `rotation`).
    pub width: u32,
    pub height: u32,
    /// Clockwise degrees (0, 90, 180, 270) the stored picture is turned by.
    pub rotation: u16,
    pub fps: FrameRate,
    pub total_frames: u64,
}

/// How decoded frames are delivered and cached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeOptions {
    /// Downscale frames wider than this (a "proxy"); `None` = full resolution.
    pub max_width: Option<u32>,
    /// Ring-buffer half-width in frames (±radius around the playhead).
    pub cache_radius: u64,
    /// Memory for cached frames. A [`DecoderPool`](super::DecoderPool) shares it
    /// between its decoders; a decoder opened on its own gets all of it.
    pub cache_budget_bytes: usize,
    /// Decode on the graphics card (falls back to the processor per file).
    pub hardware: bool,
    /// Saved-proxy generation (see `proxy_cache::epoch`); a change reopens decoders.
    pub proxy_epoch: u32,
}

static HARDWARE: AtomicBool = AtomicBool::new(false);

/// Whether live-view decoders should use the GPU (user setting). Turning it
/// on tries a graphics card again that could not be used before.
pub fn set_hardware_decoding(on: bool) {
    #[cfg(feature = "ffmpeg")]
    super::ffmpeg::retry_gpu();
    HARDWARE.store(on, Ordering::Relaxed);
}

/// Whether GPU decoding can work here (its driver is installed).
pub fn hardware_available() -> bool {
    #[cfg(feature = "ffmpeg")]
    {
        super::ffmpeg::gpu_available()
    }
    #[cfg(not(feature = "ffmpeg"))]
    {
        false
    }
}

/// The GPU gave an error while decoding: the next decoder opens it afresh.
pub(super) fn reopen_hardware() {
    #[cfg(feature = "ffmpeg")]
    super::ffmpeg::reopen_gpu();
}

/// Whether the GPU was tried and cannot be used: the processor decodes.
pub fn hardware_failed() -> bool {
    #[cfg(feature = "ffmpeg")]
    {
        super::ffmpeg::gpu_failed()
    }
    #[cfg(not(feature = "ffmpeg"))]
    {
        false
    }
}

pub fn hardware_decoding() -> bool {
    HARDWARE.load(Ordering::Relaxed)
}

impl DecodeOptions {
    /// Live-view decoding; follows the hardware-decoding setting.
    pub fn proxy(max_width: Option<u32>) -> Self {
        Self {
            max_width,
            cache_radius: 60,
            cache_budget_bytes: cache_budget(),
            hardware: hardware_decoding(),
            proxy_epoch: super::proxy_cache::epoch(),
        }
    }

    /// Full resolution with a minimal cache, for sequential export.
    pub const fn export() -> Self {
        Self {
            max_width: None,
            cache_radius: 2,
            cache_budget_bytes: 256 << 20,
            hardware: false,
            proxy_epoch: 0,
        }
    }

    /// [`export`](Self::export) keeping the last `frames` frames, so strobe
    /// ghosts are not decoded again from a keyframe for every output frame.
    pub fn export_with_history(frames: u64) -> Self {
        let base = Self::export();
        if frames == 0 {
            base
        } else {
            Self {
                cache_radius: frames + 2,
                cache_budget_bytes: cache_budget(),
                ..base
            }
        }
    }

    /// Output size for a `w × h` source: scaled to `max_width`, kept even for chroma.
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub fn output_size(&self, w: u32, h: u32) -> (u32, u32) {
        match self.max_width {
            Some(max) if w > max && w > 0 => {
                let oh = (u64::from(h) * u64::from(max) / u64::from(w)) as u32;
                (max & !1, (oh & !1).max(2))
            }
            _ => (w, h),
        }
    }
}

/// Memory the live view's frame caches may use in total: a sixth of the RAM,
/// at most half of what is free now, between 256 MB and 1.5 GB.
fn cache_budget() -> usize {
    static BUDGET: OnceLock<usize> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let bytes = |key: &str| {
            let line = info.lines().find_map(|l| l.strip_prefix(key))?;
            line.split_whitespace()
                .next()?
                .parse::<usize>()
                .ok()
                .map(|kb| kb << 10)
        };
        budget_for(bytes("MemTotal:"), bytes("MemAvailable:"))
    })
}

fn budget_for(total: Option<usize>, available: Option<usize>) -> usize {
    let share = total
        .map_or(640 << 20, |t| t / 6)
        .min(available.map_or(usize::MAX, |a| a / 2));
    share.clamp(256 << 20, 1536 << 20)
}

/// Random-access frame source. Used by one thread at a time; `Send` lets a
/// pool decode several layers at once.
pub trait FrameDecoder: Send {
    fn info(&self) -> VideoInfo;
    /// Returns the frame at `index` (0-based, presentation order), clamped to
    /// the last frame, and recentres the ring buffer on it.
    fn frame(&mut self, index: u64) -> Result<RgbaFrame, DecodeError>;
    /// Like [`frame`](Self::frame) but leaves the cache window where it is, for
    /// frames shown alongside the current one (strobe ghosts).
    fn extra_frame(&mut self, index: u64) -> Result<RgbaFrame, DecodeError>;
    /// Limits the memory used for cached frames.
    fn set_cache_budget(&mut self, bytes: usize);
    /// Decodes towards the next uncached frame in the given direction.
    /// Returns `false` when the window is full and there is nothing to do.
    fn prefetch(&mut self, forward: bool) -> Result<bool, DecodeError>;
}

/// One-time global backend initialisation.
pub fn init_backend() -> Result<(), DecodeError> {
    #[cfg(feature = "ffmpeg")]
    {
        super::ffmpeg::init()
    }
    #[cfg(not(feature = "ffmpeg"))]
    {
        Ok(())
    }
}

pub fn open_decoder(
    path: &Path,
    options: DecodeOptions,
) -> Result<Box<dyn FrameDecoder>, DecodeError> {
    #[cfg(feature = "ffmpeg")]
    {
        Ok(Box::new(super::ffmpeg::FfmpegDecoder::open(path, options)?))
    }
    #[cfg(not(feature = "ffmpeg"))]
    {
        let _ = (path, options);
        Err(DecodeError::BackendUnavailable)
    }
}

/// Reads stream metadata without keeping a decoder open.
pub fn probe(path: &Path) -> Result<VideoInfo, DecodeError> {
    open_decoder(path, DecodeOptions::export()).map(|d| d.info())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_budget_follows_the_machine() {
        const GB: usize = 1 << 30;
        assert_eq!(budget_for(Some(64 * GB), Some(40 * GB)), 1536 << 20);
        assert_eq!(budget_for(Some(6 * GB), Some(4 * GB)), GB);
        // A busy machine gets less; there is always enough for a few frames.
        assert_eq!(budget_for(Some(6 * GB), Some(GB)), GB / 2);
        assert_eq!(budget_for(Some(GB), Some(GB / 4)), 256 << 20);
    }
}
