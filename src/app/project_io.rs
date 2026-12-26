//! File dialogs, source import (probed off the UI thread) and project save/load.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::thread;

use rfd::AsyncFileDialog;
use slint::ComponentHandle;

use super::convert::counted;
use super::jobs::Job;
use super::unsaved::Pending;
use super::{Controller, EditorSession, with_controller};
use crate::model::{Project, SourceId, SourceVideo};
use crate::video;
use crate::{AppBridge, AppWindow, EditorBridge};

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mkv", "mov", "webm", "avi", "mts", "m2ts", "ts",
];

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    bind_file_drop(ctrl, ui);
    let app = ui.global::<AppBridge>();
    let editor = ui.global::<EditorBridge>();

    on!(ctrl, editor, on_import_sources, |c| c
        .spawn(Controller::import_sources));
    on!(ctrl, app, on_open_project, |c| c
        .unless_unsaved(Pending::Open));
    on!(ctrl, app, on_save_project, |c| {
        c.spawn(|c| async move {
            Controller::save_project(c, false).await;
        });
    });
    on!(ctrl, app, on_save_project_as, |c| {
        c.spawn(|c| async move {
            Controller::save_project(c, true).await;
        });
    });
    on!(ctrl, app, on_set_proxy, |c, index| {
        c.preview_chosen();
        c.engine.set_options(super::proxy_options(index));
        c.with_ui(|ui| {
            ui.global::<AppBridge>().set_proxy_index(index);
            super::settings::save(ui);
        });
        c.rerender();
    });
    on!(ctrl, app, on_locate_missing, |c| c
        .spawn(Controller::locate_missing));
    on!(ctrl, app, on_cancel_open, |c| c.cancel_open());
    on!(ctrl, app, on_dismiss_notice, |c| c.dismiss_notice());
    on!(ctrl, app, on_new_project, |c| c
        .unless_unsaved(Pending::New));
    on!(ctrl, app, on_open_example, |c| c
        .unless_unsaved(Pending::Example));
}

/// Files dropped on the window: a project file opens, videos are imported, and
/// a results list is read for its official times.
/// (winit reports drops on X11/XWayland; native Wayland sessions may not
/// deliver them, in which case Import… still works.)
fn bind_file_drop(ctrl: &Rc<Controller>, ui: &AppWindow) {
    use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};
    let weak = Rc::downgrade(ctrl);
    let pending: std::rc::Rc<std::cell::RefCell<Vec<PathBuf>>> = Rc::default();
    ui.window().on_winit_window_event(move |_, event| {
        match event {
            WindowEvent::HoveredFile(_) => {
                if let Some(c) = weak.upgrade() {
                    c.set_status("Drop to import");
                }
            }
            WindowEvent::DroppedFile(path) => {
                // One event per file: gather them, then handle the batch once
                // the event loop is idle.
                let first = pending.borrow().is_empty();
                pending.borrow_mut().push(path.clone());
                if first {
                    let (weak, pending) = (weak.clone(), Rc::clone(&pending));
                    slint::Timer::single_shot(std::time::Duration::from_millis(50), move || {
                        let paths = std::mem::take(&mut *pending.borrow_mut());
                        if let Some(c) = weak.upgrade() {
                            c.handle_dropped(paths);
                        }
                    });
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

/// Answers `--version` and `--help`; `None` = start the app.
pub fn command_line_answer(args: impl IntoIterator<Item = std::ffi::OsString>) -> Option<String> {
    let version = format!(
        "PaddleCompare {}\nBy {}\n",
        env!("CARGO_PKG_VERSION"),
        env!("CARGO_PKG_AUTHORS")
    );
    args.into_iter().find_map(|a| match a.to_str()? {
        "--version" | "-V" => Some(version.clone()),
        "--help" | "-h" => Some(format!(
            "{version}{}\n\nUsage: paddlecompare [PROJECT | VIDEO...]\n\n  -h, --help     Show this help\n  -V, --version  Show the version\n\nLicence: {}\n{}\n",
            env!("CARGO_PKG_DESCRIPTION"),
            env!("CARGO_PKG_LICENSE"),
            env!("CARGO_PKG_REPOSITORY"),
        )),
        _ => None,
    })
}

/// Files given on the command line ("Open with" in the file manager): a
/// project opens, videos are imported.
pub(super) fn open_arguments(ctrl: &Rc<Controller>) {
    let paths: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .filter(|a| !a.to_string_lossy().starts_with('-'))
        .filter_map(|a| std::path::absolute(PathBuf::from(a)).ok())
        .collect();
    if !paths.is_empty() {
        ctrl.handle_dropped(paths);
    }
}

/// Files opened with the app while it runs (the Finder on a Mac), or as it
/// starts there.
pub fn open_files(paths: Vec<PathBuf>) {
    let _ = slint::invoke_from_event_loop(move || with_controller(|c| c.handle_dropped(paths)));
}

impl Controller {
    fn handle_dropped(self: &Rc<Self>, paths: Vec<PathBuf>) {
        let is_project = |p: &PathBuf| {
            crate::share::is_shared(p)
                || p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        };
        if let Some(project) = paths.iter().find(|p| is_project(p)) {
            self.unless_unsaved(Pending::OpenPath(project.clone()));
            return;
        }
        let ends_in = |p: &PathBuf, endings: &[&str]| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| endings.iter().any(|v| v.eq_ignore_ascii_case(e)))
        };
        let results = paths
            .iter()
            .find(|p| ends_in(p, crate::results::EXTENSIONS))
            .cloned();
        let videos: Vec<PathBuf> = paths
            .into_iter()
            .filter(|p| ends_in(p, VIDEO_EXTENSIONS))
            .collect();
        if videos.is_empty() {
            match results {
                Some(list) => self.open_results(list),
                None => self.set_status(
                    "Nothing to import: choose video files, a project or a results list",
                ),
            }
            return;
        }
        self.spawn(move |c| c.import_paths(videos));
    }

    /// Runs an async UI task on the Slint event loop (dialogs must not block it).
    pub(super) fn spawn<F, Fut>(self: &Rc<Self>, task: F)
    where
        F: FnOnce(Rc<Self>) -> Fut,
        Fut: Future<Output = ()> + 'static,
    {
        if let Err(e) = slint::spawn_local(task(Rc::clone(self))) {
            self.set_error(format!("Internal error: {e}"));
        }
    }

    async fn import_sources(self: Rc<Self>) {
        let Some(files) = AsyncFileDialog::new()
            .set_title("Import videos")
            .add_filter("Video", VIDEO_EXTENSIONS)
            .add_filter("All files", &["*"])
            .pick_files()
            .await
        else {
            return;
        };
        let paths: Vec<PathBuf> = files.into_iter().map(|f| f.path().to_path_buf()).collect();
        self.import_paths(paths).await;
    }

    /// Probes and adds video files (dialog or drag-and-drop).
    pub(super) async fn import_paths(self: Rc<Self>, paths: Vec<PathBuf>) {
        self.job_running(
            Job::Import,
            format!("Checking {}…", counted(paths.len(), "video")),
            None,
        );
        let project_no = self.project_no.get();

        // Opening containers can take a while (network mounts, huge MKVs): probe off-thread.
        let (tx, rx) = futures_channel::oneshot::channel();
        thread::spawn(move || {
            let results = on_threads(&paths, |p| probe_source(p));
            let _ = tx.send(results.into_iter().zip(paths).collect::<Vec<_>>());
        });
        let results = rx.await;
        self.job_ended(Job::Import);
        let Ok(results) = results else {
            self.set_error("Import failed: the file check stopped unexpectedly");
            return;
        };

        if self.project_no.get() != project_no {
            self.set_status("Import stopped: another project was opened meanwhile");
            return;
        }

        let mut added = Vec::<SourceId>::new();
        let mut errors = Vec::new();
        {
            let mut state = self.state.borrow_mut();
            for (result, path) in results {
                match result {
                    Ok(source) => added.push(state.project.add_source(source)),
                    Err(e) => errors.push(format!("{}: {e}", path.display())),
                }
            }
        }
        if !added.is_empty() {
            self.mark_changed();
        }
        self.filmed_ones_are_new(&added);
        self.refresh_sources();
        if !added.is_empty() {
            self.auto_build_proxies();
        }
        self.set_status(format!("Imported {}", counted(added.len(), "video")));
        if !errors.is_empty() {
            self.set_error(format!(
                "Could not import {}: {}",
                counted(errors.len(), "file"),
                errors.join("; ")
            ));
        }

        let no_active = self.state.borrow().editor.active.is_none();
        if no_active && let Some(first) = added.first() {
            let index = self
                .state
                .borrow()
                .project
                .sources
                .iter()
                .position(|s| s.id == *first);
            if let Some(index) = index {
                self.select_source(super::to_i32(index));
            }
        }
    }

    pub(super) async fn open_project(self: Rc<Self>) {
        let Some(file) = AsyncFileDialog::new()
            .set_title("Open project")
            .add_filter("PaddleCompare project", &["json", crate::share::EXTENSION])
            .pick_file()
            .await
        else {
            return;
        };
        // Work may have been done while the file window was on screen.
        self.go_on_with(Pending::OpenPath(file.path().to_path_buf()));
    }

    /// Loads a project file (Open…, Recent, or dropped on the window). The
    /// file and its videos are checked on another thread; the window shows
    /// "Opening…" with a way out meanwhile.
    pub(super) fn open_path(self: &Rc<Self>, path: PathBuf) {
        if crate::share::is_shared(&path) {
            self.open_shared(path, None);
        } else {
            self.open_file(path, None);
        }
    }

    /// [`open_path`](Self::open_path) for a project file; `said` tells more
    /// than that it was opened.
    pub(super) fn open_file(self: &Rc<Self>, path: PathBuf, said: Option<String>) {
        let ticket = self.opening.get() + 1;
        self.opening.set(ticket);
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        self.with_ui(|ui| ui.global::<AppBridge>().set_opening(name.into()));
        self.spawn(move |c| async move {
            let (tx, rx) = futures_channel::oneshot::channel();
            let file = path.clone();
            thread::spawn(move || {
                let _ = tx.send(load_project(&file));
            });
            let loaded = rx.await;
            if c.opening.get() != ticket {
                return; // cancelled, or another project was asked for
            }
            c.with_ui(|ui| ui.global::<AppBridge>().set_opening("".into()));
            match loaded {
                // Something was changed while it was read.
                Ok(Ok(_)) if !c.may_be_replaced() => c.go_on_with(Pending::OpenPath(path)),
                Ok(Ok(loaded)) => {
                    let summary = loaded.summary();
                    c.clear_file_error();
                    let on_disk = loaded.on_disk;
                    c.replace_project(loaded.project, Some(path.clone()));
                    c.state.borrow_mut().on_disk = on_disk;
                    c.remember_recent(&path);
                    c.restore_position(&path);
                    let said = said.unwrap_or_else(|| format!("Opened {}", path.display()));
                    c.after_opening(summary, said);
                }
                Ok(Err(e)) => {
                    c.set_file_error(format!("Could not open {}: {e:#}", path.display()));
                }
                Err(_) => c.set_file_error(format!("Could not open {}", path.display())),
            }
        });
    }

    fn cancel_open(&self) {
        self.unpacking
            .borrow()
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.opening.set(self.opening.get() + 1);
        self.with_ui(|ui| ui.global::<AppBridge>().set_opening("".into()));
        self.set_status("Opening cancelled");
    }

    /// Opens the project that comes with the app as one that is not saved yet,
    /// so that it is always there as it was.
    pub(super) fn open_example(self: &Rc<Self>) {
        match crate::example::project() {
            Ok(project) => self.open_checked(project, None, Pending::Example, |c| {
                c.set_status("The example project: look around and try things out");
            }),
            Err(e) => self.set_file_error(format!("Could not open the example project: {e:#}")),
        }
    }

    /// Opens a project that is already in memory the way
    /// [`open_path`](Self::open_path) opens a file, then runs `then`. If
    /// something is changed meanwhile, `again` asks about that first.
    pub(super) fn open_checked(
        self: &Rc<Self>,
        project: Project,
        path: Option<PathBuf>,
        again: Pending,
        then: impl FnOnce(&Rc<Self>) + 'static,
    ) {
        let ticket = self.opening.get() + 1;
        self.opening.set(ticket);
        self.with_ui(|ui| {
            let name = match again {
                Pending::Example => "the example project",
                _ => "recovered work",
            };
            ui.global::<AppBridge>().set_opening(name.into());
        });
        self.spawn(move |c| async move {
            let (tx, rx) = futures_channel::oneshot::channel();
            let file = path.clone();
            thread::spawn(move || {
                let _ = tx.send(check_project(project, file.as_deref()));
            });
            let loaded = rx.await;
            if c.opening.get() != ticket {
                return;
            }
            c.with_ui(|ui| ui.global::<AppBridge>().set_opening("".into()));
            let Ok(loaded) = loaded else {
                c.set_file_error("Could not open the project");
                return;
            };
            if !c.may_be_replaced() {
                c.go_on_with(again);
                return;
            }
            let summary = loaded.summary();
            c.clear_file_error();
            c.replace_project(loaded.project, path);
            c.after_opening(summary, String::new());
            then(&c);
        });
    }

    /// Notices and background work after a project is shown.
    fn after_opening(&self, (fixed, missing, silent): Summary, status: String) {
        self.tidy_proxies();
        self.auto_build_proxies();
        self.set_status(status);
        let fixed = (!fixed.is_empty()).then(|| fixed.join("; "));
        if fixed.is_some() {
            self.mark_dirty();
            self.set_status("Project updated on opening");
        }
        self.show_project_notice(fixed, &missing, &silent);
    }

    /// Saves the project (asking for a file if needed); `true` once saved.
    pub(super) async fn save_project(self: Rc<Self>, choose_path: bool) -> bool {
        let project_no = self.project_no.get();
        let existing = self.state.borrow().path.clone();
        let path = match existing {
            Some(p) if !choose_path => {
                if !self.may_save_over(&p).await {
                    self.set_status("Not saved");
                    return false;
                }
                p
            }
            _ => {
                let Some(file) = AsyncFileDialog::new()
                    .set_title("Save project")
                    .add_filter("PaddleCompare project", &["json"])
                    .set_file_name("project.vcproj.json")
                    .save_file()
                    .await
                else {
                    return false;
                };
                let typed = file.path().to_path_buf();
                let path = project_file(&typed);
                // The file dialog asked about the name as typed, not this one.
                if path != typed && !self.may_replace(std::iter::once(path.as_path())).await {
                    return false;
                }
                path
            }
        };
        if let Err(e) = self.bring_voices(&path).await {
            self.set_file_error(format!(
                "Could not save the project: its recordings could not be copied: {e:#}"
            ));
            return false;
        }
        if self.project_no.get() != project_no {
            // The name was chosen for a project that is no longer open.
            self.set_file_error(format!(
                "Nothing was saved as {}: another project was opened while the save dialog was open",
                path.display()
            ));
            return false;
        }
        let result = self.state.borrow().project.save(&path);
        match result {
            Ok(on_disk) => {
                {
                    let mut state = self.state.borrow_mut();
                    state.path = Some(path.clone());
                    state.on_disk = Some(on_disk);
                    state.dirty = false;
                }
                self.clear_file_error();
                self.refresh_title();
                self.remember_recent(&path);
                self.remember_position();
                self.clear_recovery();
                self.set_status(if self.state.borrow().editor.has_unsaved_clip() {
                    format!(
                        "Saved {}, without the clip you are cutting: press Save clip to add it",
                        path.display()
                    )
                } else {
                    format!("Saved {}", path.display())
                });
                self.show_notice("", false);
                true
            }
            Err(e) => {
                self.set_file_error(format!("Could not save the project: {e:#}"));
                false
            }
        }
    }

    /// Asks before replacing what someone else has saved in the project file
    /// at `path` since it was read or written here.
    async fn may_save_over(&self, path: &Path) -> bool {
        let known = self.state.borrow().on_disk;
        let there = Project::fingerprint(path);
        if known.is_none() || there.is_none() || known == there {
            return true;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.agreed(
            &format!("Replace \"{name}\"?"),
            "This file was changed after you opened it or last saved it here: in a second PaddleCompare window, or on another computer. Saving now replaces those changes with yours.\n\nTo keep both, choose Cancel, then File → Save as… and another name.",
            "Replace",
        )
        .await
    }

    /// Shows (or with empty text hides) the notice banner.
    pub(super) fn show_notice(&self, text: &str, can_save: bool) {
        self.with_ui(|ui| {
            let a = ui.global::<AppBridge>();
            a.set_notice(text.into());
            a.set_notice_can_save(can_save);
            a.set_notice_can_locate(false);
            a.set_notice_can_straighten(false);
        });
    }

    /// Videos the project points to that are not on disk.
    fn missing_sources(&self) -> Vec<(crate::model::SourceId, String)> {
        let st = self.state.borrow();
        st.project
            .sources
            .iter()
            .filter(|s| !s.file_path.exists())
            .map(|s| (s.id, s.display_name.clone()))
            .collect()
    }

    /// Banner about what was corrected in the project, with *Save now*, and
    /// about moved videos, with *Locate…*. None of either = no banner.
    fn show_project_notice(&self, fixed: Option<String>, missing: &[String], silent: &[String]) {
        let mut text = Vec::new();
        if !missing.is_empty() {
            text.push(format!(
                "{} not found (moved or renamed?): {}.",
                counted(missing.len(), "video"),
                missing.join(", ")
            ));
        }
        if !silent.is_empty() {
            text.push(format!(
                "The sound of “{}” was not found. It belongs in the “… voice-overs” folder beside the project.",
                silent.join("”, “")
            ));
        }
        if let Some(fixed) = &fixed {
            text.push(format!(
                "This project was updated: {fixed}. Save to keep the fix."
            ));
        }
        if text.is_empty() {
            return;
        }
        self.show_notice(&text.join(" "), fixed.is_some());
        self.with_ui(|ui| {
            ui.global::<AppBridge>()
                .set_notice_can_locate(!missing.is_empty());
        });
    }

    /// Asks for the first missing video, then looks for every other missing
    /// one in the same new folder (by file name).
    async fn locate_missing(self: Rc<Self>) {
        let missing = self.missing_sources();
        let Some((first, name)) = missing.first().cloned() else {
            self.show_notice("", false);
            return;
        };
        let project_no = self.project_no.get();
        let Some(file) = AsyncFileDialog::new()
            .set_title(format!("Locate {name}"))
            .pick_file()
            .await
        else {
            return;
        };
        if self.project_no.get() != project_no {
            return; // the dialog was about another project
        }
        let picked = file.path().to_path_buf();
        let folder = picked.parent().map(Path::to_path_buf);
        // The open clip is read again below.
        self.commit_draft();
        self.observe_history();
        let mut found = Vec::new();
        {
            let mut st = self.state.borrow_mut();
            for source in st
                .project
                .sources
                .iter_mut()
                .filter(|s| !s.file_path.exists())
            {
                let candidate = if source.id == first {
                    Some(picked.clone())
                } else {
                    let file_name = crate::model::video_file_name(&source.file_path);
                    folder
                        .as_ref()
                        .zip(file_name)
                        .map(|(d, f)| d.join(f))
                        .filter(|p| p.exists())
                };
                if let Some(path) = candidate {
                    source.file_path.clone_from(&path);
                    found.push((source.id, path));
                }
            }
        }
        self.history.borrow_mut().videos_found(&found);
        // The videos were not readable when the project opened: check them now.
        let project = self.state.borrow().project.clone();
        let (tx, rx) = futures_channel::oneshot::channel();
        thread::spawn(move || {
            let _ = tx.send(check_project(project, None));
        });
        let checked = rx.await;
        if self.project_no.get() != project_no {
            return;
        }
        let mut shortened = 0;
        if let Ok(checked) = checked {
            let mut st = self.state.borrow_mut();
            let sources = checked.project.sources;
            for s in &sources {
                shortened += st
                    .project
                    .match_source(s.id, s.fps, s.total_frames)
                    .shortened;
            }
            let shown: Vec<_> = sources
                .iter()
                .map(|s| (s.id, s.rotation, s.width, s.height))
                .collect();
            st.project.turn_sources(&shown);
            // The clip being edited is a working copy of the project's.
            if let Some(clip) = st
                .editor
                .editing
                .and_then(|id| st.project.clip(id).cloned())
            {
                (st.editor.mark_in, st.editor.mark_out, st.editor.mark_sync) = (
                    Some(clip.in_frame),
                    Some(clip.out_frame),
                    Some(clip.sync_frame),
                );
                st.editor.draft = clip;
            }
        }
        self.mark_dirty();
        self.push_draft_fields();
        self.refresh_all();
        self.rerender();
        self.auto_build_proxies();
        let left: Vec<String> = self
            .missing_sources()
            .into_iter()
            .map(|(_, name)| name)
            .collect();
        let found = counted(found.len(), "video");
        let cut = (shortened > 0).then(|| shortened_text(shortened));
        if left.is_empty() {
            let but = cut.map(|t| format!(", but {t}")).unwrap_or_default();
            self.show_notice(
                &format!("Found {found}{but}. Save to keep the new locations."),
                true,
            );
        } else {
            self.show_project_notice(cut, &left, &[]);
            self.set_status(format!("Found {found}; {} still missing", left.len()));
        }
    }

    /// Ends the background work that would change the open project or show
    /// results about it. Exports and reports have their own copy and go on.
    pub(super) fn stop_project_jobs(&self) {
        self.track_queue.borrow_mut().clear();
        self.stop_tracking();
        self.stop_auto_split();
        self.stop_sound_sync();
        self.stop_quality();
    }

    pub(super) fn replace_project(&self, project: Project, path: Option<PathBuf>) {
        self.remember_position();
        self.show_notice("", false);
        self.drop_question();
        super::lens_ui::forget_offers();
        self.stop_project_jobs();
        self.close_results();
        self.close_note();
        self.project_no.set(self.project_no.get() + 1);
        self.reset_compare_session();
        {
            let mut state = self.state.borrow_mut();
            state.project = project;
            state.path = path;
            state.on_disk = None;
            state.dirty = false;
            state.editor = EditorSession::default();
        }
        self.with_ui(|ui| {
            let b = ui.global::<EditorBridge>();
            b.set_frame(slint::Image::default());
        });
        // The work these were about is gone from the screen now.
        self.clear_recovery();
        self.let_go.borrow_mut().take();
        self.push_draft_fields();
        self.refresh_all();
        self.reset_history();
    }
}

/// A project with its videos checked.
struct Loaded {
    project: Project,
    /// What the project file held, if it came from one.
    on_disk: Option<u64>,
    /// Videos whose frame rate was corrected.
    retimed: usize,
    /// Phone videos an older build showed lying on their side.
    turned: usize,
    /// Clips whose marks contradicted each other.
    repaired: usize,
    /// Clips that went on after the end of their video.
    shortened: usize,
    /// Names of the videos that are not where the project says.
    missing: Vec<String>,
    /// And of the voice-overs without their sound.
    silent: Vec<String>,
}

/// What was corrected, in words; the missing videos; the voice-overs without
/// their sound.
type Summary = (Vec<String>, Vec<String>, Vec<String>);

impl Loaded {
    fn summary(&self) -> Summary {
        let mut fixed = Vec::new();
        if self.retimed > 0 {
            fixed.push(format!(
                "the frame rate of {} was corrected and the marks moved to match",
                counted(self.retimed, "video")
            ));
        }
        if self.turned > 0 {
            fixed.push(format!(
                "{} now shown the right way up",
                counted(self.turned, "phone video")
            ));
        }
        if self.repaired > 0 {
            fixed.push(format!(
                "{} had In, Out or other marks in an impossible order: please check them",
                counted(self.repaired, "clip")
            ));
        }
        if self.shortened > 0 {
            fixed.push(shortened_text(self.shortened));
        }
        (fixed, self.missing.clone(), self.silent.clone())
    }
}

fn shortened_text(clips: usize) -> String {
    format!(
        "the video of {} is shorter than it was, so marks after its end were moved to the end or removed: please check them",
        counted(clips, "clip")
    )
}

fn load_project(path: &Path) -> anyhow::Result<Loaded> {
    // First, so that a change in between is noticed when saving.
    let on_disk = Project::fingerprint(path);
    Ok(Loaded {
        on_disk,
        ..check_project(Project::load(path)?, Some(path))
    })
}

/// Finds videos and sound that moved together with the project `file`, takes
/// over frame rates and picture rotation that older builds got wrong, and
/// lists the missing videos.
fn check_project(mut project: Project, file: Option<&Path>) -> Loaded {
    let repaired = project.repair();
    if let Some(folder) = file.and_then(Path::parent) {
        project.find_beside(folder);
    }
    let silent = file.map_or_else(Vec::new, |f| crate::voice::files::find(&mut project, f));
    let probes = on_threads(&project.sources, |s| {
        s.file_path
            .exists()
            .then(|| video::probe(&s.file_path).ok())
    });
    let missing = project
        .sources
        .iter()
        .zip(&probes)
        .filter(|(_, p)| p.is_none())
        .map(|(s, _)| s.display_name.clone())
        .collect();
    let infos: Vec<_> = project
        .sources
        .iter()
        .map(|s| s.id)
        .zip(probes.into_iter().map(Option::flatten))
        .collect();
    let infos: Vec<_> = infos
        .into_iter()
        .filter_map(|(id, info)| Some((id, info?)))
        .collect();
    let (mut retimed, mut shortened) = (0, 0);
    for (id, info) in &infos {
        let done = project.match_source(*id, info.fps, info.total_frames);
        retimed += usize::from(done.retimed);
        shortened += done.shortened;
    }
    let shown: Vec<_> = infos
        .iter()
        .map(|(id, i)| (*id, i.rotation, i.width, i.height))
        .collect();
    let turned = project.turn_sources(&shown);
    Loaded {
        project,
        on_disk: None,
        retimed,
        turned,
        repaired,
        shortened,
        missing,
        silent,
    }
}

/// `f` of every item, a few at a time: checking a video is mostly waiting for
/// the disk or network.
fn on_threads<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let per_thread = items.len().div_ceil(6).max(1);
    thread::scope(|scope| {
        let workers: Vec<_> = items
            .chunks(per_thread)
            .map(|c| scope.spawn(|| c.iter().map(&f).collect::<Vec<R>>()))
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("file check"))
            .collect()
    })
}

fn probe_source(path: &Path) -> Result<SourceVideo, video::DecodeError> {
    let info = video::probe(path)?;
    Ok(SourceVideo {
        id: SourceId(0), // assigned by Project::add_source
        file_path: path.to_path_buf(),
        display_name: path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        ),
        total_frames: info.total_frames,
        fps: info.fps,
        width: info.width,
        height: info.height,
        rotation: info.rotation,
        lens: None,
        relative_path: None,
    })
}

/// The name a project is saved under: always a `.json` file, so it is never
/// mistaken for a video.
fn project_file(typed: &Path) -> PathBuf {
    if typed
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
    {
        return typed.to_path_buf();
    }
    let mut name = typed.as_os_str().to_owned();
    name.push(".json");
    name.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ClipCut, ComparisonLayer, Timing};

    #[test]
    fn a_project_file_always_ends_in_json() {
        for (typed, saved) in [
            ("/v/day.vcproj.json", "/v/day.vcproj.json"),
            ("/v/DAY.JSON", "/v/DAY.JSON"),
            ("/v/day", "/v/day.json"),
            ("/v/16.12", "/v/16.12.json"),
            ("/v/run1.mp4", "/v/run1.mp4.json"),
        ] {
            assert_eq!(project_file(Path::new(typed)), Path::new(saved));
        }
    }

    #[test]
    fn a_clip_with_marks_out_of_order_is_put_right_on_opening() {
        let file = std::env::temp_dir().join(format!("rvc-marks-{}.json", std::process::id()));
        let mut p = Project::new();
        let source = p.add_source(probed("/nowhere/a.mp4"));
        for (i, o, s) in [(100, 10, 0), (5, 50, 20)] {
            let mut c = ClipCut::new(p.new_clip_id(), source);
            (c.in_frame, c.out_frame, c.sync_frame) = (i, o, s);
            c.pause_frames = if i > o { vec![40, 20, 40] } else { Vec::new() };
            p.comparison.push(ComparisonLayer::new(c.id, 1.0));
            p.clips.push(c);
        }
        p.save(&file).expect("save");
        let loaded = load_project(&file).expect("load");
        let _ = std::fs::remove_file(&file);
        assert_eq!(loaded.repaired, 1);
        assert!(loaded.summary().0[0].contains("1 clip"));
        let c = &loaded.project.clips[0];
        assert_eq!((c.in_frame, c.out_frame, c.sync_frame), (10, 100, 10));
        assert_eq!(c.pause_frames, [20, 40]);
        assert_eq!(loaded.project.clips[1], p.clips[1]);
        // The range the comparison opens with used to stop the app.
        let (lo, hi) = loaded.project.comparison_range(Timing::pauses(false));
        assert!(lo <= hi);
    }

    #[test]
    fn what_a_shorter_video_changed_is_told() {
        let loaded = Loaded {
            project: Project::new(),
            retimed: 0,
            turned: 0,
            repaired: 0,
            shortened: 2,
            on_disk: None,
            missing: Vec::new(),
            silent: Vec::new(),
        };
        let (fixed, ..) = loaded.summary();
        assert!(
            matches!(fixed.as_slice(), [text] if text.contains("2 clips") && text.contains("shorter")),
            "{fixed:?}"
        );
    }

    #[test]
    fn version_and_help_are_answered_without_a_window() {
        let ask = |args: &[&str]| command_line_answer(args.iter().map(Into::into));
        for flag in ["--version", "-V"] {
            let text = ask(&[flag]).expect("answer");
            assert!(
                text.contains(env!("CARGO_PKG_VERSION")) && text.contains("Adam Knox"),
                "{text}"
            );
        }
        assert!(
            ask(&["run.mp4", "--help"])
                .expect("answer")
                .contains("Usage:")
        );
        assert_eq!(ask(&["run.mp4", "/videos/--version.mp4"]), None);
    }

    fn probed(path: &str) -> SourceVideo {
        let fps = crate::model::FrameRate::new(25, 1);
        SourceVideo {
            id: SourceId(0),
            file_path: path.into(),
            display_name: path.into(),
            total_frames: 200,
            fps,
            width: 320,
            height: 180,
            rotation: 0,
            lens: None,
            relative_path: None,
        }
    }
}
