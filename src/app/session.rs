//! Autosave, crash recovery and the recent-projects list.
//!
//! While the project has unsaved changes it is written every minute to
//! `$XDG_DATA_HOME/paddlecompare/recovery.json` together with the path it
//! belongs to. A clean exit or a save removes the file, so finding it at
//! start-up means the last session ended without saving. It is then set aside
//! as `recovered-….json`, where nothing but the user's own Restore or Discard
//! touches it, and a restore is offered (again at every start until answered).
//! Several copies of the app can run at once, each with its own recovery file
//! (see [`RecoverySlot`]).
//! Recent projects live in `$XDG_CONFIG_HOME/paddlecompare/recent.json`.
//! Where you were in each project (tab, clip, frame) is kept in
//! `$XDG_DATA_HOME/paddlecompare/positions.json` and put back on opening.

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use slint::ComponentHandle;

use super::Controller;
use super::convert::strings;
use crate::model::{PROJECT_FORMAT_VERSION, Project};
use crate::{AppBridge, AppWindow, dirs};

const RECENT_LIMIT: usize = 10;

/// This copy's own recovery file. A second copy of the app running at the
/// same time gets another one: `recovery.json`, `recovery-2.json`, … The lock
/// file beside each is held for as long as its copy runs, and the system lets
/// go of it even after a crash, so a recovery file whose lock is free belongs
/// to a session that has ended.
#[derive(Debug)]
pub struct RecoverySlot {
    file: PathBuf,
    /// `None` where the folder is on a disk that cannot lock files.
    _lock: Option<fs::File>,
}

/// Far more copies than anyone runs at once.
const SLOTS: usize = 64;

impl RecoverySlot {
    /// Takes slot `n`, unless a running copy has it.
    fn take(dir: &Path, n: usize) -> Option<Self> {
        let name = slot_name(n);
        let open = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(lock_name(n)));
        let lock = match open.map(|f| (f.try_lock(), f)) {
            Ok((Err(fs::TryLockError::WouldBlock), _)) => return None,
            Ok((Ok(()), f)) => Some(f),
            _ => None,
        };
        Some(Self {
            file: dir.join(format!("{name}.json")),
            _lock: lock,
        })
    }

    /// Sets aside what ended sessions left in `dir` and takes the first free
    /// slot for this one.
    pub(super) fn claim(dir: &Path) -> Option<Self> {
        let _ = fs::create_dir_all(dir);
        let mut own = None;
        for n in 0..SLOTS {
            // Later slots only matter if a copy once used them.
            if own.is_some() && !dir.join(format!("recovery-{}.lock", n + 1)).exists() {
                continue;
            }
            if let Some(slot) = Self::take(dir, n) {
                set_aside(&slot.file);
                own.get_or_insert(slot);
            }
        }
        own
    }

    /// Ends the session of this slot, for tests. A program that another test
    /// is starting at this moment has the lock file open too, for an instant,
    /// and closing ours would leave it locked for that long.
    #[cfg(test)]
    pub(super) fn end(self) {
        if let Some(lock) = &self._lock {
            lock.unlock().expect("unlock");
        }
    }
}

/// Whether another copy of the app is open besides the one with the slot
/// `own` (`None`: this one has none yet).
pub fn others_running(own: Option<&RecoverySlot>) -> bool {
    dirs::data()
        .is_some_and(|dir| running(&dir) > usize::from(own.is_some_and(|s| s._lock.is_some())))
}

/// How many copies hold a slot in `dir`.
fn running(dir: &Path) -> usize {
    (0..SLOTS)
        .filter(|&n| {
            fs::File::options()
                .write(true)
                .open(dir.join(lock_name(n)))
                .is_ok_and(|f| matches!(f.try_lock(), Err(fs::TryLockError::WouldBlock)))
        })
        .count()
}

fn slot_name(n: usize) -> String {
    if n == 0 {
        "recovery".to_owned()
    } else {
        format!("recovery-{}", n + 1)
    }
}

fn lock_name(n: usize) -> String {
    format!("{}.lock", slot_name(n))
}

/// Moves an ended session's recovery file out of the way of this session's
/// autosaves. An unreadable file stays where it is; one of a newer version of
/// the app waits for that.
fn set_aside(file: &Path) {
    let kept = |_: &&Path| read_recovery(file).is_some() || is_newer(file);
    let Some(dir) = file.parent().filter(kept) else {
        return;
    };
    let mut stamp = fs::metadata(file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis());
    let mut to = dir.join(format!("recovered-{stamp:015}.json"));
    while to.exists() {
        stamp += 1;
        to = dir.join(format!("recovered-{stamp:015}.json"));
    }
    let _ = fs::rename(file, to);
}

/// Recovered work nobody has answered for yet, newest first.
fn waiting_recoveries(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("recovered-") && n.ends_with(".json"))
        })
        .filter(|p| read_recovery(p).is_some())
        .collect();
    found.sort();
    found.reverse();
    found
}

fn read_recovery(file: &Path) -> Option<Recovery> {
    fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str::<Recovery>(&t).ok())
        .filter(|r| r.project.version <= PROJECT_FORMAT_VERSION)
}

/// Whether a newer version of the app wrote this: here part of the work would
/// be missing, without a word.
fn is_newer(file: &Path) -> bool {
    let value = fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    value
        .and_then(|v| v["project"]["version"].as_u64())
        .is_some_and(|v| v > u64::from(PROJECT_FORMAT_VERSION))
}

/// The recovered work the banner is about: the newest one waiting.
fn offered_recovery() -> Option<PathBuf> {
    waiting_recoveries(&dirs::data()?).into_iter().next()
}

fn recent_file() -> Option<PathBuf> {
    dirs::config().map(|d| d.join("recent.json"))
}

#[derive(Serialize, Deserialize)]
struct Recovery {
    /// Where the project was saved, if it ever was.
    path: Option<PathBuf>,
    /// What the file there held when it was last read or written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    on_disk: Option<u64>,
    /// With the clip that was being cut, even if it was not saved yet.
    project: Project,
}

/// For settings, lists and the like: a crash of the app never leaves half a
/// file. The user's own work also has to outlast a power cut, see
/// [`write_safely`](crate::sys::write_safely).
pub(super) fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text)?;
    fs::rename(tmp, path)
}

/// `name.json` in `dir`, or `name-2.json`, … if there is such a file already.
pub(super) fn free_file(dir: &Path, name: &str) -> PathBuf {
    let numbered = (2..).map(|n| dir.join(format!("{name}-{n}.json")));
    std::iter::once(dir.join(format!("{name}.json")))
        .chain(numbered)
        .find(|p| !p.exists())
        .unwrap_or_default()
}

fn load_recent() -> Vec<PathBuf> {
    recent_file()
        .and_then(|f| fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Empties the recent-projects list.
pub(super) fn clear_recent() {
    if let Some(file) = recent_file() {
        let _ = write_atomic(&file, "[]");
    }
}

/// Moves `path` to the front of `list`, keeping at most `RECENT_LIMIT`.
fn push_recent(list: &mut Vec<PathBuf>, path: &Path) {
    list.retain(|p| p != path);
    list.insert(0, path.to_path_buf());
    list.truncate(RECENT_LIMIT);
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let app = ui.global::<AppBridge>();
    on!(ctrl, app, on_open_recent, |c, i| {
        let list = load_recent();
        if let Some(path) = usize::try_from(i).ok().and_then(|i| list.get(i)) {
            c.unless_unsaved(super::unsaved::Pending::OpenPath(path.clone()));
        }
    });
    on!(ctrl, app, on_restore_recovery, |c| c
        .unless_unsaved(super::unsaved::Pending::Restore));
    on!(ctrl, app, on_discard_recovery, |c| {
        if let Some(file) = offered_recovery()
            && let Err(e) = fs::remove_file(&file)
        {
            c.set_error(format!("Could not discard the recovered work: {e}"));
        }
        c.offer_recovery();
    });
    app.set_hw_decode(crate::video::hardware_decoding());
    on!(ctrl, app, on_set_hw_decode, |c, on| {
        crate::video::set_hardware_decoding(on);
        if let Some(ui) = c.ui.upgrade() {
            super::settings::save(&ui);
        }
        c.engine
            .set_options(super::proxy_options(c.preview_index()));
        c.rerender();
        let failed = on && !crate::video::hardware_available();
        // Said in the status bar now, so not in a banner as well.
        c.gpu_note_shown.set(failed);
        if !on
            && c.ui
                .upgrade()
                .is_some_and(|ui| ui.global::<AppBridge>().get_notice() == super::gpu_note())
        {
            c.show_notice("", false);
        }
        c.with_ui(|ui| ui.global::<AppBridge>().set_hw_failed(failed));
        c.set_status(match (on, failed) {
            (false, _) => "GPU decoding off",
            (true, false) => {
                "GPU decoding on: files the graphics card can't decode still use the processor"
            }
            (true, true) => super::gpu_note(),
        });
    });

    ctrl.refresh_recent();
    *ctrl.recovery.borrow_mut() = dirs::data().as_deref().and_then(RecoverySlot::claim);
    ctrl.offer_recovery();
}

impl Controller {
    /// Shows the banner for recovered work still waiting, or hides it.
    fn offer_recovery(&self) {
        let offer = offered_recovery().and_then(|f| read_recovery(&f));
        let label = offer.as_ref().map(|r| {
            let name = r.path.as_deref().and_then(Path::file_name).map_or_else(
                || "an unsaved project".to_owned(),
                |n| n.to_string_lossy().into_owned(),
            );
            format!("Unsaved changes to {name} were recovered from an earlier session.")
        });
        self.with_ui(|ui| {
            let app = ui.global::<AppBridge>();
            app.set_recovery_available(label.is_some());
            app.set_recovery_label(label.unwrap_or_default().into());
        });
    }

    /// Writes the recovery file if anything is unsaved; `true` once written.
    /// With nothing unsaved (any more), there is none.
    pub(super) fn autosave(&self) -> bool {
        let Some(file) = self.recovery_file() else {
            return false;
        };
        if !self.has_unsaved_work() {
            self.clear_recovery();
            return false;
        }
        let text = {
            let st = self.state.borrow();
            let mut project = st.project.clone();
            st.editor.keep_unsaved_clip(&mut project);
            self.add_voice_so_far(&mut project);
            project.version = project.version_needed();
            let recovery = Recovery {
                path: st.path.clone(),
                on_disk: st.on_disk,
                project,
            };
            match serde_json::to_string(&recovery) {
                Ok(t) => t,
                Err(_) => return false,
            }
        };
        if let Err(e) = write_atomic(&file, &text) {
            self.set_file_error(format!("Could not save the crash-recovery copy: {e}"));
            return false;
        }
        // Without waiting: this happens while the user works or watches.
        crate::sys::send_to_disk(file);
        true
    }

    fn recovery_file(&self) -> Option<PathBuf> {
        self.recovery.borrow().as_ref().map(|r| r.file.clone())
    }

    pub(super) fn clear_recovery(&self) {
        if let Some(f) = self.recovery_file() {
            let _ = fs::remove_file(f);
        }
    }

    /// Opens the recovered work the banner is about. The set-aside copy goes
    /// only once the work is in this session's own recovery file.
    pub(super) fn restore_recovery(self: &Rc<Self>) {
        let Some((file, mut r)) =
            offered_recovery().and_then(|f| read_recovery(&f).map(|r| (f, r)))
        else {
            self.offer_recovery();
            self.set_file_error("The recovered work could not be read");
            return;
        };
        super::voice_ui::whole_voices(&mut r.project);
        self.open_checked(
            r.project,
            r.path,
            super::unsaved::Pending::Restore,
            move |c| {
                c.state.borrow_mut().on_disk = r.on_disk;
                c.mark_dirty();
                if c.autosave() {
                    let _ = fs::remove_file(&file);
                }
                c.offer_recovery();
                c.set_status("Recovered unsaved work: save it to keep it");
            },
        );
    }

    pub(super) fn remember_recent(&self, path: &Path) {
        let mut list = load_recent();
        push_recent(&mut list, path);
        if let (Some(file), Ok(text)) = (recent_file(), serde_json::to_string_pretty(&list)) {
            let _ = write_atomic(&file, &text);
        }
        self.refresh_recent();
    }

    pub(super) fn refresh_recent(&self) {
        let names: Vec<String> = load_recent()
            .iter()
            .map(|p| {
                let name = p.file_name().map_or_else(
                    || p.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                let dir = p
                    .parent()
                    .map(|d| d.display().to_string())
                    .unwrap_or_default();
                format!("{name}  —  {dir}")
            })
            .collect();
        self.with_ui(|ui| ui.global::<AppBridge>().set_recent_projects(strings(names)));
    }

    /// Clean exit: the recovery file is only for crashes.
    pub fn shutdown(&self) {
        self.end_voice();
        self.stop_tracking();
        // These wait for the ffmpeg program to be gone.
        self.vmaf.borrow_mut().take();
        self.cancel_export();
        self.export.borrow_mut().take();
        self.share_job.borrow_mut().take();
        self.remember_position();
        if self.leaving.get() || !self.has_unsaved_work() {
            self.clear_recovery();
        } else {
            // Unsaved work at exit is kept for the next start rather than lost.
            self.autosave();
        }
    }
}

const POSITIONS_LIMIT: usize = 50;

/// Where the user was in one project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Position {
    path: PathBuf,
    tab: i32,
    clip: Option<u64>,
    frame: u64,
    master: i64,
}

fn positions_file() -> Option<PathBuf> {
    dirs::data().map(|d| d.join("positions.json"))
}

fn load_positions() -> Vec<Position> {
    positions_file()
        .and_then(|f| fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Newest first, one entry per project, capped.
fn push_position(list: &mut Vec<Position>, pos: Position) {
    list.retain(|p| p.path != pos.path);
    list.insert(0, pos);
    list.truncate(POSITIONS_LIMIT);
}

impl Controller {
    /// Notes the tab, clip and frames of the open (saved) project.
    pub(super) fn remember_position(&self) {
        let pos = {
            let st = self.state.borrow();
            let Some(path) = st.path.clone() else { return };
            let tab = self
                .ui
                .upgrade()
                .map_or(0, |ui| ui.global::<AppBridge>().get_current_tab());
            Position {
                path,
                tab,
                clip: st.editor.editing.map(|c| c.0),
                frame: st.editor.frame,
                master: st.compare.master,
            }
        };
        let mut list = load_positions();
        if list.first() == Some(&pos) {
            return;
        }
        push_position(&mut list, pos);
        if let (Some(file), Ok(text)) = (positions_file(), serde_json::to_string(&list)) {
            let _ = write_atomic(&file, &text);
        }
    }

    /// Goes back to where the user was in the project at `path`, if known.
    pub(super) fn restore_position(&self, path: &Path) {
        let Some(pos) = load_positions().into_iter().find(|p| p.path == path) else {
            return;
        };
        if let Some(id) = pos.clip {
            self.select_clip_by_id(crate::model::ClipId(id));
            self.seek_editor(pos.frame as i64);
        }
        self.state.borrow_mut().compare.master = pos.master;
        self.with_ui(|ui| {
            ui.global::<AppBridge>()
                .set_current_tab(pos.tab.clamp(0, 2))
        });
        self.refresh_compare_structure();
        self.refresh_leaderboard();
        self.seek_master(pos.master);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovered_work_waits_until_it_is_answered() {
        let dir = std::env::temp_dir().join(format!("rvc-recovery-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let write = |name: &str| {
            let r = Recovery {
                path: Some(name.into()),
                on_disk: None,
                project: Project::new(),
            };
            fs::write(
                dir.join("recovery.json"),
                serde_json::to_string(&r).expect("json"),
            )
            .expect("write");
        };
        let start = || RecoverySlot::claim(&dir).expect("slot");
        start().end();
        assert!(waiting_recoveries(&dir).is_empty());
        write("first.json");
        start().end();
        // This session's autosaves and clean exit leave the old work alone.
        assert!(!dir.join("recovery.json").exists());
        std::thread::sleep(std::time::Duration::from_millis(5));
        write("second.json");
        assert_eq!(waiting_recoveries(&dir).len(), 1);
        start().end();
        let names: Vec<_> = waiting_recoveries(&dir)
            .iter()
            .filter_map(|f| read_recovery(f)?.path)
            .collect();
        assert_eq!(
            names,
            [PathBuf::from("second.json"), PathBuf::from("first.json")],
            "newest first, none lost"
        );
        // Work of a newer version is not offered, but waits for it.
        let newer = r#"{"path":null,"project":{"version":9999,"clips":[]}}"#;
        fs::write(dir.join("recovery.json"), newer).expect("write");
        start().end();
        assert_eq!(waiting_recoveries(&dir).len(), 2);
        assert!(!dir.join("recovery.json").exists());
        assert!(
            fs::read_dir(&dir)
                .expect("dir")
                .flatten()
                .any(|f| { fs::read_to_string(f.path()).is_ok_and(|t| t == newer) })
        );
        // Damaged files are never offered.
        fs::write(dir.join("recovery.json"), "{").expect("write");
        start().end();
        assert_eq!(waiting_recoveries(&dir).len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn copies_running_together_keep_their_own_recovery_files() {
        let dir = std::env::temp_dir().join(format!("rvc-copies-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let save = |slot: &RecoverySlot, name: &str| {
            let r = Recovery {
                path: Some(name.into()),
                on_disk: None,
                project: Project::new(),
            };
            fs::write(&slot.file, serde_json::to_string(&r).expect("json")).expect("write");
        };
        let first = RecoverySlot::claim(&dir).expect("slot");
        save(&first, "first.json");
        // The second leaves the first one's live file alone.
        let second = RecoverySlot::claim(&dir).expect("slot");
        assert_ne!(first.file, second.file);
        assert!(first.file.exists() && waiting_recoveries(&dir).is_empty());
        save(&second, "second.json");
        // Both crash: the next start offers both.
        first.end();
        second.end();
        let next = RecoverySlot::claim(&dir).expect("slot");
        let mut names: Vec<_> = waiting_recoveries(&dir)
            .iter()
            .filter_map(|f| read_recovery(f)?.path)
            .collect();
        names.sort();
        assert_eq!(
            names,
            [PathBuf::from("first.json"), PathBuf::from("second.json")]
        );
        assert!(!next.file.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn positions_keep_one_entry_per_project_newest_first() {
        let pos = |p: &str, frame| Position {
            path: p.into(),
            tab: 1,
            clip: Some(3),
            frame,
            master: 0,
        };
        let mut list = Vec::new();
        for i in 0..60 {
            push_position(&mut list, pos(&format!("/p/{i}.json"), i));
        }
        assert_eq!(list.len(), POSITIONS_LIMIT);
        push_position(&mut list, pos("/p/30.json", 99));
        assert_eq!(list[0], pos("/p/30.json", 99));
        assert_eq!(
            list.iter()
                .filter(|p| p.path == Path::new("/p/30.json"))
                .count(),
            1
        );
    }

    #[test]
    fn recent_list_moves_to_front_and_caps() {
        let mut list = Vec::new();
        for i in 0..12 {
            push_recent(&mut list, Path::new(&format!("/p/{i}.json")));
        }
        push_recent(&mut list, Path::new("/p/5.json"));
        assert_eq!(list.len(), RECENT_LIMIT);
        assert_eq!(list[0], PathBuf::from("/p/5.json"));
        assert_eq!(list[1], PathBuf::from("/p/11.json"));
        assert_eq!(list.iter().filter(|p| p.ends_with("5.json")).count(), 1);
    }
}
