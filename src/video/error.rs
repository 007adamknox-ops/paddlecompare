use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Error)]
#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
pub enum DecodeError {
    #[error("cannot open {path}: {reason}")]
    Open { path: PathBuf, reason: String },
    #[error("no video stream in {0}")]
    NoVideoStream(PathBuf),
    #[error("stream reports an invalid frame rate")]
    InvalidFrameRate,
    #[error("no frame could be decoded at index {0}")]
    FrameUnavailable(u64),
    #[error("decoder error: {0}")]
    Backend(String),
    #[cfg(not(feature = "ffmpeg"))]
    #[error("this build has no video backend (rebuild with `--features ffmpeg`)")]
    BackendUnavailable,
}

#[cfg(feature = "ffmpeg")]
impl From<ffmpeg_next::Error> for DecodeError {
    fn from(err: ffmpeg_next::Error) -> Self {
        Self::Backend(err.to_string())
    }
}
