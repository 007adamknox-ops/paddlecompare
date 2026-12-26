//! Video decoding: frame-accurate random access to source files as RGBA frames,
//! with a bounded ring buffer around the playhead.

mod decoder;
mod error;
#[cfg(feature = "ffmpeg")]
pub mod ffmpeg;
mod frame;
#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
pub mod frameinfo;
pub mod gopro;
#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
pub mod gpmf;
mod pool;
pub mod proxy_cache;
#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
mod ring;
mod straighten;

pub use decoder::{
    DecodeOptions, FrameDecoder, hardware_available, hardware_decoding, hardware_failed,
    init_backend, open_decoder, probe, set_hardware_decoding,
};
pub use error::DecodeError;
pub use frame::RgbaFrame;
pub use pool::{DecoderKey, DecoderPool, FrameRequest, Lane};
#[cfg_attr(not(feature = "ffmpeg"), allow(unused_imports))]
pub use ring::FrameRing;
pub use straighten::straighten;
