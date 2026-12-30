//! "Clip Editor" controller: sources, transport/shuttle, marks, pauses, run
//! metadata, clip bin, camera-setup scope, alignment-marker and split-gate crossings.

mod calibration;
mod clips;
mod playback;
mod triggers;
pub(super) mod view;

use clips::new_draft;

use std::rc::Rc;

use slint::{ComponentHandle, Image, Model, TimerMode};

use super::convert::{counted, model, same_rows, tick};
use super::tools::parse_opt_m;
use super::tools::{TelemetryTool, Tool};
use super::{Controller, EditorSession, format_seconds, next_shuttle, opt_i32, row, to_i32};
use crate::engine::EditorJob;
use crate::model::kinematics::{detect_crossings, hull_at, pitch_deg};
use crate::model::{
    BoatClass, Calibration, ClipCut, ClipId, CopyParts, Discipline, GateKind, MAX_ZOOM,
    PenaltyStatus, Pt, RunMetadata, SourceId, TriggerMarker, ZoomMode, ZoomPath, part_shown,
};
use crate::overlay::{HullStyle, SetupLayers, hull_scene, setup_scene};
use crate::{
    AppWindow, ClipItem, CopyTarget, EditorBridge, EditorTool, GateItem, MarkerItem, SourceItem,
};

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let bridge = ui.global::<EditorBridge>();

    on!(ctrl, bridge, on_select_source, |c, i: i32| c
        .select_source(i));
    on!(ctrl, bridge, on_remove_source, |c, i: i32| c
        .ask_remove_source(i));
    on!(ctrl, bridge, on_scrub, |c, p: f32| c.scrub_editor(p));
    on!(ctrl, bridge, on_jump_to, |c, f: i32| c
        .seek_editor(i64::from(f)));
    on!(ctrl, bridge, on_step, |c, d: i32| {
        c.stop_editor_playback();
        c.step_editor(i64::from(d));
    });
    on!(ctrl, bridge, on_shuttle, |c, k: i32| {
        let next = next_shuttle(c.state.borrow().editor.shuttle, k);
        c.set_editor_shuttle(next);
    });
    on!(ctrl, bridge, on_toggle_play, |c| {
        let next = if c.state.borrow().editor.shuttle != 0 {
            0
        } else {
            1
        };
        c.set_editor_shuttle(next);
    });
    on!(ctrl, bridge, on_set_in, |c| c.set_mark(Mark::In));
    on!(ctrl, bridge, on_set_out, |c| c.set_mark(Mark::Out));
    on!(ctrl, bridge, on_set_sync, |c| c.set_mark(Mark::Sync));
    on!(ctrl, bridge, on_set_extra_sync, |c, k: i32| c
        .set_extra_sync(k, true));
    on!(ctrl, bridge, on_set_zoom_enabled, |c, on: bool| c
        .set_zoom_enabled(on));
    on!(ctrl, bridge, on_zoom_edited, |c| c.zoom_edited());
    on!(ctrl, bridge, on_clear_extra_sync, |c, k: i32| c
        .set_extra_sync(k, false));
    on!(ctrl, bridge, on_toggle_pause, |c| c.toggle_pause());
    on!(ctrl, bridge, on_toggle_stroke, |c| c.toggle_stroke());
    on!(ctrl, bridge, on_run_edited, |c| c.run_edited());
    on!(
        ctrl,
        bridge,
        on_add_gate_penalty,
        |c, gate: i32, seconds: i32| c.edit_gate_penalties(|r| {
            r.set_gate_penalty(gate.max(1) as u32, seconds.max(0) as u32);
        })
    );
    on!(ctrl, bridge, on_remove_gate_penalty, |c, i: i32| c
        .edit_gate_penalties(|r| {
            if let Ok(i) = usize::try_from(i)
                && i < r.gate_penalties.len()
            {
                r.gate_penalties.remove(i);
            }
        }));
    on!(ctrl, bridge, on_select_clip, |c, i: i32| c.select_clip(i));
    on!(ctrl, bridge, on_delete_clip, |c, i: i32| c.delete_clip(i));
    on!(ctrl, bridge, on_save_clip, |c| c.save_clip());
    on!(ctrl, bridge, on_new_clip, |c| c.new_clip());
    on!(ctrl, bridge, on_select_tool, |c, t: EditorTool| c
        .select_tool(t));
    on!(ctrl, bridge, on_finish_shape, |c| c.finish_shape());
    on!(ctrl, bridge, on_cancel_shape, |c| c.cancel_shape());
    on!(ctrl, bridge, on_canvas_pressed, |c, x: f32, y: f32| c
        .canvas_pressed(c.canvas_point(x, y)));
    on!(ctrl, bridge, on_canvas_dragged, |c, x: f32, y: f32| c
        .canvas_dragged(c.canvas_point(x, y)));
    on!(ctrl, bridge, on_canvas_hovered, |c, x: f32, y: f32| {
        if c.note_pen() {
            c.tele_hovered(Pt::new(x, y));
        }
    });
    on!(ctrl, bridge, on_canvas_released, |c, x: f32, y: f32| c
        .canvas_released(c.canvas_point(x, y)));
    on!(ctrl, bridge, on_scope_changed, |c| c.scope_changed());
    on!(ctrl, bridge, on_record_marker, |c, i: i32| c
        .record_trigger(c.marker_id(i)));
    on!(ctrl, bridge, on_clear_marker_crossing, |c, i: i32| c
        .clear_trigger_crossing(c.marker_id(i)));
    on!(ctrl, bridge, on_delete_marker, |c, i: i32| c
        .delete_marker(i));
    on!(ctrl, bridge, on_sync_to_marker, |c, i: i32| c
        .sync_to_marker(i));
    on!(
        ctrl,
        bridge,
        on_set_gate_distance,
        |c, i: i32, text: slint::SharedString| c.set_gate_distance(i, &text)
    );
    on!(
        ctrl,
        bridge,
        on_rename_trigger,
        |c, gate: bool, i: i32, text: slint::SharedString| c.rename_trigger(gate, i, &text)
    );
    on!(ctrl, bridge, on_record_gate, |c, i: i32| c
        .record_trigger(c.gate_id(i)));
    on!(ctrl, bridge, on_clear_gate_crossing, |c, i: i32| c
        .clear_trigger_crossing(c.gate_id(i)));
    on!(ctrl, bridge, on_delete_gate, |c, i: i32| c.delete_gate(i));
    on!(ctrl, bridge, on_auto_gates, |c| c.auto_gates());
    on!(ctrl, bridge, on_clear_calibration, |c| c
        .clear_setup(|s| s.calibrate(None)));
    on!(ctrl, bridge, on_open_calib_wizard, |c| c
        .open_calib_wizard());
    on!(ctrl, bridge, on_calib_from_boat, |c, every_frame| c
        .calib_from_boat(every_frame));
    on!(ctrl, bridge, on_clear_horizon, |c| c
        .clear_setup(|s| s.horizon = None));
    on!(ctrl, bridge, on_clear_roi, |c| c
        .clear_setup(|s| s.stabilize_roi = None));
    on!(ctrl, bridge, on_undo_water, |c| c.clear_setup(|s| {
        s.water_features.pop();
    }));
    on!(ctrl, bridge, on_delete_hull_key, |c| c.edit_draft(|ed| {
        let f = ed.frame;
        ed.draft.remove_hull_key(f);
    }));
    on!(ctrl, bridge, on_open_copy, |c| c.open_copy());
    on!(ctrl, bridge, on_copy_tick_all, |c, on: bool| {
        c.with_ui(|ui| {
            let b = ui.global::<EditorBridge>();
            b.set_copy_targets(model(
                b.get_copy_targets()
                    .iter()
                    .map(|t| CopyTarget { chosen: on, ..t })
                    .collect(),
            ));
        });
    });
    on!(ctrl, bridge, on_apply_copy, |c| c.apply_copy());
    on!(ctrl, bridge, on_go_doubtful, |c, d: i32| c.go_doubtful(d));
    on!(ctrl, bridge, on_accept_key, |c| c.accept_key());
    on!(ctrl, bridge, on_clear_hull, |c| c
        .edit_draft(|ed| ed.draft.hull_keys.clear()));
    on!(ctrl, bridge, on_overlays_toggled, |c| c
        .refresh_editor_overlay());
}

#[derive(Clone, Copy)]
enum Mark {
    In,
    Out,
    Sync,
}

impl Controller {
    /// Re-requests the visible frames (e.g. after a proxy change).
    pub(super) fn rerender(&self) {
        self.request_editor_frame();
        self.request_compare_frame();
    }

    /// Takes something out of the camera setup and shows the page without it.
    fn clear_setup(&self, f: impl FnOnce(&mut crate::model::CameraSetup)) {
        self.edit_setup(f);
        self.refresh_editor();
    }

    pub(super) fn select_source(&self, index: i32) {
        self.stop_editor_playback();
        self.leave_note();
        self.track_queue.borrow_mut().clear();
        self.stop_tracking();
        {
            let mut st = self.state.borrow_mut();
            let Some(id) = row(index)
                .and_then(|i| st.project.sources.get(i))
                .map(|s| s.id)
            else {
                return;
            };
            let keep = st.editor.draft.run.clone();
            let tool = st.editor.tool;
            st.editor = EditorSession {
                active: Some(id),
                tool,
                ..EditorSession::default()
            };
            st.editor.draft = new_draft(id, &keep);
        }
        self.push_draft_fields();
        self.refresh_sources();
        self.refresh_clips();
        self.refresh_editor();
        self.request_editor_frame();
    }

    /// Removing a video takes the clips cut from it along: ask first then.
    fn ask_remove_source(&self, index: i32) {
        let found = {
            let st = self.state.borrow();
            row(index).and_then(|i| st.project.sources.get(i)).map(|s| {
                let clips: Vec<&str> = st
                    .project
                    .clips
                    .iter()
                    .filter(|c| c.source_video_id == s.id)
                    .map(|c| c.name.as_str())
                    .collect();
                let mut without = st.project.clone();
                without.remove_source(s.id);
                let talks = st.project.voice_overs.len() - without.voice_overs.len();
                let mut gone = clips.join(", ");
                if talks > 0 {
                    gone += &format!(". And {} of only them", counted(talks, "voice-over"));
                }
                (s.id, s.display_name.clone(), clips.len(), gone)
            })
        };
        let Some((id, name, count, clips)) = found else {
            return;
        };
        if count == 0 {
            self.remove_source(id);
            return;
        }
        let text = format!(
            "This also removes {} cut from it, with all marks, notes, tracking and times: {clips}.\n\nThe video file itself is kept, and Undo brings everything back.",
            counted(count, "clip")
        );
        self.ask(&format!("Remove \"{name}\"?"), &text, "Remove", move |c| {
            c.remove_source(id)
        });
    }

    fn remove_source(&self, id: SourceId) {
        self.keep_open_note();
        {
            let mut st = self.state.borrow_mut();
            st.project.remove_source(id);
            if st.editor.active == Some(id) {
                st.editor = EditorSession::default();
            }
        }
        self.mark_dirty();
        self.refresh_all();
        self.request_editor_frame();
        self.request_compare_frame();
    }

    fn set_mark(&self, mark: Mark) {
        {
            let mut st = self.state.borrow_mut();
            if st.editor.active.is_none() {
                return;
            }
            let ed = &mut st.editor;
            let f = ed.frame;
            match mark {
                Mark::In => {
                    ed.mark_in = Some(f);
                    if ed.mark_out.is_some_and(|o| o < f) {
                        ed.mark_out = None;
                    }
                }
                Mark::Out => {
                    ed.mark_out = Some(f);
                    if ed.mark_in.is_some_and(|i| i > f) {
                        ed.mark_in = None;
                    }
                }
                Mark::Sync => ed.mark_sync = Some(f),
            }
            // A sync mark outside the trimmed range would be meaningless.
            let (lo, hi) = (ed.mark_in.unwrap_or(0), ed.mark_out.unwrap_or(u64::MAX));
            if ed.mark_sync.is_some_and(|s| !(lo..=hi).contains(&s)) {
                ed.mark_sync = None;
            }
            for s in &mut ed.draft.extra_syncs {
                if s.is_some_and(|s| !(lo..=hi).contains(&s)) {
                    *s = None;
                }
            }
        }
        self.commit_draft();
        self.refresh_editor();
    }

    /// Sets (or clears) sync point 2 or 3 at the playhead. They are optional
    /// extra alignment points, e.g. a mid-course gate and the finish.
    fn set_extra_sync(&self, slot: i32, set: bool) {
        let Some(k) = usize::try_from(slot)
            .ok()
            .filter(|k| (1..ClipCut::SYNC_SLOTS).contains(k))
        else {
            return;
        };
        let msg = {
            let st = self.state.borrow();
            let ed = &st.editor;
            if ed.active.is_none() {
                return;
            }
            let (lo, hi) = (ed.mark_in.unwrap_or(0), ed.mark_out.unwrap_or(u64::MAX));
            if set && !(lo..=hi).contains(&ed.frame) {
                Err("Sync points must lie between In and Out".to_owned())
            } else if set {
                Ok(format!("Sync {} set at frame {}", k + 1, ed.frame))
            } else {
                Ok(format!("Sync {} removed", k + 1))
            }
        };
        match msg {
            Ok(msg) => {
                self.edit_draft(|ed| ed.draft.extra_syncs[k - 1] = set.then_some(ed.frame));
                self.mark_dirty();
                self.refresh_compare_structure();
                self.set_status(msg);
            }
            Err(msg) => self.set_status(msg),
        }
    }

    /// Turns this clip's zoom-follow path on (default settings) or off.
    fn set_zoom_enabled(&self, on: bool) {
        if on && self.state.borrow().editor.draft.hull_keys.len() < 2 {
            self.set_status("Track the boat first: Bow & Stern keys, or Auto-track");
            return;
        }
        let prefs = super::settings::current(self);
        let fresh = ZoomPath {
            mode: ZoomMode::BoatSize {
                fill: prefs.zoom_fill,
            },
            smoothing_s: prefs.zoom_smoothing,
        };
        self.edit_draft(|ed| ed.draft.zoom = on.then_some(fresh));
        self.with_ui(|ui| ui.global::<EditorBridge>().set_zoom_preview(true));
        self.refresh_editor_overlay();
        self.mark_dirty();
        self.refresh_compare_structure();
        self.request_compare_frame();
        self.set_status(if on {
            "Zoom path made: it appears as a Zoom button on this clip's layer card in Overlay & Compare"
        } else {
            "Zoom path removed"
        });
    }

    /// Reads the zoom sliders and mode into the draft.
    fn zoom_edited(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let b = ui.global::<EditorBridge>();
        if self.state.borrow().editor.draft.zoom.is_none() {
            self.refresh_editor_overlay();
            return;
        }
        let mode = if b.get_zoom_mode() == 1 {
            ZoomMode::Fixed {
                factor: b.get_zoom_factor().clamp(1.0, MAX_ZOOM as f32),
            }
        } else {
            ZoomMode::BoatSize {
                fill: b.get_zoom_fill().clamp(0.05, 1.0),
            }
        };
        let zoom = ZoomPath {
            mode,
            smoothing_s: b.get_zoom_smoothing().clamp(0.0, 2.0),
        };
        self.state.borrow_mut().editor.draft.zoom = Some(zoom);
        self.commit_draft();
        self.refresh_editor_overlay();
        self.request_compare_frame();
    }

    /// Applies `f` to the editor session's draft, then commits and refreshes.
    pub(super) fn edit_draft(&self, f: impl FnOnce(&mut EditorSession)) {
        f(&mut self.state.borrow_mut().editor);
        self.commit_draft();
        self.refresh_clips();
        self.refresh_editor();
    }

    fn toggle_pause(&self) {
        if self.state.borrow().editor.active.is_none() {
            return;
        }
        let mut added = false;
        self.edit_draft(|ed| {
            let f = ed.frame;
            added = ed.draft.toggle_pause(f);
        });
        self.set_status(if added {
            "2 s slalom pause marked"
        } else {
            "Pause removed"
        });
    }

    fn toggle_stroke(&self) {
        if self.state.borrow().editor.active.is_none() {
            return;
        }
        let mut added = false;
        self.edit_draft(|ed| {
            let f = ed.frame;
            added = ed.draft.toggle_stroke(f);
        });
        self.set_status(if added {
            "Stroke marked"
        } else {
            "Stroke removed"
        });
    }

    fn edit_gate_penalties(&self, f: impl FnOnce(&mut RunMetadata)) {
        f(&mut self.state.borrow_mut().editor.draft.run);
        self.commit_draft();
        self.push_draft_fields();
        self.refresh_clips();
    }

    /// Reads the form fields into the draft.
    fn run_edited(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let b = ui.global::<EditorBridge>();
        let old = self.state.borrow().editor.draft.run.clone();
        let run = RunMetadata {
            paddler_name: b.get_paddler().to_string(),
            discipline: Discipline::from_index(b.get_discipline()),
            boat_class: BoatClass::from_index(b.get_boat_class()),
            penalty_status: PenaltyStatus::from_index(b.get_penalty()),
            notes: b.get_notes().to_string(),
            ..old
        };
        let name = b.get_clip_name().trim().to_owned();
        {
            let mut st = self.state.borrow_mut();
            st.editor.draft.run = run;
            if !name.is_empty() {
                st.editor.draft.name = name;
            }
        }
        self.commit_draft();
        self.refresh_clips();
    }
}
