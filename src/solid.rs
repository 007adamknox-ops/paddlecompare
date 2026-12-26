//! "Solid boats": finds the moving boats in a fixed-camera clip, so stacked
//! runs can show every boat at full strength and blend only the river.
//!
//! A clip's river is learned once from frames spread over the clip: the
//! typical colour of each spot, and how much that spot changes by itself
//! (waves do, rocks do not). What differs more than that is a boat, its
//! paddler or its splash.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use rayon::prelude::*;

use crate::model::{Lens, NormRect, Warp};
use crate::video::{DecodeOptions, RgbaFrame, open_decoder, proxy_cache, straighten};

/// Boats are looked for in a small picture: quick, and wave detail is gone.
pub const WIDTH: u32 = 480;
/// Frames looked at to learn a river, and the fewest that will do.
const SAMPLES: u64 = 25;
const MIN_SAMPLES: usize = 7;
/// The same for one spot past a camera that moves.
const MIN_SEEN: usize = 5;
/// Learned rivers kept in memory (about half a megabyte each).
const KEEP: usize = 48;

/// A spot is calm up to this distance (0–255) from its colour. The bank in real
/// clips from a tripod stays below 4; with a camera that turns it is above 9.
const CALM: f32 = 6.0;

/// A part of a video that something was learned from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Stretch {
    pub path: PathBuf,
    /// Whose bend was taken out of it.
    pub lens: Option<Lens>,
    pub first: u64,
    pub last: u64,
}

/// A clip without its boat.
#[derive(Debug, PartialEq)]
pub struct River {
    width: usize,
    height: usize,
    /// Typical colour of each spot.
    colour: Vec<[u8; 3]>,
    /// How far each spot usually is from that colour.
    restless: Vec<f32>,
    /// Spots seen too seldom to say anything of. Empty when there are none.
    unknown: Vec<bool>,
}

/// Where the boat is, 0 (river) to 255 (boat), over the whole picture.
#[derive(Debug, Clone)]
pub struct Mask {
    pub width: usize,
    pub height: usize,
    pub px: Vec<u8>,
    /// Spots of which nothing is known. Empty when there are none.
    pub unknown: Vec<bool>,
}

impl Mask {
    /// The mask as another camera saw it, given where the things in that view
    /// are in this one.
    pub fn through(&self, warp: &Warp) -> Self {
        let (w, h) = (self.width, self.height);
        let px = (0..w * h)
            .into_par_iter()
            .map(|i| {
                let x = ((i % w) as f64 + 0.5) / w as f64;
                let y = ((i / w) as f64 + 0.5) / h as f64;
                let inside = |t: f64| (0.0..=1.0).contains(&t);
                let at = warp.at(x, y).filter(|(x, y)| inside(*x) && inside(*y));
                at.map_or(0, |(x, y)| (self.at(x, y) * 255.0) as u8)
            })
            .collect();
        Self {
            px,
            unknown: Vec::new(),
            ..*self
        }
    }

    /// Whether anything is known of the spot at `(x, y)`, both 0 to 1.
    pub fn knows(&self, x: f64, y: f64) -> bool {
        let along = |t: f64, n: usize| ((t * n as f64).max(0.0) as usize).min(n - 1);
        let i = along(y, self.height) * self.width + along(x, self.width);
        !self.unknown.get(i).copied().unwrap_or(false)
    }

    /// The mask at `(x, y)`, both 0 to 1 over the picture, as 0 (river) to 1
    /// (boat), blended between the nearest four spots.
    pub fn at(&self, x: f64, y: f64) -> f32 {
        let along = |t: f64, n: usize| {
            let t = (t * n as f64 - 0.5).clamp(0.0, (n - 1) as f64);
            let i = t as usize;
            (i, (i + 1).min(n - 1), (t - i as f64) as f32)
        };
        let ((x0, x1, tx), (y0, y1, ty)) = (along(x, self.width), along(y, self.height));
        let px = |x: usize, y: usize| f32::from(self.px[y * self.width + x]);
        let row = |y: usize| px(x0, y) * (1.0 - tx) + px(x1, y) * tx;
        (row(y0) * (1.0 - ty) + row(y1) * ty) / 255.0
    }
}

/// What came of learning each clip, so one it does not work for is not tried
/// again for every frame of an export.
type Learned = Vec<(Stretch, Result<Arc<River>, String>)>;

static LEARNED: Mutex<Learned> = Mutex::new(Vec::new());

/// The river of `key`, if it has been learned.
pub fn learned(key: &Stretch) -> Option<Arc<River>> {
    outcome(key)?.ok()
}

fn outcome(key: &Stretch) -> Option<Result<Arc<River>, String>> {
    LEARNED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, r)| r.clone())
}

/// Lets clips it did not work for be tried again.
pub fn forget_failures() {
    LEARNED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .retain(|(_, r)| r.is_ok());
}

pub fn remember(key: Stretch, river: Result<River, String>) -> Result<Arc<River>, String> {
    let river = river.map(Arc::new);
    let mut all = LEARNED.lock().unwrap_or_else(PoisonError::into_inner);
    all.retain(|(k, _)| *k != key);
    if all.len() >= KEEP {
        drop(all.remove(0));
    }
    all.push((key, river.clone()));
    river
}

/// The river of `key`, learned now if need be (takes a second or two).
pub fn learn(key: &Stretch, cancel: &AtomicBool) -> Result<Arc<River>, String> {
    if let Some(known) = outcome(key) {
        return known;
    }
    let river = look(key, cancel);
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    remember(key.clone(), river)
}

fn look(key: &Stretch, cancel: &AtomicBool) -> Result<River, String> {
    let count = (key.last.saturating_sub(key.first) + 1).min(SAMPLES);
    let frames = (0..count).map(|i| key.first + (key.last - key.first) * i / (count - 1).max(1));
    let options = DecodeOptions {
        max_width: Some(WIDTH),
        cache_radius: 1,
        cache_budget_bytes: 16 << 20,
        hardware: false,
        proxy_epoch: 0,
    };
    // The small preview file jumps about much faster than a camera file.
    let open = |path: &Path| open_decoder(path, options).map_err(|e| e.to_string());
    let mut decoder = match proxy_cache::lookup(&key.path).map(|p| open(&p)) {
        Some(Ok(d)) => d,
        _ => open(&key.path)?,
    };
    let mut seen = Vec::new();
    for f in frames {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        // One bad frame does not matter.
        seen.extend(decoder.frame(f).map(|f| straighten(f, key.lens)));
    }
    River::from_frames(&seen).ok_or_else(|| "the clip is too short".into())
}

impl River {
    /// `None` when there are too few frames to tell boat from river.
    pub fn from_frames(frames: &[RgbaFrame]) -> Option<Self> {
        let first = frames.first()?;
        let (width, height) = (first.width as usize, first.height as usize);
        if frames.len() < MIN_SAMPLES
            || width == 0
            || height == 0
            || frames
                .iter()
                .any(|f| (f.width, f.height) != (first.width, first.height))
        {
            return None;
        }
        Some(Self::from_spots(width, height, frames.len(), |i, spots| {
            spots.extend(frames.iter().map(|f| rgb(f, i)));
        }))
    }

    /// The river as it is seen in one picture of a camera that moves, from other
    /// pictures of it, all of one size. With each comes where the things in the
    /// one are in it. `hidden` tells whether the boat was in front of a spot of
    /// the one, 0 to 1 over the picture, in the frame of this number. Only what
    /// is in `part` is looked at.
    pub fn from_moving(
        frames: &[(RgbaFrame, Warp)],
        part: NormRect,
        hidden: impl Fn(usize, f64, f64) -> bool + Sync,
    ) -> Option<Self> {
        let (first, _) = frames.first()?;
        let (width, height) = (first.width as usize, first.height as usize);
        if frames.len() < MIN_SEEN {
            return None;
        }
        Some(Self::from_spots(width, height, frames.len(), |i, spots| {
            let x = ((i % width) as f64 + 0.5) / width as f64;
            let y = ((i / width) as f64 + 0.5) / height as f64;
            let across = f64::from(part.x)..f64::from(part.x + part.w);
            let down = f64::from(part.y)..f64::from(part.y + part.h);
            if !across.contains(&x) || !down.contains(&y) {
                return;
            }
            spots.extend(frames.iter().enumerate().filter_map(|(k, (f, warp))| {
                if hidden(k, x, y) {
                    return None;
                }
                let (x, y) = warp.at(x, y)?;
                let inside = (0.0..1.0).contains(&x) && (0.0..1.0).contains(&y);
                inside.then(|| rgb_between(f, x, y))
            }));
        }))
    }

    /// `look` puts what was seen of a spot at different times into the list.
    fn from_spots(
        width: usize,
        height: usize,
        most: usize,
        look: impl Fn(usize, &mut Vec<[u8; 3]>) + Sync,
    ) -> Self {
        let lists = || (Vec::with_capacity(most), Vec::with_capacity(most));
        let spots: Vec<Option<([u8; 3], f32)>> = (0..width * height)
            .into_par_iter()
            .map_init(lists, |(seen, v): &mut (Vec<[u8; 3]>, Vec<u8>), i| {
                seen.clear();
                look(i, seen);
                if seen.len() < MIN_SEEN {
                    return None;
                }
                let mid = seen.len() / 2;
                let mut middle = |values: &mut dyn Iterator<Item = u8>| {
                    v.clear();
                    v.extend(values);
                    *v.select_nth_unstable(mid).1
                };
                let typical = [0, 1, 2].map(|c| middle(&mut seen.iter().map(|s| s[c])));
                let change = middle(
                    &mut seen
                        .iter()
                        .map(|s| (0..3).map(|c| s[c].abs_diff(typical[c])).max().unwrap_or(0)),
                );
                Some((typical, f32::from(change)))
            })
            .collect();
        let all_known = spots.iter().all(Option::is_some);
        let mut river = Self {
            width,
            height,
            colour: spots.iter().map(|s| s.unwrap_or_default().0).collect(),
            restless: spots.iter().map(|s| s.unwrap_or_default().1).collect(),
            unknown: if all_known {
                Vec::new()
            } else {
                spots.iter().map(Option::is_none).collect()
            },
        };
        blur(&mut river.restless, width, height, 2);
        river
    }

    /// Whether the camera stood still: at least a quarter of the picture then
    /// hardly changes, such as the bank. Water always does.
    pub fn is_steady(&self) -> bool {
        let calm = self.restless.iter().filter(|r| **r < CALM).count();
        calm * 4 >= self.restless.len()
    }

    /// Finds the boat in `frame`, a picture of the same clip at any size.
    /// `sensitivity` runs from 0 (only what stands out most) to 1.
    pub fn boat_in(&self, frame: &RgbaFrame, sensitivity: f32) -> Mask {
        let (w, h) = (self.width, self.height);
        let mut diff: Vec<[i16; 3]> = shrink(frame, w, h);
        diff.par_iter_mut().zip(&self.colour).for_each(|(d, c)| {
            for k in 0..3 {
                d[k] -= i16::from(c[k]);
            }
        });
        for (d, _) in diff.iter_mut().zip(&self.unknown).filter(|(_, u)| **u) {
            *d = [0; 3];
        }
        // The light changing over the whole picture is not a boat.
        let light = overall_shift(&diff, &self.unknown, w);
        let mut away: Vec<f32> = diff
            .par_iter()
            .map(|d| {
                (0..3)
                    .map(|k| (d[k] - light[k]).unsigned_abs())
                    .max()
                    .unwrap_or(0)
                    .into()
            })
            .collect();
        for _ in 0..2 {
            blur(&mut away, w, h, 1);
        }
        let strict = 2f32.powf(1.0 - 2.0 * sensitivity.clamp(0.0, 1.0));
        let px = away
            .par_iter()
            .zip(&self.restless)
            .map(|(a, r)| {
                ((a - strict * (10.0 + 3.0 * r)) / (8.0 + r) * 255.0).clamp(0.0, 255.0) as u8
            })
            .collect();
        Mask {
            width: w,
            height: h,
            px,
            unknown: self.unknown.clone(),
        }
    }
}

fn rgb(f: &RgbaFrame, i: usize) -> [u8; 3] {
    let p = &f.pixels()[i * 4..i * 4 + 3];
    [p[0], p[1], p[2]]
}

/// The colour at `(x, y)`, both 0 to 1 over the picture.
fn rgb_between(f: &RgbaFrame, x: f64, y: f64) -> [u8; 3] {
    let (w, h) = (f.width as usize, f.height as usize);
    let along = |t: f64, n: usize| {
        let t = (t * n as f64 - 0.5).clamp(0.0, (n - 1) as f64) as f32;
        let i = t as usize;
        (i, (i + 1).min(n - 1), t - i as f32)
    };
    let ((x0, x1, tx), (y0, y1, ty)) = (along(x, w), along(y, h));
    let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| rgb(f, y * w + x));
    std::array::from_fn(|c| {
        let [a, b, d, e] = corners.map(|p| f32::from(p[c]));
        ((a * (1.0 - tx) + b * tx) * (1.0 - ty) + (d * (1.0 - tx) + e * tx) * ty) as u8
    })
}

/// `frame` at `w × h`, each pixel the average of up to 4 × 4 spread over it.
fn shrink(frame: &RgbaFrame, w: usize, h: usize) -> Vec<[i16; 3]> {
    let (fw, fh) = (frame.width as usize, frame.height as usize);
    let src = frame.pixels().as_chunks::<4>().0;
    let mut out = vec![[0i16; 3]; w * h];
    if fw == 0 || fh == 0 {
        return out;
    }
    let (nx, ny) = ((fw / w).clamp(1, 4), (fh / h).clamp(1, 4));
    let spots = |i: usize, n: usize, from: usize, to: usize| {
        ((2 * (i * n)..).step_by(2).take(n))
            .map(move |k| ((k + 1) * from / (2 * n * to)).min(from - 1))
    };
    let columns: Vec<usize> = (0..w).flat_map(|x| spots(x, nx, fw, w)).collect();
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let mut sums = vec![[0u32; 3]; w];
        for sy in spots(y, ny, fh, h) {
            let line = &src[sy * fw..(sy + 1) * fw];
            for (sum, xs) in sums.iter_mut().zip(columns.chunks_exact(nx)) {
                for &x in xs {
                    for k in 0..3 {
                        sum[k] += u32::from(line[x][k]);
                    }
                }
            }
        }
        let n = (nx * ny) as u32;
        for (px, sum) in row.iter_mut().zip(&sums) {
            *px = sum.map(|s| ((s + n / 2) / n) as i16);
        }
    });
    out
}

/// The middle difference of each colour over the picture.
fn overall_shift(diff: &[[i16; 3]], unknown: &[bool], width: usize) -> [i16; 3] {
    let mut counts = [[0u32; 511]; 3];
    let mut n = 0;
    for (y, row) in diff.chunks_exact(width).enumerate().step_by(4) {
        for (x, d) in row.iter().enumerate().step_by(4) {
            if unknown.get(y * width + x).copied().unwrap_or(false) {
                continue;
            }
            for k in 0..3 {
                counts[k][(d[k] + 255).clamp(0, 510) as usize] += 1;
            }
            n += 1;
        }
    }
    counts.map(|c| {
        let mut seen = 0;
        let middle = c.iter().position(|&k| {
            seen += k;
            seen * 2 >= n
        });
        middle.map_or(0, |m| m as i16 - 255)
    })
}

/// Averages each value with its neighbours up to `r` away.
fn blur(px: &mut [f32], w: usize, h: usize, r: usize) {
    let n = (2 * r + 1) as f32;
    px.par_chunks_mut(w)
        .for_each_init(Vec::new, |line: &mut Vec<f32>, row| {
            line.clear();
            line.extend_from_slice(row);
            for (x, out) in row.iter_mut().enumerate() {
                *out = (0..=2 * r)
                    .map(|k| line[(x + k).saturating_sub(r).min(w - 1)])
                    .sum::<f32>()
                    / n;
            }
        });
    let lines = px.to_vec();
    px.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        row.fill(0.0);
        for k in 0..=2 * r {
            let from = (y + k).saturating_sub(r).min(h - 1) * w;
            for (out, v) in row.iter_mut().zip(&lines[from..from + w]) {
                *out += v / n;
            }
        }
    });
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn a_mask_is_read_between_its_spots() {
        let m = Mask {
            width: 2,
            height: 2,
            px: vec![0, 255, 0, 255],
            unknown: Vec::new(),
        };
        for (x, want) in [(0.0, 0.0), (0.25, 0.0), (0.5, 0.5), (0.75, 1.0), (1.0, 1.0)] {
            assert_eq!(m.at(x, 0.5), want, "at {x}");
        }
    }

    const W: usize = 96;
    const H: usize = 54;

    /// A river (calm bank on top, waves below) with a red boat at `boat`.
    pub fn picture(t: usize, boat: Option<usize>, light: i32) -> RgbaFrame {
        let mut px = Vec::with_capacity(W * H * 4);
        for y in 0..H {
            for x in 0..W {
                let wave = if y > 20 {
                    ((x * 7 + y * 13 + t * 31) % 41) as i32 - 20
                } else {
                    0
                };
                let water = [90 + wave, 100 + wave, 95 + wave];
                let on_boat =
                    boat.is_some_and(|b| (b..b + 14).contains(&x) && (26..36).contains(&y));
                let c = if on_boat { [220, 30, 30] } else { water };
                px.extend(c.map(|v| (v + light).clamp(0, 255) as u8));
                px.push(255);
            }
        }
        RgbaFrame::new(W as u32, H as u32, px)
    }

    pub fn river() -> River {
        let frames: Vec<_> = (0..25).map(|t| picture(t, Some(t * 3), 0)).collect();
        River::from_frames(&frames).expect("river")
    }

    /// Lowest value on the boat (without its edge) and highest well away from it.
    fn boat_and_water(m: &Mask, boat: usize) -> (u8, u8) {
        let at = |x: usize, y: usize| m.px[y * W + x];
        let on = (boat + 3..boat + 11)
            .flat_map(|x| (29..33).map(move |y| at(x, y)))
            .min()
            .expect("boat");
        let off = (0..W)
            .filter(|x| x + 4 < boat || *x > boat + 18)
            .flat_map(|x| (0..H).map(move |y| at(x, y)))
            .max()
            .expect("water");
        (on, off)
    }

    #[test]
    fn boats_stand_out_from_waves_and_changing_light() {
        let river = river();
        for (t, light) in [(100, 0), (101, 25), (102, -25)] {
            let (on, off) = boat_and_water(&river.boat_in(&picture(t, Some(40), light), 0.5), 40);
            assert!(
                on == 255 && off == 0,
                "light {light}: boat {on}, water {off}"
            );
        }
        assert!(
            river
                .boat_in(&picture(7, None, 0), 0.5)
                .px
                .iter()
                .all(|&m| m == 0)
        );
    }

    #[test]
    fn a_bigger_picture_gives_the_same_boat() {
        let (small, river) = (picture(100, Some(40), 0), river());
        let big: Vec<u8> = (0..H * 3)
            .flat_map(|y| (0..W * 3).map(move |x| (y / 3 * W + x / 3) * 4))
            .flat_map(|i| small.pixels()[i..i + 4].to_vec())
            .collect();
        let big = RgbaFrame::new(W as u32 * 3, H as u32 * 3, big);
        assert_eq!(river.boat_in(&big, 0.5).px, river.boat_in(&small, 0.5).px);
    }

    #[test]
    fn sensitivity_picks_up_more_and_short_clips_are_refused() {
        let (river, frame) = (river(), picture(100, Some(40), 0));
        let found = |s: f32| {
            river
                .boat_in(&frame, s)
                .px
                .iter()
                .map(|&m| u64::from(m))
                .sum::<u64>()
        };
        assert!(found(0.0) < found(0.5) && found(0.5) < found(1.0));
        assert!(River::from_frames(&vec![frame; MIN_SAMPLES - 1]).is_none());
    }

    #[test]
    fn a_clip_that_cannot_be_learned_is_tried_once() {
        let key = Stretch {
            path: "/tmp/solid-boats-no-such-video.mp4".into(),
            lens: None,
            first: 0,
            last: 50,
        };
        assert!(
            learn(&key, &AtomicBool::new(false)).is_err()
                && outcome(&key).is_some()
                && learned(&key).is_none()
        );
        forget_failures();
        assert!(outcome(&key).is_none());
    }
}
