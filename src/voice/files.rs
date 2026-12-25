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
use crate::model::Project;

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

/// Points the voice-overs and voice notes of a project just read from `file` at their sound
/// where the project says nothing right any more: in the folder of this
/// project file, or that of another one beside it, as when files were renamed.
/// Returns the names of those whose sound is nowhere.
pub fn find(project: &mut Project, file: &Path) -> Vec<String> {
    let own = beside(file);
    let others = || {
        let there = fs::read_dir(file.parent()?).ok()?;
        let mut folders: Vec<PathBuf> = there
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.to_string_lossy().ends_with(FOLDER) && p.is_dir())
            .collect();
        folders.sort();
        Some(folders)
    };
    let mut folders: Option<Vec<PathBuf>> = None;
    let mut silent = Vec::new();
    for v in project.sounds_mut() {
        let name = v.sound.file_name().unwrap_or_default().to_owned();
        // Not a file of the app's: a project from somebody else must not get
        // hold of others, to be copied beside it and shared.
        if !name.to_str().is_some_and(is_name) {
            *v.sound = own.join("voice-0.m4a");
        } else if !v.sound.is_file() {
            let folders = folders.get_or_insert_with(|| others().unwrap_or_default());
            let found = std::iter::once(&own)
                .chain(folders.iter())
                .map(|f| f.join(&name))
                .find(|p| p.is_file());
            // Where it belongs, should it come later.
            *v.sound = found.unwrap_or_else(|| own.join(&name));
        }
        if !v.sound.is_file() {
            silent.push(v.name);
        }
    }
    silent
}

/// Copies those of `sounds` that are not there yet into the folder of the
/// project file `project`. Returns each old place with its new one.
pub fn bring(sounds: &[PathBuf], project: &Path) -> Result<Vec<(PathBuf, PathBuf)>> {
    let folder = beside(project);
    let mut brought = Vec::new();
    for from in sounds {
        let Some(name) = from.file_name() else {
            continue;
        };
        let here = folder.join(name);
        if *from == here {
            continue;
        }
        // One that is missing must not keep the rest from being saved. It may
        // be here from before, as when the project was on a stick meanwhile.
        if !from.is_file() {
            if here.is_file() {
                brought.push((from.clone(), here));
            }
            continue;
        }
        let size = |p: &Path| fs::metadata(p).map(|m| m.len()).ok();
        // Another recording that has this name by chance stays as it is.
        let stem = from.file_stem().unwrap_or_default().to_string_lossy();
        let mut to = here;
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
            fs::copy(from, part.path())
                .and_then(|_| crate::sys::wait_for_disk(part.path()))
                .with_context(|| format!("writing {}", to.display()))?;
            // Windows may refuse the name.
            to = part.commit()?.path;
            crate::sys::folder_to_disk(&to);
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
        // Back from a stick that is not plugged in any more.
        let stick = dir.join("stick").join("voice-1.m4a");
        assert_eq!(
            bring(std::slice::from_ref(&stick), &day).expect("brought"),
            [(stick, to(1))]
        );
        // No folder where there is nothing to put into it.
        let none = dir.join("none.vcproj.json");
        assert!(bring(&[gone], &none).expect("brought").is_empty());
        assert!(!beside(&none).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sound_is_found_after_files_were_renamed() {
        let dir = folder("find-voice");
        let talk = |name: &str, sound: PathBuf| {
            let mut v = crate::model::coaching::tests::empty();
            (v.name, v.sound) = (name.to_owned(), sound);
            v
        };
        let gone = dir.join("day voice-overs");
        let (race, old) = (dir.join("race voice-overs"), dir.join("old voice-overs"));
        for f in [&race, &old] {
            fs::create_dir_all(f).expect("dir");
        }
        fs::write(race.join("voice-1.m4a"), "one").expect("write");
        fs::write(old.join("voice-2.m4a"), "two").expect("write");
        fs::write(dir.join("secret"), "nobody's business").expect("write");
        let mut p = Project::new();
        p.voice_overs = vec![
            talk("One", gone.join("voice-1.m4a")),
            talk("Two", gone.join("voice-2.m4a")),
            talk("Three", gone.join("voice-3.m4a")),
            talk("Four", dir.join("secret")),
        ];
        let silent = find(&mut p, &dir.join("race.vcproj.json"));
        assert_eq!(silent, ["Three", "Four"]);
        let at: Vec<_> = p.voice_overs.iter().map(|v| v.sound.clone()).collect();
        let want = [
            race.join("voice-1.m4a"),
            old.join("voice-2.m4a"),
            race.join("voice-3.m4a"),
            race.join("voice-0.m4a"),
        ];
        assert_eq!(at, want);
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
