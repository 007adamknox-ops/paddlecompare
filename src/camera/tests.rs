//! Drawn banks with a river that moves by itself, filmed by a turning camera.

use super::*;

const WIDE: u32 = 640;
const HIGH: u32 = 360;
const TALL: f64 = HIGH as f64 / WIDE as f64;

/// The brightness of a place out there: patches of many sizes.
fn patches(x: f64, y: f64, seed: i64) -> f64 {
    let one = |size: f64, seed: i64| {
        let (u, v) = (x / size, y / size);
        let (i, j) = (u.floor(), v.floor());
        let at = |i: f64, j: f64| {
            let n = (i as i64) * 374_761_393 + (j as i64) * 668_265_263 + seed * 1_442_695_041;
            let n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
            ((n ^ (n >> 16)) & 255) as f64
        };
        let (tx, ty) = (u - i, v - j);
        let (tx, ty) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
        (at(i, j) * (1.0 - tx) + at(i + 1.0, j) * tx) * (1.0 - ty)
            + (at(i, j + 1.0) * (1.0 - tx) + at(i + 1.0, j + 1.0) * tx) * ty
    };
    0.5 * one(0.05, seed) + 0.5 * one(0.018, seed + 7)
}

/// What a camera sees: a bank above a river whose waves run along and change.
fn seen(pose: &Pose, time: f64) -> RgbaFrame {
    let straight = Pose::straight(1.0);
    let out = pose.warp_to(&straight, (TALL, TALL));
    let data = (0..WIDE * HIGH)
        .into_par_iter()
        .flat_map_iter(|i| {
            let x = (f64::from(i % WIDE) + 0.5) / f64::from(WIDE);
            let y = (f64::from(i / WIDE) + 0.5) / f64::from(HIGH);
            let (x, y) = out.at(x, y).unwrap_or_default();
            let y = y * TALL;
            let v = if y < 0.3 {
                patches(x, y, 1)
            } else {
                // Waves last for a few pictures only.
                let (now, on) = ((time / 6.0).floor(), (time / 6.0).fract());
                let run = x - 0.012 * time;
                patches(run, y, 50 + now as i64) * (1.0 - on)
                    + patches(run, y, 51 + now as i64) * on
            };
            [v as u8, v as u8, v as u8, 255]
        })
        .collect();
    RgbaFrame::new(WIDE, HIGH, data)
}

/// A camera that turns to the right, nods and zooms in; `late` is how many
/// pictures later than another it does so.
fn moving(late: f64, i: usize) -> Pose {
    let t = i as f64 - late;
    Pose::straight(1.2).after(&Turn {
        about: [0.02 * (t / 9.0).sin(), 0.006 * t, 0.01 * (t / 14.0).sin()],
        zoom: 0.004 * t,
    })
}

fn path(late: f64, count: usize, step: u64) -> Path {
    let frames: Vec<_> = (0..count)
        .map(|i| seen(&moving(late, i), i as f64 + late))
        .collect();
    let mut watch = Watch::default();
    for some in frames.chunks(16) {
        watch.add(some);
    }
    watch.finish(100, step).expect("pictures")
}

/// A video of 60 pictures by the same camera, `late` pictures later. Nothing
/// is the same in one of `another` place.
#[cfg(all(feature = "ffmpeg", target_os = "linux"))]
pub fn film(file: &std::path::Path, late: f64, another: bool) {
    let fps = crate::model::FrameRate::new(25, 1);
    let mut out = crate::export::Mp4Writer::create(file, WIDE, HIGH, fps, false).expect("video");
    for i in 0..60 {
        let away = Turn {
            about: [0.0, if another { -3.0 } else { 0.0 }, 0.0],
            zoom: 0.0,
        };
        let frame = seen(&moving(late, i).after(&away), i as f64 + late);
        out.write(&frame.data).expect("picture");
    }
    out.finish().expect("video");
}

/// How a picture of the later camera truly lies over one of the first.
#[cfg(all(feature = "ffmpeg", target_os = "linux"))]
pub fn truly_laid(under: usize, late: f64, over: usize) -> Warp {
    moving(0.0, under).warp_to(&moving(late, over), (TALL, TALL))
}

/// How far apart two warps put the middle parts of the picture.
pub fn apart(a: &Warp, b: &Warp) -> f64 {
    let at = |w: &Warp, p: (f64, f64)| w.at(p.0, p.1).expect("in front");
    [(0.3, 0.3), (0.7, 0.3), (0.5, 0.7)]
        .map(|p| (at(a, p), at(b, p)))
        .iter()
        .map(|(a, b)| (a.0 - b.0).hypot(a.1 - b.1))
        .fold(0.0, f64::max)
}

#[test]
fn a_turning_camera_is_followed_past_running_water() {
    let path = path(0.0, 60, 2);
    assert!((path.followed() - 1.0).abs() < 1e-9);
    assert!(path.is_followed(100, 218) && !path.is_still());
    for (from, to) in [(100, 102), (100, 160), (130, 218)] {
        let place = |f: u64| moving(0.0, (f as usize - 100) / 2);
        let true_one = place(from).warp_to(&place(to), (TALL, TALL));
        let off = apart(&path.warp(from, to), &true_one);
        assert!(off < 0.012, "{from} to {to}: {off}");
    }
    // Between two pictures it is half way.
    let half = apart(&path.warp(100, 131), &path.warp(100, 130));
    let whole = apart(&path.warp(100, 132), &path.warp(100, 130));
    assert!((half / whole - 0.5).abs() < 0.05);
}

#[test]
fn a_camera_that_stands_still_is_known_as_such() {
    let mut watch = Watch::default();
    let frames: Vec<_> = (0..30)
        .map(|i| seen(&moving(0.0, 0), f64::from(i)))
        .collect();
    watch.add(&frames);
    let path = watch.finish(0, 1).expect("pictures");
    assert!(path.is_still());
    assert!(Watch::default().finish(0, 1).is_none());
}

#[test]
fn the_same_place_is_found_in_another_video() {
    let (a, b) = (path(0.0, 48, 1), path(12.0, 60, 1));
    let link = Link::find(&a, &b).expect("the same bank");
    for (fa, fb) in [(100, 112), (120, 120), (140, 156)] {
        let place = |late, f| moving(late, f as usize - 100);
        let true_one = place(0.0, fa).warp_to(&place(12.0, fb), (TALL, TALL));
        let off = apart(&link.warp(&a, &b, fa, fb), &true_one);
        assert!(off < 0.012, "{fa} on {fb}: {off}");
        assert!(link.sureness(&a, &b, fa, fb) > 1.0);
    }
}

#[test]
fn different_places_are_not_taken_for_the_same() {
    let away = |i: usize| {
        moving(0.0, i).after(&Turn {
            about: [0.0, -3.0, 0.0],
            zoom: 0.0,
        })
    };
    let mut watch = Watch::default();
    let frames: Vec<_> = (0..40)
        .map(|i| {
            // Another bank: the same camera, other patches.
            let mut f = seen(&moving(0.0, i), i as f64 + 400.0);
            let other = seen(&away(i), i as f64);
            f.data = other.data.clone();
            f
        })
        .collect();
    watch.add(&frames);
    let other = watch.finish(0, 1).expect("pictures");
    assert!(Link::find(&path(0.0, 40, 1), &other).is_none());
}
