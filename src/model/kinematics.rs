//! Hull track interpolation, pitch/trim, calibrated speed, trigger crossings and run summaries.

use super::{
    CameraSetup, ClipCut, FrameRate, GateKind, HullKeyFrame, LineSeg, Pt, Ruler, TriggerMarker,
    segment_crossing,
};

/// Interpolated `(bow, stern)` at a (fractional) source frame, or `None` outside
/// the keyframed range.
///
/// Uses a cubic Hermite spline with Catmull-Rom style tangents computed for
/// *non-uniform* key spacing, so positions and velocity are continuous even
/// when keyframes are clicked at irregular intervals.
pub fn hull_at(keys: &[HullKeyFrame], frame: f64) -> Option<(Pt, Pt)> {
    let first = keys.first()?;
    let last = keys.last()?;
    if frame < first.frame as f64 || frame > last.frame as f64 {
        return None;
    }
    if keys.len() == 1 {
        return Some((first.bow, first.stern));
    }
    let k = keys
        .partition_point(|k| (k.frame as f64) <= frame)
        .clamp(1, keys.len() - 1)
        - 1;
    let bow = hermite(keys, k, frame, |k| k.bow);
    let stern = hermite(keys, k, frame, |k| k.stern);
    Some((bow, stern))
}

fn hermite(keys: &[HullKeyFrame], k: usize, t: f64, get: impl Fn(&HullKeyFrame) -> Pt) -> Pt {
    let time = |i: usize| keys[i].frame as f64;
    let pos = |i: usize| {
        let p = get(&keys[i]);
        [f64::from(p.x), f64::from(p.y)]
    };
    // Tangent dp/dt at key i: central difference over neighbours, one-sided at the ends.
    let tangent = |i: usize| {
        let (lo, hi) = (i.saturating_sub(1), (i + 1).min(keys.len() - 1));
        let dt = time(hi) - time(lo);
        let (a, b) = (pos(lo), pos(hi));
        if dt <= 0.0 {
            [0.0, 0.0]
        } else {
            [(b[0] - a[0]) / dt, (b[1] - a[1]) / dt]
        }
    };
    let h = time(k + 1) - time(k);
    let s = if h > 0.0 { (t - time(k)) / h } else { 0.0 };
    let (s2, s3) = (s * s, s * s * s);
    let (h00, h10, h01, h11) = (
        2.0 * s3 - 3.0 * s2 + 1.0,
        s3 - 2.0 * s2 + s,
        -2.0 * s3 + 3.0 * s2,
        s3 - s2,
    );
    let (p0, p1, m0, m1) = (pos(k), pos(k + 1), tangent(k), tangent(k + 1));
    let c = |j: usize| h00 * p0[j] + h10 * h * m0[j] + h01 * p1[j] + h11 * h * m1[j];
    Pt {
        x: c(0) as f32,
        y: c(1) as f32,
    }
}

/// Hull pitch/trim in degrees relative to the waterline: positive = bow up
/// (planing), negative = bow down (plowing). Independent of travel direction.
/// Meaningful for side-on camera angles; from above it reads as yaw instead.
pub fn pitch_deg(bow: Pt, stern: Pt, horizon_deg: f64, w: f64, h: f64) -> f64 {
    let [bx, by] = bow.to_px(w, h);
    let [sx, sy] = stern.to_px(w, h);
    let boat = (-(by - sy)).atan2(bx - sx).to_degrees();
    let mut d = boat - horizon_deg;
    while d > 180.0 {
        d -= 360.0;
    }
    while d <= -180.0 {
        d += 360.0;
    }
    // Boat pointing "backwards" along the horizon: mirror so bow-up stays positive.
    if d > 90.0 {
        180.0 - d
    } else if d < -90.0 {
        -180.0 - d
    } else {
        d
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpeedSample {
    /// Clip seconds relative to sync.
    pub t: f64,
    pub mps: f64,
}

/// Fractional source frame at which this clip's boat (hull midpoint) passes
/// closest to `spot`, searched over the tracked range. `None` when the track
/// never comes within `reach_px` of the spot (it is not on this run's line).
pub fn frame_at_spot(clip: &ClipCut, spot: Pt, reach_px: f64, w: f64, h: f64) -> Option<f64> {
    let (first, last) = (clip.hull_keys.first()?.frame, clip.hull_keys.last()?.frame);
    let [sx, sy] = spot.to_px(w, h);
    let mid = |f: u64| hull_at(&clip.hull_keys, f as f64).map(|(b, s)| b.midpoint(s).to_px(w, h));
    let dist = |p: [f64; 2]| (p[0] - sx).hypot(p[1] - sy);
    let (best, d) = (first..=last)
        .filter_map(|f| Some((f, dist(mid(f)?))))
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    if d > reach_px {
        return None;
    }
    // Refine between the best frame and its closer neighbour by projecting the
    // spot onto that step of the path.
    let p = mid(best)?;
    let neighbour = [best.checked_sub(1), (best < last).then_some(best + 1)]
        .into_iter()
        .flatten()
        .filter_map(|f| Some((f, mid(f)?)))
        .min_by(|a, b| dist(a.1).total_cmp(&dist(b.1)));
    let Some((nf, q)) = neighbour else {
        return Some(best as f64);
    };
    let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
    let len2 = dx * dx + dy * dy;
    if len2 <= f64::EPSILON {
        return Some(best as f64);
    }
    let t = (((sx - p[0]) * dx + (sy - p[1]) * dy) / len2).clamp(0.0, 1.0);
    Some(best as f64 + t * (nf as f64 - best as f64))
}

/// Half-width of the speed smoothing window in seconds: speeds are averaged
/// over about half a second so one slightly misplaced key does not show up
/// as a false peak.
pub const SPEED_SMOOTHING_S: f64 = 0.25;

/// Triangle-weighted moving average of `values` over ±`half` samples.
pub fn smooth(values: &[f64], half: usize) -> Vec<f64> {
    if half == 0 {
        return values.to_vec();
    }
    (0..values.len())
        .map(|i| {
            let (lo, hi) = (i.saturating_sub(half), (i + half).min(values.len() - 1));
            let (mut sum, mut weight) = (0.0, 0.0);
            for (j, v) in values.iter().enumerate().take(hi + 1).skip(lo) {
                let w = (half + 1 - i.abs_diff(j)) as f64;
                sum += v * w;
                weight += w;
            }
            sum / weight
        })
        .collect()
}

/// Calibrated hull-centre speed for every frame inside the keyframed range
/// (central difference of the track over ±1 frame), smoothed over
/// ±[`SPEED_SMOOTHING_S`].
pub fn speed_series(clip: &ClipCut, fps: FrameRate, ruler: &Ruler) -> Vec<SpeedSample> {
    let mut samples = raw_speed_series(clip, fps, ruler);
    let half = (SPEED_SMOOTHING_S * fps.as_f64()).round() as usize;
    let smoothed = smooth(&samples.iter().map(|s| s.mps).collect::<Vec<_>>(), half);
    for (s, v) in samples.iter_mut().zip(smoothed) {
        s.mps = v;
    }
    samples
}

fn raw_speed_series(clip: &ClipCut, fps: FrameRate, ruler: &Ruler) -> Vec<SpeedSample> {
    let (Some(first), Some(last)) = (clip.hull_keys.first(), clip.hull_keys.last()) else {
        return Vec::new();
    };
    if last.frame <= first.frame || fps.num == 0 {
        return Vec::new();
    }
    let hull = |f: u64| hull_at(&clip.hull_keys, f as f64);
    let dt_frame = fps.frame_to_seconds(1);
    (first.frame..=last.frame)
        .filter_map(|f| {
            let lo = f.saturating_sub(1).max(first.frame);
            let hi = (f + 1).min(last.frame);
            let mps = ruler.speed(hull(lo)?, hull(hi)?, (hi - lo) as f64 * dt_frame)?;
            Some(SpeedSample {
                t: fps.frame_to_seconds(f as i64 - clip.sync_frame as i64),
                mps,
            })
        })
        .collect()
}

/// A bow must pass within this fraction of the frame diagonal of a point
/// marker for the closest approach to count as its crossing.
pub const POINT_CAPTURE_RADIUS: f64 = 0.04;

/// Bow crossing frames for every trigger (point/line markers and split gates)
/// found along the interpolated bow track, as `(trigger id, frame)`.
///
/// Lines (markers and gates) give the moment between two frames at which the
/// bow meets them. Points use the frame of the bow's closest approach, if it
/// comes within [`POINT_CAPTURE_RADIUS`].
pub fn detect_crossings(clip: &ClipCut, setup: &CameraSetup, w: f64, h: f64) -> Vec<(u64, f64)> {
    let (Some(first), Some(last)) = (clip.hull_keys.first(), clip.hull_keys.last()) else {
        return Vec::new();
    };
    let (first, last) = (first.frame, last.frame);
    let bow = |f: u64| hull_at(&clip.hull_keys, f as f64).map(|(b, _)| b);
    let line_crossing = |line: LineSeg| {
        (first + 1..=last).find_map(|f| {
            let t = segment_crossing(bow(f - 1)?, bow(f)?, line, w, h)?;
            Some((f - 1) as f64 + t)
        })
    };
    let point_crossing = |at: Pt| {
        let [px, py] = at.to_px(w, h);
        let (dist, frame) = (first..=last)
            .filter_map(|f| {
                let [bx, by] = bow(f)?.to_px(w, h);
                Some(((bx - px).hypot(by - py), f))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        (dist <= POINT_CAPTURE_RADIUS * w.hypot(h)).then_some(frame as f64)
    };

    let markers = setup.markers.iter().filter_map(|m| {
        let frame = match m {
            TriggerMarker::Point { at, .. } => point_crossing(*at),
            TriggerMarker::Line { line, .. } => line_crossing(*line),
        }?;
        Some((m.id(), frame))
    });
    let gates = setup
        .gates
        .iter()
        .filter_map(|g| Some((g.id, line_crossing(g.line)?)));
    markers.chain(gates).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct SplitTime {
    pub gate: String,
    /// Seconds since the start-gate crossing.
    pub seconds: f64,
    /// Average speed over the segment from the previous recorded gate, when
    /// the course distances between them are known.
    pub segment_mps: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunSummary {
    /// Every gate after the start with a recorded crossing, in course order.
    pub splits: Vec<SplitTime>,
    /// Start → finish, without penalties.
    pub run_time: Option<f64>,
    /// `run_time` plus penalty seconds.
    pub total_time: Option<f64>,
    /// Peak calibrated hull speed.
    pub peak_mps: Option<f64>,
    /// Mean calibrated hull speed or, without a calibration, course distance
    /// over run time when every gate distance is known.
    pub avg_mps: Option<f64>,
}

#[cfg(test)]
pub fn summarize(
    clip: &ClipCut,
    setup: &CameraSetup,
    fps: FrameRate,
    ruler: Option<&Ruler>,
) -> RunSummary {
    let speeds = ruler
        .map(|r| speed_series(clip, fps, r))
        .unwrap_or_default();
    summarize_with(clip, setup, fps, &speeds)
}

/// [`summarize`] with the boat speeds already worked out (from the track or
/// from GPS).
pub fn summarize_with(
    clip: &ClipCut,
    setup: &CameraSetup,
    fps: FrameRate,
    speeds: &[SpeedSample],
) -> RunSummary {
    let start = setup.start_gate().and_then(|g| clip.crossing(g.id));
    let finish = setup.finish_gate().and_then(|g| clip.crossing(g.id));
    let since_start = |f: f64| start.map(|s| fps.exact_seconds(f - s));

    // Walk the gates in course order, accumulating distance since the last
    // gate this paddler has a time for.
    let mut splits = Vec::new();
    let mut prev_time = start.map(|_| 0.0);
    let mut dist_since: Option<f64> = Some(0.0);
    let mut course_m: Option<f64> = Some(0.0);
    for (i, g) in setup.gates.iter().enumerate() {
        if g.kind == GateKind::Start {
            continue;
        }
        dist_since = dist_since.zip(g.distance_m).map(|(a, b)| a + b);
        course_m = course_m.zip(g.distance_m).map(|(a, b)| a + b);
        let Some(t) = clip.crossing(g.id).and_then(since_start) else {
            continue;
        };
        let segment_mps = prev_time
            .zip(dist_since)
            .and_then(|(p, d)| (t > p && d > 0.0).then_some(d / (t - p)));
        splits.push(SplitTime {
            gate: setup.gate_label(i),
            seconds: t,
            segment_mps,
        });
        prev_time = Some(t);
        dist_since = Some(0.0);
    }
    let run_time = finish.and_then(since_start).filter(|t| *t > 0.0);
    let total_time = run_time.map(|t| t + clip.run.penalty_seconds());

    let peak_mps = speeds.iter().map(|s| s.mps).reduce(f64::max);
    let avg_mps = if speeds.is_empty() {
        course_m
            .filter(|d| *d > 0.0)
            .zip(run_time)
            .map(|(d, t)| d / t)
    } else {
        Some(speeds.iter().map(|s| s.mps).sum::<f64>() / speeds.len() as f64)
    };

    RunSummary {
        splits,
        run_time,
        total_time,
        peak_mps,
        avg_mps,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Calibration, ClipId, SourceId, TriggerGate};

    fn clip_with_track() -> ClipCut {
        let mut c = ClipCut::new(ClipId(1), SourceId(1));
        c.out_frame = 100;
        // Boat moves left→right at a constant 0.01 of the frame width per frame.
        for f in [0u64, 30, 60, 100] {
            let x = 0.1 + 0.008 * f as f32;
            c.upsert_hull_key(HullKeyFrame {
                frame: f,
                bow: Pt::new(x + 0.05, 0.5),
                stern: Pt::new(x - 0.05, 0.5),
                score: None,
            });
        }
        c
    }

    #[test]
    fn smoothing_flattens_a_one_frame_spike() {
        let mut v = vec![5.0; 21];
        v[10] = 15.0;
        let s = smooth(&v, 5);
        assert!(s[10] < 7.0, "{}", s[10]);
        assert!((s[0] - 5.0).abs() < 1e-9);
        assert_eq!(smooth(&v, 0), v);
    }

    #[test]
    fn finds_when_the_boat_passes_a_spot() {
        let clip = clip_with_track();
        // Midpoint x = 0.1 + 0.008·f, so x = 0.304 is passed at frame 25.5.
        let f =
            frame_at_spot(&clip, Pt::new(0.304, 0.5), 20.0, 1000.0, 500.0).expect("on the line");
        assert!((f - 25.5).abs() < 0.01, "{f}");
        // A spot far off the boat's line is not on this run.
        assert_eq!(
            frame_at_spot(&clip, Pt::new(0.3, 0.9), 20.0, 1000.0, 500.0),
            None
        );
    }

    #[test]
    fn constant_motion_gives_constant_speed() {
        let clip = clip_with_track();
        // 1000 px wide, 0.008 · 1000 = 8 px/frame; 10 px per metre; 25 fps → 20 m/s
        // (tolerance covers f32 normalised coordinates).
        let cal = Calibration::TwoPoint {
            a: Pt::new(0.0, 0.0),
            b: Pt::new(0.1, 0.0),
            meters: 10.0,
        };
        let m = cal.mapper(1000.0, 500.0).expect("valid");
        let s = speed_series(&clip, FrameRate::new(25, 1), &Ruler::Places(m));
        assert_eq!(s.len(), 101);
        assert!(
            s.iter().all(|x| (x.mps - 20.0).abs() < 1e-4),
            "{:?}",
            &s[..3]
        );
    }

    #[test]
    fn the_boat_is_the_right_ruler_near_and_far() {
        // A 4.5 m boat comes from 40 m away to 10 m, aimed well past the camera,
        // at a steady 5 m/s and 50 fps.
        let (len, mps, fps) = (4.5, 5.0, 50u32);
        let on_picture = |along: f64| {
            let (across, away) = (along * 0.4 - 12.0, 40.0 - along * 0.9);
            let (x, y) = (0.5 + 0.8 * across / away, 0.5 + 0.8 * 1.5 / away);
            Pt::new(x as f32, y as f32)
        };
        let unit = 0.4f64.hypot(0.9);
        let mut clip = ClipCut::new(ClipId(1), SourceId(1));
        clip.hull_keys = (0..=300)
            .map(|f| {
                let stern = f as f64 / f64::from(fps) * mps / unit;
                let (bow, stern) = (on_picture(stern + len / unit), on_picture(stern));
                HullKeyFrame::manual(f, bow, stern)
            })
            .collect();
        let ruler = CameraSetup {
            boat_ruler_m: Some(len),
            ..CameraSetup::default()
        }
        .ruler(1000.0, 1000.0)
        .expect("ruler");
        let speeds = speed_series(&clip, FrameRate::new(fps, 1), &ruler);
        assert_eq!(speeds.len(), 301);
        for s in &speeds {
            assert!((s.mps - mps).abs() < 0.05, "{} m/s at {} s", s.mps, s.t);
        }
        // The boat of one frame as the ruler is far off elsewhere.
        let k = clip.hull_keys[150];
        let scale = Calibration::TwoPoint {
            a: k.stern,
            b: k.bow,
            meters: len,
        };
        let scale = Ruler::Places(scale.mapper(1000.0, 1000.0).expect("scale"));
        let speeds = speed_series(&clip, FrameRate::new(fps, 1), &scale);
        assert!(speeds[10].mps < 2.5 && speeds[290].mps > 10.0);
    }

    #[test]
    fn a_boat_that_is_only_a_dot_is_no_ruler() {
        let ruler = Ruler::Boat {
            length_m: 3.5,
            w: 1000.0,
            h: 500.0,
        };
        let dot = |x: f32| (Pt::new(x, 0.5), Pt::new(x, 0.5));
        assert_eq!(ruler.speed(dot(0.2), dot(0.3), 0.04), None);
    }

    #[test]
    fn pitch_sign_independent_of_direction() {
        let up_right = pitch_deg(Pt::new(0.6, 0.45), Pt::new(0.4, 0.5), 0.0, 1000.0, 1000.0);
        let up_left = pitch_deg(Pt::new(0.4, 0.45), Pt::new(0.6, 0.5), 0.0, 1000.0, 1000.0);
        assert!(up_right > 0.0 && (up_right - up_left).abs() < 1e-9);
    }

    #[test]
    fn gate_crossing_detected() {
        let clip = clip_with_track();
        let setup = CameraSetup {
            gates: vec![TriggerGate {
                id: 7,
                name: "Start".into(),
                kind: GateKind::Start,
                line: LineSeg::new(Pt::new(0.5, 0.0), Pt::new(0.5, 1.0)),
                distance_m: None,
            }],
            markers: vec![
                // Bow passes y = 0.5; nearest approach to x 0.31 is at f = 20.
                TriggerMarker::Point {
                    id: 1,
                    name: "Buoy".into(),
                    at: Pt::new(0.31, 0.52),
                },
                TriggerMarker::Line {
                    id: 2,
                    name: "Ref".into(),
                    line: LineSeg::new(Pt::new(0.7, 0.2), Pt::new(0.7, 0.8)),
                },
                // Far off the track: no crossing.
                TriggerMarker::Point {
                    id: 3,
                    name: "Rock".into(),
                    at: Pt::new(0.5, 0.95),
                },
            ],
            ..Default::default()
        };
        // Bow x = 0.15 + 0.008 f: = 0.5 at f = 43.75 → 44; = 0.7 at f = 68.75 → 69.
        let found = detect_crossings(&clip, &setup, 1000.0, 1000.0);
        assert_eq!(
            found
                .iter()
                .map(|&(id, f)| (id, f.round() as u64))
                .collect::<Vec<_>>(),
            vec![(1, 20), (2, 69), (7, 44)]
        );
    }

    #[test]
    fn segment_speeds_from_gate_distances() {
        let gate = |id, kind, distance_m| TriggerGate {
            id,
            name: format!("G{id}"),
            kind,
            line: LineSeg::new(Pt::new(0.0, 0.0), Pt::new(0.0, 1.0)),
            distance_m,
        };
        let setup = CameraSetup {
            gates: vec![
                gate(1, GateKind::Start, None),
                gate(2, GateKind::Split, Some(50.0)),
                gate(3, GateKind::Split, Some(30.0)),
                gate(4, GateKind::Finish, Some(20.0)),
            ],
            ..Default::default()
        };
        let mut clip = ClipCut::new(ClipId(1), SourceId(1));
        // 25 fps: start f0, split 1 at 10 s, (split 2 missing), finish at 20 s.
        clip.gate_frames.extend([(1, 0), (2, 250), (4, 500)]);
        let s = summarize(&clip, &setup, FrameRate::new(25, 1), None);
        assert_eq!(s.splits.len(), 2);
        assert_eq!(s.splits[0].segment_mps, Some(5.0));
        // Missing split 2 folds its 30 m into the finish segment: 50 m / 10 s.
        assert_eq!(s.splits[1].segment_mps, Some(5.0));
        assert_eq!(s.run_time, Some(20.0));
        assert_eq!(s.avg_mps, Some(5.0));
    }

    #[test]
    fn split_times_fall_between_frames() {
        use crate::model::TriggerGate;
        // The bow moves 0.008 of the width per frame from x = 0.15.
        let mut clip = clip_with_track();
        let gate = |id, kind, x| TriggerGate {
            id,
            name: format!("G{id}"),
            kind,
            line: LineSeg::new(Pt::new(x, 0.0), Pt::new(x, 1.0)),
            distance_m: None,
        };
        // Crossed at frames 10.25 and 60.75.
        let gates = vec![
            gate(1, GateKind::Start, 0.232),
            gate(2, GateKind::Finish, 0.636),
        ];
        let setup = CameraSetup {
            gates,
            ..CameraSetup::default()
        };
        for (id, at) in detect_crossings(&clip, &setup, 1000.0, 1000.0) {
            clip.gate_frames.insert(id, at.round() as u64);
            clip.gate_exact.insert(id, at);
        }
        let run = |c: &ClipCut| {
            summarize(c, &setup, FrameRate::new(25, 1), None)
                .run_time
                .expect("timed")
        };
        assert!((run(&clip) - 50.5 / 25.0).abs() < 1e-3, "{}", run(&clip));
        // Moved by hand to another frame: the marked frame counts.
        clip.gate_frames.insert(2, 63);
        assert!((run(&clip) - (63.0 - 10.25) / 25.0).abs() < 1e-3);
        clip.gate_exact.clear();
        assert!((run(&clip) - (63.0 - 10.0) / 25.0).abs() < 1e-9);
    }

    #[test]
    fn gates_with_one_name_are_told_apart() {
        let mut setup = CameraSetup::default();
        let line = LineSeg::new(Pt::new(0.1, 0.1), Pt::new(0.1, 0.9));
        let gates = [
            ("Start", GateKind::Start),
            ("Gate 3", GateKind::Split),
            ("Gate 3", GateKind::Split),
            ("Finish", GateKind::Finish),
        ];
        for (id, (name, kind)) in (1..).zip(gates) {
            setup.gates.push(TriggerGate {
                id,
                name: name.into(),
                kind,
                line,
                distance_m: None,
            });
        }
        let mut clip = clip_with_track();
        clip.gate_frames.extend([(1, 0), (3, 50), (4, 75)]);
        let times: Vec<_> = summarize(&clip, &setup, FrameRate::new(25, 1), None)
            .splits
            .into_iter()
            .map(|s| (s.gate, s.seconds))
            .collect();
        // Also in a run without a time at the first of the two.
        assert_eq!(times, [("Gate 3 (2)".into(), 2.0), ("Finish".into(), 3.0)]);
        // A new gate gets a name of its own.
        let name = |n: usize| format!("Gate {n}");
        assert_eq!(setup.free_name(2, name), "Gate 2");
        assert_eq!(setup.free_name(3, name), "Gate 4");
    }
}
