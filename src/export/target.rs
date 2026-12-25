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
        // Through a link, the file it points to is the one replaced. Any other
        // path stays as it was chosen: the user is told it, and Windows would
        // resolve it to `\\?\C:\…`.
        let dest = match dest.canonicalize() {
            Ok(file) if dest.is_symlink() => file,
            _ => dest.to_path_buf(),
        };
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

    /// The file is complete: gives it its real name. Windows refuses that
    /// while another program has the old file open; the new one then gets a
    /// name of its own beside it, so that nothing is lost.
    pub fn commit(self) -> Result<Written> {
        let Err(e) = rename_patiently(&self.part, &self.dest) else {
            return Ok(Written {
                path: self.dest.clone(),
                asked: None,
            });
        };
        let other = free_name(&self.dest);
        if std::fs::rename(&self.part, &other).is_ok() {
            return Ok(Written {
                path: other,
                asked: Some(self.dest.clone()),
            });
        }
        Err(e).with_context(|| format!("creating {}", self.dest.display()))
    }
}

/// Where a finished file is.
#[derive(Debug)]
pub struct Written {
    pub path: PathBuf,
    /// The file asked for, where it could not be replaced.
    pub asked: Option<PathBuf>,
}

impl Written {
    /// What to tell the user if the file has another name than asked for.
    pub fn note(&self) -> Option<String> {
        let name = |p: &Path| p.file_name().unwrap_or_default().display().to_string();
        let asked = name(self.asked.as_deref()?);
        Some(format!(
            "\"{asked}\" could not be replaced; another program probably has it open. The new file is beside it: \"{}\"",
            name(&self.path)
        ))
    }
}

/// Virus scanners on Windows look into a new file for a moment, and it cannot
/// be renamed meanwhile.
fn rename_patiently(from: &Path, to: &Path) -> std::io::Result<()> {
    let tries = if cfg!(windows) { 8 } else { 1 };
    let mut result = std::fs::rename(from, to);
    for _ in 1..tries {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        result = std::fs::rename(from, to);
    }
    result
}

/// `run (2).mp4` beside `run.mp4`, or the next number not taken.
pub fn free_name(taken: &Path) -> PathBuf {
    let stem = taken.file_stem().unwrap_or_default().to_string_lossy();
    let end = taken
        .extension()
        .map_or_else(String::new, |e| format!(".{}", e.to_string_lossy()));
    (2u32..)
        .map(|n| taken.with_file_name(format!("{stem} ({n}){end}")))
        .find(|p| !p.exists())
        .unwrap_or_else(|| taken.to_path_buf())
}

impl Drop for PartFile {
    fn drop(&mut self) {
        // Already renamed after a commit.
        let _ = std::fs::remove_file(&self.part);
    }
}

/// Writes a small file in one go, the same careful way.
pub fn write_file(dest: &Path, protected: &[PathBuf], bytes: impl AsRef<[u8]>) -> Result<Written> {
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
    fn a_file_that_cannot_be_replaced_gets_a_neighbour() {
        let dir = std::env::temp_dir().join(format!("rvc-in-use-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let dest = dir.join("day.1.mp4");
        // Windows: open in a player. Elsewhere nothing but a folder is in the way.
        #[cfg(windows)]
        let _player = {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 1;
            fs::write(&dest, "old").expect("write");
            fs::File::options()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(&dest)
                .expect("open")
        };
        #[cfg(not(windows))]
        fs::create_dir(&dest).expect("dir");
        for (n, text) in [(2, "new"), (3, "newer")] {
            let done = write_file(&dest, &[], text).expect("kept");
            assert_eq!(done.path, dir.join(format!("day.1 ({n}).mp4")));
            assert_eq!(fs::read_to_string(&done.path).expect("read"), text);
            let note = done.note().expect("said");
            assert!(note.contains("day.1.mp4") && note.contains(&format!("day.1 ({n}).mp4")));
        }
        assert_eq!(fs::read_dir(&dir).expect("dir").count(), 3, "no part left");
        let done = write_file(&dir.join("other.csv"), &[], "x").expect("written");
        assert!(done.note().is_none());
        // Nowhere to put it at all: that is an error as before.
        assert!(write_file(&dir.join("gone/x.csv"), &[], "x").is_err());
        #[cfg(windows)]
        drop(_player);
        let _ = fs::remove_dir_all(&dir);
    }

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
