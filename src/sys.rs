//! What the computer offers, and small operating-system settings that keep the
//! app light: memory given back promptly, background work at low priority.
//!
//! Each system has a file of its own with the same functions.

#[cfg_attr(target_os = "linux", path = "sys/linux.rs")]
#[cfg_attr(windows, path = "sys/windows.rs")]
#[cfg_attr(not(any(target_os = "linux", windows)), path = "sys/other.rs")]
mod system;

pub use system::*;

/// Main memory in bytes, as far as the system says.
#[derive(Debug, Clone, Copy, Default)]
pub struct Memory {
    pub total: Option<usize>,
    pub available: Option<usize>,
}

/// A computer that should start with the lighter 720p preview.
pub fn is_modest() -> bool {
    !has_gpu() || std::thread::available_parallelism().is_ok_and(|n| n.get() <= 4)
}
