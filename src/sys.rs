//! What the computer offers, and small operating-system settings that keep the
//! app light: memory given back promptly, background work at low priority.
//!
//! Each system has a file of its own with the same functions.

#[cfg_attr(target_os = "linux", path = "sys/linux.rs")]
#[cfg_attr(windows, path = "sys/windows.rs")]
#[cfg_attr(target_os = "macos", path = "sys/macos.rs")]
mod system;

pub use system::*;

/// How this system writes the shortcut of Ctrl and `$key`.
macro_rules! ctrl {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("⌘", $key)
        } else {
            concat!("Ctrl+", $key)
        }
    };
}
pub(crate) use ctrl;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_says_how_much_memory_there_is() {
        let Memory { total, available } = memory();
        let (total, available) = (total.expect("total"), available.expect("available"));
        assert!(total >= 1 << 30, "{total}");
        assert!((1 << 20..=total).contains(&available), "{available}");
    }
}
