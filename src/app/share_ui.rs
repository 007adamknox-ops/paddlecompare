//! "Share project": the project and its videos as one file for somebody else,
//! and opening such a file.

use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use rfd::AsyncFileDialog;
use slint::ComponentHandle;

use super::convert::{counted, project_name, size_text};
use super::jobs::Job;
use super::{Controller, with_controller};
use crate::export::target::Written;
use crate::model::{ClipId, Project};
use crate::share::{self, Unpacked};
use crate::{AppBridge, AppWindow};

/// A shared project being written. Dropped it stops and leaves nothing behind.
pub(super) struct ShareJob {
    cancel: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for ShareJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let app = ui.global::<AppBridge>();
    on!(ctrl, app, on_share_project, |c| c.ask_what_to_share());
    on!(ctrl, app, on_share_start, |c| c.spawn(Controller::share));
}

/// The clips in Overlay & Compare, if those are not all there are.
fn compared(p: &Project) -> Option<Vec<ClipId>> {
    let mut ids: Vec<ClipId> = p.comparison.iter().map(|l| l.clip_id).collect();
    ids.sort_unstable_by_key(|c| c.0);
    ids.dedup();
    (!ids.is_empty() && ids.len() < p.clips.len()).then_some(ids)
}

impl Controller {
    /// The project as it is on screen, with the clip being cut.
    fn project_to_share(&self) -> Project {
        let st = self.state.borrow();
        let mut project = st.project.clone();
        st.editor.keep_unsaved_clip(&mut project);
        project
    }

    fn ask_what_to_share(&self) {
        let p = self.project_to_share();
        if p.sources.is_empty() {
            self.set_status("There is nothing to share yet: import a video first");
            return;
        }
        if self.exporting() {
            self.set_status("Wait until the running export is done, or cancel it");
            return;
        }
        let can_cut = cfg!(feature = "ffmpeg") && !p.clips.is_empty();
        let compared = compared(&p).map_or_else(String::new, |ids| {
            format!(
                "Only the {} in Overlay & Compare",
                counted(ids.len(), "run")
            )
        });
        let text = format!(
            "One file with {} and what you marked, named and noted in them. Whoever gets it opens it in PaddleCompare {} or newer.",
            if p.clips.is_empty() {
                counted(p.sources.len(), "video")
            } else {
                counted(p.clips.len(), "run")
            },
            if p.has_coaching() { "0.2.0" } else { "0.1.2" }
        );
        let whole = format!(
            "Whole original videos ({})",
            size_text(share::size_of_videos(&p))
        );
        self.with_ui(|ui| {
            let a = ui.global::<AppBridge>();
            a.set_share_text(text.into());
            a.set_share_compared_label(compared.into());
            a.set_share_only_compared(false);
            a.set_share_whole_label(whole.into());
            a.set_share_whole(!can_cut);
            a.set_share_can_cut(can_cut);
            a.set_share_open(true);
        });
    }

    async fn share(self: Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        let a = ui.global::<AppBridge>();
        a.set_share_open(false);
        let (only, whole) = (a.get_share_only_compared(), a.get_share_whole());
        // As it is now, whatever is done while the file window is open.
        let mut project = self.project_to_share();
        let sources = project.source_paths();
        if only && let Some(ids) = compared(&project) {
            project.keep_clips(&ids);
        }
        let name =
            project_name(self.state.borrow().path.as_deref()).unwrap_or_else(|| "runs".to_owned());
        let Some(file) = AsyncFileDialog::new()
            .set_title("Share project")
            .add_filter("Shared PaddleCompare project", &[share::EXTENSION])
            .set_file_name(format!("{name}.{}", share::EXTENSION))
            .save_file()
            .await
        else {
            return;
        };
        let mut path = file.path().to_path_buf();
        if !share::is_shared(&path) {
            let mut name = path.into_os_string();
            name.push(format!(".{}", share::EXTENSION));
            path = name.into();
            // The file dialog asked about the name as typed, not this one.
            if !self.may_replace(std::iter::once(path.as_path())).await {
                return;
            }
        }
        if self.exporting() {
            self.set_status("An export is already running");
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let send = |done: Result<Option<Written>, String>| {
            let _ = slint::invoke_from_event_loop(move || with_controller(|c| c.shared(done)));
        };
        let worker = std::thread::Builder::new()
            .name("share".into())
            .spawn(move || {
                let progress = |p: f32| {
                    let _ = slint::invoke_from_event_loop(move || {
                        with_controller(|c| c.job_progress(Job::Share, p));
                    });
                };
                let done = share::write(project, whole, &path, &sources, &flag, &progress);
                send(done.map_err(|e| format!("{e:#}")));
            });
        match worker {
            Ok(worker) => {
                *self.share_job.borrow_mut() = Some(ShareJob {
                    cancel,
                    worker: Some(worker),
                });
                self.job_running(Job::Share, "Putting the project into one file", Some(0.0));
            }
            Err(e) => self.set_error(format!("Could not share the project: {e}")),
        }
    }

    /// Asks the thread to stop; it says when it has.
    pub(super) fn cancel_share(&self) {
        if let Some(job) = self.share_job.borrow().as_ref() {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn shared(&self, done: Result<Option<Written>, String>) {
        self.share_job.borrow_mut().take();
        self.job_ended(Job::Share);
        match done {
            Ok(Some(file)) => {
                let size = std::fs::metadata(&file.path).map_or(0, |m| m.len());
                self.written(&format!("Ready to send ({}):", size_text(size)), &file);
            }
            Ok(None) => self.set_status("Sharing cancelled"),
            Err(e) => self.set_error(format!("Could not share the project: {e}")),
        }
    }

    /// Unpacks a shared project next to its file, or in the folder `into`,
    /// and opens it.
    pub(super) fn open_shared(self: &Rc<Self>, file: PathBuf, into: Option<PathBuf>) {
        let ticket = self.opening.get() + 1;
        self.opening.set(ticket);
        let name = file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.with_ui(|ui| ui.global::<AppBridge>().set_opening(name.as_str().into()));
        let cancel = Arc::new(AtomicBool::new(false));
        // One that is still at it is not wanted any more.
        self.unpacking
            .replace(Arc::clone(&cancel))
            .store(true, Ordering::Relaxed);
        self.spawn(move |c| async move {
            let (tx, rx) = futures_channel::oneshot::channel();
            let from = file.clone();
            std::thread::spawn(move || {
                let _ = tx.send(share::unpack(&from, into.as_deref(), &cancel, &|_| {}));
            });
            let done = rx.await;
            if c.opening.get() != ticket {
                return;
            }
            c.with_ui(|ui| ui.global::<AppBridge>().set_opening("".into()));
            match done {
                Ok(Ok(Some(Unpacked { project, again }))) => {
                    let folder = project.parent().unwrap_or(&project).display();
                    let said = if again {
                        format!("Opened your copy of {name}, unpacked earlier into {folder}")
                    } else {
                        format!("Unpacked {name} into {folder}")
                    };
                    c.open_file(project, Some(said));
                }
                Ok(Ok(None)) => {}
                Ok(Err(e)) if cannot_write_there(&e) => c.unpack_elsewhere(file).await,
                Ok(Err(e)) => c.set_file_error(format!("Could not open {name}: {e:#}")),
                Err(_) => c.set_file_error(format!("Could not open {name}")),
            }
        });
    }

    /// The folder the shared project is in cannot be written to.
    async fn unpack_elsewhere(self: &Rc<Self>, file: PathBuf) {
        let folder = AsyncFileDialog::new()
            .set_title("Choose a folder for the project and its videos")
            .pick_folder()
            .await;
        if let Some(folder) = folder {
            self.open_shared(file, Some(folder.path().to_path_buf()));
        }
    }
}

fn cannot_write_there(e: &anyhow::Error) -> bool {
    e.downcast_ref::<io::Error>().is_some_and(|e| {
        matches!(
            e.kind(),
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_cannot_be_written_is_told_from_other_trouble() {
        use anyhow::Context;
        let fail = |kind: io::ErrorKind| {
            Err::<(), _>(io::Error::from(kind))
                .context("creating x")
                .expect_err("error")
        };
        assert!(cannot_write_there(&fail(io::ErrorKind::PermissionDenied)));
        assert!(!cannot_write_there(&fail(io::ErrorKind::StorageFull)));
        assert!(!cannot_write_there(&anyhow::anyhow!("no")));
    }
}
