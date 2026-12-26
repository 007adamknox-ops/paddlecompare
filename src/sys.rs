//! What the computer offers, and small operating-system settings that keep the
//! app light: memory given back promptly, background work at low priority.
//!
//! Each system has a file of its own with the same functions.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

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

/// Writes work the user must not lose to `path`, by way of the file `part`
/// beside it. When this returns it is on the disk and not only in memory, so
/// even a power cut leaves the old file or the new one.
pub fn write_safely(path: &Path, part: &Path, text: &str) -> io::Result<()> {
    let mut file = File::create(part)?;
    file.write_all(text.as_bytes())?;
    to_disk(&file)?;
    drop(file);
    rename_patiently(part, path)?;
    folder_to_disk(path);
    Ok(())
}

/// Virus scanners on Windows look into a new file for a moment, and it cannot
/// be renamed meanwhile.
pub fn rename_patiently(from: &Path, to: &Path) -> io::Result<()> {
    let tries = if cfg!(windows) { 8 } else { 1 };
    let mut result = fs::rename(from, to);
    for _ in 1..tries {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        result = fs::rename(from, to);
    }
    result
}

/// Sends a file that was just written to the disk without waiting for it.
pub fn send_to_disk(path: PathBuf) {
    std::thread::spawn(move || {
        if let Ok(file) = File::options().write(true).open(&path) {
            let _ = to_disk(&file);
            folder_to_disk(&path);
        }
    });
}

/// The same, and waits for it: for a file that something is about to rely on.
pub fn wait_for_disk(path: &Path) -> io::Result<()> {
    to_disk(&File::options().write(true).open(path)?)
}

fn to_disk(file: &File) -> io::Result<()> {
    /// The disk could not write it.
    const EIO: i32 = 5;
    match file.sync_all() {
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
            ) || (cfg!(unix) && e.raw_os_error() == Some(EIO)) =>
        {
            Err(e)
        }
        // Some network drives cannot do this. The file is written all the same.
        _ => Ok(()),
    }
}

/// The new name in the folder of `path`. Windows does this by itself.
pub fn folder_to_disk(path: &Path) {
    if let Some(folder) = path.parent().and_then(|p| File::open(p).ok()) {
        let _ = folder.sync_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_safe_write_replaces_the_file_and_leaves_nothing_else() {
        let dir = std::env::temp_dir().join(format!("rvc-safely-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("dir");
        let (path, part) = (dir.join("day.json"), dir.join("day.json.tmp"));
        for text in ["first, and longer", "second"] {
            write_safely(&path, &part, text).expect("write");
            assert_eq!(fs::read_to_string(&path).expect("read"), text);
        }
        assert_eq!(fs::read_dir(&dir).expect("dir").count(), 1);
        fs::remove_dir_all(&dir).expect("remove");
        assert!(write_safely(&path, &part, "nowhere").is_err());
    }

    #[test]
    fn the_system_says_how_much_memory_there_is() {
        let Memory { total, available } = memory();
        let (total, available) = (total.expect("total"), available.expect("available"));
        assert!(total >= 1 << 30, "{total}");
        assert!((1 << 20..=total).contains(&available), "{available}");
    }
}
