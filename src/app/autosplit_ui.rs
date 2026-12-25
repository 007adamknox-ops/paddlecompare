//! "Auto-split runs" button: scans the active source for motion and adds one
//! clip per detected run (non-destructive, and a single undo step).

use std::rc::Rc;

use slint::ComponentHandle;

use super::convert::counted;
use super::jobs::Job;
use super::{Controller, with_controller};
use crate::autosplit::{self, SplitEvent};
use crate::model::{ClipCut, SourceId};
use crate::{AppWindow, EditorBridge};

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let b = ui.global::<EditorBridge>();
    on!(ctrl, b, on_auto_split, |c| c.toggle_auto_split());
}

impl Controller {
    pub(super) fn toggle_auto_split(&self) {
        if self.stop_auto_split() {
            self.set_status("Auto-split cancelled");
            return;
        }
        let job = {
            let st = self.state.borrow();
            st.editor
                .active
                .and_then(|id| st.project.source(id))
                .map(|s| (s.id, s.file_path.clone(), s.total_frames, s.fps.as_f64()))
        };
        let Some((source, path, total, fps)) = job else {
            self.set_status("Select a source video to split");
            return;
        };
        let run = self.next_run();
        let handle = autosplit::spawn(path, total, fps, move |event| {
            let _ = slint::invoke_from_event_loop(move || {
                with_controller(|c| c.on_split_event(run, source, event))
            });
        });
        *self.splitter.borrow_mut() = Some((run, handle));
        self.with_ui(|ui| {
            let b = ui.global::<EditorBridge>();
            b.set_splitting(true);
            b.set_split_progress(0.0);
        });
        self.job_running(Job::Split, "Scanning for runs", Some(0.0));
    }

    /// Stops a running scan; `true` if there was one.
    pub(super) fn stop_auto_split(&self) -> bool {
        let stopped = self.splitter.borrow_mut().take().is_some();
        if stopped {
            self.with_ui(|ui| ui.global::<EditorBridge>().set_splitting(false));
            self.job_ended(Job::Split);
        }
        stopped
    }

    fn on_split_event(&self, run: u64, source: SourceId, event: SplitEvent) {
        if self
            .splitter
            .borrow()
            .as_ref()
            .is_none_or(|(r, _)| *r != run)
        {
            return;
        }
        match event {
            SplitEvent::Progress(p) => {
                self.with_ui(|ui| ui.global::<EditorBridge>().set_split_progress(p));
                self.job_progress(Job::Split, p);
            }
            SplitEvent::Done(result) => {
                self.stop_auto_split();
                if self.state.borrow().project.source(source).is_none() {
                    return; // the video was removed meanwhile
                }
                match result {
                    Ok(runs) if runs.is_empty() => {
                        self.set_status("No runs found: the footage has no clear motion bursts")
                    }
                    Ok(runs) => {
                        let n = runs.len();
                        {
                            let mut st = self.state.borrow_mut();
                            let name = st
                                .project
                                .source(source)
                                .map(|s| s.display_name.clone())
                                .unwrap_or_default();
                            let stem = name
                                .rsplit_once('.')
                                .map_or(name.as_str(), |(s, _)| s)
                                .to_owned();
                            for (k, (a, b)) in runs.into_iter().enumerate() {
                                let id = st.project.new_clip_id();
                                let mut clip = ClipCut::new(id, source);
                                clip.name = format!("{stem} · Run {}", k + 1);
                                (clip.in_frame, clip.out_frame, clip.sync_frame) = (a, b, a);
                                st.project.upsert_clip(clip);
                            }
                        }
                        self.mark_changed();
                        self.refresh_clips();
                        self.refresh_compare_structure();
                        self.refresh_leaderboard();
                        self.set_status(format!(
                            "Added {}: open each to set its sync frame and paddler ({} removes them)",
                            counted(n, "run clip"),
                            crate::sys::ctrl!("Z")
                        ));
                    }
                    Err(e) => self.set_error(format!("Auto-split failed: {e}")),
                }
            }
        }
    }
}
