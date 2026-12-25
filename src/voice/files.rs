//! Where the sound of voice-overs lies: beside the project file once that is
//! saved, and until then in the app's own data folder.
//!
//! Files are only ever added and never changed, because undo, a recovery copy
//! or the project under its old name may still need one. What nothing needs
//! any more goes from the data folder in [`tidy`]; beside a project everything
//! stays, as nobody can tell which other project uses it.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};

use crate::dirs;
use crate::export::target::PartFile;

/// The folder in the app's data, and the end of the name of one beside a
/// project.
const FOLDER: &str = "voice-overs";

/// How long sound that nothing needs is kept all the same.
const KEPT: Duration = Duration::from_hours(7 * 24);

/// Whether `name` is one that [`new_file`] gives. A shared project from
/// somebody else must not name any other place.
pub fn is_name(name: &str) -> bool {
    name.strip_prefix("voice-")
        .and_then(|n| n.strip_suffix(".m4a"))
        .is_some_and(|n| {
            (1..40).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit() || b == b'-')
        })
}

/// The folder for the sound of the project file `project`: `day voice-overs`
/// beside `day.vcproj.json`.
pub fn beside(project: &Path) -> PathBuf {
    let name = project.file_name().unwrap_or_default().to_string_lossy();
    let name = name.trim_end_matches(".json").trim_end_matches(".vcproj");
    project.with_file_name(format!("{name} {FOLDER}"))
}

/// By the time in milliseconds: a name that no other recording has.
#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
fn new_name(time: u128) -> String {
    format!("voice-{time}.m4a")
}

/// A new file in the app's data folder.
#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
pub fn new_file() -> Result<PathBuf> {
    let folder = dirs::data()
        .context("no folder for the app's data")?
        .join(FOLDER);
    fs::create_dir_all(&folder).with_context(|| format!("creating {}", folder.display()))?;
    let time = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    (time..)
        .map(|n| folder.join(new_name(n)))
        .find(|p| !p.exists())
        .context("no name for the recording")
}

/// Copies those of `sounds` that are not there yet into the folder of the
/// project file `project`. Returns each old place with its new one.
pub fn bring(sounds: &[PathBuf], project: &Path) -> Result<Vec<(PathBuf, PathBuf)>> {
    let folder = beside(project);
    let mut brought = Vec::new();
    for from in sounds {
        // One that is missing must not keep the rest from being saved.
        let (Some(name), true) = (from.file_name(), from.is_file()) else {
            continue;
        };
        if *from == folder.join(name) {
            continue;
        }
        let size = |p: &Path| fs::metadata(p).map(|m| m.len()).ok();
        // Another recording that has this name by chance stays as it is.
        let stem = from.file_stem().unwrap_or_default().to_string_lossy();
        let mut to = folder.join(name);
        for n in 2.. {
            if size(&to).is_none_or(|there| Some(there) == size(from)) {
                break;
            }
            to = folder.join(format!("{stem}-{n}.m4a"));
        }
        if !to.exists() {
            fs::create_dir_all(&folder)
                .with_context(|| format!("creating {}", folder.display()))?;
            let part = PartFile::new(&to, "m4a", &[])?;
            fs::copy(from, part.path()).with_context(|| format!("writing {}", to.display()))?;
            part.commit()?;
        }
        brought.push((from.clone(), to));
    }
    Ok(brought)
}

/// `sound` in its new place, if it was brought there.
pub fn follow(brought: &[(PathBuf, PathBuf)], sound: &mut PathBuf) {
    if let Some((_, to)) = brought.iter().find(|(from, _)| from == sound) {
        sound.clone_from(to);
    }
}

/// Removes recordings from the app's data folder that no recovery copy
/// mentions and that have been there for a while. Only while no other copy of
/// the app is open: its unsaved work is not known here.
pub fn tidy(data: &Path) {
    let Some(old) = SystemTime::now().checked_sub(KEPT) else {
        return;
    };
    let _ = tidy_before(data, old);
}

fn tidy_before(data: &Path, old: SystemTime) -> std::io::Result<()> {
    let folder = data.join(FOLDER);
    if !folder.is_dir() {
        return Ok(());
    }
    let mut kept = String::new();
    for file in fs::read_dir(data)? {
        let path = file?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        // `recovery.json`, `recovered-….json` and the like. One that cannot
        // be read may need any of them.
        if name.starts_with("recover") && !name.ends_with(".lock") {
            kept += &String::from_utf8_lossy(&fs::read(&path)?);
        }
    }
    for file in fs::read_dir(&folder)? {
        let file = file?;
        let name = file.file_name().to_string_lossy().into_owned();
        if is_name(&name) && !kept.contains(&name) && file.metadata()?.modified()? < old {
            fs::remove_file(file.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rvc-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        dir
    }

    #[test]
    fn only_names_of_its_own_are_taken() {
        let new = new_name(1_766_600_000_123);
        assert!(is_name(&new) && is_name("voice-1-2.m4a"));
        for other in [
            "voice-.m4a",
            "voice-1.mp4",
            "voice-1/2.m4a",
            "voice-..m4a",
            "../voice-1.m4a",
            "voice-1.m4a.sh",
        ] {
            assert!(!is_name(other), "{other}");
        }
    }

    #[test]
    fn every_project_file_has_its_own_folder() {
        let at = |p: &str| {
            let folder = beside(&Path::new("runs").join(p));
            assert_eq!(folder.parent(), Some(Path::new("runs")));
            folder
                .file_name()
                .expect("name")
                .to_string_lossy()
                .into_owned()
        };
        assert_eq!(at("day.vcproj.json"), "day voice-overs");
        assert_eq!(at("day 2.json"), "day 2 voice-overs");
        assert_eq!(at("v1.2.vcproj.json"), "v1.2 voice-overs");
    }

    #[test]
    fn saving_brings_the_sound_along_and_takes_none_away() {
        let dir = folder("bring");
        let data = dir.join("data");
        fs::create_dir_all(&data).expect("dir");
        let (a, b, gone) = (
            data.join("voice-1.m4a"),
            data.join("voice-2.m4a"),
            data.join("voice-3.m4a"),
        );
        fs::write(&a, "first").expect("write");
        fs::write(&b, "second").expect("write");
        let day = dir.join("day.vcproj.json");
        let there = bring(&[a.clone(), b.clone(), gone.clone()], &day).expect("brought");
        let to = |n: u8| dir.join("day voice-overs").join(format!("voice-{n}.m4a"));
        assert_eq!(there, [(a.clone(), to(1)), (b.clone(), to(2))]);
        assert_eq!(fs::read_to_string(to(1)).expect("read"), "first");
        assert!(a.exists() && b.exists());
        // Saved again: nothing to do. From an undone state: known by its name.
        assert!(bring(&[to(1), to(2)], &day).expect("brought").is_empty());
        assert_eq!(
            bring(std::slice::from_ref(&a), &day).expect("brought"),
            [(a, to(1))]
        );
        // Under another name each project has its own.
        let copy = dir.join("copy.vcproj.json");
        let there = bring(&[to(1)], &copy).expect("brought");
        assert_eq!(there[0].1, dir.join("copy voice-overs/voice-1.m4a"));
        assert!(to(1).exists() && there[0].1.exists());
        // One that only has the same name is not written over.
        let other = dir.join("voice-1.m4a");
        fs::write(&other, "another one").expect("write");
        let there = bring(&[other], &day).expect("brought");
        assert_eq!(there[0].1, dir.join("day voice-overs/voice-1-2.m4a"));
        assert_eq!(fs::read_to_string(to(1)).expect("read"), "first");
        // No folder where there is nothing to put into it.
        let none = dir.join("none.vcproj.json");
        assert!(bring(&[gone], &none).expect("brought").is_empty());
        assert!(!beside(&none).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_sound_that_nothing_needs_is_tidied_away() {
        let data = folder("tidy-voice");
        let talks = data.join(FOLDER);
        fs::create_dir_all(&talks).expect("dir");
        for n in 1..=4 {
            fs::write(talks.join(format!("voice-{n}.m4a")), "sound").expect("write");
        }
        fs::write(talks.join("mine.txt"), "something else").expect("write");
        fs::write(
            data.join("recovery-2.json"),
            r#"{"sound":"/x/voice-1.m4a"}"#,
        )
        .expect("write");
        fs::write(
            data.join("recovered-77.json"),
            r#"half a file "voice-3.m4a"#,
        )
        .expect("write");
        let left = || {
            let mut names: Vec<_> = fs::read_dir(&talks)
                .expect("dir")
                .flatten()
                .map(|f| f.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        };
        // Fresh ones stay in any case.
        tidy(&data);
        assert_eq!(left().len(), 5);
        let later = SystemTime::now() + Duration::from_secs(60);
        tidy_before(&data, later).expect("tidied");
        assert_eq!(left(), ["mine.txt", "voice-1.m4a", "voice-3.m4a"]);
        let _ = fs::remove_dir_all(&data);
    }
}
