//! Auto-track button: runs the bow/stern tracker from the hull keyframe at or
//! before the playhead and merges the keyframes it finds into the draft.

use std::rc::Rc;

use slint::ComponentHandle;

use super::convert::counted;
use super::jobs::Job;
use super::{Controller, EditorSession, with_controller};
use crate::model::{ClipCut, ClipId, SourceId, SourceVideo};
use crate::tracking::{self, TrackEvent, TrackHandle, TrackJob};
use crate::{AppWindow, EditorBridge};

/// A running tracker and where its points go.
pub(super) struct Tracking {
    run: u64,
    source: SourceId,
    /// `None` = the clip being cut, not saved yet.
    clip: Option<ClipId>,
    handle: TrackHandle,
    /// What the status bar says while it runs.
    status: slint::SharedString,
}

impl EditorSession {
    /// The part of the video that shows the tracker what the river looks like
    /// without the boat: the clip, or as much of it as is within a minute of
    /// `frame`. In a long recording the camera may have been moved.
    fn around(&self, frame: u64, source: &SourceVideo) -> (u64, u64) {
        let minute = (source.fps.as_f64() * 60.0) as u64;
        let first = self.mark_in.filter(|&i| i <= frame).unwrap_or(0);
        let last = (self.mark_out.filter(|&o| o >= frame)).unwrap_or(source.last_frame());
        (
            first.max(frame.saturating_sub(minute)),
            last.min(frame + minute),
        )
    }
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let b = ui.global::<EditorBridge>();
    on!(ctrl, b, on_auto_track, |c| c.start_tracking());
    on!(ctrl, b, on_auto_track_back, |c| c.start_tracking_back());
    on!(ctrl, b, on_retrack_between, |c| c.retrack_between());
    on!(ctrl, b, on_smooth_track, |c| {
        let moved = {
            let mut st = c.state.borrow_mut();
            st.editor.draft.smooth_hull(2)
        };
        c.commit_draft();
        c.mark_dirty();
        c.refresh_editor();
        c.set_status(if moved > 0 {
            format!(
                "Smoothed {}; hand-placed keys were kept",
                counted(moved, "auto-tracked key")
            )
        } else {
            "Nothing to smooth: only auto-tracked keys are smoothed".to_owned()
        });
    });
    on!(ctrl, b, on_stop_track, |c| c.stop_all_tracking());
    on!(ctrl, b, on_track_all, |c| c.track_all());
}

impl Controller {
    /// Tracks every clip that has a starting bow & stern key, one after
    /// another, from its last key to its Out mark.
    fn track_all(&self) {
        self.keep_open_note();
        let (mut ids, skipped) = {
            let st = self.state.borrow();
            let clips = &st.project.clips;
            let ids: Vec<crate::model::ClipId> = clips
                .iter()
                .filter(|c| !c.hull_keys.is_empty())
                .map(|c| c.id)
                .collect();
            let skipped = clips.len() - ids.len();
            (ids, skipped)
        };
        ids.reverse();
        let total = ids.len();
        *self.track_queue.borrow_mut() = ids;
        if total == 0 {
            self.set_status(
                "No clip has a bow & stern key yet: click bow then stern once on each clip first",
            );
            return;
        }
        if skipped > 0 {
            self.set_status(format!(
                "Skipping {} without a bow & stern key",
                counted(skipped, "clip")
            ));
        }
        self.track_next_queued();
    }

    /// Opens the next queued clip and tracks from its last key to Out. A clip
    /// being cut that is not saved yet would be lost by that: it ends the queue.
    /// A note being written is waited for.
    fn track_next_queued(&self) {
        if self.is_writing(None) && !self.track_queue.borrow().is_empty() {
            let label = "Track all goes on once the note is written";
            self.job_running(Job::Track, label, None);
            return;
        }
        let Some(id) = self.track_queue.borrow_mut().pop() else {
            return;
        };
        if self.state.borrow().editor.has_unsaved_clip() {
            self.track_queue.borrow_mut().clear();
            self.set_status(
                "Track all stopped: save the clip you are cutting first, then press it again",
            );
            return;
        }
        if self.state.borrow().project.clip(id).is_none() {
            self.track_next_queued(); // deleted while it waited
            return;
        }
        self.select_clip_by_id(id);
        let job = {
            let st = self.state.borrow();
            let ed = &st.editor;
            let Some(source) = ed.active.and_then(|id| st.project.source(id)) else {
                return;
            };
            let Some(start) = ed.draft.hull_keys.last().copied() else {
                return;
            };
            let end = ed.draft.out_frame;
            if end <= start.frame {
                drop(st);
                // Already tracked to the end: next one.
                self.track_next_queued();
                return;
            }
            let left = self.track_queue.borrow().len();
            let name = if ed.draft.run.paddler_name.is_empty() {
                ed.draft.name.clone()
            } else {
                ed.draft.run.paddler_name.clone()
            };
            if start.is_poor() {
                drop(st);
                // The boat was lost there: going on would only follow the mistake.
                self.set_status(format!(
                    "{name} was left out: the boat was lost there. Put the points to check right first"
                ));
                self.track_next_queued();
                return;
            }
            (
                source.id,
                TrackJob {
                    path: source.file_path.clone(),
                    lens: source.lens,
                    start,
                    end,
                    step: self.track_step(),
                    key_at_end: true,
                    clip: ed.around(start.frame, source),
                },
                format!("Tracking {name} ({left} more after this)…"),
            )
        };
        self.launch_tracking(job.0, job.1, &job.2);
    }

    /// The field for a note was put away: goes on with the clips that waited.
    pub(super) fn go_on_tracking(&self) {
        if self.tracker.borrow().is_none() && !self.track_queue.borrow().is_empty() {
            self.job_ended(Job::Track);
            self.track_next_queued();
        }
    }

    /// Forward from the key at or before the playhead to the out mark.
    fn start_tracking(&self) {
        let job = {
            let st = self.state.borrow();
            let ed = &st.editor;
            let Some(source) = ed.active.and_then(|id| st.project.source(id)) else {
                drop(st);
                self.set_status("Load a video first");
                return;
            };
            let keys = &ed.draft.hull_keys;
            let Some(start) = keys
                .iter()
                .rev()
                .find(|k| k.frame <= ed.frame)
                .or(keys.first())
                .copied()
            else {
                drop(st);
                self.set_status(
                    "Click bow then stern on one frame first (Bow & stern tool), then auto-track",
                );
                return;
            };
            let end = ed
                .mark_out
                .filter(|&o| o > start.frame)
                .unwrap_or(source.last_frame());
            (
                source.id,
                TrackJob {
                    path: source.file_path.clone(),
                    lens: source.lens,
                    start,
                    end,
                    step: self.track_step(),
                    key_at_end: true,
                    clip: ed.around(start.frame, source),
                },
            )
        };
        self.track_one(job.0, job.1, "Tracking the boat…");
    }

    /// Backward from the key at or after the playhead to the in mark.
    fn start_tracking_back(&self) {
        let job = {
            let st = self.state.borrow();
            let ed = &st.editor;
            let Some(source) = ed.active.and_then(|id| st.project.source(id)) else {
                drop(st);
                self.set_status("Load a video first");
                return;
            };
            let keys = &ed.draft.hull_keys;
            let Some(start) = keys
                .iter()
                .find(|k| k.frame >= ed.frame)
                .or(keys.last())
                .copied()
            else {
                drop(st);
                self.set_status(
                    "Click bow then stern on one frame first (Bow & stern tool), then track back",
                );
                return;
            };
            let end = ed.mark_in.filter(|&i| i < start.frame).unwrap_or(0);
            if start.frame == end {
                drop(st);
                self.set_status("Already at the start of the clip");
                return;
            }
            (
                source.id,
                TrackJob {
                    path: source.file_path.clone(),
                    lens: source.lens,
                    start,
                    end,
                    step: self.track_step(),
                    key_at_end: true,
                    clip: ed.around(start.frame, source),
                },
            )
        };
        self.track_one(job.0, job.1, "Tracking the boat backwards…");
    }

    /// From the key at or before the playhead up to the next key, replacing
    /// the keys in between (hand-placed ones too) so the track joins up.
    fn retrack_between(&self) {
        let job = {
            let mut st = self.state.borrow_mut();
            let ed = &mut st.editor;
            let keys = &ed.draft.hull_keys;
            let (Some(start), Some(next)) = (
                keys.iter().rev().find(|k| k.frame <= ed.frame).copied(),
                keys.iter().find(|k| k.frame > ed.frame).copied(),
            ) else {
                drop(st);
                self.set_status("Put the playhead between two bow & stern keys to re-track the part between them");
                return;
            };
            if next.frame <= start.frame + 1 {
                drop(st);
                self.set_status("Those keys are on neighbouring frames: nothing to re-track");
                return;
            }
            ed.draft
                .hull_keys
                .retain(|k| k.frame <= start.frame || k.frame >= next.frame);
            let ed = &st.editor;
            let Some(source) = ed.active.and_then(|id| st.project.source(id)) else {
                return;
            };
            let job = TrackJob {
                path: source.file_path.clone(),
                lens: source.lens,
                start,
                end: next.frame - 1,
                step: 0,
                key_at_end: false,
                clip: ed.around(start.frame, source),
            };
            (source.id, job)
        };
        self.commit_draft();
        self.mark_dirty();
        self.refresh_editor();
        let (source, mut job) = job;
        job.step = self.track_step();
        self.track_one(source, job, "Re-tracking between the keys…");
    }

    /// Goes to the next (or previous) point the tracker was unsure about,
    /// starting over at the other end after the last one.
    pub(super) fn go_doubtful(&self, direction: i32) {
        let found = {
            let st = self.state.borrow();
            let ed = &st.editor;
            let doubtful: Vec<(u64, f32)> = ed
                .draft
                .hull_keys
                .iter()
                .filter(|k| k.is_doubtful())
                .map(|k| (k.frame, k.score.unwrap_or(0.0)))
                .collect();
            next_in_turn(
                &doubtful.iter().map(|d| d.0).collect::<Vec<_>>(),
                ed.frame,
                direction,
            )
            .map(|i| (i, doubtful.len(), doubtful[i]))
        };
        let Some((i, count, (frame, score))) = found else {
            self.set_status("No track points to check");
            return;
        };
        self.stop_editor_playback();
        self.seek_editor(frame as i64);
        self.set_status(format!(
            "Point {} of {count} to check: the tracker was {:.0} % sure",
            i + 1,
            score * 100.0
        ));
    }

    /// The user looked at the point on this frame and it is right: from now
    /// on it counts as placed by hand.
    pub(super) fn accept_key(&self) {
        self.edit_draft(|ed| {
            let f = ed.frame;
            if let Some(k) = ed.draft.hull_keys.iter_mut().find(|k| k.frame == f) {
                k.score = None;
            }
        });
        self.go_doubtful(1);
    }

    fn track_step(&self) -> u64 {
        self.ui
            .upgrade()
            .map_or(5, |ui| ui.global::<EditorBridge>().get_hull_step())
            .max(1) as u64
    }

    /// Tracks what the user asked for by hand, in place of any queued clips.
    fn track_one(&self, source: SourceId, job: TrackJob, status: &str) {
        self.track_queue.borrow_mut().clear();
        self.launch_tracking(source, job, status);
    }

    fn launch_tracking(&self, source: crate::model::SourceId, job: TrackJob, status: &str) {
        self.stop_tracking();
        let run = self.next_run();
        let handle = tracking::spawn(job, move |event| {
            let _ = slint::invoke_from_event_loop(move || {
                with_controller(|c| c.on_track_event(run, event))
            });
        });
        let clip = self.state.borrow().editor.editing;
        *self.tracker.borrow_mut() = Some(Tracking {
            run,
            source,
            clip,
            handle,
            status: status.into(),
        });
        self.with_ui(|ui| {
            let b = ui.global::<EditorBridge>();
            b.set_tracking(true);
            b.set_track_progress(0.0);
        });
        self.job_running(Job::Track, status, Some(0.0));
    }

    /// Stops the tracker and forgets the clips still queued.
    pub(super) fn stop_all_tracking(&self) {
        self.track_queue.borrow_mut().clear();
        self.stop_tracking();
        self.set_status("Tracking stopped: the points found so far are kept");
    }

    pub(super) fn stop_tracking(&self) {
        if let Some(t) = self.tracker.borrow_mut().take() {
            t.handle.cancel();
        }
        self.with_ui(|ui| ui.global::<EditorBridge>().set_tracking(false));
        self.job_ended(Job::Track);
    }

    /// Another clip is about to be shown. A saved clip's tracking goes on;
    /// points for one that was never saved have nowhere to go any more.
    pub(super) fn leave_draft(&self) {
        if self
            .tracker
            .borrow()
            .as_ref()
            .is_some_and(|t| t.clip.is_none())
        {
            self.stop_tracking();
        }
    }

    /// The clip being cut was saved as `id`: its tracking follows it.
    pub(super) fn draft_saved(&self, id: ClipId) {
        if let Some(t) = self.tracker.borrow_mut().as_mut() {
            t.clip.get_or_insert(id);
        }
    }

    /// Changes the clip being tracked, open in the editor or not. Returns
    /// false if it has been deleted.
    fn change_tracked(
        &self,
        source: SourceId,
        clip: Option<ClipId>,
        change: impl FnOnce(&mut ClipCut),
    ) -> bool {
        let shown = {
            let mut st = self.state.borrow_mut();
            let st = &mut *st;
            let shown = st.editor.editing == clip && st.editor.active == Some(source);
            let to = if shown {
                Some(&mut st.editor.draft)
            } else {
                clip.and_then(|id| st.project.clip_mut(id))
            };
            let Some(to) = to else { return false };
            change(to);
            shown
        };
        if !shown || self.store_draft() {
            self.mark_changed();
        }
        if shown {
            self.refresh_editor();
        }
        true
    }

    fn on_track_event(&self, run: u64, event: TrackEvent) {
        let Some((source, clip)) = self
            .tracker
            .borrow()
            .as_ref()
            .filter(|t| t.run == run)
            .map(|t| (t.source, t.clip))
        else {
            return;
        };
        match event {
            TrackEvent::Preparing { progress } => {
                // From here on the bar starts over, for the tracking itself.
                let (status, progress) = if progress < 1.0 {
                    ("Measuring how the camera moved…".into(), progress)
                } else {
                    let tracker = self.tracker.borrow();
                    (
                        tracker
                            .as_ref()
                            .map(|t| t.status.clone())
                            .unwrap_or_default(),
                        0.0,
                    )
                };
                self.with_ui(|ui| ui.global::<EditorBridge>().set_track_progress(progress));
                self.job_running(Job::Track, status, Some(progress));
            }
            TrackEvent::Keys { keys, progress } => {
                let added = self.change_tracked(source, clip, |to| {
                    keys.into_iter().for_each(|k| to.upsert_hull_key(k));
                });
                if !added {
                    self.stop_tracking();
                    self.set_status("Tracking stopped: its clip was deleted");
                    self.track_next_queued();
                    return;
                }
                self.with_ui(|ui| ui.global::<EditorBridge>().set_track_progress(progress));
                self.job_progress(Job::Track, progress);
            }
            TrackEvent::Doubtful { after, last } => {
                self.change_tracked(source, clip, |to| to.doubt_hull(after, last));
            }
            TrackEvent::Finished { message } => {
                self.stop_tracking();
                self.set_status(message);
                self.track_next_queued();
            }
        }
    }
}

/// Index of the first of `frames` (sorted) after `at`, or before it when
/// `direction` is negative; past the end it starts over.
fn next_in_turn(frames: &[u64], at: u64, direction: i32) -> Option<usize> {
    let last = frames.len().checked_sub(1)?;
    Some(if direction >= 0 {
        frames.iter().position(|&f| f > at).unwrap_or(0)
    } else {
        frames.iter().rposition(|&f| f < at).unwrap_or(last)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_to_check_come_in_turn() {
        let f = [10, 20, 30];
        assert_eq!(next_in_turn(&f, 0, 1), Some(0));
        assert_eq!(next_in_turn(&f, 10, 1), Some(1));
        assert_eq!(next_in_turn(&f, 30, 1), Some(0));
        assert_eq!(next_in_turn(&f, 25, -1), Some(1));
        assert_eq!(next_in_turn(&f, 10, -1), Some(2));
        assert_eq!(next_in_turn(&[], 5, 1), None);
    }
}
