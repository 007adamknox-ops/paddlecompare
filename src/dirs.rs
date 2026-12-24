//! The app's own folders for settings, saved data and preview files.

use std::fs;
use std::path::{Path, PathBuf};

const NAME: &str = "paddlecompare";
/// What the app, and so its folders, was called until December 2026.
const OLD_NAME: &str = "rust_video_comp";

#[derive(Clone, Copy)]
enum Kind {
    Config,
    Data,
    Cache,
}

/// `$XDG_CONFIG_HOME/paddlecompare`; on Windows `%APPDATA%\paddlecompare`.
pub fn config() -> Option<PathBuf> {
    base(Kind::Config).map(|b| folder(&b))
}

/// `$XDG_DATA_HOME/paddlecompare`; on Windows `%APPDATA%\paddlecompare`.
pub fn data() -> Option<PathBuf> {
    base(Kind::Data).map(|b| folder(&b))
}

/// `$XDG_CACHE_HOME/paddlecompare`; on Windows `%LOCALAPPDATA%\paddlecompare-cache`,
/// because the installer puts the app itself into `%LOCALAPPDATA%\PaddleCompare`
/// and removes all of that folder with the app.
pub fn cache() -> Option<PathBuf> {
    base(Kind::Cache).map(|b| {
        if cfg!(windows) {
            b.join("paddlecompare-cache")
        } else {
            folder(&b)
        }
    })
}

/// Gives folders made under the app's old name the new one, so settings,
/// recovered work and previews carry over. Call before anything is read.
pub fn adopt_old() {
    for kind in [Kind::Config, Kind::Data, Kind::Cache] {
        if let Some(base) = base(kind) {
            adopt(&base);
        }
    }
}

/// The folder that holds every app's folder of this kind. The XDG variables
/// count on every system, which is how tests keep to folders of their own.
fn base(kind: Kind) -> Option<PathBuf> {
    let var = match kind {
        Kind::Config => "XDG_CONFIG_HOME",
        Kind::Data => "XDG_DATA_HOME",
        Kind::Cache => "XDG_CACHE_HOME",
    };
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| usual(kind))
}

#[cfg(windows)]
fn usual(kind: Kind) -> Option<PathBuf> {
    let var = match kind {
        Kind::Config | Kind::Data => "APPDATA",
        Kind::Cache => "LOCALAPPDATA",
    };
    std::env::var_os(var).map(PathBuf::from)
}

#[cfg(not(windows))]
fn usual(kind: Kind) -> Option<PathBuf> {
    let folder = match kind {
        Kind::Config | Kind::Data if cfg!(target_os = "macos") => "Library/Application Support",
        Kind::Cache if cfg!(target_os = "macos") => "Library/Caches",
        Kind::Config => ".config",
        Kind::Data => ".local/share",
        Kind::Cache => ".cache",
    };
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(folder))
}

fn adopt(base: &Path) {
    let (old, new) = (base.join(OLD_NAME), base.join(NAME));
    if old.is_dir() && !new.exists() {
        let _ = fs::rename(old, new);
    }
}

/// The app's folder in `base`: still the old one if it could not be renamed.
fn folder(base: &Path) -> PathBuf {
    let (old, new) = (base.join(OLD_NAME), base.join(NAME));
    if old.is_dir() && !new.exists() {
        old
    } else {
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_from_the_old_name_carry_over_once() {
        let dir = std::env::temp_dir().join(format!("rvc-dirs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        // Nothing to carry over: nothing is made.
        adopt(&dir);
        assert!(!dir.join(NAME).exists());
        assert_eq!(folder(&dir), dir.join(NAME));

        fs::create_dir_all(dir.join(OLD_NAME).join("setups")).expect("dir");
        fs::write(dir.join(OLD_NAME).join("setups/weir.json"), "old").expect("write");
        assert_eq!(folder(&dir), dir.join(OLD_NAME));
        adopt(&dir);
        assert_eq!(folder(&dir), dir.join(NAME));
        assert_eq!(
            fs::read_to_string(dir.join(NAME).join("setups/weir.json")).expect("moved"),
            "old"
        );
        assert!(!dir.join(OLD_NAME).exists());

        // An old folder that turns up later never replaces the new one.
        fs::create_dir_all(dir.join(OLD_NAME)).expect("dir");
        adopt(&dir);
        assert_eq!(folder(&dir), dir.join(NAME));
        assert!(dir.join(OLD_NAME).is_dir() && dir.join(NAME).join("setups/weir.json").is_file());
        let _ = fs::remove_dir_all(&dir);
    }
}
