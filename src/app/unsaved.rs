//! "Save changes?" before New, Open, a recent project, a dropped project or
//! closing the window throws away unsaved work. A clip that is being cut and
//! not saved yet counts too.
//!
//! "Don't save" is an answer about the work as it is at that moment. It stays
//! unsaved work, with its recovery file, until the other project is on screen
//! or the app closes: the file window may be cancelled, or the file unreadable.

use std::path::PathBuf;
use std::rc::Rc;

use slint::ComponentHandle;

use super::convert::project_name;
use super::{Controller, with_controller};
use crate::model::{ClipCut, Project};
use crate::{AppBridge, AppWindow};

/// What to do once the unsaved work is saved or discarded.
#[derive(Debug, Clone, PartialEq)]
pub enum Pending {
    New,
    Open,
    OpenPath(PathBuf),
    /// The project that comes with the app.
    Example,
    /// Opening the work recovered from an earlier session.
    Restore,
    Close,
    /// Closing to install a new version of the app.
    Update,
}

/// What is on screen, to tell whether it changed since a question about it.
#[derive(PartialEq)]
pub(super) struct Work {
    project: Project,
    draft: ClipCut,
    marks: [Option<u64>; 3],
}

impl Pending {
    fn verb(&self) -> &'static str {
        match self {
            Self::New => "starting a new project",
            Self::Open | Self::OpenPath(_) | Self::Example => "opening another project",
            Self::Restore => "restoring the recovered work",
            Self::Close => "closing",
            Self::Update => "installing the update",
        }
    }
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let app = ui.global::<AppBridge>();
    on!(ctrl, app, on_unsaved_save, |c| {
        let Some(action) = c.take_pending() else {
            return;
        };
        c.stop_project_jobs();
        c.save_unsaved_clip();
        c.spawn(move |c| async move {
            if Controller::save_project(Rc::clone(&c), false).await {
                c.run_pending(action);
            }
        });
    });
    let weak = Rc::downgrade(ctrl);
    app.on_unsaved_discard(move || {
        if let Some(c) = weak.upgrade()
            && let Some(action) = c.take_pending()
        {
            // Tracking would go on changing the project, and the question
            // would come back.
            c.stop_project_jobs();
            let work = c.work();
            *c.let_go.borrow_mut() = Some(work);
            c.run_pending(action);
        }
    });
    on!(ctrl, app, on_unsaved_cancel, |c| c.take_pending());
    let weak = Rc::downgrade(ctrl);
    ui.window().on_close_requested(move || {
        let Some(c) = weak.upgrade() else {
            return slint::CloseRequestResponse::HideWindow;
        };
        if c.would_lose_work() {
            c.leave_for(Pending::Close);
            slint::CloseRequestResponse::KeepWindowShown
        } else {
            // An open viewer would keep the app going on its own.
            let _ = slint::quit_event_loop();
            slint::CloseRequestResponse::HideWindow
        }
    });
}

/// Whether the system may end the app at once. If not, the app asks about what
/// would be lost and then closes by itself.
pub fn may_quit() -> bool {
    let mut may = true;
    with_controller(|c| {
        may = !c.would_lose_work();
        if may {
            // Nothing after the window's end is reached any more.
            c.shutdown();
        } else {
            c.leave_for(Pending::Close);
        }
    });
    may
}

/// Has Windows wait before it signs out or shuts down with something unsaved.
#[cfg(windows)]
pub(super) fn watch_sign_out(ctrl: &Rc<Controller>) {
    use slint::winit_030::WinitWindowAccessor;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    // There is no window yet before the app runs.
    ctrl.spawn(|c| async move {
        let Some(ui) = c.ui.upgrade() else { return };
        let Ok(window) = ui.window().winit_window().await else {
            return;
        };
        let handle = window.window_handle().map(|h| h.as_raw());
        if let Ok(RawWindowHandle::Win32(h)) = handle {
            crate::sys::watch_sign_out(
                h.hwnd.get(),
                crate::sys::SignOut {
                    at_risk: || {
                        let mut reason = None;
                        with_controller(|c| reason = c.at_risk());
                        reason
                    },
                    ask: || {
                        let _ = slint::invoke_from_event_loop(|| {
                            with_controller(|c| c.leave_for(Pending::Close));
                        });
                    },
                    ending: || {
                        with_controller(|c| {
                            // First of all: Windows does not wait for long.
                            c.keep_open_note();
                            c.autosave();
                            c.shutdown();
                        });
                    },
                },
            );
        }
    });
}

impl Controller {
    /// What ending the app now would lose, in words. Unsaved work goes into
    /// the recovery copy as it is at this moment.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) fn at_risk(&self) -> Option<String> {
        self.keep_open_note();
        self.autosave();
        match (self.has_unsaved_work(), self.exporting()) {
            (true, true) => Some("Work is not saved and a video is being exported."),
            (true, false) => Some("Work is not saved yet."),
            (false, true) => Some("A video is still being exported."),
            (false, false) => None,
        }
        .map(str::to_owned)
    }

    fn would_lose_work(&self) -> bool {
        self.keep_open_note();
        self.has_unsaved_work() || self.exporting()
    }

    /// Whether anything is not in the project file yet.
    pub(super) fn has_unsaved_work(&self) -> bool {
        let st = self.state.borrow();
        st.dirty || st.editor.has_unsaved_clip() || self.voice_recording()
    }

    fn work(&self) -> Work {
        let st = self.state.borrow();
        let ed = &st.editor;
        Work {
            project: st.project.clone(),
            draft: ed.draft.clone(),
            marks: [ed.mark_in, ed.mark_out, ed.mark_sync],
        }
    }

    /// Whether another project may take the place of this one: nothing is
    /// unsaved, or "Don't save" was the answer about just this.
    pub(super) fn may_be_replaced(&self) -> bool {
        self.keep_open_note();
        !self.has_unsaved_work()
            || self
                .let_go
                .borrow()
                .as_ref()
                .is_some_and(|w| *w == self.work())
    }

    /// Closes the window for `action`, asking first about an export that would
    /// be lost and then about unsaved work.
    pub(super) fn leave_for(self: &Rc<Self>, action: Pending) {
        self.end_voice();
        if self.exporting() {
            let text = "The video being exported is not finished. Closing now stops it, and the file is not made.";
            self.ask("Stop the export?", text, "Stop and close", |c| {
                c.unless_unsaved(action)
            });
        } else {
            self.unless_unsaved(action);
        }
    }

    /// Runs `action` now if nothing is unsaved, otherwise asks first.
    pub(super) fn unless_unsaved(self: &Rc<Self>, action: Pending) {
        // A recording is kept, so there is something to ask about.
        self.end_voice();
        // An answer about something else does not count for this.
        self.let_go.borrow_mut().take();
        self.go_on_with(action);
    }

    /// Goes on with `action`, and asks (again) if there is unsaved work the
    /// user has not agreed to lose.
    pub(super) fn go_on_with(self: &Rc<Self>, action: Pending) {
        if self.may_be_replaced() {
            self.run_pending(action);
            return;
        }
        let (dirty, cutting, name) = {
            let st = self.state.borrow();
            let name = project_name(st.path.as_deref())
                .map_or_else(|| "this project".to_owned(), |n| format!("\"{n}\""));
            (st.dirty, st.editor.has_unsaved_clip(), name)
        };
        let verb = action.verb();
        let text = match (dirty, cutting) {
            (false, _) => format!(
                "The clip you are cutting is not saved yet. Save it in {name} before {verb}?"
            ),
            (true, true) => {
                format!("Save changes to {name}, with the clip you are cutting, before {verb}?")
            }
            (true, false) => format!("Save changes to {name} before {verb}?"),
        };
        *self.pending.borrow_mut() = Some(action);
        self.with_ui(|ui| ui.global::<AppBridge>().set_unsaved_prompt(text.into()));
    }

    fn take_pending(&self) -> Option<Pending> {
        self.with_ui(|ui| ui.global::<AppBridge>().set_unsaved_prompt("".into()));
        self.pending.borrow_mut().take()
    }

    fn run_pending(self: &Rc<Self>, action: Pending) {
        match action {
            Pending::New => {
                self.replace_project(Project::new(), None);
                self.set_status("New project");
            }
            Pending::Open => self.spawn(Controller::open_project),
            Pending::OpenPath(path) => self.open_path(path),
            Pending::Example => self.open_example(),
            Pending::Restore => self.restore_recovery(),
            Pending::Close => self.leave(),
            Pending::Update => self.close_and_install(),
        }
    }

    /// Closes the app. Every question about unsaved work has been answered,
    /// so no recovery file is left for it.
    pub(super) fn leave(&self) {
        self.leaving.set(true);
        self.with_ui(|ui| {
            let _ = ui.hide();
        });
        let _ = slint::quit_event_loop();
    }
}
