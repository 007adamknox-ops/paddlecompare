//! Renderer-agnostic vector overlay scene.
//!
//! Everything drawn on top of video — gates, water features, trails, hull axes,
//! telestrator shapes, HUD text — is built here once as normalised polylines and
//! labels. The Slint view turns a [`Scene`] into `Path` commands; the exporter
//! rasterises the same scene, so stills and MP4s match the screen.

use crate::model::kinematics::{hull_at, pitch_deg};
use crate::model::{
    CameraSetup, ClipCut, ClipId, GateKind, NormRect, NoteSize, Pt, TelestratorShape,
    TriggerMarker, WaterFeatureKind, WorldMapper,
};

pub type Rgba = [u8; 4];

pub const LAYER_COLORS: [[u8; 3]; 6] = [
    [255, 90, 90],
    [74, 184, 255],
    [255, 210, 63],
    [110, 224, 122],
    [199, 125, 255],
    [255, 159, 67],
];

/// Colours offered when picking a layer colour (the automatic six, then more).
pub const LAYER_PALETTE: [[u8; 3]; 12] = [
    [255, 90, 90],
    [74, 184, 255],
    [255, 210, 63],
    [110, 224, 122],
    [199, 125, 255],
    [255, 159, 67],
    [255, 255, 255],
    [255, 105, 200],
    [64, 224, 208],
    [180, 255, 80],
    [140, 150, 255],
    [255, 130, 130],
];

pub fn layer_color(index: usize) -> [u8; 3] {
    LAYER_COLORS[index % LAYER_COLORS.len()]
}

pub fn opaque([r, g, b]: [u8; 3]) -> Rgba {
    [r, g, b, 255]
}

#[derive(Debug, Clone, PartialEq)]
pub struct VPath {
    pub points: Vec<Pt>,
    pub closed: bool,
    pub stroke: Option<Rgba>,
    pub fill: Option<Rgba>,
    /// Stroke width in logical pixels at 720p; exporters scale with the short side.
    pub width: f32,
    pub dashed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VLabel {
    pub at: Pt,
    pub text: String,
    pub color: Rgba,
    /// Draw on a dark backing box for legibility over water.
    pub boxed: bool,
}

/// A note written at a moment of a run.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VNote {
    /// Whose run it is about (empty where there is only one).
    pub who: String,
    pub text: String,
    /// That run's colour.
    pub color: Rgba,
    pub size: NoteSize,
    /// Where its middle is in the area, `0..=1`; `None` = with the others at
    /// the bottom.
    pub place: Option<Pt>,
    /// Which note it is: that of this clip (`None`: one not saved yet) at this
    /// frame.
    pub clip: Option<ClipId>,
    pub frame: u64,
    /// Which of its texts.
    pub part: usize,
}

/// Notes in a part of the picture (normalised), at its bottom unless they have
/// a place of their own, the first on top. Long ones go on in the next line, so how high they are is only known
/// where they are drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct VNotes {
    pub area: NormRect,
    pub notes: Vec<VNote>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scene {
    pub paths: Vec<VPath>,
    pub labels: Vec<VLabel>,
    /// Added last: `map_into` and crops leave them out.
    pub notes: Vec<VNotes>,
}

impl Scene {
    /// Multiplies every line's thickness (user's line-thickness setting).
    /// Zero or negative leaves the scene as it is.
    pub fn scale_widths(&mut self, factor: f32) {
        if factor > 0.0 && (factor - 1.0).abs() > f32::EPSILON {
            for p in &mut self.paths {
                p.width *= factor;
            }
        }
    }

    pub fn extend(&mut self, other: Scene) {
        self.paths.extend(other.paths);
        self.labels.extend(other.labels);
        self.notes.extend(other.notes);
    }

    /// Puts notes at the bottom of `area`, if there are any.
    pub fn add_notes(&mut self, area: NormRect, notes: Vec<VNote>) {
        if !notes.is_empty() {
            self.notes.push(VNotes { area, notes });
        }
    }

    pub fn polyline(&mut self, points: Vec<Pt>, color: Rgba, width: f32, dashed: bool) {
        if points.len() >= 2 {
            self.paths.push(VPath {
                points,
                closed: false,
                stroke: Some(color),
                fill: None,
                width,
                dashed,
            });
        }
    }

    pub fn polygon(&mut self, points: Vec<Pt>, stroke: Rgba, fill: Rgba) {
        if points.len() >= 3 {
            self.paths.push(VPath {
                points,
                closed: true,
                stroke: Some(stroke),
                fill: Some(fill),
                width: 1.5,
                dashed: false,
            });
        }
    }

    /// Moves the whole scene into the canvas rectangle `(x, y, w, h)`
    /// (normalised), for side-by-side and grid tiles.
    pub fn map_into(mut self, x: f32, y: f32, w: f32, h: f32) -> Self {
        let f = |p: Pt| Pt {
            x: x + p.x * w,
            y: y + p.y * h,
        };
        for path in &mut self.paths {
            for p in &mut path.points {
                *p = f(*p);
            }
        }
        for label in &mut self.labels {
            label.at = f(label.at);
        }
        self
    }

    /// Re-maps a full-frame scene into a zoom-follow crop, cutting off what
    /// falls outside it. A no-op without a crop.
    pub fn through_crop(mut self, crop: Option<crate::model::NormRect>) -> Self {
        let Some(r) = crop else { return self };
        for path in &mut self.paths {
            for p in &mut path.points {
                *p = r.frame_to_view(*p);
            }
        }
        for label in &mut self.labels {
            label.at = r.frame_to_view(label.at);
        }
        self.clip_to_unit()
    }

    /// Cuts everything to the unit square, so a tile's drawings never spill
    /// into the neighbouring tile. Lines are split where they leave the
    /// square, filled shapes are clipped, and labels outside it are dropped.
    pub fn clip_to_unit(mut self) -> Self {
        let mut paths = Vec::with_capacity(self.paths.len());
        for path in self.paths.drain(..) {
            if path.closed {
                let points = clip_polygon(&path.points);
                if points.len() >= 3 {
                    paths.push(VPath { points, ..path });
                }
                continue;
            }
            for run in clip_polyline(&path.points) {
                paths.push(VPath {
                    points: run,
                    ..path.clone()
                });
            }
        }
        self.paths = paths;
        self.labels
            .retain(|l| (0.0..=1.0).contains(&l.at.x) && (0.0..=1.0).contains(&l.at.y));
        self
    }

    pub fn line(&mut self, a: Pt, b: Pt, color: Rgba, width: f32) {
        self.polyline(vec![a, b], color, width, false);
    }

    pub fn label(&mut self, at: Pt, text: impl Into<String>, color: Rgba) {
        self.labels.push(VLabel {
            at,
            text: text.into(),
            color,
            boxed: true,
        });
    }

    /// Small square handle that stays square at any aspect ratio.
    pub fn handle(&mut self, at: Pt, color: Rgba, w: f64, h: f64) {
        self.handle_sized(at, color, 1.0, w, h);
    }

    /// A square handle `scale` times the normal size.
    pub fn handle_sized(&mut self, at: Pt, color: Rgba, scale: f32, w: f64, h: f64) {
        // Half-size is 0.6 % of frame height; x scaled by aspect so it stays square.
        let dy = 0.006 * scale;
        let dx = (0.006 * h / w) as f32 * scale;
        let pts = vec![
            Pt {
                x: at.x - dx,
                y: at.y - dy,
            },
            Pt {
                x: at.x + dx,
                y: at.y - dy,
            },
            Pt {
                x: at.x + dx,
                y: at.y + dy,
            },
            Pt {
                x: at.x - dx,
                y: at.y + dy,
            },
        ];
        self.paths.push(VPath {
            points: pts,
            closed: true,
            stroke: Some(color),
            fill: Some(color),
            width: 1.0,
            dashed: false,
        });
    }

    pub fn arrow(&mut self, from: Pt, to: Pt, color: Rgba, width: f32, w: f64, h: f64) {
        self.line(from, to, color, width);
        let [fx, fy] = from.to_px(w, h);
        let [tx, ty] = to.to_px(w, h);
        let len = (tx - fx).hypot(ty - fy);
        if len < 1.0 {
            return;
        }
        self.arrow_head([fx, fy], [tx, ty], len, color, width, (w, h));
    }

    /// The head of an arrow `len` pixels long that comes to `tip` from the
    /// direction of `back`.
    fn arrow_head(
        &mut self,
        back: [f64; 2],
        tip: [f64; 2],
        len: f64,
        color: Rgba,
        width: f32,
        (w, h): (f64, f64),
    ) {
        let ([fx, fy], [tx, ty]) = (back, tip);
        let far = (tx - fx).hypot(ty - fy).max(1e-6);
        let (ux, uy) = ((tx - fx) / far, (ty - fy) / far);
        let head = (len * 0.25).min(h * 0.03);
        let wing = |sign: f64| {
            // Rotate the reversed direction by ±28°.
            let (c, s) = (28f64.to_radians().cos(), sign * 28f64.to_radians().sin());
            let (rx, ry) = (-ux * c + uy * s, -uy * c - ux * s);
            Pt::from_px([tx + rx * head, ty + ry * head], w, h)
        };
        let to = Pt::from_px(tip, w, h);
        self.polyline(vec![wing(1.0), to, wing(-1.0)], color, width, false);
    }

    /// `done` (0 to 1) of a part of a circle with an arrow at its end. See
    /// [`arc_points`].
    pub fn arc(&mut self, ends: [Pt; 3], done: f64, color: Rgba, width: f32, (w, h): (f64, f64)) {
        let [from, via, to] = ends.map(|p| p.to_px(w, h));
        let mut points = arc_points(from, via, to);
        let apart = |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]).hypot(b[1] - a[1]);
        let whole: f64 = points.windows(2).map(|p| apart(p[0], p[1])).sum();
        let len = whole * done;
        if len < 1.0 {
            return;
        }
        // Up to where it is drawn.
        let mut left = len;
        let end = points.windows(2).position(|p| {
            let step = apart(p[0], p[1]);
            let last = left <= step;
            if !last {
                left -= step;
            }
            last
        });
        if let Some(i) = end {
            let (a, b) = (points[i], points[i + 1]);
            let t = left / apart(a, b).max(1e-6);
            points.truncate(i + 1);
            points.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
        let tip = points[points.len() - 1];
        // Where the curve is as far back as the head is long.
        let head = (len * 0.25).min(h * 0.03);
        let back = points.iter().rev().find(|p| apart(**p, tip) >= head);
        let back = back.copied().unwrap_or(points[0]);
        let line = points.iter().map(|p| Pt::from_px(*p, w, h)).collect();
        self.polyline(line, color, width, false);
        self.arrow_head(back, tip, len, color, width, (w, h));
    }

    /// Pixel-space circle (round on screen regardless of aspect ratio).
    /// Filled dot with a dark rim, `radius` as a fraction of frame height.
    pub fn dot(&mut self, at: Pt, color: Rgba, radius: f64, w: f64, h: f64) {
        let [cx, cy] = at.to_px(w, h);
        let r = radius * h;
        let pts: Vec<Pt> = (0..24)
            .map(|i| {
                let a = f64::from(i) / 24.0 * std::f64::consts::TAU;
                Pt::from_px([cx + r * a.cos(), cy + r * a.sin()], w, h)
            })
            .collect();
        self.paths.push(VPath {
            points: pts,
            closed: true,
            stroke: Some([0, 0, 0, 200]),
            fill: Some(color),
            width: 1.5,
            dashed: false,
        });
    }

    pub fn circle(&mut self, center: Pt, radius_px: f64, color: Rgba, width: f32, w: f64, h: f64) {
        let [cx, cy] = center.to_px(w, h);
        let pts: Vec<Pt> = (0..=48)
            .map(|i| {
                let a = f64::from(i) / 48.0 * std::f64::consts::TAU;
                Pt::from_px([cx + radius_px * a.cos(), cy + radius_px * a.sin()], w, h)
            })
            .collect();
        self.polyline(pts, color, width, false);
    }
}

/// Points along the part of a circle from `from` to `to`, in pixels. Its
/// middle is as far from the straight line between them as `via` is, and on
/// the same side.
fn arc_points(from: [f64; 2], via: [f64; 2], to: [f64; 2]) -> Vec<[f64; 2]> {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let chord = dx.hypot(dy);
    if chord < 1e-6 {
        return vec![from, to];
    }
    // Along the line, and across it.
    let ((ux, uy), (nx, ny)) = ((dx / chord, dy / chord), (-dy / chord, dx / chord));
    let mid = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
    let bend = (via[0] - mid[0]) * nx + (via[1] - mid[1]) * ny;
    if bend.abs() < 0.01 * chord {
        return vec![from, to];
    }
    // The circle through both ends and the middle of the arc.
    let half = chord / 2.0;
    let radius = (half * half + bend * bend) / (2.0 * bend.abs());
    let off = (bend.abs() - radius) * bend.signum();
    let sweep = 2.0 * (half / radius).clamp(-1.0, 1.0).asin();
    let sweep = if bend.abs() > half {
        std::f64::consts::TAU - sweep
    } else {
        sweep
    };
    let steps = (sweep / 0.06).ceil().max(8.0) as usize;
    let mut points: Vec<[f64; 2]> = (0..=steps)
        .map(|i| {
            let a = (i as f64 / steps as f64 - 0.5) * sweep;
            let (along, across) = (radius * a.sin(), radius * a.cos() * bend.signum() + off);
            [
                mid[0] + ux * along + nx * across,
                mid[1] + uy * along + ny * across,
            ]
        })
        .collect();
    (points[0], points[steps]) = (from, to);
    points
}

/// Liang–Barsky: the part of segment `a→b` inside the unit square, as
/// parameters `(t0, t1)` along it.
fn clip_segment(a: Pt, b: Pt) -> Option<(f32, f32)> {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for (p, q) in [(-dx, a.x), (dx, 1.0 - a.x), (-dy, a.y), (dy, 1.0 - a.y)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
        }
    }
    (t0 <= t1).then_some((t0, t1))
}

/// Splits an open polyline into the runs that lie inside the unit square.
fn clip_polyline(points: &[Pt]) -> Vec<Vec<Pt>> {
    let lerp = |a: Pt, b: Pt, t: f32| Pt {
        x: a.x + (b.x - a.x) * t,
        y: a.y + (b.y - a.y) * t,
    };
    let mut runs: Vec<Vec<Pt>> = Vec::new();
    let mut current: Vec<Pt> = Vec::new();
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        match clip_segment(a, b) {
            Some((t0, t1)) => {
                if t0 > 0.0 || current.is_empty() {
                    if current.len() >= 2 {
                        runs.push(std::mem::take(&mut current));
                    }
                    current = vec![lerp(a, b, t0)];
                }
                current.push(lerp(a, b, t1));
                if t1 < 1.0 {
                    runs.push(std::mem::take(&mut current));
                }
            }
            None => {
                if current.len() >= 2 {
                    runs.push(std::mem::take(&mut current));
                }
                current.clear();
            }
        }
    }
    if current.len() >= 2 {
        runs.push(current);
    }
    runs.retain(|r| r.len() >= 2);
    runs
}

/// Sutherland–Hodgman: a closed polygon clipped to the unit square.
fn clip_polygon(points: &[Pt]) -> Vec<Pt> {
    type Edge = (fn(Pt) -> f32, fn(Pt, Pt) -> f32);
    // Signed distance inside each edge, and the crossing parameter.
    let edges: [Edge; 4] = [
        (|p| p.x, |a, b| a.x / (a.x - b.x)),
        (|p| 1.0 - p.x, |a, b| (1.0 - a.x) / (b.x - a.x)),
        (|p| p.y, |a, b| a.y / (a.y - b.y)),
        (|p| 1.0 - p.y, |a, b| (1.0 - a.y) / (b.y - a.y)),
    ];
    let mut out = points.to_vec();
    for (inside, cross) in edges {
        let input = std::mem::take(&mut out);
        let Some(&last) = input.last() else { break };
        let mut prev = last;
        for &p in &input {
            let (pin, cin) = (inside(prev) >= 0.0, inside(p) >= 0.0);
            if pin != cin {
                let t = cross(prev, p);
                out.push(Pt {
                    x: prev.x + (p.x - prev.x) * t,
                    y: prev.y + (p.y - prev.y) * t,
                });
            }
            if cin {
                out.push(p);
            }
            prev = p;
        }
    }
    out
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SetupLayers {
    /// Point / line alignment markers.
    pub markers: bool,
    pub gates: bool,
    pub water: bool,
    pub calibration: bool,
    pub horizon: bool,
    pub roi: bool,
}

/// A note of the only run there is, as on the timeline.
pub const NOTE_COLOR: Rgba = [227, 107, 255, 255];
pub const MARKER_POINT_COLOR: Rgba = [255, 120, 220, 255];
pub const MARKER_LINE_COLOR: Rgba = [190, 140, 255, 255];

fn gate_color(kind: GateKind) -> Rgba {
    match kind {
        GateKind::Start => [80, 230, 120, 255],
        GateKind::Split => [255, 212, 0, 255],
        GateKind::Finish => [255, 80, 80, 255],
    }
}

fn water_style(kind: WaterFeatureKind) -> (Rgba, Rgba, bool) {
    match kind {
        WaterFeatureKind::MainCurrentTongue => ([60, 160, 255, 255], [60, 160, 255, 70], false),
        WaterFeatureKind::EddyBoilHole => ([200, 110, 255, 255], [200, 110, 255, 70], false),
        WaterFeatureKind::WaveTrain => ([90, 240, 240, 255], [90, 240, 240, 50], true),
        WaterFeatureKind::IdealApex => ([255, 160, 40, 255], [255, 160, 40, 60], true),
    }
}

/// Gates, river features, calibration markers, horizon and stabilisation ROI.
pub fn setup_scene(setup: &CameraSetup, layers: SetupLayers, w: f64, h: f64) -> Scene {
    let mut s = Scene::default();
    if layers.water {
        for f in &setup.water_features {
            let (stroke, fill, dashed) = water_style(f.kind);
            if f.closed {
                s.polygon(f.points.clone(), stroke, fill);
            } else {
                s.polyline(f.points.clone(), stroke, 3.0, dashed);
            }
            if let Some(first) = f.points.first() {
                let text = if f.label.is_empty() {
                    f.kind.label().to_owned()
                } else {
                    f.label.clone()
                };
                s.label(*first, text, stroke);
            }
        }
    }
    if layers.markers {
        for m in &setup.markers {
            match m {
                TriggerMarker::Point { at, name, .. } => {
                    let c = MARKER_POINT_COLOR;
                    // Crosshair ring so the exact spot stays visible.
                    s.circle(*at, 0.018 * h, c, 2.0, w, h);
                    let [x, y] = at.to_px(w, h);
                    let arm = 0.028 * h;
                    s.line(
                        Pt::from_px([x - arm, y], w, h),
                        Pt::from_px([x + arm, y], w, h),
                        c,
                        1.5,
                    );
                    s.line(
                        Pt::from_px([x, y - arm], w, h),
                        Pt::from_px([x, y + arm], w, h),
                        c,
                        1.5,
                    );
                    s.label(*at, name.clone(), c);
                }
                TriggerMarker::Line { line, name, .. } => {
                    let c = MARKER_LINE_COLOR;
                    s.line(line.a, line.b, c, 2.5);
                    s.handle(line.a, c, w, h);
                    s.handle(line.b, c, w, h);
                    s.label(line.a, name.clone(), c);
                }
            }
        }
    }
    if layers.gates {
        for g in &setup.gates {
            let c = gate_color(g.kind);
            s.line(g.line.a, g.line.b, c, 2.5);
            s.handle(g.line.a, c, w, h);
            s.handle(g.line.b, c, w, h);
            let text = match g.distance_m {
                Some(d) if g.kind != GateKind::Start => format!("{} · +{d:.0} m", g.name),
                _ => g.name.clone(),
            };
            s.label(g.line.a, text, c);
        }
    }
    if layers.horizon
        && let Some(hz) = setup.horizon
    {
        s.polyline(vec![hz.a, hz.b], [180, 220, 255, 200], 1.5, true);
        s.label(hz.b, "waterline", [180, 220, 255, 255]);
    }
    if layers.calibration
        && let Some(cal) = setup.calibration
    {
        let c = [255, 255, 255, 230];
        match cal {
            crate::model::Calibration::TwoPoint { a, b, meters } => {
                s.polyline(vec![a, b], c, 1.5, true);
                s.handle(a, c, w, h);
                s.handle(b, c, w, h);
                s.label(a.midpoint(b), format!("{meters:.1} m"), c);
            }
            crate::model::Calibration::Plane {
                quad,
                width_m,
                length_m,
            } => {
                s.paths.push(VPath {
                    points: quad.to_vec(),
                    closed: true,
                    stroke: Some(c),
                    fill: Some([255, 255, 255, 25]),
                    width: 1.5,
                    dashed: true,
                });
                s.label(quad[0], format!("{width_m:.1} × {length_m:.1} m"), c);
            }
        }
    }
    if layers.roi
        && let Some(r) = setup.stabilize_roi
    {
        let pts = vec![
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
        s.paths.push(VPath {
            points: pts,
            closed: true,
            stroke: Some([0, 255, 200, 255]),
            fill: None,
            width: 1.5,
            dashed: true,
        });
        s.label(Pt { x: r.x, y: r.y }, "stabilise ROI", [0, 255, 200, 255]);
    }
    s
}

/// Options for drawing one clip's hull track.
#[derive(Debug, Clone, Copy)]
pub struct HullStyle {
    pub color: [u8; 3],
    /// Draw the trail up to this source frame (the "snail trail"); `None` = whole track.
    pub trail_until: Option<f64>,
    pub show_trail: bool,
    /// Draw the bow→stern axis and pitch readout at this source frame.
    pub axis_at: Option<f64>,
    pub show_keys: bool,
    pub horizon_deg: f64,
    /// When set (placing keys in the editor), keys on other frames, the trail
    /// and an interpolated axis are drawn at `faint` opacity so they do not
    /// hide the boat; `clean` hides them altogether.
    pub focus_frame: Option<u64>,
    pub faint: u8,
    pub clean: bool,
    /// Key handle size multiplier.
    pub key_size: f32,
}

impl Default for HullStyle {
    fn default() -> Self {
        Self {
            color: [255, 90, 90],
            trail_until: None,
            show_trail: false,
            axis_at: None,
            show_keys: false,
            horizon_deg: 0.0,
            focus_frame: None,
            faint: 77,
            clean: false,
            key_size: 1.0,
        }
    }
}

/// Hull-centre track of a clip as ~`n` points (empty without two keys).
fn centre_track(clip: &ClipCut, n: usize) -> Vec<Pt> {
    let keys = &clip.hull_keys;
    let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
        return Vec::new();
    };
    if last.frame <= first.frame {
        return Vec::new();
    }
    let span = (last.frame - first.frame) as f64;
    (0..=n)
        .filter_map(|i| {
            hull_at(keys, first.frame as f64 + span * i as f64 / n as f64)
                .map(|(b, s)| b.midpoint(s))
        })
        .collect()
}

/// Colour for a line gap: green (same line) → yellow → red (`full` apart).
fn gap_color(gap: f64, full: f64) -> Rgba {
    let t = (gap / full).clamp(0.0, 1.0);
    let (r, g) = if t < 0.5 {
        (2.0 * t, 1.0)
    } else {
        (1.0, 2.0 * (1.0 - t))
    };
    [(r * 255.0) as u8, (g * 220.0) as u8, 40, 255]
}

/// Racing-line comparison: `other`'s track coloured by how far it runs from
/// `reference`'s track (metres when calibrated, else % of picture width),
/// with the widest point labelled. Both clips must be from the same camera.
pub fn line_gap_scene(
    reference: &ClipCut,
    other: &ClipCut,
    mapper: Option<&WorldMapper>,
    w: f64,
    h: f64,
) -> Scene {
    let mut s = Scene::default();
    let (a, b) = (centre_track(reference, 300), centre_track(other, 200));
    if a.len() < 2 || b.len() < 2 {
        return s;
    }
    let world = |p: Pt| match mapper {
        Some(m) => m.to_world(p),
        None => [f64::from(p.x) * w, f64::from(p.y) * h],
    };
    let a_world: Vec<[f64; 2]> = a.iter().map(|p| world(*p)).collect();
    let nearest = |q: [f64; 2]| {
        a_world
            .windows(2)
            .map(|seg| {
                let (p0, p1) = (seg[0], seg[1]);
                let (dx, dy) = (p1[0] - p0[0], p1[1] - p0[1]);
                let len2 = dx * dx + dy * dy;
                let t = if len2 > 0.0 {
                    (((q[0] - p0[0]) * dx + (q[1] - p0[1]) * dy) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (q[0] - p0[0] - t * dx).hypot(q[1] - p0[1] - t * dy)
            })
            .fold(f64::INFINITY, f64::min)
    };
    let gaps: Vec<f64> = b.iter().map(|p| nearest(world(*p))).collect();
    // Red at 2 m apart, or 8% of the picture width without a calibration.
    let full = if mapper.is_some() { 2.0 } else { 0.08 * w };
    for (pair, g) in b.windows(2).zip(gaps.windows(2)) {
        s.polyline(
            vec![pair[0], pair[1]],
            gap_color((g[0] + g[1]) / 2.0, full),
            5.0,
            false,
        );
    }
    if let Some((i, g)) = gaps.iter().enumerate().max_by(|x, y| x.1.total_cmp(y.1)) {
        let text = if mapper.is_some() {
            format!("{g:.1} m off line 1")
        } else {
            format!("{:.0}% of width off line 1", g / w * 100.0)
        };
        s.dot(b[i], gap_color(*g, full), 6.0, w, h);
        s.label(
            Pt {
                x: b[i].x + 0.01,
                y: b[i].y - 0.02,
            },
            text,
            [255, 255, 255, 255],
        );
    }
    s
}

pub fn hull_scene(clip: &ClipCut, style: HullStyle, w: f64, h: f64) -> Scene {
    let mut s = Scene::default();
    let keys = &clip.hull_keys;
    let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
        return s;
    };
    let color = opaque(style.color);
    let faint = |[r, g, b, _]: Rgba| [r, g, b, style.faint];
    let dim = |c: Rgba| {
        if style.focus_frame.is_some() {
            faint(c)
        } else {
            c
        }
    };
    let clean = style.clean && style.focus_frame.is_some();
    if style.show_trail && !clean {
        let end = style
            .trail_until
            .map_or(last.frame as f64, |f| f.min(last.frame as f64));
        let start = first.frame as f64;
        if end > start {
            // Keep paths light: at most ~400 vertices regardless of track length.
            let step = ((end - start) / 400.0).max(1.0);
            let mut t = start;
            let mut pts = Vec::new();
            while t <= end {
                if let Some((bow, stern)) = hull_at(keys, t) {
                    pts.push(bow.midpoint(stern));
                }
                t += step;
            }
            if let Some((bow, stern)) = hull_at(keys, end) {
                pts.push(bow.midpoint(stern));
            }
            s.polyline(pts, dim(color), 2.5, false);
        }
    }
    if style.show_keys {
        // Faint keys first so this frame's key is drawn on top.
        let mut ordered: Vec<_> = keys.iter().collect();
        ordered.sort_by_key(|k| Some(k.frame) == style.focus_frame);
        for k in ordered {
            let here = style.focus_frame.is_none_or(|f| f == k.frame);
            if !here && clean {
                continue;
            }
            let (white, red) = if here {
                ([255; 4], color)
            } else {
                (faint([255; 4]), faint(color))
            };
            s.handle_sized(k.bow, white, style.key_size, w, h);
            s.handle_sized(k.stern, red, style.key_size, w, h);
        }
    }
    if let Some(f) = style.axis_at
        && let Some((bow, stern)) = hull_at(keys, f)
    {
        let pitch = pitch_deg(bow, stern, style.horizon_deg, w, h);
        let keyed = style
            .focus_frame
            .is_none_or(|ff| keys.iter().any(|k| k.frame == ff));
        let c = if keyed { color } else { faint(color) };
        if keyed || !clean {
            s.arrow(stern, bow, c, 3.0, w, h);
            s.label(bow, format!("{pitch:+.1}°"), c);
        }
    }
    s
}

pub fn annotation_scene<'a>(
    shapes: impl IntoIterator<Item = &'a TelestratorShape>,
    w: f64,
    h: f64,
) -> Scene {
    let mut s = Scene::default();
    for shape in shapes {
        let c = opaque(shape.color());
        match shape {
            TelestratorShape::Line { from, to, .. } => s.line(*from, *to, c, 3.0),
            TelestratorShape::Point { at, .. } => s.dot(*at, c, 0.009, w, h),
            TelestratorShape::Freehand { points, .. } => s.polyline(points.clone(), c, 3.0, false),
            TelestratorShape::Arrow { from, to, .. } => s.arrow(*from, *to, c, 3.0, w, h),
            TelestratorShape::Circle { center, edge, .. } => {
                let [cx, cy] = center.to_px(w, h);
                let [ex, ey] = edge.to_px(w, h);
                s.circle(*center, (ex - cx).hypot(ey - cy), c, 3.0, w, h);
            }
            TelestratorShape::Arc {
                from,
                to,
                via,
                done,
                ..
            } => s.arc([*from, *via, *to], f64::from(*done), c, 3.0, (w, h)),
            TelestratorShape::Text { at, text, .. } => s.label(*at, text.clone(), c),
            TelestratorShape::Measure {
                from, to, meters, ..
            } => {
                s.line(*from, *to, c, 3.0);
                // Short end ticks across the line.
                let [fx, fy] = from.to_px(w, h);
                let [tx, ty] = to.to_px(w, h);
                let len = (tx - fx).hypot(ty - fy).max(1e-6);
                let (nx, ny) = (-(ty - fy) / len * 8.0 / w, (tx - fx) / len * 8.0 / h);
                for p in [from, to] {
                    let a = Pt {
                        x: p.x - nx as f32,
                        y: p.y - ny as f32,
                    };
                    let b = Pt {
                        x: p.x + nx as f32,
                        y: p.y + ny as f32,
                    };
                    s.line(a, b, c, 3.0);
                }
                let mid = from.midpoint(*to);
                let text = match meters {
                    Some(m) => format!("{m:.2} m"),
                    None => format!("{len:.0} px (calibrate for metres)"),
                };
                s.label(
                    Pt {
                        x: mid.x + 0.01,
                        y: mid.y - 0.015,
                    },
                    text,
                    c,
                );
            }
            TelestratorShape::AngleProtractor { a, vertex, b, .. } => {
                s.polyline(vec![*a, *vertex, *b], c, 3.0, false);
                if let Some(deg) = shape.angle_deg(w, h) {
                    s.label(*vertex, format!("{deg:.1}°"), c);
                }
            }
        }
    }
    s
}

/// HUD text block anchored top-left (used by the exporter; the live UI shows
/// the same lines in a Slint panel).
pub fn hud_scene(lines: &[(String, [u8; 3])]) -> Scene {
    let mut s = Scene::default();
    for (i, (text, color)) in lines.iter().enumerate() {
        // Labels sit above their anchor, so anchor each line at its bottom.
        s.label(
            Pt {
                x: 0.012,
                y: 0.06 + 0.045 * i as f32,
            },
            text.clone(),
            opaque(*color),
        );
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arc_is_a_part_of_a_circle_with_an_arrow_at_its_end() {
        let (from, to) = ([100.0, 300.0], [500.0, 300.0]);
        for (via, top) in [([300.0, 200.0], 200.0), ([350.0, 750.0], 750.0)] {
            let all = arc_points(from, via, to);
            assert_eq!((all[0], all[all.len() - 1]), (from, to));
            let far = |p: &[f64; 2]| (p[1] - 300.0).abs();
            let most = all.iter().max_by(|a, b| far(a).total_cmp(&far(b)));
            let most = most.expect("points");
            assert!((most[1] - top).abs() < 1.0, "{most:?}");
            // Round: every point is as far from the middle of the circle.
            let sag = f64::abs(top - 300.0);
            let radius = (200.0 * 200.0 + sag * sag) / (2.0 * sag);
            let middle = [300.0, top + radius * (300.0 - top).signum()];
            for p in &all {
                let r = (p[0] - middle[0]).hypot(p[1] - middle[1]);
                assert!((r - radius).abs() < 0.01, "{p:?}: {r}, not {radius}");
            }
        }
        // Not bent, or not anywhere: a straight line.
        assert_eq!(arc_points(from, [900.0, 300.0], to), [from, to]);
        assert_eq!(arc_points(from, [0.0, 0.0], from), [from, from]);

        let (w, h) = (1000.0, 500.0);
        let ends = [Pt::new(0.1, 0.6), Pt::new(0.3, 0.4), Pt::new(0.5, 0.6)];
        let drawn = |done| {
            let mut s = Scene::default();
            s.arc(ends, done, [255; 4], 3.0, (w, h));
            s
        };
        assert!(drawn(0.0).paths.is_empty());
        let (half, all) = (drawn(0.5), drawn(1.0));
        assert_eq!((half.paths.len(), all.paths.len()), (2, 2));
        let tip = |s: &Scene| s.paths[1].points[1];
        assert!((tip(&half).x - 0.3).abs() < 0.01 && (tip(&half).y - 0.4).abs() < 0.01);
        assert_eq!(tip(&all), ends[2]);
        // The head points the way the curve goes: down to the right.
        let wings = [all.paths[1].points[0], all.paths[1].points[2]];
        assert!(wings.iter().all(|p| p.x < 0.505 && p.y < 0.6));
    }

    #[test]
    fn clipping_keeps_tile_drawings_inside_their_tile() {
        let pt = |x, y| Pt { x, y };
        let mut s = Scene::default();
        let white = [255; 4];
        // Crosses the right edge and comes back.
        s.polyline(
            vec![pt(0.5, 0.5), pt(1.5, 0.5), pt(1.5, 0.8), pt(0.5, 0.8)],
            white,
            2.0,
            false,
        );
        // Entirely outside.
        s.line(pt(1.2, 0.1), pt(1.4, 0.2), white, 2.0);
        s.dot(pt(1.0, 0.5), white, 0.05, 100.0, 100.0);
        s.label(pt(1.2, 0.5), "gone", white);
        let c = s.clip_to_unit();
        let open: Vec<&VPath> = c.paths.iter().filter(|p| !p.closed).collect();
        assert_eq!(
            open.len(),
            2,
            "the polyline splits into its two inside runs"
        );
        assert_eq!(open[0].points, vec![Pt::new(0.5, 0.5), Pt::new(1.0, 0.5)]);
        assert_eq!(open[1].points, vec![Pt::new(1.0, 0.8), Pt::new(0.5, 0.8)]);
        let dot = c
            .paths
            .iter()
            .find(|p| p.closed)
            .expect("half the dot stays");
        assert!(dot.points.iter().all(|p| p.x <= 1.0 + 1e-6));
        assert!(c.labels.is_empty());
    }
}
