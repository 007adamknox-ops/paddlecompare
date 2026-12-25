//! Spoken comments: records a voice into a sound file while the comparison is
//! on screen. Hearing one again is `sound::spoken`.

// `pw-record` (PipeWire's own recorder) on Linux, the sound device elsewhere.
#[cfg(feature = "ffmpeg")]
#[cfg_attr(target_os = "linux", path = "voice/pipewire.rs")]
#[cfg_attr(not(target_os = "linux"), path = "voice/device.rs")]
mod input;

pub mod files;
#[cfg(feature = "ffmpeg")]
mod recorder;
#[cfg(all(feature = "ffmpeg", any(test, not(target_os = "linux"))))]
mod resample;

#[cfg(feature = "ffmpeg")]
pub use recorder::{Ended, Recorder};

/// Where sound comes from: the microphone, or made-up sound in a test.
#[cfg(feature = "ffmpeg")]
pub trait Source {
    /// The next piece of sound: one channel at [`RATE`](crate::export::audio::RATE).
    /// Waits for a moment at most, and is empty if nothing came. An error
    /// tells the user why no more will come.
    fn next(&mut self) -> Result<Vec<f32>, String>;
}

/// FFmpeg makes one channel 3 dB quieter when it spreads it over two. This
/// makes a voice as loud again as it was recorded.
#[cfg(feature = "ffmpeg")]
pub const AS_RECORDED: f32 = std::f32::consts::SQRT_2;

/// The longest [`Source::next`] waits.
#[cfg(feature = "ffmpeg")]
const MOMENT: std::time::Duration = std::time::Duration::from_millis(50);

/// How many pieces of sound can wait while the disk is slow. Of the ten or
/// twenty milliseconds each has, that is half a minute: more than that is lost.
#[cfg(feature = "ffmpeg")]
const WAITING: usize = 3000;

/// How long the sound file at `path` is, in seconds.
#[cfg(feature = "ffmpeg")]
pub fn length(path: &std::path::Path) -> Option<f64> {
    let file = ffmpeg_next::format::input(path).ok()?;
    (file.duration() > 0).then(|| file.duration() as f64 / 1e6)
}

/// The microphone that is chosen in the system's settings.
#[cfg(feature = "ffmpeg")]
pub fn microphone() -> Result<Box<dyn Source>, String> {
    input::open()
}
