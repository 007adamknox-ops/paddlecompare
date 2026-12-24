//! Writing an exported file without risk to what is already on disk: it is
//! written beside its destination under a temporary name and takes the real
//! name only once complete, and never takes the place of a source video.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use anyhow::{Context, Result, bail};

/// A file being written. Dropped before [`commit`](Self::commit) it goes
/// again and the destination stays as it was.
pub struct PartFile {
    part: PathBuf,
    dest: PathBuf,
}

impl PartFile {
    /// `extension` tells FFmpeg what kind of file to write. Fails if `dest`
    /// is one of `protected`.
    pub fn new(dest: &Path, extension: &str, protected: &[PathBuf]) -> Result<Self> {
        refuse_sources(dest, protected)?;
        // Through a link, the file it points to is the one replaced.
        let dest = dest.canonicalize().unwrap_or_else(|_| dest.to_path_buf());
        let Some(name) = dest.file_name() else {
            bail!("{} is not a file name", dest.display())
        };
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let part = dest.with_file_name(format!(
            ".paddlecompare-{}-{n}.part.{extension}",
            std::process::id()
        ));
        debug_assert_ne!(part.file_name(), Some(name));
        Ok(Self { part, dest })
    }

    /// Where to write.
    pub fn path(&self) -> &Path {
        &self.part
    }

    /// The file is complete: gives it its real name.
    pub fn commit(self) -> Result<()> {
        std::fs::rename(&self.part, &self.dest)
            .with_context(|| format!("creating {}", self.dest.display()))
    }
}

impl Drop for PartFile {
    fn drop(&mut self) {
        // Already renamed after a commit.
        let _ = std::fs::remove_file(&self.part);
    }
}

/// Writes a small file in one go, the same careful way.
pub fn write_file(dest: &Path, protected: &[PathBuf], bytes: impl AsRef<[u8]>) -> Result<()> {
    let part = PartFile::new(dest, "tmp", protected)?;
    std::fs::write(part.path(), bytes).with_context(|| format!("writing {}", dest.display()))?;
    part.commit()
}

/// Fails if writing `dest` would replace one of the `protected` videos, by
/// whatever path or link it is reached.
pub fn refuse_sources(dest: &Path, protected: &[PathBuf]) -> Result<()> {
    if protected.iter().any(|p| same_file(dest, p)) {
        bail!(
            "{} is one of this project's videos, which are never changed: choose another name",
            dest.display()
        );
    }
    Ok(())
}

#[cfg(not(unix))]
fn same_file(a: &Path, b: &Path) -> bool {
    // A video on a drive that is not there now is still not replaced.
    same_file::is_same_file(a, b).unwrap_or(a == b)
}

#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(a), Ok(b)) => (a.dev(), a.ino()) == (b.dev(), b.ino()),
        // A video on a drive that is not there now is still not replaced.
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn the_old_file_stays_until_the_new_one_is_complete() {
        let dir = std::env::temp_dir().join(format!("rvc-target-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let dest = dir.join("out.mp4");
        fs::write(&dest, "old").expect("write");

        let part = PartFile::new(&dest, "mp4", &[]).expect("part");
        fs::write(part.path(), "half").expect("write");
        drop(part);
        assert_eq!(fs::read_to_string(&dest).expect("read"), "old");
        assert_eq!(
            fs::read_dir(&dir).expect("dir").count(),
            1,
            "nothing left behind"
        );

        let part = PartFile::new(&dest, "mp4", &[]).expect("part");
        fs::write(part.path(), "new").expect("write");
        part.commit().expect("commit");
        assert_eq!(fs::read_to_string(&dest).expect("read"), "new");
        assert_eq!(fs::read_dir(&dir).expect("dir").count(), 1);

        // Source videos are refused however they are reached.
        let (soft, hard) = (dir.join("soft.mp4"), dir.join("hard.mp4"));
        #[cfg(unix)]
        std::os::unix::fs::symlink(&dest, &soft).expect("link");
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(&dest, &soft).expect("link");
        fs::hard_link(&dest, &hard).expect("link");
        let videos = [dest.clone(), PathBuf::from("/not/mounted/run.mp4")];
        for path in [
            &dest,
            &soft,
            &hard,
            &dir.join("../")
                .join(dir.file_name().expect("name"))
                .join("out.mp4"),
            &videos[1],
        ] {
            assert!(
                PartFile::new(path, "mp4", &videos).is_err(),
                "{}",
                path.display()
            );
        }
        assert!(PartFile::new(&dir.join("other.mp4"), "mp4", &videos).is_ok());
        let _ = fs::remove_dir_all(&dir);
    }
}
