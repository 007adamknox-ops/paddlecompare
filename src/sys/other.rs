//! Systems without settings of their own yet, such as macOS.

use std::process::Command;

use super::Memory;

pub fn return_freed_frames() {}

#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
pub fn run_in_background() {}

/// A helper program such as `ffmpeg`.
pub fn program(name: &str) -> Command {
    Command::new(name)
}

pub fn use_terminal() {}

pub fn memory() -> Memory {
    Memory::default()
}

pub fn has_gpu() -> bool {
    true
}

pub fn lacks_nvidia_decoder() -> bool {
    false
}
