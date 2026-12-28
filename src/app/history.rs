//! Undo / redo by snapshots. A short timer compares the editable state (the
//! project plus the editor's draft clip and marks) with the last recorded
//! snapshot, so every edit path is covered without each one opting in. Bursts
//! of changes (typing, dragging) within `COALESCE` become one undo step.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, TimerMode};

use super::Controller;
use crate::model::{ClipCut, ClipId, Project, SourceId};
use crate::{AppBridge, AppWindow};

const POLL: Duration = Duration::from_millis(250);
const COALESCE: Duration = Duration::from_millis(700);
const LIMIT: usize = 200;

#[derive(Clone, PartialEq)]
pub(super) struct Snapshot {
    project: Project,
    draft: ClipCut,
    editing: Option<ClipId>,
    marks: [Option<u64>; 3],
    /// Saved app settings, so undo also covers the Settings page and the
    /// display toggles.
    settings: Option<super::settings::Settings>,
}

#[derive(Default)]
pub(super) struct History {
    current: Option<Snapshot>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last_change: Option<Instant>,
}

impl History {
    /// Records `now` if it differs from the current snapshot. Returns whether
    /// the undo/redo availability may have changed.
    fn observe(&mut self, now: Snapshot) -> bool {
        let Some(current) = self.current.as_ref() else {
            self.current = Some(now);
            return false;
        };
        if *current == now {
            return false;
        }
        let burst =
            self.last_change.is_some_and(|t| t.elapsed() < COALESCE) && !self.undo.is_empty();
        let previous = self.current.replace(now).expect("current");
        if !burst {
            self.undo.push(previous);
            if self.undo.len() > LIMIT {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last_change = Some(Instant::now());
        true
    }

    fn step(&mut self, back: bool) -> Option<Snapshot> {
        let (from, to) = if back {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let target = from.pop()?;
        if let Some(current) = self.current.replace(target.clone()) {
            to.push(current);
        }
        self.last_change = None;
        Some(target)
    }

    /// The sound of voice-overs has another place now: no step of its own.
    pub(super) fn voices_moved(&mut self, to: &[(PathBuf, PathBuf)]) {
        let steps = self.undo.iter_mut().chain(&mut self.redo);
        for s in steps.chain(&mut self.current) {
            let sounds = s.project.sounds_mut().chain(s.draft.note_sounds_mut());
            for v in sounds {
                crate::voice::files::follow(to, v.sound);
            }
        }
    }

    /// Videos were found in another place: that is no step of its own, and
    /// undoing what was done before does not lose them again.
    pub(super) fn videos_found(&mut self, at: &[(SourceId, PathBuf)]) {
        let steps = self.undo.iter_mut().chain(&mut self.redo);
        for s in steps.chain(&mut self.current) {
            for source in &mut s.project.sources {
                if let Some((_, path)) = at.iter().find(|(id, _)| *id == source.id) {
                    source.file_path.clone_from(path);
                }
            }
        }
    }

    /// Forgets everything (new / opened project).
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let app = ui.global::<AppBridge>();
    on!(ctrl, app, on_undo, |c| c.undo_redo(true));
    on!(ctrl, app, on_redo, |c| c.undo_redo(false));
    let weak = Rc::downgrade(ctrl);
    ctrl.history_timer
        .start(TimerMode::Repeated, POLL, move || {
            if let Some(c) = weak.upgrade() {
                c.observe_history();
            }
        });
}

impl Controller {
    fn snapshot(&self) -> Snapshot {
        let st = self.state.borrow();
        let ed = &st.editor;
        Snapshot {
            project: st.project.clone(),
            draft: ed.draft.clone(),
            editing: ed.editing,
            marks: [ed.mark_in, ed.mark_out, ed.mark_sync],
            settings: super::settings::saved(),
        }
    }

    pub(super) fn observe_history(&self) {
        // Compare in place first: copying the whole project four times a
        // second only to find nothing changed is wasteful on big projects.
        let unchanged = {
            let st = self.state.borrow();
            let ed = &st.editor;
            self.history.borrow().current.as_ref().is_some_and(|cur| {
                cur.editing == ed.editing
                    && cur.marks == [ed.mark_in, ed.mark_out, ed.mark_sync]
                    && cur.draft == ed.draft
                    && cur.project == st.project
                    && cur.settings == super::settings::saved()
            })
        };
        if unchanged {
            return;
        }
        let snap = self.snapshot();
        if self.history.borrow_mut().observe(snap) {
            self.update_undo_buttons();
        }
    }

    /// What was done so far is a step of its own, also if something else
    /// follows at once.
    pub(super) fn end_undo_step(&self) {
        self.observe_history();
        self.history.borrow_mut().last_change = None;
    }

    fn update_undo_buttons(&self) {
        let (u, r) = {
            let h = self.history.borrow();
            (!h.undo.is_empty(), !h.redo.is_empty())
        };
        self.with_ui(|ui| {
            let b = ui.global::<AppBridge>();
            b.set_can_undo(u);
            b.set_can_redo(r);
        });
    }

    fn undo_redo(&self, back: bool) {
        self.end_replay();
        // Drawings are what is undone while somebody speaks; there is nothing
        // to redo.
        if self.voice_recording() {
            if back {
                self.voice_wipe(false);
            }
            return;
        }
        // So are those of a note that is being written.
        if back && self.draws_in_note() && self.take_back_in_note(false) {
            self.focus_note();
            return;
        }
        // Fold any pending edit in first so it is what gets undone.
        self.observe_history();
        let Some(snap) = self.history.borrow_mut().step(back) else {
            self.set_status(if back {
                "Nothing to undo"
            } else {
                "Nothing to redo"
            });
            return;
        };
        if snap.settings.is_some()
            && snap.settings != super::settings::saved()
            && let Some(settings) = snap.settings.as_ref()
        {
            let settings = settings.clone();
            super::with_controller(|c| super::settings::restore(c, &settings));
        }
        // The clip comes back with its video: with another one shown, the next
        // change would make it a part of that.
        let video = Some(snap.draft.source_video_id).filter(|v| snap.project.source(*v).is_some());
        let other_video = self.state.borrow().editor.active != video;
        if other_video {
            self.stop_editor_playback();
        }
        {
            let mut st = self.state.borrow_mut();
            let project_changed = st.project != snap.project;
            st.project = snap.project;
            let ed = &mut st.editor;
            ed.draft = snap.draft;
            ed.editing = snap.editing;
            [ed.mark_in, ed.mark_out, ed.mark_sync] = snap.marks;
            if other_video {
                ed.active = video;
                ed.frame = ed.mark_sync.or(ed.mark_in).unwrap_or(0);
            }
            ed.points.clear();
            ed.drag = None;
            ed.grab = None;
            st.dirty |= project_changed;
        }
        self.update_undo_buttons();
        self.push_draft_fields();
        self.refresh_all();
        self.request_editor_frame();
        self.set_status(if back { "Undone" } else { "Redone" });
    }

    pub(super) fn reset_history(&self) {
        self.history.borrow_mut().reset();
        self.update_undo_buttons();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(name: &str) -> Snapshot {
        let mut draft = ClipCut::new(ClipId(0), crate::model::SourceId(0));
        draft.name = name.into();
        Snapshot {
            project: Project::new(),
            draft,
            editing: None,
            marks: [None; 3],
            settings: None,
        }
    }

    #[test]
    fn undo_and_redo_walk_snapshots() {
        let mut h = History::default();
        h.observe(snap("a"));
        h.observe(snap("b"));
        h.last_change = None; // end of burst
        h.observe(snap("c"));
        assert_eq!(h.undo.len(), 2);
        assert_eq!(h.step(true).map(|s| s.draft.name), Some("b".into()));
        assert_eq!(h.step(true).map(|s| s.draft.name), Some("a".into()));
        assert!(h.step(true).is_none());
        assert_eq!(h.step(false).map(|s| s.draft.name), Some("b".into()));
        // A new edit drops the redo branch.
        h.observe(snap("d"));
        assert!(h.redo.is_empty());
    }
}
