//! Background work in one place: each running job is a row in the status bar
//! with its progress and, where it can be stopped, a Cancel button. Also the
//! error bar and the "are you sure?" question.

use std::rc::Rc;

use slint::{ComponentHandle, Model, SharedString};

use super::Controller;
use crate::{AppBridge, AppWindow, CompareBridge, JobItem};

/// Kinds of background work; at most one of each runs at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Job {
    Import,
    Export,
    Report,
    Proxies,
    Track,
    Split,
    Quality,
    Vmaf,
    Sound,
    River,
    Banks,
    Update,
    Share,
}

impl Job {
    const ALL: [Self; 13] = [
        Self::Import,
        Self::Export,
        Self::Report,
        Self::Proxies,
        Self::Track,
        Self::Split,
        Self::Quality,
        Self::Vmaf,
        Self::Sound,
        Self::River,
        Self::Banks,
        Self::Update,
        Self::Share,
    ];

    fn can_cancel(self) -> bool {
        !matches!(self, Self::Import | Self::Report)
    }
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let app = ui.global::<AppBridge>();
    app.set_jobs(slint::ModelRc::from(ctrl.jobs.clone()));
    on!(ctrl, app, on_cancel_job, |c, id: i32| c.cancel_job(id));
    on!(ctrl, app, on_dismiss_error, |c| c
        .with_ui(|ui| ui.global::<AppBridge>().set_error("".into())));
    on!(ctrl, app, on_confirm_yes, |c| {
        c.with_ui(|ui| ui.global::<AppBridge>().set_confirm_text("".into()));
        let action = c.confirm.borrow_mut().take();
        if let Some(action) = action {
            action(&c);
        }
    });
    on!(ctrl, app, on_confirm_no, |c| c.drop_question());
}

impl Controller {
    /// Shows `job` as running (or updates it). `None` = no measurable progress.
    pub(super) fn job_running(
        &self,
        job: Job,
        label: impl Into<SharedString>,
        progress: Option<f32>,
    ) {
        let item = JobItem {
            id: job as i32,
            label: label.into(),
            progress: progress.unwrap_or(-1.0),
            can_cancel: job.can_cancel(),
        };
        match self.jobs.iter().position(|j| j.id == item.id) {
            Some(i) => self.jobs.set_row_data(i, item),
            None => self.jobs.push(item),
        }
    }

    /// Moves a running job's progress bar; ignored once it has ended.
    pub(super) fn job_progress(&self, job: Job, progress: f32) {
        if let Some((i, mut item)) = self
            .jobs
            .iter()
            .enumerate()
            .find(|(_, j)| j.id == job as i32)
        {
            item.progress = progress;
            self.jobs.set_row_data(i, item);
        }
    }

    pub(super) fn job_ended(&self, job: Job) {
        if let Some(i) = self.jobs.iter().position(|j| j.id == job as i32) {
            self.jobs.remove(i);
        }
    }

    fn cancel_job(&self, id: i32) {
        let Some(job) = Job::ALL.into_iter().find(|j| *j as i32 == id) else {
            return;
        };
        match job {
            Job::Export => self.cancel_export(),
            Job::Proxies => self.toggle_proxy_build(),
            Job::Track => self.stop_all_tracking(),
            Job::Split => self.toggle_auto_split(),
            Job::Quality => self.cancel_metrics(),
            Job::Vmaf => self.cancel_vmaf(),
            Job::Sound => self.cancel_sound_sync(),
            Job::River => self.cancel_solid_boats(),
            Job::Banks => self.cancel_matching(),
            Job::Update => self.cancel_update_download(),
            Job::Share => self.cancel_share(),
            Job::Import | Job::Report => {}
        }
    }

    /// Something went wrong: stays on screen until dismissed.
    pub(super) fn set_error(&self, message: impl Into<SharedString>) {
        let message = message.into();
        self.remember_error(&message);
        self.with_ui(|ui| ui.global::<AppBridge>().set_error(message));
    }

    /// Says where a finished file is, and why if it is not where it was meant
    /// to be.
    pub(super) fn written(&self, what: &str, file: &crate::export::target::Written) {
        self.set_status(format!("{what} {}", file.path.display()));
        if let Some(note) = file.note() {
            self.set_error(note);
        }
    }

    /// [`set_error`](Self::set_error) for a project that could not be saved or
    /// opened: goes by itself once the next save or open works.
    pub(super) fn set_file_error(&self, message: impl Into<SharedString>) {
        let message = message.into();
        self.file_error.replace(message.clone());
        self.set_error(message);
    }

    /// Saving or opening worked. Errors about anything else stay.
    pub(super) fn clear_file_error(&self) {
        let old = self.file_error.take();
        self.with_ui(|ui| {
            let app = ui.global::<AppBridge>();
            if !old.is_empty() && app.get_error() == old {
                app.set_error("".into());
            }
        });
    }

    /// Asks before doing something the user may not expect the extent of.
    pub(super) fn ask(
        &self,
        title: &str,
        text: &str,
        button: &str,
        action: impl FnOnce(&Rc<Self>) + 'static,
    ) {
        *self.confirm.borrow_mut() = Some(Box::new(action));
        self.with_ui(|ui| {
            let b = ui.global::<AppBridge>();
            b.set_confirm_title(title.into());
            b.set_confirm_action(button.into());
            b.set_confirm_text(text.into());
        });
    }

    /// Takes the question off the screen: the answer is no.
    pub(super) fn drop_question(&self) {
        self.with_ui(|ui| ui.global::<AppBridge>().set_confirm_text("".into()));
        self.confirm.borrow_mut().take();
    }

    /// [`ask`](Self::ask) from an async task: `true` once the user agrees.
    pub(super) async fn agreed(&self, title: &str, text: &str, button: &str) -> bool {
        let (tx, rx) = futures_channel::oneshot::channel();
        // Declining drops the action, and `tx` with it.
        self.ask(title, text, button, move |_| {
            let _ = tx.send(());
        });
        rx.await.is_ok()
    }

    /// Whether the comparison can be seen now (its tab or the pop-out viewer);
    /// while it cannot, there is no point in working it out.
    pub(super) fn compare_visible(&self) -> bool {
        self.viewer.borrow().is_some() || self.current_tab() == super::compare::COMPARE_TAB
    }

    pub(super) fn current_tab(&self) -> i32 {
        self.ui
            .upgrade()
            .map_or(0, |ui| ui.global::<AppBridge>().get_current_tab())
    }

    /// Ends a quality measurement's progress display with a closing line.
    pub(super) fn quality_ended(&self, job: Job, status: Option<&str>) {
        self.job_ended(job);
        self.with_ui(|ui| {
            let b = ui.global::<CompareBridge>();
            b.set_metrics_progress(-1.0);
            if let Some(text) = status {
                b.set_metrics_status(text.into());
            }
        });
    }
}
