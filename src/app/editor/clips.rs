//! The clip being cut: saving it, starting another, and the clips bin.

use super::*;
use crate::model::Project;

impl EditorSession {
    /// The clip being cut as clip `id` of video `source`, between two frames.
    fn finished(&self, id: ClipId, source: SourceId, (from, to): (u64, u64)) -> ClipCut {
        let mut clip = self.draft.clone();
        if clip.name.is_empty() {
            clip.name = if clip.run.paddler_name.is_empty() {
                format!("Clip {}", id.0)
            } else {
                format!("{} - Run", clip.run.paddler_name)
            };
        }
        (clip.id, clip.source_video_id, clip.in_frame, clip.out_frame) = (id, source, from, to);
        clip.sync_frame = self.mark_sync.unwrap_or(from);
        clip
    }

    /// Puts the clip being cut in `project` if that was not done yet, so that
    /// nothing marked is lost. Where In or Out is missing it reaches to that
    /// end of the video.
    pub(in crate::app) fn keep_unsaved_clip(&self, project: &mut Project) -> Option<ClipCut> {
        let source = self.active.filter(|_| self.has_unsaved_clip())?;
        let last = project.source(source)?.last_frame();
        let from = self.mark_in.unwrap_or(0);
        let to = self.mark_out.unwrap_or(last).max(from);
        let clip = self.finished(project.new_clip_id(), source, (from, to));
        project.upsert_clip(clip.clone());
        Some(clip)
    }
}

impl Controller {
    /// When re-editing a saved clip, writes the draft (with current marks) back
    /// into the project immediately.
    pub(in crate::app) fn commit_draft(&self) {
        if self.store_draft() {
            self.mark_dirty();
        }
    }

    /// `true` if that changed the clip.
    pub(in crate::app) fn store_draft(&self) -> bool {
        let mut st = self.state.borrow_mut();
        let (Some(id), Some(source)) = (st.editor.editing, st.editor.active) else {
            return false;
        };
        let ed = &st.editor;
        let mut clip = ed.draft.clone();
        clip.id = id;
        clip.source_video_id = source;
        if let (Some(i), Some(o)) = (ed.mark_in, ed.mark_out) {
            (clip.in_frame, clip.out_frame) = (i, o);
            clip.sync_frame = ed.mark_sync.unwrap_or(i);
        }
        let changed = clip.is_valid() && st.project.clip(id) != Some(&clip);
        if changed {
            st.project.upsert_clip(clip);
        }
        changed
    }

    /// Another clip or video is about to be shown: a note being written stays
    /// with the one it is about.
    pub(super) fn leave_note(&self) {
        if self.keep_open_note() && self.state.borrow().editor.has_unsaved_clip() {
            self.set_status(format!(
                "The clip with this note was not saved ({} brings it back)",
                crate::sys::ctrl!("Z")
            ));
        }
    }

    pub(super) fn save_clip(&self) {
        let noted = self.keep_open_note();
        self.run_edited();
        let result = {
            let mut st = self.state.borrow_mut();
            let ed = &st.editor;
            match (ed.active, ed.mark_in, ed.mark_out) {
                (Some(source), Some(in_frame), Some(out_frame)) => {
                    let id = ed.editing.unwrap_or_else(|| st.project.new_clip_id());
                    let ed = &mut st.editor;
                    let clip = ed.finished(id, source, (in_frame, out_frame));
                    if clip.is_valid() {
                        ed.draft = clip.clone();
                        ed.editing = Some(id);
                        let name = clip.name.clone();
                        st.project.upsert_clip(clip);
                        Ok((id, name))
                    } else {
                        Err("Sync frame must lie between In and Out")
                    }
                }
                (None, ..) => Err("Select a source video first"),
                _ => Err("Set both In and Out marks before saving a clip"),
            }
        };
        match result {
            Ok((id, name)) => {
                self.clip_saved(id, &name);
                if noted {
                    self.set_status(format!("Note written, and clip “{name}” saved"));
                }
            }
            Err(msg) if noted => self.set_status(format!("Note written. {msg}")),
            Err(msg) => self.set_status(msg),
        }
    }

    fn clip_saved(&self, id: ClipId, name: &str) {
        self.draft_saved(id);
        self.with_ui(|ui| ui.global::<EditorBridge>().set_clip_name(name.into()));
        self.set_status(format!("Saved clip “{name}”"));
        self.mark_dirty();
        self.refresh_clips();
        self.refresh_editor();
        self.refresh_compare_structure();
        self.refresh_leaderboard();
    }

    /// Saves the clip being cut the way [`save_clip`](Self::save_clip) does,
    /// also without In or Out: "Save" was the answer about unsaved work.
    pub(in crate::app) fn save_unsaved_clip(&self) {
        if !self.state.borrow().editor.has_unsaved_clip() {
            return;
        }
        self.run_edited();
        let kept = {
            let mut st = self.state.borrow_mut();
            let st = &mut *st;
            let kept = st.editor.keep_unsaved_clip(&mut st.project);
            if let Some(clip) = &kept {
                let ed = &mut st.editor;
                ed.editing = Some(clip.id);
                [ed.mark_in, ed.mark_out, ed.mark_sync] =
                    [clip.in_frame, clip.out_frame, clip.sync_frame].map(Some);
                ed.draft = clip.clone();
            }
            kept
        };
        if let Some(clip) = kept {
            self.clip_saved(clip.id, &clip.name);
        }
    }

    /// Opens the "copy to other clips" dialog for the clip being edited.
    pub(super) fn open_copy(&self) {
        self.run_edited();
        self.commit_draft();
        let found = {
            let mut st = self.state.borrow_mut();
            let editing = st
                .editor
                .editing
                .filter(|id| st.project.clip(*id).is_some());
            editing.map(|id| {
                let p = &st.project;
                let others: Vec<(ClipId, CopyTarget)> = p
                    .clips
                    .iter()
                    .filter(|c| c.id != id)
                    .map(|c| {
                        let video = p.clip_source(c).map_or("?", |s| s.display_name.as_str());
                        (
                            c.id,
                            CopyTarget {
                                name: format!("{} — {video}", c.name).into(),
                                chosen: false,
                            },
                        )
                    })
                    .collect();
                let (ids, rows): (Vec<_>, Vec<_>) = others.into_iter().unzip();
                let name = p.clip(id).map(|c| c.name.clone()).unwrap_or_default();
                st.editor.copy_ids = ids;
                (name, rows)
            })
        };
        match found {
            None => self.set_status("Save this clip first, then copy from it"),
            Some((_, rows)) if rows.is_empty() => {
                self.set_status("There is no other clip to copy to yet")
            }
            Some((name, rows)) => self.with_ui(|ui| {
                let b = ui.global::<EditorBridge>();
                b.set_copy_name(name.into());
                b.set_copy_targets(model(rows));
                b.set_copy_open(true);
            }),
        }
    }

    pub(super) fn apply_copy(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let b = ui.global::<EditorBridge>();
        let parts = CopyParts {
            paddler: b.get_copy_paddler(),
            event: b.get_copy_event(),
            notes: b.get_copy_notes(),
            marks: b.get_copy_marks(),
            track: b.get_copy_track(),
            setup: b.get_copy_setup(),
        };
        let copied = {
            let mut st = self.state.borrow_mut();
            let to: Vec<ClipId> = st
                .editor
                .copy_ids
                .iter()
                .copied()
                .zip(b.get_copy_targets().iter())
                .filter(|(_, t)| t.chosen)
                .map(|(id, _)| id)
                .collect();
            let from = st.editor.editing;
            from.filter(|_| parts.any())
                .map_or(0, |from| st.project.copy_to_clips(from, &to, parts))
        };
        if copied == 0 {
            self.set_status("Tick at least one clip and one thing to copy");
            return;
        }
        b.set_copy_open(false);
        self.mark_dirty();
        self.refresh_clips();
        self.refresh_editor();
        self.refresh_compare_structure();
        self.refresh_compare_frame();
        self.refresh_leaderboard();
        self.set_status(format!(
            "Copied to {} ({} takes it back)",
            counted(copied, "clip"),
            crate::sys::ctrl!("Z")
        ));
    }

    pub(super) fn new_clip(&self) {
        self.leave_note();
        self.leave_draft();
        {
            let mut st = self.state.borrow_mut();
            let Some(active) = st.editor.active else {
                return;
            };
            let keep = st.editor.draft.run.clone();
            let (frame, tool) = (st.editor.frame, st.editor.tool);
            st.editor = EditorSession {
                active: Some(active),
                frame,
                tool,
                ..EditorSession::default()
            };
            st.editor.draft = new_draft(active, &keep);
        }
        self.push_draft_fields();
        self.refresh_clips();
        self.refresh_editor();
    }

    /// Reloads a saved clip's parent source and jumps to its sync frame for re-editing.
    pub(in crate::app) fn select_clip(&self, index: i32) {
        self.stop_editor_playback();
        self.leave_note();
        self.leave_draft();
        {
            let mut st = self.state.borrow_mut();
            let Some(clip) = row(index).and_then(|i| st.project.clips.get(i)).cloned() else {
                return;
            };
            let tool = st.editor.tool;
            st.editor = EditorSession {
                active: Some(clip.source_video_id),
                frame: clip.sync_frame,
                mark_in: Some(clip.in_frame),
                mark_out: Some(clip.out_frame),
                mark_sync: Some(clip.sync_frame),
                editing: Some(clip.id),
                draft: clip,
                tool,
                ..EditorSession::default()
            };
        }
        self.push_draft_fields();
        self.refresh_sources();
        self.refresh_clips();
        self.refresh_editor();
        self.request_editor_frame();
    }

    pub(in crate::app) fn select_clip_by_id(&self, id: ClipId) {
        let index = self
            .state
            .borrow()
            .project
            .clips
            .iter()
            .position(|c| c.id == id);
        if let Some(i) = index {
            self.select_clip(to_i32(i));
        }
    }

    pub(super) fn delete_clip(&self, index: i32) {
        let id = {
            let st = self.state.borrow();
            row(index)
                .and_then(|i| st.project.clips.get(i))
                .map(|c| c.id)
        };
        let Some(id) = id else { return };
        // A note being written for it comes back with it.
        let noted = self.is_writing(Some(id)) && self.keep_open_note();
        if noted {
            self.set_status(format!(
                "Removed the clip with its new note ({} brings both back)",
                crate::sys::ctrl!("Z")
            ));
        }
        let silent = {
            let mut st = self.state.borrow_mut();
            let talks = st.project.voice_overs.len();
            let removed = st.project.remove_clip(id);
            if st.editor.editing == Some(id) {
                st.editor.editing = None;
            }
            // They show nothing else.
            let talks = talks - st.project.voice_overs.len();
            (removed.filter(|_| talks > 0)).map(|c| (c.name, talks))
        };
        if let Some((name, talks)) = silent {
            self.set_status(format!(
                "Removed {name} and {} ({} brings them back)",
                counted(talks, "voice-over"),
                crate::sys::ctrl!("Z")
            ));
        }
        self.mark_dirty();
        self.refresh_clips();
        self.refresh_editor();
        self.refresh_compare_structure();
        self.refresh_compare_frame();
        self.refresh_leaderboard();
    }
}

pub(super) fn new_draft(source: SourceId, keep: &RunMetadata) -> ClipCut {
    let mut d = ClipCut::new(ClipId(0), source);
    // Successive runs are usually the same discipline and class.
    d.run.discipline = keep.discipline;
    d.run.boat_class = keep.boat_class;
    d
}
