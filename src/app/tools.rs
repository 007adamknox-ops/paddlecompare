//! Clip Editor canvas tools. Tools come in two purpose-built groups, and
//! pointer events are routed first by group, then by the specific tool:
//!
//! * **Alignment & Trigger Markers** ([`AlignTool`]): basic point marker,
//!   basic trigger line, ordered split gates.
//! * **River & Boat Telemetry** ([`TelemetryTool`]): river features, bow/stern
//!   hull keyframes, stabilisation ROI, plus the measurement references that
//!   telemetry depends on (distance calibration, waterline).
//!
//! The Overlay & Compare telestrator is the third group; see `compare.rs`.

use slint::ComponentHandle;

use super::Controller;
use crate::model::{
    Calibration, CameraSetup, GateKind, HullKeyFrame, LineSeg, NormRect, Pt, TriggerGate,
    TriggerMarker, WaterFeatureKind, WaterFeatureOverlay,
};
use crate::overlay::{MARKER_LINE_COLOR, MARKER_POINT_COLOR, Scene};
use crate::{EditorBridge, EditorTool};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignTool {
    /// Click a single `(x, y)` reference point (buoy tip, rock edge).
    Point,
    /// Drag a single straight start / reference line.
    Line,
    /// Drag ordered timing gates: start → splits → finish.
    SplitGate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TelemetryTool {
    /// Click polyline points; Enter finishes.
    WaterFeature,
    /// Click bow, then stern, per keyframe.
    HullKeyFrame,
    /// Drag a box around a stationary feature.
    StabilizationRoi,
    /// Drag between two points a known distance apart.
    CalibTwoPoint,
    /// Click the 4 corners of a known rectangle on the water.
    CalibPlane,
    /// Drag along the waterline.
    Horizon,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Off,
    Align(AlignTool),
    Telemetry(TelemetryTool),
}

impl From<EditorTool> for Tool {
    fn from(t: EditorTool) -> Self {
        use {AlignTool as A, TelemetryTool as T};
        match t {
            EditorTool::None => Self::Off,
            EditorTool::Point => Self::Align(A::Point),
            EditorTool::Line => Self::Align(A::Line),
            EditorTool::SplitGate => Self::Align(A::SplitGate),
            EditorTool::WaterFeature => Self::Telemetry(T::WaterFeature),
            EditorTool::HullKeyFrame => Self::Telemetry(T::HullKeyFrame),
            EditorTool::StabilizationRoi => Self::Telemetry(T::StabilizationRoi),
            EditorTool::CalibTwoPoint => Self::Telemetry(T::CalibTwoPoint),
            EditorTool::CalibPlane => Self::Telemetry(T::CalibPlane),
            EditorTool::Horizon => Self::Telemetry(T::Horizon),
        }
    }
}

impl From<Tool> for EditorTool {
    fn from(t: Tool) -> Self {
        use {AlignTool as A, TelemetryTool as T};
        match t {
            Tool::Off => Self::None,
            Tool::Align(A::Point) => Self::Point,
            Tool::Align(A::Line) => Self::Line,
            Tool::Align(A::SplitGate) => Self::SplitGate,
            Tool::Telemetry(T::WaterFeature) => Self::WaterFeature,
            Tool::Telemetry(T::HullKeyFrame) => Self::HullKeyFrame,
            Tool::Telemetry(T::StabilizationRoi) => Self::StabilizationRoi,
            Tool::Telemetry(T::CalibTwoPoint) => Self::CalibTwoPoint,
            Tool::Telemetry(T::CalibPlane) => Self::CalibPlane,
            Tool::Telemetry(T::Horizon) => Self::Horizon,
        }
    }
}

impl Tool {
    /// Press → drag → release tools (the draft is a line or box).
    fn drags(self) -> bool {
        use {AlignTool as A, TelemetryTool as T};
        matches!(
            self,
            Self::Align(A::Point | A::Line | A::SplitGate)
                | Self::Telemetry(T::StabilizationRoi | T::CalibTwoPoint | T::Horizon)
        )
    }

    /// Multi-click tools that show Finish / Cancel while points are pending.
    pub fn collects_points(self) -> bool {
        use TelemetryTool as T;
        matches!(
            self,
            Self::Telemetry(T::WaterFeature | T::CalibPlane | T::HullKeyFrame)
        )
    }

    pub fn hint(self, points: usize) -> &'static str {
        use {AlignTool as A, TelemetryTool as T};
        match (self, points) {
            (Self::Off, _) => {
                "Pick a tool from the Alignment or Telemetry panel. Overlays use normalised coordinates, so they survive any window size or proxy resolution."
            }
            (Self::Align(A::Point), _) => {
                "Click a fixed spot on the water (buoy tip, rock edge); drag before releasing to fine-tune. Then step to each run's bow crossing and press ● Here — ⇄ Sync makes it the clip's sync frame."
            }
            (Self::Align(A::Line), _) => {
                "Drag a single start / reference line across the water. Record each run's bow crossing below; ⇄ Sync aligns runs on it."
            }
            (Self::Align(A::SplitGate), _) => {
                "Drag timing lines in course order. Gate 1 is the start, then splits, then the finish; enter metres between gates for segment speeds."
            }
            (Self::Telemetry(T::WaterFeature), 0) => {
                "Click points along the feature; Enter finishes. Eddies/boils/holes close into zones, tongues/waves/apexes stay lines."
            }
            (Self::Telemetry(T::WaterFeature), _) => {
                "Keep clicking points… Enter finishes, Esc cancels."
            }
            (Self::Telemetry(T::HullKeyFrame), 0) => "Click the BOW on this frame.",
            (Self::Telemetry(T::HullKeyFrame), _) => {
                "Now click the STERN. The keyframe is stored and the playhead advances."
            }
            (Self::Telemetry(T::StabilizationRoi), _) => {
                "Drag a box around a stationary bank feature or gate pole to lock out tripod shake."
            }
            (Self::Telemetry(T::CalibTwoPoint), _) => {
                "Drag between two markers a known distance apart (set metres first)."
            }
            (Self::Telemetry(T::CalibPlane), n) if n < 4 => {
                "Click 4 corners of a known rectangle on the water: near-left, near-right, far-right, far-left."
            }
            (Self::Telemetry(T::CalibPlane), _) => "Plane calibrated.",
            (Self::Telemetry(T::Horizon), _) => {
                "Drag along the waterline / horizon; hull pitch is measured relative to it."
            }
        }
    }
}

fn gate_kind(i: i32) -> GateKind {
    usize::try_from(i)
        .ok()
        .and_then(|i| GateKind::ALL.get(i).copied())
        .unwrap_or_default()
}

fn parse_m(s: &str) -> f64 {
    parse_opt_m(s).unwrap_or(0.0)
}

/// Positive metres from user text ("25", "25.5 m", "25,5"); `None` if blank or invalid.
pub(super) fn parse_opt_m(s: &str) -> Option<f64> {
    let s = s.trim().trim_end_matches('m').trim().replace(',', ".");
    s.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0)
}

/// Movement below this (normalised, Manhattan) is a click, not a drag.
const CLICK_SLOP: f32 = 0.01;

impl Controller {
    /// Toolbar button: selecting the active tool again switches tools off.
    pub(super) fn select_tool(&self, requested: EditorTool) {
        let current = self.state.borrow().editor.tool;
        let tool = if Tool::from(requested) == current {
            Tool::Off
        } else {
            Tool::from(requested)
        };
        // Split gates: start with Gate 1 if the course has none yet.
        if tool == Tool::Align(AlignTool::SplitGate) {
            let has_start = {
                let st = self.state.borrow();
                st.editor
                    .draft
                    .setup_override
                    .as_ref()
                    .unwrap_or(&st.project.setup)
                    .start_gate()
                    .is_some()
            };
            self.with_ui(|ui| {
                let b = ui.global::<EditorBridge>();
                if !has_start {
                    b.set_gate_kind(0);
                } else if b.get_gate_kind() == 0 {
                    b.set_gate_kind(1);
                }
            });
        }
        self.set_tool(tool);
    }

    pub(super) fn set_tool(&self, tool: Tool) {
        // One of the two draws.
        self.with_ui(|ui| {
            ui.global::<crate::NotesBridge>()
                .set_pen(crate::TeleTool::None);
        });
        {
            let mut st = self.state.borrow_mut();
            st.editor.tool = tool;
            st.editor.points.clear();
            st.editor.drag = None;
        }
        self.refresh_editor();
    }

    /// Esc: drop the shape in progress, or put the tool down if there is none.
    pub(super) fn cancel_shape(&self) {
        if self.note_pen() {
            self.with_ui(|ui| {
                ui.global::<crate::NotesBridge>()
                    .set_pen(crate::TeleTool::None);
            });
            self.pen_changed();
            self.refresh_editor_overlay();
            return;
        }
        let idle = {
            let st = self.state.borrow();
            st.editor.points.is_empty() && st.editor.drag.is_none()
        };
        if idle {
            self.set_tool(Tool::Off);
            return;
        }
        {
            let mut st = self.state.borrow_mut();
            st.editor.points.clear();
            st.editor.drag = None;
        }
        self.refresh_editor();
    }

    /// Whether the pointer draws in the note being written in the Clip Editor.
    pub(super) fn note_pen(&self) -> bool {
        self.current_tab() == 0
            && self.draws_in_note()
            && (self.ui.upgrade()).is_some_and(|ui| {
                ui.global::<crate::NotesBridge>().get_pen() != crate::TeleTool::None
            })
    }

    // ── Pointer routing ────────────────────────────────────────────────────

    /// Canvas position → frame point. The bow & stern tool may place points up
    /// as far beyond the picture as the Settings page's border allows (a bow
    /// that has left the frame);
    /// everything else stays inside it.
    pub(super) fn canvas_point(&self, x: f32, y: f32) -> Pt {
        let hull = {
            let ed = &self.state.borrow().editor;
            ed.tool == Tool::Telemetry(TelemetryTool::HullKeyFrame)
                || matches!(ed.grab, Some(super::handles::Handle::Hull(..)))
        };
        if hull {
            let r = super::settings::current(self).key_border;
            Pt {
                x: x.clamp(-r, 1.0 + r),
                y: y.clamp(-r, 1.0 + r),
            }
        } else {
            Pt::new(x, y)
        }
    }

    pub(super) fn canvas_pressed(&self, p: Pt) {
        if self.note_pen() {
            self.tele_pressed(p);
            return;
        }
        let tool = self.state.borrow().editor.tool;
        if tool.drags() {
            self.state.borrow_mut().editor.drag = Some((p, p));
            self.refresh_editor_overlay();
            return;
        }
        match tool {
            Tool::Off => {
                if self.grab_handle(p) {
                    self.refresh_editor_overlay();
                }
            }
            Tool::Align(_) => {}
            Tool::Telemetry(t) => self.telemetry_clicked(t, p),
        }
    }

    pub(super) fn canvas_dragged(&self, p: Pt) {
        if self.note_pen() {
            self.tele_dragged(p);
            return;
        }
        if self.drag_handle(p) {
            return;
        }
        let changed = {
            let mut st = self.state.borrow_mut();
            st.editor.drag.as_mut().map(|drag| drag.1 = p).is_some()
        };
        if changed {
            self.refresh_editor_overlay();
        }
    }

    pub(super) fn canvas_released(&self, p: Pt) {
        if self.note_pen() {
            self.tele_released(p);
            return;
        }
        if self.release_handle() {
            self.refresh_editor_overlay();
            return;
        }
        let Some((a, _)) = self.state.borrow_mut().editor.drag.take() else {
            return;
        };
        let b = p;
        let is_click = (a.x - b.x).abs() + (a.y - b.y).abs() < CLICK_SLOP;
        match self.state.borrow().editor.tool {
            // A point is placed where the press ends, so click or press-drag-release both work.
            Tool::Align(AlignTool::Point) => {}
            _ if is_click => {
                self.refresh_editor_overlay();
                return;
            }
            _ => {}
        }
        let tool = self.state.borrow().editor.tool;
        match tool {
            Tool::Off => {}
            Tool::Align(t) => self.align_drawn(t, a, b),
            Tool::Telemetry(t) => self.telemetry_drawn(t, a, b),
        }
        self.refresh_editor();
    }

    /// Alignment & Trigger Markers: a finished press → release gesture.
    fn align_drawn(&self, tool: AlignTool, a: Pt, b: Pt) {
        let id = self.state.borrow_mut().project.alloc_id();
        match tool {
            AlignTool::Point => self.edit_setup(|s| {
                let n = s
                    .markers
                    .iter()
                    .filter(|m| matches!(m, TriggerMarker::Point { .. }))
                    .count()
                    + 1;
                let name = s.free_name(n, |n| format!("Point {n}"));
                s.markers.push(TriggerMarker::Point { id, name, at: b });
            }),
            AlignTool::Line => self.edit_setup(|s| {
                let n = s
                    .markers
                    .iter()
                    .filter(|m| matches!(m, TriggerMarker::Line { .. }))
                    .count()
                    + 1;
                let name = s.free_name(n, |n| format!("Line {n}"));
                s.markers.push(TriggerMarker::Line {
                    id,
                    name,
                    line: LineSeg::new(a, b),
                });
            }),
            AlignTool::SplitGate => {
                let kind = gate_kind(
                    self.ui
                        .upgrade()
                        .map_or(0, |ui| ui.global::<EditorBridge>().get_gate_kind()),
                );
                self.edit_setup(|s| {
                    let name = match kind {
                        GateKind::Start => "Gate 1 · Start".to_owned(),
                        GateKind::Split => {
                            let n = s.gates.iter().filter(|g| g.kind == GateKind::Split).count();
                            s.free_name(n + 2, |n| format!("Gate {n} · Split"))
                        }
                        GateKind::Finish => "Finish".to_owned(),
                    };
                    s.gates.push(TriggerGate {
                        id,
                        name,
                        kind,
                        line: LineSeg::new(a, b),
                        distance_m: None,
                    });
                    s.sort_gates();
                });
                // After the start gate the natural next gate is a split.
                if kind == GateKind::Start {
                    self.with_ui(|ui| ui.global::<EditorBridge>().set_gate_kind(1));
                }
            }
        }
    }

    /// River & Boat Telemetry: a single click.
    fn telemetry_clicked(&self, tool: TelemetryTool, p: Pt) {
        match tool {
            TelemetryTool::WaterFeature => {
                self.state.borrow_mut().editor.points.push(p);
                self.refresh_editor();
            }
            TelemetryTool::CalibPlane => {
                let done = {
                    let mut st = self.state.borrow_mut();
                    st.editor.points.push(p);
                    st.editor.points.len() == 4
                };
                if done {
                    self.finish_shape();
                } else {
                    self.refresh_editor();
                }
            }
            TelemetryTool::HullKeyFrame => self.hull_click(p),
            // Drag tools never get here (see `Tool::drags`).
            TelemetryTool::StabilizationRoi
            | TelemetryTool::CalibTwoPoint
            | TelemetryTool::Horizon => {}
        }
    }

    /// River & Boat Telemetry: a finished drag.
    fn telemetry_drawn(&self, tool: TelemetryTool, a: Pt, b: Pt) {
        match tool {
            TelemetryTool::StabilizationRoi => {
                self.edit_setup(|s| s.stabilize_roi = Some(NormRect::from_corners(a, b)))
            }
            TelemetryTool::Horizon => self.edit_setup(|s| s.horizon = Some(LineSeg::new(a, b))),
            TelemetryTool::CalibTwoPoint => {
                let meters = self.ui.upgrade().map_or(0.0, |ui| {
                    parse_m(&ui.global::<EditorBridge>().get_calib_meters())
                });
                if meters <= 0.0 {
                    self.set_status("Enter the distance in metres first");
                } else {
                    self.edit_setup(|s| s.calibrate(Some(Calibration::TwoPoint { a, b, meters })));
                }
            }
            TelemetryTool::WaterFeature
            | TelemetryTool::HullKeyFrame
            | TelemetryTool::CalibPlane => {}
        }
    }

    /// Completes the current multi-click shape (Enter / Finish button).
    pub(super) fn finish_shape(&self) {
        let (tool, points) = {
            let mut st = self.state.borrow_mut();
            (st.editor.tool, std::mem::take(&mut st.editor.points))
        };
        let ui = self.ui.upgrade();
        let bridge = ui.as_ref().map(|u| u.global::<EditorBridge>());
        match tool {
            Tool::Telemetry(TelemetryTool::WaterFeature) if points.len() >= 2 => {
                let kind =
                    WaterFeatureKind::from_index(bridge.as_ref().map_or(0, |b| b.get_water_kind()));
                let closed = kind == WaterFeatureKind::EddyBoilHole && points.len() >= 3;
                self.edit_setup(|s| {
                    s.water_features.push(WaterFeatureOverlay {
                        kind,
                        points,
                        closed,
                        label: String::new(),
                    })
                });
            }
            Tool::Telemetry(TelemetryTool::CalibPlane) if points.len() == 4 => {
                let width_m = parse_m(
                    &bridge
                        .as_ref()
                        .map_or_else(Default::default, |b| b.get_calib_width()),
                );
                let length_m = parse_m(
                    &bridge
                        .as_ref()
                        .map_or_else(Default::default, |b| b.get_calib_length()),
                );
                let quad = [points[0], points[1], points[2], points[3]];
                let cal = Calibration::Plane {
                    quad,
                    width_m,
                    length_m,
                };
                if cal.mapper(1920.0, 1080.0).is_some() {
                    self.edit_setup(|s| s.calibrate(Some(cal)));
                } else {
                    self.set_error(
                        "Plane calibration failed: check the corners and the width/length",
                    );
                }
            }
            _ => {}
        }
        self.refresh_editor();
    }

    fn hull_click(&self, p: Pt) {
        let stern_done = {
            let mut st = self.state.borrow_mut();
            let ed = &mut st.editor;
            if ed.active.is_none() {
                return;
            }
            match ed.points.pop() {
                None => {
                    ed.points.push(p);
                    false
                }
                Some(bow) => {
                    let frame = ed.frame;
                    ed.draft
                        .upsert_hull_key(HullKeyFrame::manual(frame, bow, p));
                    true
                }
            }
        };
        if stern_done {
            self.commit_draft();
            let step = self
                .ui
                .upgrade()
                .map_or(0, |ui| ui.global::<EditorBridge>().get_hull_step());
            if step > 0 {
                self.step_editor(i64::from(step));
            } else {
                self.refresh_editor();
            }
        } else {
            self.refresh_editor_overlay();
        }
    }

    /// Mutates the camera setup in the current scope (this clip's override or
    /// the global tripod setup) and commits.
    pub(super) fn edit_setup<R>(&self, f: impl FnOnce(&mut CameraSetup) -> R) -> R {
        let r = {
            let mut st = self.state.borrow_mut();
            let st = &mut *st;
            match st.editor.draft.setup_override.as_mut() {
                Some(setup) => f(setup),
                None => f(&mut st.project.setup),
            }
        };
        self.commit_draft();
        self.mark_dirty();
        self.refresh_clips();
        r
    }

    /// In-progress drawing (drag line/box/point, clicked points) for the overlay.
    pub(super) fn tool_draft_scene(&self, w: f64, h: f64) -> Scene {
        let st = self.state.borrow();
        let ed = &st.editor;
        if ed.tool == Tool::Off {
            drop(st);
            return self.handle_scene(w, h);
        }
        let mut s = Scene::default();
        let c = [255, 255, 255, 255];
        if let Some((a, b)) = ed.drag {
            match ed.tool {
                Tool::Align(AlignTool::Point) => {
                    s.circle(b, 0.018 * h, MARKER_POINT_COLOR, 2.0, w, h);
                    s.handle(b, MARKER_POINT_COLOR, w, h);
                }
                Tool::Align(AlignTool::Line) => {
                    s.polyline(vec![a, b], MARKER_LINE_COLOR, 2.0, true)
                }
                Tool::Telemetry(TelemetryTool::StabilizationRoi) => {
                    let r = NormRect::from_corners(a, b);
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
                        Pt { x: r.x, y: r.y },
                    ];
                    s.polyline(corners, c, 1.5, true);
                }
                _ => s.polyline(vec![a, b], c, 2.0, true),
            }
        }
        if !ed.points.is_empty() {
            s.polyline(ed.points.clone(), c, 2.0, true);
            for p in &ed.points {
                s.handle(*p, c, w, h);
            }
            if ed.tool == Tool::Telemetry(TelemetryTool::HullKeyFrame) {
                s.label(ed.points[0], "bow", c);
            }
        }
        s
    }
}
