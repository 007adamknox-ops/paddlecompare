//! New versions in the window: the banner that offers one, and "Check now" in
//! the settings. Nothing is downloaded or installed unasked, and installing
//! goes through the same questions as closing the window.

use std::ffi::OsString;
use std::rc::Rc;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use slint::{ComponentHandle, Timer};

use super::jobs::Job;
use super::unsaved::Pending;
use super::{Controller, session, with_controller};
use crate::updates::{self, Update};
use crate::{AppBridge, AppWindow, SettingsBridge};

/// What the banner offers (`AppBridge.update-stage`).
#[derive(Clone, Copy)]
enum Stage {
    Hidden,
    /// There is a new version to download.
    Found,
    /// It is here and can be installed.
    Ready,
    /// There is one, but not for this copy to install.
    OnThePage,
    /// There is one, and the system's updates bring it.
    WithTheSystem,
}

/// The new version, once one was found.
#[derive(Default)]
pub(super) struct Updates {
    found: Option<Arc<Update>>,
    /// Looking or downloading.
    busy: bool,
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let app = ui.global::<AppBridge>();
    app.set_update_page(updates::page().into());
    on!(ctrl, app, on_update_download, |c| c.download_update());
    on!(ctrl, app, on_update_install, |c| c.install_update());
    on!(ctrl, app, on_update_later, |c| c
        .show_update(Stage::Hidden, String::new()));
    let settings = ui.global::<SettingsBridge>();
    on!(ctrl, settings, on_look_for_updates, |c| c
        .look_for_updates(true));
}

impl Controller {
    /// Looks for a new version shortly after the start, unless that is turned
    /// off. For the real app only: tests stay off the network.
    pub fn look_for_updates_soon(&self) {
        if cfg!(debug_assertions) || !super::settings::current(self).check_updates {
            return;
        }
        Timer::single_shot(Duration::from_secs(4), || {
            with_controller(|c| c.look_for_updates(false));
        });
    }

    /// `asked`: say how it went even if there is nothing new.
    fn look_for_updates(&self, asked: bool) {
        if std::mem::replace(&mut self.updates.borrow_mut().busy, true) {
            return;
        }
        if asked {
            self.update_status("Looking for a new version…");
        }
        let work = move || {
            let found = updates::look();
            let _ = slint::invoke_from_event_loop(move || {
                with_controller(|c| c.on_looked(found, asked));
            });
        };
        if thread::Builder::new()
            .name("updates".into())
            .spawn(work)
            .is_err()
        {
            self.updates.borrow_mut().busy = false;
        }
    }

    fn on_looked(&self, found: Result<Option<Update>, String>, asked: bool) {
        self.updates.borrow_mut().busy = false;
        match found {
            Ok(Some(update)) => {
                self.update_status(&format!("Version {} is available", update.version));
                self.offer_update(update);
            }
            Ok(None) if asked => self.update_status("This is the newest version"),
            Err(e) if asked => {
                self.update_status(&format!("Could not look for a new version: {e}"));
            }
            // Being offline is no news.
            Ok(None) | Err(_) => {}
        }
    }

    pub(super) fn offer_update(&self, update: Update) {
        let version = &update.version;
        if update.installs_itself() {
            self.show_update(
                Stage::Found,
                format!("PaddleCompare {version} is available."),
            );
        } else if updates::come_with_the_system() {
            self.show_update(
                Stage::WithTheSystem,
                format!(
                    "PaddleCompare {version} is available. It comes with your next system update."
                ),
            );
        } else {
            self.show_update(
                Stage::OnThePage,
                format!(
                    "PaddleCompare {version} is available. Download it and install it over this one."
                ),
            );
        }
        self.updates.borrow_mut().found = Some(Arc::new(update));
    }

    fn download_update(&self) {
        let Some(update) = self.updates.borrow().found.clone() else {
            return;
        };
        if std::mem::replace(&mut self.updates.borrow_mut().busy, true) {
            return;
        }
        update.set_cancelled(false);
        self.show_update(Stage::Hidden, String::new());
        let label = format!("Downloading PaddleCompare {}", update.version);
        self.job_running(Job::Update, label, Some(0.0));
        let work = move || {
            let fetched = update.fetch(|done| {
                let _ = slint::invoke_from_event_loop(move || {
                    with_controller(|c| c.job_progress(Job::Update, done));
                });
            });
            let _ = slint::invoke_from_event_loop(move || {
                with_controller(|c| c.on_downloaded(&update, fetched));
            });
        };
        if thread::Builder::new()
            .name("updates".into())
            .spawn(work)
            .is_err()
        {
            self.updates.borrow_mut().busy = false;
            self.job_ended(Job::Update);
        }
    }

    pub(super) fn cancel_update_download(&self) {
        if let Some(update) = &self.updates.borrow().found {
            update.set_cancelled(true);
        }
    }

    fn on_downloaded(&self, update: &Update, fetched: Result<(), String>) {
        self.updates.borrow_mut().busy = false;
        self.job_ended(Job::Update);
        let version = &update.version;
        match fetched {
            Ok(()) => self.show_update(
                Stage::Ready,
                format!(
                    "PaddleCompare {version} is ready. Restart now to install it, or carry on: it is installed the next time you start the app."
                ),
            ),
            Err(e) => {
                self.show_update(
                    Stage::Found,
                    format!("PaddleCompare {version} is available."),
                );
                if update.is_cancelled() {
                    self.set_status("Download cancelled");
                } else {
                    self.set_error(format!("The update could not be downloaded: {e}"));
                }
            }
        }
    }

    /// Asks what closing the window asks, then installs.
    fn install_update(self: &Rc<Self>) {
        if self.other_copies_running() {
            return;
        }
        self.leave_for(Pending::Update);
    }

    /// Installing would close other copies without asking, whatever is in them.
    fn other_copies_running(&self) -> bool {
        let others = session::others_running(self.recovery.borrow().as_ref());
        if others {
            self.set_error(
                "PaddleCompare is open a second time. Close the other window first, so nothing in it is lost, then install the update.",
            );
        }
        others
    }

    /// The questions are answered. Leaves the app open if the update cannot
    /// be installed.
    pub(super) fn close_and_install(&self) {
        let Some(update) = self.updates.borrow().found.clone() else {
            return;
        };
        // One may have been opened while the question was on screen.
        if self.other_copies_running() {
            return;
        }
        let project = self.state.borrow().path.clone();
        let args = project.map(OsString::from).into_iter().collect();
        match update.install(args) {
            Ok(()) => self.leave(),
            Err(e) => self.set_error(format!("The update could not be installed: {e}")),
        }
    }

    fn show_update(&self, stage: Stage, text: String) {
        self.with_ui(|ui| {
            let app = ui.global::<AppBridge>();
            app.set_update_stage(stage as i32);
            app.set_update_text(text.into());
        });
    }

    fn update_status(&self, text: &str) {
        self.with_ui(|ui| ui.global::<SettingsBridge>().set_update_status(text.into()));
    }
}
