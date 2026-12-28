//! Clip Editor display: source and clip bins, transport, marks, ticks,
//! panels and the overlay drawn over the frame.

use super::*;
use crate::app::notes_ui::{editor_note_texts, editor_notes, note_drawings};
use crate::app::sound_ui::Owner;
use crate::model::{NormRect, Part, SourceVideo};
use crate::overlay::annotation_scene;

/// The part of the picture that is shown of the clip being cut, unless that is
/// all of it.
pub(in crate::app) fn shown_part(ed: &EditorSession, source: &SourceVideo) -> Option<Part> {
    part_shown(
        &ed.draft,
        ed.draft.framing.as_ref(),
        ed.draft.zoom.as_ref(),
        ed.frame,
        source.fps.as_f64(),
        (f64::from(source.width), f64::from(source.height)),
    )
}

/// What stands beside the box around it: "3:4 · zoom 2.0×".
fn part_name(ed: &EditorSession, part: NormRect, w: f64, h: f64) -> String {
    let shape = ed.draft.framing.map(|f| f.shape);
    let most = shape.map_or(1.0, |s| s.largest_in(w, h).0);
    let zoom = ed
        .draft
        .zoom
        .map(|_| format!("zoom {:.1}×", most / f64::from(part.w).max(1e-3)));
    let shape = shape.map(|s| s.to_string());
    let words: Vec<String> = shape.into_iter().chain(zoom).collect();
    words.join(" · ")
}

impl Controller {
    pub(in crate::app) fn refresh_sources(&self) {
        self.scan_telemetry();
        self.refresh_filmstrip();
        self.refresh_source_rows();
    }

    pub(in crate::app) fn refresh_source_rows(&self) {
        let st = self.state.borrow();
        let items: Vec<SourceItem> = st
            .project
            .sources
            .iter()
            .map(|s| SourceItem {
                name: s.display_name.clone().into(),
                info: s.summary().into(),
                thumb: self.thumb(s, s.total_frames / 10),
            })
            .collect();
        let active = st
            .editor
            .active
            .and_then(|id| st.project.sources.iter().position(|s| s.id == id))
            .map_or(-1, to_i32);
        self.with_ui(|ui| {
            let b = ui.global::<EditorBridge>();
            b.set_sources(model(items));
            b.set_active_source(active);
        });
    }

    pub(in crate::app) fn refresh_clips(&self) {
        let st = self.state.borrow();
        let p = &st.project;
        let items: Vec<ClipItem> = p
            .clips
            .iter()
            .map(|c| {
                let src = p.clip_source(c);
                let secs = src.map_or(0.0, |s| s.fps.frame_to_seconds(c.len_frames() as i64));
                let who = if c.run.paddler_name.is_empty() {
                    String::new()
                } else {
                    format!("{} · ", c.run.paddler_name)
                };
                let mut badge = String::new();
                if !c.pause_frames.is_empty() {
                    badge.push_str(&format!("⏸{} ", c.pause_frames.len()));
                }
                if c.setup_override.is_some() {
                    badge.push('◆');
                }
                ClipItem {
                    name: c.name.clone().into(),
                    detail: format!(
                        "{who}{} · {} · {secs:.2}s",
                        src.map_or("?", |s| s.display_name.as_str()),
                        c.run.discipline.label()
                    )
                    .into(),
                    badge: badge.trim().to_owned().into(),
                    thumb: src.map(|s| self.thumb(s, c.sync_frame)).unwrap_or_default(),
                }
            })
            .collect();
        let selected = st
            .editor
            .editing
            .and_then(|id| p.clips.iter().position(|c| c.id == id))
            .map_or(-1, to_i32);
        self.with_ui(|ui| {
            let b = ui.global::<EditorBridge>();
            b.set_clips(model(items));
            b.set_selected_clip(selected);
        });
    }

    /// Pushes the draft's text/combos into the form (only when a clip is loaded,
    /// so typing is never clobbered by refreshes).
    pub(in crate::app) fn push_draft_fields(&self) {
        let (name, run, scope) = {
            let st = self.state.borrow();
            let d = &st.editor.draft;
            (
                d.name.clone(),
                d.run.clone(),
                i32::from(d.setup_override.is_some()),
            )
        };
        let total = format!("Total +{} s", run.penalty_seconds());
        self.with_ui(|ui| {
            let b = ui.global::<EditorBridge>();
            b.set_clip_name(name.into());
            b.set_paddler(run.paddler_name.into());
            b.set_discipline(run.discipline.index());
            b.set_boat_class(run.boat_class.index());
            b.set_penalty(run.penalty_status.index());
            b.set_gate_penalties(crate::app::convert::strings(
                run.gate_penalties
                    .iter()
                    .map(|p| format!("G{} +{}", p.gate, p.seconds)),
            ));
            b.set_penalty_total(total.into());
            b.set_notes(run.notes.into());
            b.set_setup_scope(scope);
        });
    }

    /// Transport, marks, panels, ticks and overlay (not the frame image).
    pub(in crate::app) fn refresh_editor(&self) {
        let st = self.state.borrow();
        let ed = &st.editor;
        let project = &st.project;
        let source = ed.active.and_then(|id| project.source(id));
        let setup = ed.draft.setup_override.as_ref().unwrap_or(&project.setup);
        let last = source.map_or(1, |s| s.last_frame().max(1)) as f64;
        let norm = |f: u64| f as f64 / last;

        let (timecode, fps) = match source {
            Some(s) => {
                let t = s.fps.frame_to_seconds(ed.frame as i64);
                let mut tc = format!(
                    "frame {} / {} · {}",
                    ed.frame,
                    s.last_frame(),
                    format_seconds(t)
                );
                if let Some(sync) = ed.mark_sync {
                    tc.push_str(&format!(
                        " · sync {}",
                        format_seconds(s.fps.frame_to_seconds(ed.frame as i64 - sync as i64))
                    ));
                }
                (tc, s.fps)
            }
            None => (String::new(), Default::default()),
        };

        let mut ticks = Vec::new();
        ticks.extend(ed.mark_in.and_then(|f| tick(norm(f), 0)));
        ticks.extend(ed.mark_out.and_then(|f| tick(norm(f), 1)));
        ticks.extend(ed.mark_sync.and_then(|f| tick(norm(f), 2)));
        ticks.extend(
            ed.draft
                .extra_syncs
                .iter()
                .flatten()
                .filter_map(|&f| tick(norm(f), 2)),
        );
        ticks.extend(
            ed.draft
                .pause_frames
                .iter()
                .filter_map(|&f| tick(norm(f), 3)),
        );
        ticks.extend(ed.draft.strokes.iter().filter_map(|&f| tick(norm(f), 10)));
        ticks.extend(
            ed.draft
                .gate_frames
                .values()
                .filter_map(|&f| tick(norm(f), 4)),
        );
        // Hand-placed keys white; auto-tracked keys green, amber or red by how sure the tracker was.
        ticks.extend(ed.draft.hull_keys.iter().filter_map(|k| {
            let kind = match k.score {
                None => 5,
                Some(s) if s < crate::model::HullKeyFrame::POOR => 9,
                Some(s) if s < crate::model::HullKeyFrame::DOUBTFUL => 8,
                Some(_) => 7,
            };
            tick(norm(k.frame), kind)
        }));

        let start_cross = setup.start_gate().and_then(|g| ed.draft.crossing(g.id));
        let gates: Vec<GateItem> = setup
            .gates
            .iter()
            .map(|g| {
                let f = ed.draft.gate_frames.get(&g.id).copied();
                let crossing = match (f, start_cross) {
                    (Some(f), Some(s)) if g.kind != GateKind::Start => {
                        format!(
                            "f{f} · {:+.2}s",
                            fps.exact_seconds(ed.draft.crossing(g.id).unwrap_or(f as f64) - s)
                        )
                    }
                    (Some(f), _) => format!("f{f}"),
                    (None, _) => "—".into(),
                };
                GateItem {
                    name: g.name.clone().into(),
                    kind: match g.kind {
                        GateKind::Start => 0,
                        GateKind::Split => 1,
                        GateKind::Finish => 2,
                    },
                    crossing: crossing.into(),
                    has_crossing: f.is_some(),
                    distance: g
                        .distance_m
                        .map_or_else(String::new, |d| format!("{d}"))
                        .into(),
                }
            })
            .collect();
        let markers: Vec<MarkerItem> = setup
            .markers
            .iter()
            .map(|m| {
                let f = ed.draft.gate_frames.get(&m.id()).copied();
                MarkerItem {
                    name: m.name().into(),
                    is_point: matches!(m, TriggerMarker::Point { .. }),
                    crossing: f.map_or_else(|| "—".to_owned(), |f| format!("f{f}")).into(),
                    has_crossing: f.is_some(),
                    is_sync: f.is_some() && f == ed.mark_sync,
                }
            })
            .collect();

        let (w, h) = source.map_or((1920.0, 1080.0), |s| {
            (f64::from(s.width), f64::from(s.height))
        });
        let calib = match (setup.boat_ruler_m, setup.calibration) {
            (Some(m), _) => format!("The boat, {m:.2} m long, measured in every frame"),
            (None, Some(c)) => c.describe(w, h),
            (None, None) => "Not calibrated (speed needs calibration)".to_owned(),
        };
        let keys = &ed.draft.hull_keys;
        let doubtful = keys.iter().filter(|k| k.is_doubtful()).count();
        let doubtful_here = keys.iter().any(|k| k.frame == ed.frame && k.is_doubtful());
        let mut hull = match (keys.first(), keys.last()) {
            (Some(a), Some(b)) => {
                let check = if doubtful > 0 {
                    format!(" · {doubtful} to check (amber/red on the timeline)")
                } else {
                    String::new()
                };
                format!(
                    "Hull keys: {} (frames {}–{}){check}",
                    keys.len(),
                    a.frame,
                    b.frame
                )
            }
            _ => "Hull keys: none — use the Bow/stern tool".into(),
        };
        if let Some((bow, stern)) = hull_at(keys, ed.frame as f64) {
            hull.push_str(&format!(
                " · pitch here {:+.1}°",
                pitch_deg(bow, stern, setup.horizon_deg(w, h), w, h)
            ));
        }
        let summary = format!(
            "{} · {} · {} · {}{}{}",
            if ed.draft.setup_override.is_some() {
                "Per-clip setup"
            } else {
                "Global tripod setup"
            },
            counted(setup.markers.len(), "marker"),
            counted(setup.gates.len(), "gate"),
            counted(setup.water_features.len(), "river feature"),
            if setup.horizon.is_some() {
                " · waterline"
            } else {
                ""
            },
            if setup.stabilize_roi.is_some() {
                " · ROI"
            } else {
                ""
            },
        );
        let pause_here = ed.draft.pause_frames.contains(&ed.frame);
        let stroke_here = ed.draft.strokes.contains(&ed.frame);
        let stroke_summary = match (
            ed.draft.strokes.len(),
            source.and_then(|_| ed.draft.mean_stroke_rate(fps)),
        ) {
            (0, _) => String::new(),
            (n, Some(r)) => format!("{n} strokes · {r:.0} per minute"),
            (n, None) => format!("{}: mark 3 or more for a rate", counted(n, "stroke")),
        };
        let pause_summary = if ed.draft.pause_frames.is_empty() {
            String::new()
        } else {
            counted(ed.draft.pause_frames.len(), "pause")
        };
        let shuttle = match ed.shuttle {
            0 => String::new(),
            s => format!("{}{}×", if s < 0 { "◀ " } else { "▶ " }, s.abs()),
        };
        let range = match (ed.mark_in, ed.mark_out) {
            (Some(i), Some(o)) => (norm(i) as f32, norm(o) as f32),
            _ => (-1.0, -1.0),
        };
        let (frame, mark_in, mark_out, mark_sync, editing, shuttle_on, tool, points) = (
            ed.frame,
            ed.mark_in,
            ed.mark_out,
            ed.mark_sync,
            ed.editing.is_some(),
            ed.shuttle != 0,
            ed.tool,
            ed.points.len(),
        );
        let [sync2, sync3] = ed.draft.extra_syncs;
        let (zoom, zoom_available) = (ed.draft.zoom, ed.draft.hull_keys.len() >= 2);
        drop(st);

        self.with_ui(|ui| {
            let b = ui.global::<EditorBridge>();
            b.set_frames(last as i32 + 1);
            b.set_position(norm(frame) as f32);
            b.set_timecode(timecode.into());
            b.set_shuttle_label(shuttle.into());
            b.set_playing(shuttle_on);
            b.set_ticks(model(ticks));
            b.set_range_start(range.0);
            b.set_range_end(range.1);
            b.set_mark_in(opt_i32(mark_in));
            b.set_mark_out(opt_i32(mark_out));
            b.set_mark_sync(opt_i32(mark_sync));
            b.set_mark_sync2(opt_i32(sync2));
            b.set_mark_sync3(opt_i32(sync3));
            b.set_editing_existing(editing);
            b.set_pause_here(pause_here);
            b.set_stroke_here(stroke_here);
            b.set_stroke_summary(stroke_summary.into());
            b.set_pause_summary(pause_summary.into());
            // Keep rows (and a distance field being typed in) when nothing changed.
            if !same_rows(&b.get_gates(), &gates) {
                b.set_gates(model(gates));
            }
            if !same_rows(&b.get_markers(), &markers) {
                b.set_markers(model(markers));
            }
            b.set_active_tool(tool.into());
            b.set_calib_status(calib.into());
            b.set_hull_status(hull.into());
            b.set_doubtful_count(to_i32(doubtful));
            b.set_doubtful_here(doubtful_here);
            b.set_zoom_available(zoom_available);
            b.set_zoom_enabled(zoom.is_some());
            if let Some(z) = zoom {
                match z.mode {
                    ZoomMode::BoatSize { fill } => {
                        b.set_zoom_mode(0);
                        b.set_zoom_fill(fill);
                    }
                    ZoomMode::Fixed { factor } => {
                        b.set_zoom_mode(1);
                        b.set_zoom_factor(factor);
                    }
                }
                b.set_zoom_smoothing(z.smoothing_s);
            }
            b.set_setup_summary(summary.into());
            b.set_tool_hint(tool.hint(points).into());
            b.set_shape_in_progress(points > 0 && tool.collects_points());
        });
        self.show_lens();
        self.show_clip_shape();
        self.refresh_clip_notes();
        self.refresh_clip_parts();
        self.refresh_editor_overlay();
    }

    pub(in crate::app) fn refresh_editor_overlay(&self) {
        let open = self.open_note_shown();
        let (paces, waited) = (self.uses_paces(), self.notes_waited(Owner::Editor));
        let usual = self.usual_note_size();
        let scene = {
            let st = self.state.borrow();
            let ed = &st.editor;
            let source = ed.active.and_then(|id| st.project.source(id));
            let (w, h) = source.map_or((1920.0, 1080.0), |s| {
                (f64::from(s.width), f64::from(s.height))
            });
            let setup = ed
                .draft
                .setup_override
                .as_ref()
                .unwrap_or(&st.project.setup);
            let all = SetupLayers {
                markers: true,
                gates: true,
                water: true,
                calibration: true,
                horizon: true,
                roi: true,
            };
            let mut scene = setup_scene(setup, all, w, h);
            let placing = ed.tool == Tool::Telemetry(TelemetryTool::HullKeyFrame);
            let prefs = crate::app::settings::current(self);
            let style = HullStyle {
                color: [255, 90, 90],
                trail_until: None,
                show_trail: prefs.editor_track_line,
                axis_at: Some(ed.frame as f64),
                show_keys: true,
                horizon_deg: setup.horizon_deg(w, h),
                // While placing keys, everything but this frame's key is faint
                // (or hidden) so it does not hide the boat.
                focus_frame: placing.then_some(ed.frame),
                faint: (prefs.key_opacity * 255.0).round() as u8,
                clean: prefs.clean_keys,
                key_size: prefs.key_size,
            };
            scene.extend(hull_scene(&ed.draft, style, w, h));
            // The part that is shown, with its shape and zoom, as a dashed box.
            let preview = self
                .ui
                .upgrade()
                .is_some_and(|ui| ui.global::<EditorBridge>().get_zoom_preview());
            if preview
                && let Some(src) = source
                && let Some(part) = shown_part(ed, src)
            {
                let r = part.rect;
                let c = [77, 210, 255, 255];
                let corners = vec![
                    Pt { x: r.x, y: r.y },
                    Pt {
                        x: r.x + r.w,
                        y: r.y,
                    },
                    Pt {
                        x: r.x + r.w,
                        y: r.y + r.h,
                    },
                    Pt {
                        x: r.x,
                        y: r.y + r.h,
                    },
                ];
                scene.paths.push(crate::overlay::VPath {
                    points: corners,
                    closed: true,
                    stroke: Some(c),
                    fill: Some([77, 210, 255, 22]),
                    width: 2.0,
                    dashed: true,
                });
                scene.label(Pt { x: r.x, y: r.y }, part_name(ed, r, w, h), c);
            }
            drop(st);
            scene.extend(self.tool_draft_scene(w, h));
            let st = self.state.borrow();
            let notes = editor_notes(&st.editor, &st.project, paces, waited, open.as_ref());
            scene.extend(annotation_scene(note_drawings(&notes).iter(), w, h));
            scene.scale_widths(crate::app::settings::current(self).line_scale);
            let whole = NormRect {
                w: 1.0,
                h: 1.0,
                ..NormRect::default()
            };
            scene.add_notes(whole, editor_note_texts(&st.editor, &notes, usual));
            scene
        };
        self.editor_overlay.show(&scene);
    }

    pub(in crate::app) fn request_editor_frame(&self) {
        let st = self.state.borrow();
        match st.editor.active.and_then(|id| st.project.source(id)) {
            Some(source) => self.engine.request_editor(EditorJob {
                source: source.id,
                path: source.file_path.clone(),
                lens: source.lens,
                frame: st.editor.frame,
            }),
            None => self.with_ui(|ui| ui.global::<EditorBridge>().set_frame(Image::default())),
        }
    }
}
