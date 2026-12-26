//! Draws the video of the example project and marks what is in it. Everything
//! is made up, so nobody's face or run goes out with the app.

use std::f64::consts::{PI, TAU};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use tiny_skia::{Color, FillRule, LineCap, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

use crate::export::Mp4Writer;
use crate::model::kinematics::detect_crossings;
use crate::model::{
    BlendMode, BoatClass, Calibration, ClipCut, ClipId, ComparisonLayer, Discipline, FrameRate,
    GateKind, HullKeyFrame, LineSeg, Project, Pt, SourceId, SourceVideo, TriggerGate,
    WaterFeatureKind, WaterFeatureOverlay, ZoomPath,
};

const W: f64 = 1280.0;
const H: f64 = 720.0;
const FPS: f64 = 30.0;

/// The water, from the far bank to the near one.
const FAR: f64 = 205.0;
const NEAR: f64 = 610.0;
/// Start and finish line, 30 m apart.
const START: f64 = 150.0;
const FINISH: f64 = 1165.0;
const METRES: f64 = 30.0;
const PX_PER_M: f64 = (FINISH - START) / METRES;
/// Half the length of a boat of 3.5 m.
const HALF: f64 = 1.75 * PX_PER_M;

/// The slalom gates: where the boats go through. All are for going downstream,
/// so they are green.
const GATES: [(f64, f64); 4] = [
    (315.0, 330.0),
    (560.0, 480.0),
    (815.0, 345.0),
    (1035.0, 455.0),
];
const ROCKS: [(f64, f64, f64); 3] = [
    (600.0, 300.0, 34.0),
    (430.0, 560.0, 26.0),
    (905.0, 540.0, 40.0),
];

struct Run {
    paddler: &'static str,
    name: &'static str,
    notes: &'static str,
    /// Metres per second from the start on, by thirds of the course.
    speed: [f64; 3],
    /// How far the line swings out: 1 goes through the middle of the gates.
    swing: f64,
    boat: [u8; 3],
    helmet: [u8; 3],
    /// Strokes a second, both sides counted.
    strokes: f64,
    /// Gate 3 is touched.
    touch: bool,
}

const RUNS: [Run; 3] = [
    Run {
        paddler: "Ann",
        name: "Ann run 1",
        notes: "Quick at the top, wide after gate 2",
        speed: [3.6, 2.9, 2.75],
        swing: 1.1,
        boat: [214, 58, 46],
        helmet: [250, 214, 60],
        strokes: 1.15,
        touch: false,
    },
    Run {
        paddler: "Bea",
        name: "Bea run 1",
        notes: "Touched gate 3",
        speed: [3.2, 3.15, 3.3],
        swing: 0.93,
        boat: [44, 96, 204],
        helmet: [244, 246, 250],
        strokes: 1.3,
        touch: true,
    },
    Run {
        paddler: "Ann",
        name: "Ann run 2",
        notes: "Slow start, tight line to the finish",
        speed: [3.05, 3.2, 3.45],
        swing: 0.97,
        boat: [214, 58, 46],
        helmet: [250, 214, 60],
        strokes: 1.25,
        touch: false,
    },
];

/// Where a boat is, in pixels.
#[derive(Clone, Copy)]
struct Boat {
    x: f64,
    y: f64,
    /// Its heading, in radians.
    turn: f64,
}

impl Boat {
    fn end(&self, along: f64) -> [f64; 2] {
        [
            self.x + along * self.turn.cos(),
            self.y + along * self.turn.sin(),
        ]
    }
}

impl Run {
    /// The line through the gates, `y` at `x`.
    fn line(&self, x: f64) -> f64 {
        let ends = [(-200.0, 430.0), (1480.0, 420.0)];
        let mut points = vec![ends[0]];
        points.extend(GATES.map(|(x, y)| (x, 405.0 + (y - 405.0) * self.swing)));
        points.push(ends[1]);
        let i = points
            .windows(2)
            .position(|p| x < p[1].0)
            .unwrap_or(points.len() - 2);
        let ((x0, y0), (x1, y1)) = (points[i], points[i + 1]);
        let t = ((x - x0) / (x1 - x0)).clamp(0.0, 1.0);
        y0 + (y1 - y0) * (1.0 - (t * PI).cos()) / 2.0
    }

    fn speed_at(&self, x: f64) -> f64 {
        let along = (x - START) / (FINISH - START) * 3.0;
        let ease = |edge: f64| ((along - edge) * 4.0).clamp(-0.5, 0.5) + 0.5;
        let [a, b, c] = self.speed;
        a + (b - a) * ease(1.0) + (c - b) * ease(2.0)
    }

    /// The boat in every frame, from the left edge of the picture to the
    /// right one.
    fn boats(&self) -> Vec<Boat> {
        let mut x = -HALF - 40.0;
        let mut boats = Vec::new();
        while x < W + HALF + 30.0 {
            let slope = (self.line(x + 25.0) - self.line(x - 25.0)) / 50.0;
            let y = self.line(x);
            let turn = (slope * 0.8).atan();
            boats.push(Boat { x, y, turn });
            // A little surge with every stroke.
            let t = boats.len() as f64 / FPS;
            let surge = 1.0 + 0.05 * (t * self.strokes * TAU).sin();
            x += self.speed_at(x) * surge * PX_PER_M / FPS;
        }
        boats
    }

    /// The paddle's place in its cycle: a blade goes in at every whole number.
    fn stroke(&self, frame: usize) -> f64 {
        frame as f64 / FPS * self.strokes + 0.3
    }
}

struct Canvas(Pixmap);

impl Canvas {
    fn paint([r, g, b]: [u8; 3], alpha: f64) -> Paint<'static> {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color(Color::from_rgba8(r, g, b, (alpha * 255.0) as u8));
        paint
    }

    fn rect(&mut self, [x0, y0, x1, y1]: [f64; 4], color: [u8; 3]) {
        let rect = Rect::from_ltrb(x0 as f32, y0 as f32, x1 as f32, y1 as f32).expect("rect");
        let paint = Self::paint(color, 1.0);
        self.0.fill_rect(rect, &paint, Transform::identity(), None);
    }

    fn shape(&mut self, points: &[[f64; 2]], color: [u8; 3], alpha: f64) {
        let mut pb = PathBuilder::new();
        for (i, [x, y]) in points.iter().enumerate() {
            if i == 0 {
                pb.move_to(*x as f32, *y as f32);
            } else {
                pb.line_to(*x as f32, *y as f32);
            }
        }
        pb.close();
        let path = pb.finish().expect("shape");
        self.0.fill_path(
            &path,
            &Self::paint(color, alpha),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    fn oval(&mut self, [x, y]: [f64; 2], [rx, ry]: [f64; 2], color: [u8; 3], alpha: f64) {
        let points: Vec<_> = (0..40)
            .map(|k| f64::from(k) / 40.0 * TAU)
            .map(|a| [x + rx * a.cos(), y + ry * a.sin()])
            .collect();
        self.shape(&points, color, alpha);
    }

    fn line(&mut self, points: &[[f64; 2]], width: f64, color: [u8; 3], alpha: f64) {
        let mut pb = PathBuilder::new();
        pb.move_to(points[0][0] as f32, points[0][1] as f32);
        for [x, y] in &points[1..] {
            pb.line_to(*x as f32, *y as f32);
        }
        let stroke = Stroke {
            width: width as f32,
            line_cap: LineCap::Round,
            ..Stroke::default()
        };
        let path = pb.finish().expect("line");
        self.0.stroke_path(
            &path,
            &Self::paint(color, alpha),
            &stroke,
            Transform::identity(),
            None,
        );
    }
}

/// The same numbers on every computer, `0..1`.
fn random(n: u32) -> f64 {
    let mut x = n.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    x ^= x >> 15;
    x = x.wrapping_mul(0x85eb_ca6b);
    x ^= x >> 13;
    x = x.wrapping_mul(0xc2b2_ae35);
    f64::from(x ^ (x >> 16)) / f64::from(u32::MAX)
}

fn mix(a: [u8; 3], b: [u8; 3], t: f64) -> [u8; 3] {
    [0, 1, 2].map(|k| (f64::from(a[k]) * (1.0 - t) + f64::from(b[k]) * t).round() as u8)
}

/// All that stands still behind the waves: the banks and the water's colour.
fn landscape() -> Canvas {
    let mut c = Canvas(Pixmap::new(W as u32, H as u32).expect("picture"));
    for k in 0..12 {
        let y = f64::from(k) * 18.0;
        let sky = mix([196, 220, 236], [226, 236, 238], f64::from(k) / 11.0);
        c.rect([0.0, y, W, y + 19.0], sky);
    }
    // Hills, two rows of trees, the grass.
    let hill: Vec<_> = (0..=32)
        .map(|k| f64::from(k) * 40.0)
        .map(|x| [x, 88.0 + 26.0 * (x / 210.0).sin() + 12.0 * (x / 83.0).sin()])
        .chain([[W, 220.0], [0.0, 220.0]])
        .collect();
    c.shape(&hill, [150, 178, 172], 1.0);
    for (row, (y, size, color)) in [(132.0, 34.0, [86, 128, 92]), (160.0, 30.0, [58, 104, 70])]
        .into_iter()
        .enumerate()
    {
        for k in 0..34 {
            let n = k + 100 * row as u32;
            let x = f64::from(k) * 40.0 + random(n) * 26.0 - 20.0;
            let r = size * (0.8 + 0.5 * random(n + 50));
            let shade = mix(color, [30, 70, 50], random(n + 70) * 0.4);
            c.oval([x, y], [r * 0.85, r], shade, 1.0);
        }
    }
    c.rect([0.0, 176.0, W, FAR], [112, 146, 84]);
    for k in 0..70 {
        let x = f64::from(k) * 19.0 + random(k + 300) * 12.0;
        let r = 7.0 + 7.0 * random(k + 400);
        let grey = mix([150, 146, 138], [104, 102, 98], random(k + 500));
        c.oval([x, FAR], [r * 1.4, r], grey, 1.0);
    }
    let bands = 45;
    for k in 0..bands {
        let t = f64::from(k) / f64::from(bands);
        let y = FAR + (NEAR - FAR) * t;
        let water = mix([92, 146, 150], [38, 98, 112], t);
        c.rect([0.0, y, W, y + 10.0], water);
    }
    c.rect([0.0, NEAR, W, H], [98, 136, 70]);
    for k in 0..60 {
        let x = f64::from(k) * 22.0 + random(k + 600) * 14.0;
        let r = 9.0 + 9.0 * random(k + 700);
        let grey = mix([164, 158, 148], [112, 108, 102], random(k + 800));
        c.oval([x, NEAR + 3.0], [r * 1.4, r], grey, 1.0);
    }
    for k in 0..110 {
        let (x, y) = (random(k + 900) * W, NEAR + 25.0 + random(k + 1100) * 85.0);
        let blade = mix([74, 112, 52], [136, 168, 92], random(k + 1300));
        c.line(&[[x, y], [x + 4.0, y - 12.0]], 2.0, blade, 1.0);
    }
    // The wire the gates hang from.
    c.line(&[[0.0, 118.0], [W, 118.0]], 1.5, [60, 64, 70], 1.0);
    c
}

/// The moving water at `t` seconds, and the rocks in it.
fn water(c: &mut Canvas, t: f64) {
    for k in 0..75 {
        let y = FAR + 16.0 + random(k + 2000) * (NEAR - FAR - 34.0);
        let near = (y - FAR) / (NEAR - FAR);
        let long = 26.0 + 50.0 * random(k + 2200) * (0.5 + near);
        let speed = 55.0 + 60.0 * near + 25.0 * random(k + 2300);
        let x = (random(k + 2100) * (W + 200.0) + speed * t) % (W + 200.0) - 100.0;
        let bob = 2.0 * (t * 2.0 + f64::from(k)).sin();
        let points: Vec<_> = (0..=6)
            .map(|i| f64::from(i) / 6.0)
            .map(|s| [x + s * long, y + bob + 3.0 * (s * PI).sin()])
            .collect();
        c.line(&points, 1.5 + 1.5 * near, [214, 236, 236], 0.32);
    }
    for (x, y, r) in ROCKS {
        c.oval(
            [x + 6.0, y + r * 0.5],
            [r * 1.5, r * 0.5],
            [24, 66, 78],
            0.6,
        );
        c.oval([x, y], [r * 1.3, r * 0.8], [110, 106, 100], 1.0);
        c.oval(
            [x - r * 0.25, y - r * 0.2],
            [r * 0.8, r * 0.42],
            [148, 144, 136],
            1.0,
        );
    }
    // White water below the rocks.
    for (i, (x, y, r)) in ROCKS.into_iter().enumerate() {
        for k in 0..5u32 {
            let wave = (t * 3.0 + f64::from(k) + i as f64).sin();
            let at = [
                x + r * 1.5 + f64::from(k) * r * 0.55,
                y + r * 0.3 + 5.0 * wave,
            ];
            c.oval(
                at,
                [r * 0.42, r * 0.16],
                [238, 246, 246],
                0.6 - 0.1 * f64::from(k),
            );
        }
    }
}

/// One pole of a gate, that swings by `sway` pixels at its lower end.
fn pole(c: &mut Canvas, x: f64, foot: f64, sway: f64) {
    let long = 105.0;
    let top = [x, foot - long];
    c.line(&[[x, 118.0], top], 1.0, [60, 64, 70], 0.9);
    for k in 0..5 {
        let at = |s: f64| [x + sway * s, top[1] + long * s];
        let (a, b) = (f64::from(k) / 5.0, f64::from(k + 1) / 5.0);
        let stripe = if k % 2 == 0 {
            [40, 150, 74]
        } else {
            [250, 250, 248]
        };
        c.line(&[at(a), at(b)], 6.0, stripe, 1.0);
    }
}

fn boat(c: &mut Canvas, run: &Run, b: Boat, stroke: f64) {
    let put = |along: f64, up: f64| {
        let [x, y] = b.end(along);
        [x, y - up]
    };
    // Its shadow, and the water it pushes aside.
    c.oval([b.x, b.y + 9.0], [HALF * 0.95, 9.0], [18, 52, 62], 0.35);
    for side in [-1.0, 1.0] {
        let wake: Vec<_> = (0..=8)
            .map(|k| f64::from(k) / 8.0)
            .map(|s| {
                let [x, y] = put(-HALF * (0.6 + 1.5 * s), -4.0);
                [x, y + side * (3.0 + 15.0 * s)]
            })
            .collect();
        c.line(&wake, 2.0, [236, 246, 246], 0.5);
    }
    let hull: Vec<_> = (0..=20)
        .map(|k| f64::from(k) / 10.0 - 1.0)
        .map(|s| (s, 11.0 * (1.0 - s.abs().powf(2.6))))
        .map(|(s, up)| put(s * HALF, up))
        .chain(
            (0..=20)
                .map(|k| 1.0 - f64::from(k) / 10.0)
                .map(|s| put(s * HALF, -7.0 * (1.0 - s * s))),
        )
        .collect();
    c.shape(&hull, run.boat, 1.0);
    c.line(
        &[put(-HALF * 0.82, 1.0), put(HALF * 0.82, 1.0)],
        2.5,
        [250, 250, 250],
        0.9,
    );
    // The paddler leans into every stroke.
    let swing = (stroke * PI).cos();
    let lean = 5.0 + 3.0 * swing.abs();
    let body = [
        put(-14.0, 7.0),
        put(12.0, 7.0),
        put(11.0 + lean, 34.0),
        put(-8.0 + lean, 36.0),
    ];
    c.shape(&body, mix(run.boat, [30, 34, 44], 0.55), 1.0);
    c.oval(put(3.0 + lean, 45.0), [9.0, 10.5], [222, 178, 146], 1.0);
    c.shape(
        &[
            put(-7.0 + lean, 45.0),
            put(-6.0 + lean, 54.0),
            put(3.0 + lean, 57.5),
            put(12.0 + lean, 53.0),
            put(13.5 + lean, 48.0),
        ],
        run.helmet,
        1.0,
    );
    let hands = put(16.0 + lean, 25.0);
    let angle = 0.62 * swing;
    let tip = |r: f64| [hands[0] + r * angle.cos(), hands[1] + r * angle.sin()];
    c.line(&[tip(-42.0), tip(42.0)], 3.0, [40, 42, 48], 1.0);
    for side in [-1.0, 1.0] {
        c.line(
            &[tip(side * 38.0), tip(side * 52.0)],
            9.0,
            [250, 196, 40],
            1.0,
        );
    }
    c.line(&[put(4.0 + lean, 30.0), hands], 6.0, [222, 178, 146], 1.0);
    // A blade that just went in throws up some water.
    let since = stroke.fract();
    if since < 0.25 {
        let blade = if swing > 0.0 { tip(52.0) } else { tip(-52.0) };
        for k in 0..4 {
            let up = 60.0 * since * (1.0 - since * 3.0);
            let at = [blade[0] - 9.0 + 6.0 * f64::from(k), blade[1] + 6.0 - up];
            c.oval(at, [2.6, 2.6], [244, 250, 250], 0.9);
        }
    }
}

/// Everything at `frame` of the video; `now` is the run on the water with the
/// number of its frame.
fn picture(land: &Canvas, frame: u64, now: Option<(&Run, usize, &[Boat])>) -> Pixmap {
    let mut c = Canvas(land.0.clone());
    let t = frame as f64 / FPS;
    water(&mut c, t);
    let touched = now.and_then(|(run, k, boats)| {
        let there = boats.iter().position(|b| b.x + 20.0 > GATES[2].0)?;
        (run.touch && k >= there).then(|| (k - there) as f64 / FPS)
    });
    let sway = |gate: usize| {
        let wind = 1.5 * (t * 1.3 + gate as f64).sin();
        match touched {
            Some(s) if gate == 2 => wind + 20.0 * (-0.9 * s).exp() * (5.0 * s).sin(),
            _ => wind,
        }
    };
    for (i, (x, y)) in GATES.into_iter().enumerate() {
        pole(&mut c, x - 9.0, y - 34.0, sway(i) * 0.4);
    }
    if let Some((run, k, boats)) = now {
        boat(&mut c, run, boats[k], run.stroke(k));
    }
    for (i, (x, y)) in GATES.into_iter().enumerate() {
        pole(&mut c, x + 9.0, y + 44.0, sway(i));
    }
    c.0
}

fn at([x, y]: [f64; 2]) -> Pt {
    Pt::new((x / W) as f32, (y / H) as f32)
}

fn across(x: f64) -> LineSeg {
    LineSeg::new(at([x, FAR + 8.0]), at([x, NEAR - 12.0]))
}

/// The project as somebody would have marked it, for the video at `video`.
fn project(video: &Path, runs: &[(u64, Vec<Boat>)], frames: u64) -> Project {
    let mut p = Project::new();
    let source = p.add_source(SourceVideo {
        id: SourceId(0),
        file_path: video.into(),
        display_name: "Three runs.mp4".into(),
        total_frames: frames,
        fps: FrameRate::new(FPS as u32, 1),
        width: W as u32,
        height: H as u32,
        rotation: 0,
        lens: None,
        relative_path: None,
    });
    let lines = [
        ("Start", GateKind::Start, START),
        ("Gate 2", GateKind::Split, GATES[1].0),
        ("Gate 3", GateKind::Split, GATES[2].0),
        ("Finish", GateKind::Finish, FINISH),
    ];
    let mut before = None;
    for (name, kind, x) in lines {
        let id = p.alloc_id();
        p.setup.gates.push(TriggerGate {
            id,
            name: name.into(),
            kind,
            line: across(x),
            distance_m: before.map(|b: f64| ((x - b) / PX_PER_M * 10.0).round() / 10.0),
        });
        before = Some(x);
    }
    p.setup.calibration = Some(Calibration::TwoPoint {
        a: at([START, 405.0]),
        b: at([FINISH, 405.0]),
        meters: METRES,
    });
    let feature = |kind, closed, label: &str, points: &[[f64; 2]]| WaterFeatureOverlay {
        kind,
        points: points.iter().copied().map(at).collect(),
        closed,
        label: label.into(),
    };
    p.setup.water_features = vec![
        feature(
            WaterFeatureKind::EddyBoilHole,
            true,
            "Eddy",
            &[
                [640.0, 282.0],
                [735.0, 290.0],
                [745.0, 322.0],
                [645.0, 330.0],
            ],
        ),
        feature(
            WaterFeatureKind::MainCurrentTongue,
            false,
            "",
            &[
                [180.0, 420.0],
                [380.0, 440.0],
                [640.0, 415.0],
                [880.0, 430.0],
                [1120.0, 415.0],
            ],
        ),
    ];
    for (run, (first, boats)) in RUNS.iter().zip(runs) {
        let mut c = ClipCut::new(p.new_clip_id(), source);
        c.name = run.name.into();
        c.run.paddler_name = run.paddler.into();
        c.run.discipline = Discipline::Slalom;
        c.run.boat_class = BoatClass::K1;
        c.run.notes = run.notes.into();
        if run.touch {
            c.run.set_gate_penalty(3, 2);
        }
        (c.in_frame, c.out_frame) = (*first, first + boats.len() as u64 - 1);
        for (k, b) in boats.iter().enumerate() {
            let on_screen = b.x + HALF > 0.0 && b.x - HALF < W;
            if k % 5 == 0 && on_screen {
                let (bow, stern) = (at(b.end(HALF)), at(b.end(-HALF)));
                c.upsert_hull_key(HullKeyFrame::manual(first + k as u64, bow, stern));
            }
            if k > 0 && run.stroke(k).floor() > run.stroke(k - 1).floor() && on_screen {
                c.strokes.push(first + k as u64);
            }
        }
        for (id, exact) in detect_crossings(&c, &p.setup, W, H) {
            c.gate_frames.insert(id, exact.round() as u64);
            c.gate_exact.insert(id, exact);
        }
        let crossed = |n: usize| c.gate_frames[&p.setup.gates[n].id];
        c.sync_frame = crossed(0);
        c.extra_syncs = [Some(crossed(2)), Some(crossed(3))];
        c.zoom = Some(ZoomPath::default());
        p.upsert_clip(c);
    }
    let layer = |id: ClipId, opacity| {
        let mut l = ComparisonLayer::new(id, opacity);
        l.blend_mode = BlendMode::default();
        l
    };
    let ids: Vec<_> = p.clips.iter().map(|c| c.id).collect();
    p.comparison = vec![layer(ids[2], 1.0), layer(ids[1], 0.5)];
    p
}

/// Frames of empty river before, between and after the runs.
const EMPTY: u64 = 25;

fn make(folder: &Path) -> (PathBuf, Project) {
    let video = folder.join("Three runs.mp4");
    let land = landscape();
    let fps = FrameRate::new(FPS as u32, 1);
    let mut w = Mp4Writer::create_shared(&video, W as u32, H as u32, fps, false).expect("writer");
    let mut frame = 0;
    let mut add = |now: Option<(&Run, usize, &[Boat])>| {
        w.write(picture(&land, frame, now).data()).expect("frame");
        frame += 1;
        frame
    };
    let mut runs = Vec::new();
    let mut next = 0;
    for _ in 0..EMPTY {
        next = add(None);
    }
    for run in &RUNS {
        let boats = run.boats();
        let first = next;
        for k in 0..boats.len() {
            next = add(Some((run, k, &boats)));
        }
        for _ in 0..EMPTY {
            next = add(None);
        }
        runs.push((first, boats));
    }
    w.finish().expect("finish");
    let project = project(&video, &runs, next);
    (video, project)
}

/// Writes the file that goes into the app, and three pictures of it to look at
/// in the folder `EXAMPLE_PICTURES`:
/// `cargo test make_the_example -- --ignored`.
#[test]
#[ignore = "makes a file of the repository anew"]
fn make_the_example() {
    crate::video::init_backend().expect("video");
    let folder = std::env::temp_dir().join(format!("rvc-example-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("folder");
    let (video, project) = make(&folder);
    if let Some(pictures) = std::env::var_os("EXAMPLE_PICTURES").map(PathBuf::from) {
        let mut d = crate::video::open_decoder(&video, crate::video::DecodeOptions::export())
            .expect("decoder");
        for c in &project.clips {
            let f = c.gate_frames[&project.setup.gates[2].id];
            let shown = d.frame(f).expect("frame");
            let mut out = Pixmap::new(shown.width, shown.height).expect("picture");
            out.data_mut().copy_from_slice(shown.pixels());
            out.save_png(pictures.join(format!("{}.png", c.name)))
                .expect("picture");
        }
    }
    let to = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/example/example.paddlecompare");
    crate::share::write(project, true, &to, &[], &AtomicBool::new(false), &|_| {}).expect("write");
    std::fs::remove_dir_all(&folder).expect("remove");
}
