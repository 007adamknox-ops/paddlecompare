//! The app's own folders for settings, saved data and preview files.

use std::fs;
use std::path::{Path, PathBuf};

const NAME: &str = "paddlecompare";
/// What the app, and so its folders, was called until December 2026.
const OLD_NAME: &str = "rust_video_comp";

/// `$XDG_CONFIG_HOME/paddlecompare`
pub fn config() -> Option<PathBuf> {
    base("XDG_CONFIG_HOME", ".config").map(|b| folder(&b))
}

/// `$XDG_DATA_HOME/paddlecompare`
pub fn data() -> Option<PathBuf> {
    base("XDG_DATA_HOME", ".local/share").map(|b| folder(&b))
}

/// `$XDG_CACHE_HOME/paddlecompare`
pub fn cache() -> Option<PathBuf> {
    base("XDG_CACHE_HOME", ".cache").map(|b| folder(&b))
}

/// Gives folders made under the app's old name the new one, so settings,
/// recovered work and previews carry over. Call before anything is read.
pub fn adopt_old() {
    for base in [
        base("XDG_CONFIG_HOME", ".config"),
        base("XDG_DATA_HOME", ".local/share"),
        base("XDG_CACHE_HOME", ".cache"),
    ]
    .iter()
    .flatten()
    {
        adopt(base);
    }
}

fn base(var: &str, fallback: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(fallback)))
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
