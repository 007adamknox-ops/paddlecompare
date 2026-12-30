//! "Overlay & Compare" controller: layer stack, pause-aware master clock,
//! analysis overlays and HUD, telestrator, speed graph and quality metrics.
//!
//! Split by concern: `frame` builds what one master-clock position shows
//! (shared with export), `tele` handles drawing, `groups` the clip groups,
//! `metrics` PSNR/SSIM.

use std::borrow::Cow;
use std::cell::RefCell;
use std::fmt::Write;
use std::rc::Rc;
use std::sync::Arc;

use slint::{ComponentHandle, TimerMode};

use super::convert::{model, path_commands, rgb, strings, sync_model, tick};
use super::notes_ui::NotesShown;
use super::sound_ui::Owner;
use super::{Controller, format_seconds, next_shuttle, row, to_i32};
use crate::metrics::{MetricsEvent, MetricsJob, MetricsSide};
use crate::model::{
    Annotation, BlendMode, ClipCut, ClipGroup, ClipId, ComparisonLayer, GateKind, HullKeyFrame,
    LayerSample, NotesPlaying, Project, Pt, TelestratorShape, Timing, Warp,
};
use crate::overlay::{
    HullStyle, LAYER_PALETTE, Scene, SetupLayers, annotation_scene, hull_scene, line_gap_scene,
    opaque, setup_scene,
};
use crate::render::{CompositeSpec, Inset, LayerSpec, Layout, Wipe, inset_rect};
use crate::{AppWindow, CompareBridge, GraphSeries, HudLine, LayerItem, TeleTool};

pub(super) const COMPARE_TAB: i32 = 1;
pub(super) const LEADERBOARD_TAB: i32 = 2;

mod banks;
mod encode;
mod frame;
mod graph;
mod groups;
mod layers;
mod metrics;
mod playback;
mod tele;

pub(super) use encode::VmafRun;
use frame::*;
pub use frame::{BankOpts, CompareOpts, GhostOpts, SolidOpts, build_compare_frame, wipe_line};
use graph::*;
use metrics::*;
pub(super) use playback::section;
pub use tele::TeleTarget;

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let bridge = ui.global::<CompareBridge>();

    on!(ctrl, bridge, on_add_layer, |c, i: i32| c.add_layer(i));
    on!(ctrl, bridge, on_remove_layer, |c, i: i32| c.edit_layers(
        |layers| {
            if let Some(i) = row(i).filter(|&i| i < layers.len()) {
                layers.remove(i);
            }
        }
    ));
    on!(ctrl, bridge, on_move_layer, |c, i: i32, d: i32| c
        .edit_layers(|layers| {
            let (Some(from), Some(to)) = (row(i), row(i + d)) else {
                return;
            };
            if from < layers.len() && to < layers.len() {
                layers.swap(from, to);
            }
        }));
    on!(ctrl, bridge, on_move_layer_to, |c, from: i32, to: i32| c
        .edit_layers(|layers| {
            let (Some(from), Some(to)) = (row(from), row(to.max(0))) else {
                return;
            };
            if from < layers.len() {
                let layer = layers.remove(from);
                layers.insert(to.min(layers.len()), layer);
            }
        }));
    on!(ctrl, bridge, on_set_layer_color, |c, i: i32, k: i32| c
        .edit_layer(i, |l| {
            l.color = row(k).and_then(|k| LAYER_PALETTE.get(k)).copied();
        }));
    bridge.set_layer_palette(slint::ModelRc::new(slint::VecModel::from(
        LAYER_PALETTE.iter().map(|&c| rgb(c)).collect::<Vec<_>>(),
    )));
    on!(ctrl, bridge, on_set_visible, |c, i: i32, v: bool| c
        .show_layer(i, v));
    on!(ctrl, bridge, on_even_opacity, |c| c.even_layers());
    on!(ctrl, bridge, on_set_opacity, |c, i: i32, v: f32| c
        .restyle_layer(i, |l| l.opacity = v.clamp(0.0, 1.0)));
    on!(ctrl, bridge, on_nudge, |c, i: i32, d: i32| c
        .edit_layer(i, |l| l.frame_offset += i64::from(d)));
    on!(ctrl, bridge, on_set_blend, |c, i: i32, b: i32| c
        .restyle_layer(i, |l| l.blend_mode =
            BlendMode::from_index(b)));
    on!(ctrl, bridge, on_set_zoom, |c, i: i32, z: bool| c
        .edit_layers(|layers| {
            let index = row(i).filter(|_| z);
            for (j, l) in layers.iter_mut().enumerate() {
                l.zoomed = Some(j) == index;
            }
        }));
    on!(ctrl, bridge, on_scrub, |c, p: f32| c.compare_scrub(p));
    on!(ctrl, bridge, on_step, |c, d: i32| c.compare_step(d));
    on!(ctrl, bridge, on_go_zero, |c| {
        if !c.end_replay() {
            c.seek_master(0);
        }
    });
    on!(ctrl, bridge, on_toggle_play, |c| c.compare_toggle_play());
    on!(ctrl, bridge, on_shuttle, |c, k: i32| c
        .compare_shuttle_key(k));
    on!(ctrl, bridge, on_set_speed, |c, _i: i32| {
        c.end_replay();
        let s = c.state.borrow().compare.shuttle;
        if s != 0 {
            c.set_compare_shuttle(s);
        }
    });
    on!(ctrl, bridge, on_loop_toggled, |c| c.refresh_loop());
    on!(ctrl, bridge, on_loop_mark, |c, start: bool| c
        .mark_loop(start));
    on!(ctrl, bridge, on_loop_gate, |c| c.loop_gate());
    on!(ctrl, bridge, on_loop_clear, |c| c.clear_loop());
    on!(ctrl, bridge, on_toggles_changed, |c| {
        c.end_replay();
        c.with_ui(super::settings::save);
        c.state.borrow_mut().compare.tele_points.clear();
        // Only the timing choices move anything on the timeline and graphs.
        let timing = c.compare_opts().timing;
        if c.state.borrow().compare.shown_timing != Some(timing) {
            c.refresh_compare_structure();
        }
        c.refresh_compare_frame();
    });
    on!(ctrl, bridge, on_select_tele_tool, |c, t: TeleTool| c
        .select_tele_tool(t));
    on!(ctrl, bridge, on_canvas_pressed, |c, x: f32, y: f32| {
        if c.is_marking() {
            c.mark_pressed(Pt::new(x, y));
        } else {
            c.tele_pressed(Pt::new(x, y));
        }
    });
    on!(ctrl, bridge, on_start_marking, |c| c.start_marking());
    on!(ctrl, bridge, on_unmark, |c| c.unmark());
    on!(ctrl, bridge, on_cancel_marking, |c| c.cancel_marking());
    on!(ctrl, bridge, on_finish_marking, |c| c.finish_marking());
    on!(ctrl, bridge, on_forget_marks, |c| c.forget_marks());
    on!(ctrl, bridge, on_canvas_dragged, |c, x: f32, y: f32| c
        .tele_dragged(Pt::new(x, y)));
    on!(ctrl, bridge, on_canvas_hovered, |c, x: f32, y: f32| c
        .tele_hovered(Pt::new(x, y)));
    on!(ctrl, bridge, on_canvas_released, |c, x: f32, y: f32| c
        .tele_released(Pt::new(x, y)));
    on!(ctrl, bridge, on_set_sync_slot, |c, slot: i32| c
        .set_sync_slot(slot));
    on!(ctrl, bridge, on_group_selected, |c, i: i32| c
        .select_group(i));
    on!(
        ctrl,
        bridge,
        on_new_group,
        |c, name: slint::SharedString| c.new_group(name.trim())
    );
    on!(
        ctrl,
        bridge,
        on_rename_group,
        |c, name: slint::SharedString| c.rename_group(name.trim())
    );
    on!(ctrl, bridge, on_delete_group, |c| c.delete_group());
    on!(ctrl, bridge, on_load_group, |c| c.load_group());
    on!(ctrl, bridge, on_add_to_group, |c, i: i32| c.add_to_group(i));
    on!(ctrl, bridge, on_remove_from_group, |c, i: i32| c
        .remove_from_group(i));
    on!(ctrl, bridge, on_tele_undo, |c| {
        if c.end_replay() {
            return;
        }
        if c.draws_in_note() {
            c.take_back_in_note(false);
            return;
        }
        if c.voice_wipe(false) {
            return;
        }
        c.state.borrow_mut().project.annotations.pop();
        c.mark_dirty();
        c.refresh_compare_frame();
    });
    on!(ctrl, bridge, on_tele_clear, |c| {
        if c.end_replay() {
            return;
        }
        if c.draws_in_note() {
            c.take_back_in_note(true);
            return;
        }
        if c.voice_wipe(true) {
            return;
        }
        c.state.borrow_mut().project.annotations.clear();
        c.mark_dirty();
        c.refresh_compare_frame();
    });
    on!(ctrl, bridge, on_compute_metrics, |c| c.compute_metrics());
    on!(ctrl, bridge, on_metric_kind_changed, |c| c
        .refresh_compare_structure());
    on!(ctrl, bridge, on_run_vmaf, |c| c.run_vmaf());
    on!(ctrl, bridge, on_next_worst, |c| c.next_worst_frame());
    on!(ctrl, bridge, on_metric_layers_changed, |c| {
        c.scan_encode_info();
        c.refresh_encode_strips();
        c.refresh_frame_here();
    });
    on!(ctrl, bridge, on_graph_unit_changed, |c| c
        .refresh_compare_structure());

    on!(
        ctrl,
        ui.global::<crate::AppBridge>(),
        on_tab_changed,
        |c, tab| {
            c.keep_open_note();
            if tab != COMPARE_TAB {
                // Nobody would see that it is still listening.
                c.end_voice();
                c.pause_compare();
            }
            match tab {
                COMPARE_TAB => {
                    c.refresh_compare_structure();
                    c.refresh_compare_frame();
                }
                LEADERBOARD_TAB => c.refresh_leaderboard(),
                _ => {}
            }
        }
    );
}

/// What the window shows for one position of the comparison. While playing it
/// waits for its picture, so the window is drawn once per step and overlays
/// stay on the frame they belong to.
pub(in crate::app) struct CompareStep {
    layers: Vec<LayerItem>,
    scene: crate::overlay::Scene,
    hud: Vec<HudLine>,
    position: f32,
    timecode: String,
}

impl Controller {
    pub(super) fn compare_opts(&self) -> CompareOpts {
        let Some(ui) = self.ui.upgrade() else {
            return CompareOpts::default();
        };
        let b = ui.global::<CompareBridge>();
        let max_width = row(self.preview_index())
            .and_then(|i| super::PROXY_WIDTHS.get(i).copied())
            .flatten()
            .unwrap_or(3840);
        let playing = {
            let c = &self.state.borrow().compare;
            // Where a note is being written the video stands still, also if it
            // was stopped there just now.
            let writing = self.written_at().is_some_and(|(_, at)| at == c.master);
            let stopped = c.played_to == Some(c.master) && !writing;
            let playing = c.shuttle != 0 || stopped;
            playing.then(|| NotesPlaying {
                speed: self.chosen_speed() * f64::from(c.shuttle.abs().max(1)),
                paces: self.uses_paces(),
                waited: self.notes_waited(Owner::Compare),
                // Backwards or fast it goes past them.
                freezes: (0..=1).contains(&c.shuttle) && !self.microphone_on(),
            })
        };
        let opts = CompareOpts {
            timing: Timing {
                pauses: b.get_pauses_enabled(),
                gate_lock: b.get_gate_lock(),
                sync: usize::try_from(b.get_sync_slot())
                    .unwrap_or(0)
                    .min(ClipCut::SYNC_SLOTS - 1),
            },
            layout: Layout::from_index(b.get_layout()),
            ghosts: b.get_ghosts_enabled().then(|| GhostOpts {
                count: u32::try_from(b.get_ghost_count()).unwrap_or(6).clamp(1, 12),
                spacing: u32::try_from(b.get_ghost_spacing())
                    .unwrap_or(5)
                    .clamp(1, 30),
            }),
            solid: b.get_solid_boats().then(|| SolidOpts {
                sensitivity: b.get_solid_sensitivity(),
                wait: false,
            }),
            banks: b.get_match_banks().then_some(BankOpts { wait: false }),
            shapes: self.chosen_shapes(),
            output: self.chosen_output(),
            max_width: Some(max_width),
            water: b.get_show_water(),
            gates: b.get_show_gates(),
            markers: b.get_show_markers(),
            zoom_inset: b.get_zoom_inset(),
            line_scale: ui.global::<crate::SettingsBridge>().get_line_scale(),
            trails: b.get_show_trails(),
            line_gap: b.get_show_line_gap(),
            hull: b.get_show_hull(),
            hud: b.get_show_hud(),
            notes: match (ui.global::<crate::NotesBridge>().get_show(), playing) {
                (false, _) => NotesShown::Off,
                (true, Some(how)) => NotesShown::Playing(how),
                (true, None) => NotesShown::Here,
            },
            note_size: self.usual_note_size(),
            paces: self.uses_paces(),
            annotations: b.get_show_annotations(),
            mirror_drawings: b.get_mirror_drawings(),
            stabilize: b.get_stabilize(),
            wipe: b.get_wipe_enabled().then(|| Wipe {
                vertical: b.get_wipe_vertical(),
                position: b.get_wipe_pos(),
            }),
        };
        match &self.state.borrow().compare.replay {
            Some(r) => opts.with_view(&r.view),
            None => opts,
        }
    }

    /// Things that change with the layer set or toggles, not with the playhead:
    /// clip picker, layer names, timeline ticks, sparkline and speed graph.
    pub(super) fn refresh_compare_structure(&self) {
        if !self.compare_visible() {
            return;
        }
        let opts = self.compare_opts();
        let Some(ui) = self.ui.upgrade() else { return };
        let b = ui.global::<CompareBridge>();
        let st = self.state.borrow();
        let replay = st.compare.replay.is_some();
        let p = st.shown();
        let (lo, hi) = p.comparison_range(opts.timing);
        let span = (hi - lo).max(1) as f64;
        let norm = |m: i64| (m - lo) as f64 / span;

        let label = |c: &ClipCut| {
            let src = p.clip_source(c).map_or("?", |s| s.display_name.as_str());
            format!("{} — {src}", c.name)
        };
        // A selected group narrows the clip picker to its members.
        let group = st
            .compare
            .group
            .and_then(|id| p.groups.iter().find(|g| g.id == id));
        let picker: Vec<ClipId> = match group {
            Some(g) => g
                .clips
                .iter()
                .copied()
                .filter(|id| p.clip(*id).is_some())
                .collect(),
            None => p.clips.iter().map(|c| c.id).collect(),
        };
        let choices: Vec<String> = picker
            .iter()
            .filter_map(|id| p.clip(*id))
            .map(label)
            .collect();
        let candidates: Vec<ClipId> = group
            .map(|g| {
                p.clips
                    .iter()
                    .map(|c| c.id)
                    .filter(|id| !g.clips.contains(id))
                    .collect()
            })
            .unwrap_or_default();
        let candidate_names: Vec<String> = candidates
            .iter()
            .filter_map(|id| p.clip(*id))
            .map(label)
            .collect();
        let mut group_names = vec![format!("All clips ({})", p.clips.len())];
        group_names.extend(
            p.groups
                .iter()
                .map(|g| format!("{} ({})", g.name, g.clips.len())),
        );
        let group_index = group
            .and_then(|g| p.groups.iter().position(|x| x.id == g.id))
            .map_or(0, |i| i + 1);
        let group_name = group.map(|g| g.name.clone()).unwrap_or_default();
        let sync_available: Vec<bool> = (0..ClipCut::SYNC_SLOTS)
            .map(|k| p.sync_available(k))
            .collect();
        let names: Vec<String> = p
            .comparison
            .iter()
            .enumerate()
            .map(|(i, l)| {
                format!(
                    "{} {}",
                    i + 1,
                    p.clip(l.clip_id).map_or("?", |c| c.name.as_str())
                )
            })
            .collect();

        // Ticks: base layer's gate crossings, every layer's pauses, quality drops.
        let mut ticks = Vec::new();
        if let Some((layer, clip)) = p
            .comparison
            .first()
            .and_then(|l| Some((l, p.clip(l.clip_id)?)))
        {
            for g in &p.setup_for(clip).gates {
                ticks.extend(
                    crossing_master(p, layer, g.id, opts.timing).and_then(|m| tick(norm(m), 4)),
                );
            }
        }
        for layer in &p.comparison {
            let Some(clip) = p.clip(layer.clip_id) else {
                continue;
            };
            let Some(fps) = p.clip_source(clip).map(|s| s.fps) else {
                continue;
            };
            for t in clip.pause_times(fps) {
                ticks.extend(
                    p.master_frame_for(layer, t, opts.timing)
                        .and_then(|m| tick(norm(m), 3)),
                );
            }
        }
        self.refresh_compared_notes(&opts);
        self.refresh_compared_grips(&opts);
        let metric_kind = b.get_metric_kind();
        let (sparkline, drops) = sparkline(&st.compare.metrics, metric_kind, lo, span);
        ticks.extend(drops.into_iter().filter_map(|x| tick(x, 6)));

        let graph = graph(
            p,
            opts.timing,
            b.get_graph_mode(),
            b.get_graph_unit() == 1,
            &norm,
        );
        drop(st);
        {
            let mut st = self.state.borrow_mut();
            st.compare.shown_timing = Some(opts.timing);
            st.compare.picker = picker;
            st.compare.candidates = candidates;
        }

        // Aligning on sync 2 or 3 needs every layer to have that point.
        let slot = row(b.get_sync_slot()).unwrap_or(0);
        if slot > 0 && !replay && !sync_available.get(slot).copied().unwrap_or(false) {
            b.set_sync_slot(0);
        }
        b.set_sync_available(model(sync_available));
        b.set_group_names(strings(group_names));
        b.set_group_index(to_i32(group_index as i64));
        b.set_group_name(group_name.into());
        b.set_group_candidates(strings(candidate_names));
        b.set_clip_choices(strings(choices));
        let layer_count = names.len() as i32;
        b.set_layer_names(strings(names));
        // A new name list can leave A and B on the same layer (or past the
        // end): keep them on two different layers when there are two.
        if layer_count >= 2 && !replay {
            let a = b.get_metric_a().clamp(0, layer_count - 1);
            let mut m = b.get_metric_b().clamp(0, layer_count - 1);
            if m == a {
                m = if a == 0 { 1 } else { 0 };
            }
            b.set_metric_a(a);
            b.set_metric_b(m);
        }
        b.set_frames(span as i32 + 1);
        b.set_ticks(model(ticks));
        b.set_sparkline(sparkline.into());
        b.set_graph_series(model(graph.series));
        b.set_graph_max_label(graph.max_label.into());
        b.set_graph_min_label(graph.min_label.into());
        b.set_graph_zero(graph.zero);
        b.set_graph_note(graph.note.into());
        self.refresh_loop();
    }

    /// Playhead-dependent state: position, timecode, layer rows, HUD, overlay
    /// scene, and the render request.
    pub(super) fn refresh_compare_frame(&self) {
        self.note_for_voice();
        if !self.compare_visible() {
            return;
        }
        self.refresh_frame_here();
        let mut opts = self.compare_opts();
        if self.is_marking() {
            opts = opts.for_marking();
        }
        let open = self.open_note_shown();
        let in_note = self.draws_in_note();
        let (mut bundle, range, master, fps, playing, moving, items) = {
            let mut st = self.state.borrow_mut();
            let range = st.shown().comparison_range(opts.timing);
            st.compare.master = st.compare.master.clamp(range.0, range.1);
            let st = &*st;
            let (master, project) = (st.compare.master, st.shown());
            let draft = st.compare.tele_draft.clone().filter(|_| !in_note);
            let draft = draft.map(|shape| Annotation {
                shape,
                clip: st.compare.tele_target.clip,
            });
            let drawings = st.drawings().iter().chain(&draft).collect();
            let bundle = build_compare_frame_with(project, master, &opts, drawings, open.as_ref());
            // The lowest visible layer is the backdrop and always drawn at 100 %.
            let base = project.comparison.iter().position(|l| l.visible);
            let leader = project.zoom_leader();
            let leader_name = leader
                .and_then(|i| project.clip(project.comparison[i].clip_id))
                .map(|c| c.name.clone());
            let items: Vec<LayerItem> = project
                .comparison
                .iter()
                .zip(&bundle.samples)
                .enumerate()
                .map(|(i, (layer, sample))| {
                    let clip = project.clip(layer.clip_id);
                    LayerItem {
                        name: clip.map_or_else(|| "<deleted>".into(), |c| c.name.clone().into()),
                        visible: layer.visible,
                        opacity: layer.opacity,
                        offset: to_i32(layer.frame_offset),
                        blend: layer.blend_mode.index(),
                        frame_label: sample
                            .map_or_else(
                                || "missing clip".to_owned(),
                                |s| {
                                    let follows = match (&leader_name, project.zoom_view(i)) {
                                        (Some(n), crate::model::ZoomView::Follows) => {
                                            format!(" · zoom follows {n}")
                                        }
                                        (_, crate::model::ZoomView::Own) => {
                                            " · other camera: own zoom".to_owned()
                                        }
                                        (_, crate::model::ZoomView::Whole) => {
                                            " · other camera: not zoomed".to_owned()
                                        }
                                        _ => String::new(),
                                    };
                                    format!(
                                        "frame {}{}{follows}",
                                        s.frame,
                                        if s.held { " (held)" } else { "" }
                                    )
                                },
                            )
                            .into(),
                        color: rgb(project.layer_rgb(i)),
                        paused: sample.is_some_and(|s| s.paused_remaining.is_some()),
                        base: base == Some(i),
                        can_zoom: clip.is_some_and(|c| c.zoom.is_some()),
                        zoomed: leader == Some(i),
                        custom_color: layer.color.is_some(),
                    }
                })
                .collect();
            (
                bundle,
                range,
                master,
                project.master_fps(),
                st.compare.shuttle != 0 || st.compare.replay.is_some(),
                st.compare.shuttle != 0 || st.compare.replay.as_ref().is_some_and(|r| r.moving),
                items,
            )
        };

        let blocked = opts
            .solid
            .and_then(|_| solid_blocked(self.state.borrow().shown(), &opts));
        let even = layers::is_even(&self.state.borrow().shown().comparison);
        // The window's own line belongs to the user's wipe.
        if self.state.borrow().compare.replay.is_some() {
            wipe_line(&mut bundle.scene, &opts);
        }
        // Kept for pointer handling (which tile, which crop) without recomputing.
        {
            let compare = &mut self.state.borrow_mut().compare;
            compare.samples.clone_from(&bundle.samples);
            compare.warps = std::mem::take(&mut bundle.warps);
        }
        self.show_part_here();
        self.check_marking();
        self.show_marks(&mut bundle, &opts);
        self.show_export_size(bundle.canvas, bundle.enlarged);
        let banks_note = self.banks_note(&opts, &bundle.banks_unsure);
        let marking = self.marking_hint();
        let marks = self.has_clicked_here();
        self.with_ui(|ui| {
            let b = ui.global::<CompareBridge>();
            b.set_banks_note(banks_note.into());
            b.set_marking(marking.is_some());
            let (hint, enough) = marking.unwrap_or_default();
            b.set_marking_hint(hint.into());
            b.set_marking_enough(enough);
            b.set_marks_here(marks);
            b.set_solid_note(blocked.unwrap_or_default().into());
            b.set_opacity_even(even);
        });
        if opts.solid.is_some() {
            self.learn_rivers(bundle.rivers_missing);
        } else {
            self.stop_learning_rivers();
        }
        if opts.banks.is_some() {
            self.match_banks(bundle.banks_missing);
        } else if !self.is_marking() {
            self.stop_matching();
        }

        let span = (range.1 - range.0).max(1) as f32;
        let pos = (master - range.0) as f32 / span;
        let step = CompareStep {
            layers: items,
            scene: bundle.scene,
            hud: bundle
                .hud
                .into_iter()
                .map(|(t, c)| HudLine {
                    text: t.into(),
                    color: rgb(c),
                })
                .collect(),
            position: pos,
            timecode: format!(
                "t = {} · frame {master:+}",
                format_seconds(fps.frame_to_seconds(master))
            ),
        };
        // A step still waiting is shown now: its picture is late, or the same
        // picture is held (a simulated pause) and none will come.
        self.show_waiting_step();
        self.with_ui(|ui| ui.global::<CompareBridge>().set_playing(playing));
        if moving {
            *self.waiting_step.borrow_mut() = Some(step);
        } else {
            self.show_step(step);
        }
        self.engine.request_compare(bundle.spec);
    }

    /// Shows the step that waits for its picture, if any.
    pub(in crate::app) fn show_waiting_step(&self) {
        let step = self.waiting_step.borrow_mut().take();
        if let Some(step) = step {
            self.show_step(step);
        }
    }

    fn show_step(&self, step: CompareStep) {
        sync_model(&self.layers, step.layers);
        self.compare_overlay.show(&step.scene);
        sync_model(&self.hud, step.hud);
        self.with_ui(|ui| {
            let b = ui.global::<CompareBridge>();
            b.set_position(step.position);
            b.set_graph_playhead(step.position);
            b.set_timecode(step.timecode.into());
        });
        self.sync_viewer();
    }

    pub(super) fn request_compare_frame(&self) {
        self.refresh_compare_frame();
    }

    pub(super) fn reset_compare_session(&self) {
        self.end_voice();
        self.pause_compare();
        let mut st = self.state.borrow_mut();
        st.compare.master = 0;
        st.compare.metrics.clear();
        st.compare.tele_draft = None;
        st.compare.tele_target = TeleTarget::default();
        st.compare.tele_points.clear();
        st.compare.group = None;
        st.compare.export_in = None;
        st.compare.export_out = None;
        st.compare.loop_in = None;
        st.compare.loop_out = None;
        st.compare.sound_undo = None;
        drop(st);
        self.with_ui(|ui| ui.global::<CompareBridge>().set_sound_report("".into()));
        self.refresh_export_range();
    }
}
