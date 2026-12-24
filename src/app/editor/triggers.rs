//! Camera setup scope, alignment markers and split gates: recording
//! crossings, renaming, distances and automatic gate crossings.

use super::*;

impl Controller {
    pub(super) fn scope_changed(&self) {
        let scope = self
            .ui
            .upgrade()
            .map_or(0, |ui| ui.global::<EditorBridge>().get_setup_scope());
        {
            let mut st = self.state.borrow_mut();
            let st = &mut *st;
            if scope == 1 {
                // Start from a copy of the tripod setup so gate ids (and recorded crossings) carry over.
                if st.editor.draft.setup_override.is_none() {
                    st.editor.draft.setup_override = Some(st.project.setup.clone());
                }
            } else {
                st.editor.draft.setup_override = None;
            }
        }
        self.commit_draft();
        self.mark_dirty();
        self.set_status(if scope == 1 {
            "This clip now has its own camera setup (copied from the tripod setup)"
        } else {
            "This clip uses the global tripod setup"
        });
        self.refresh_clips();
        self.refresh_editor();
    }

    pub(super) fn current_setup<R>(&self, f: impl FnOnce(&crate::model::CameraSetup) -> R) -> R {
        let st = self.state.borrow();
        f(st.editor
            .draft
            .setup_override
            .as_ref()
            .unwrap_or(&st.project.setup))
    }

    pub(super) fn gate_id(&self, index: i32) -> Option<u64> {
        self.current_setup(|s| row(index).and_then(|i| s.gates.get(i)).map(|g| g.id))
    }

    pub(super) fn marker_id(&self, index: i32) -> Option<u64> {
        self.current_setup(|s| {
            row(index)
                .and_then(|i| s.markers.get(i))
                .map(TriggerMarker::id)
        })
    }

    /// Records this clip's bow crossing of a marker or gate at the current frame.
    pub(super) fn record_trigger(&self, id: Option<u64>) {
        let Some(id) = id else { return };
        self.edit_draft(|ed| {
            let f = ed.frame;
            ed.draft.gate_frames.insert(id, f);
            ed.draft.gate_exact.remove(&id);
        });
    }

    pub(super) fn clear_trigger_crossing(&self, id: Option<u64>) {
        let Some(id) = id else { return };
        self.edit_draft(|ed| {
            ed.draft.gate_frames.remove(&id);
            ed.draft.gate_exact.remove(&id);
        });
    }

    pub(super) fn delete_gate(&self, index: i32) {
        let Some(id) = self.gate_id(index) else {
            return;
        };
        self.edit_setup(|s| s.gates.retain(|g| g.id != id));
        self.clear_trigger_crossing(Some(id));
    }

    pub(super) fn delete_marker(&self, index: i32) {
        let Some(id) = self.marker_id(index) else {
            return;
        };
        self.edit_setup(|s| s.markers.retain(|m| m.id() != id));
        self.clear_trigger_crossing(Some(id));
    }

    /// Makes the marker's recorded bow crossing this clip's sync frame, so every
    /// run lines up on the same physical spot in Overlay & Compare.
    pub(super) fn sync_to_marker(&self, index: i32) {
        let Some(id) = self.marker_id(index) else {
            return;
        };
        let crossing = self
            .state
            .borrow()
            .editor
            .draft
            .gate_frames
            .get(&id)
            .copied();
        let Some(f) = crossing else {
            self.set_status("Record this run's bow crossing (● Here) before syncing to it");
            return;
        };
        let inside = {
            let st = self.state.borrow();
            let (lo, hi) = (
                st.editor.mark_in.unwrap_or(0),
                st.editor.mark_out.unwrap_or(u64::MAX),
            );
            (lo..=hi).contains(&f)
        };
        if !inside {
            self.set_status("That crossing lies outside the clip's In/Out range");
            return;
        }
        self.edit_draft(|ed| ed.mark_sync = Some(f));
        self.refresh_compare_structure();
        self.refresh_compare_frame();
        self.set_status(format!("Sync set to the bow crossing at frame {f}"));
    }

    /// Course distance from the previous gate, typed into the gate row.
    /// Only the overlay and leaderboard refresh, so the field keeps focus.
    pub(super) fn rename_trigger(&self, gate: bool, index: i32, text: &str) {
        let name = text.trim().to_owned();
        let Some(i) = usize::try_from(index).ok().filter(|_| !name.is_empty()) else {
            self.refresh_editor();
            return;
        };
        self.edit_setup(|s| {
            if gate {
                if let Some(g) = s.gates.get_mut(i) {
                    g.name = name;
                }
            } else if let Some(
                TriggerMarker::Point { name: n, .. } | TriggerMarker::Line { name: n, .. },
            ) = s.markers.get_mut(i)
            {
                *n = name;
            }
        });
        self.refresh_editor();
        self.refresh_compare_structure();
        self.refresh_leaderboard();
    }

    pub(super) fn set_gate_distance(&self, index: i32, text: &str) {
        let Some(id) = self.gate_id(index) else {
            return;
        };
        let distance = parse_opt_m(text);
        {
            let mut st = self.state.borrow_mut();
            let st = &mut *st;
            let setup = st
                .editor
                .draft
                .setup_override
                .as_mut()
                .unwrap_or(&mut st.project.setup);
            match setup.gates.iter_mut().find(|g| g.id == id) {
                Some(g) if g.distance_m != distance => g.distance_m = distance,
                _ => return,
            }
        }
        self.commit_draft();
        self.mark_dirty();
        self.refresh_editor_overlay();
        self.refresh_leaderboard();
    }

    pub(super) fn auto_gates(&self) {
        let found = {
            let st = self.state.borrow();
            let ed = &st.editor;
            let Some(source) = ed.active.and_then(|id| st.project.source(id)) else {
                return;
            };
            let setup = ed
                .draft
                .setup_override
                .as_ref()
                .unwrap_or(&st.project.setup);
            detect_crossings(
                &ed.draft,
                setup,
                f64::from(source.width),
                f64::from(source.height),
            )
        };
        let n = found.len();
        self.edit_draft(|ed| {
            for (id, at) in found {
                ed.draft.gate_frames.insert(id, at.round() as u64);
                ed.draft.gate_exact.insert(id, at);
            }
        });
        self.set_status(if n == 0 {
            "No crossings found: the bow track must span the trigger lines or pass near the point markers".to_owned()
        } else {
            format!("Detected {} from the hull track", counted(n, "bow crossing"))
        });
    }
}
