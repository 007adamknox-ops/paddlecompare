//! "Save changes?" before New, Open, a recent project, a dropped project or
//! closing the window throws away unsaved work.

use std::path::PathBuf;
use std::rc::Rc;

use slint::ComponentHandle;

use super::{Controller, with_controller};
use crate::model::Project;
use crate::{AppBridge, AppWindow};

/// What to do once the unsaved work is saved or discarded.
#[derive(Debug, Clone, PartialEq)]
pub enum Pending {
    New,
    Open,
    OpenPath(PathBuf),
    /// Opening the work recovered from an earlier session.
    Restore,
    Close,
    /// Closing to install a new version of the app.
    Update,
}

impl Pending {
    fn verb(&self) -> &'static str {
        match self {
            Self::New => "starting a new project",
            Self::Open | Self::OpenPath(_) => "opening another project",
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
            // The work is let go on purpose: no recovery file for it.
            c.state.borrow_mut().dirty = false;
            c.clear_recovery();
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

impl Controller {
    fn would_lose_work(&self) -> bool {
        self.state.borrow().dirty || self.exporting()
    }

    /// Closes the window for `action`, asking first about an export that would
    /// be lost and then about unsaved work.
    pub(super) fn leave_for(self: &Rc<Self>, action: Pending) {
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
        let (dirty, name) = {
            let st = self.state.borrow();
            let name = st.path.as_ref().and_then(|p| p.file_stem()).map_or_else(
                || "this project".to_owned(),
                |n| format!("\"{}\"", n.to_string_lossy()),
            );
            (st.dirty, name)
        };
        if !dirty {
            self.run_pending(action);
            return;
        }
        let text = format!("Save changes to {name} before {}?", action.verb());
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
            Pending::Restore => self.restore_recovery(),
            Pending::Close => self.quit(),
            Pending::Update => self.close_and_install(),
        }
    }

    pub(super) fn quit(&self) {
        self.with_ui(|ui| {
            let _ = ui.hide();
        });
        let _ = slint::quit_event_loop();
    }
}
