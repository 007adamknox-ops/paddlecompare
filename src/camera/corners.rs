//! Corners that can be found again in another picture of the same place: looked
//! up at several sizes and described by the edges round them. The same corner
//! has nearly the same description in another picture, also in another video.

use std::sync::LazyLock;

use rayon::prelude::*;

use crate::video::RgbaFrame;

/// The longer side of the picture corners are looked for in.
pub const LONG_SIDE: u32 = 640;
/// Every size a corner is looked for at is this much smaller than the last.
const SIZE_STEP: f32 = 1.25;
const SIZES: usize = 7;
/// Weaker corners than this are noise.
const LEAST_CORNER: f32 = 4.0;
/// A description covers this many pixels to either side of its corner.
const REACH: i32 = 10;
/// Numbers in a description: 4 × 4 places with 8 directions each.
const NUMBERS: usize = 128;
/// What 1 becomes in them. More than half of it does not occur.
const ONE: f32 = 512.0;
/// The second best match must be this much worse, or it may be either.
const CLEARLY_BEST: f32 = 0.85;

/// A small grey picture.
pub struct Picture {
    w: usize,
    h: usize,
    px: Vec<f32>,
}

/// A corner that can be found again.
#[derive(Clone)]
pub struct Corner {
    /// Its place in picture widths, both ways.
    x: f32,
    y: f32,
    look: Look,
}

/// The edges round a corner, by place and direction.
type Look = [u8; NUMBERS];

/// The corners of one picture.
#[derive(Clone, Default)]
pub struct Corners {
    all: Vec<Corner>,
    /// How high the picture is for its width.
    tall: f64,
}

impl Picture {
    /// `frame`, its longer side at most [`LONG_SIDE`].
    pub fn new(frame: &RgbaFrame) -> Self {
        let (fw, fh) = (frame.width as usize, frame.height as usize);
        let n = (fw.max(fh)).div_ceil(LONG_SIDE as usize).max(1);
        let (w, h) = (fw / n, fh / n);
        let px = frame.pixels();
        let share = 1.0 / (n * n) as f32;
        let grey = (0..w * h)
            .into_par_iter()
            .map(|i| {
                let (x, y) = (i % w * n, i / w * n);
                let mut sum = 0.0;
                for row in y..y + n {
                    for p in px[(row * fw + x) * 4..][..n * 4].as_chunks::<4>().0 {
                        sum +=
                            0.3 * f32::from(p[0]) + 0.59 * f32::from(p[1]) + 0.11 * f32::from(p[2]);
                    }
                }
                sum * share
            })
            .collect();
        Self { w, h, px: grey }
    }

    fn at(&self, x: f32, y: f32) -> f32 {
        let (x, y) = (
            x.clamp(0.0, self.w as f32 - 1.01),
            y.clamp(0.0, self.h as f32 - 1.01),
        );
        let (i, j) = (x as usize, y as usize);
        let (tx, ty) = (x - i as f32, y - j as f32);
        let p = |k: usize| self.px[j * self.w + i + k];
        (p(0) * (1.0 - tx) + p(1) * tx) * (1.0 - ty)
            + (p(self.w) * (1.0 - tx) + p(self.w + 1) * tx) * ty
    }

    fn smoothed(&self) -> Self {
        let (w, h) = (self.w, self.h);
        let mix = |out: &mut [f32], v: [&[f32]; 5]| {
            let n = out.len();
            let [a, b, c, d, e] = v.map(|v| &v[..n]);
            for i in 0..n {
                out[i] = 0.0625 * (a[i] + e[i]) + 0.25 * (b[i] + d[i]) + 0.375 * c[i];
            }
        };
        let mut along = vec![0.0f32; w * h];
        // One line with its ends repeated.
        let mut line = vec![0.0f32; w + 4];
        for (row, out) in self.px.chunks_exact(w).zip(along.chunks_exact_mut(w)) {
            line[2..w + 2].copy_from_slice(row);
            line[..2].fill(row[0]);
            line[w + 2..].fill(row[w - 1]);
            mix(out, std::array::from_fn(|k| &line[k..]));
        }
        let mut px = vec![0.0f32; w * h];
        for (y, out) in px.chunks_exact_mut(w).enumerate() {
            let row = |k: usize| &along[(y + k).saturating_sub(2).min(h - 1) * w..];
            mix(out, std::array::from_fn(row));
        }
        Self { w, h, px }
    }

    /// The same picture, `size` times smaller.
    fn smaller(&self, size: f32) -> Self {
        let mut from = self.smoothed();
        if size > 2.0 {
            from = from.smoothed().smoothed();
        }
        let (w, h) = (
            (self.w as f32 / size) as usize,
            (self.h as f32 / size) as usize,
        );
        let px = (0..w * h)
            .map(|i| from.at((i % w) as f32 * size, (i / w) as f32 * size))
            .collect();
        Self { w, h, px }
    }

    /// Up to about `count` corners, spread over the picture.
    pub fn corners(&self, count: usize) -> Corners {
        let mut all = Vec::new();
        // Smaller pictures have fewer corners of their own.
        let shares: Vec<f32> = (0..SIZES).map(|i| SIZE_STEP.powi(-(i as i32))).collect();
        let total: f32 = shares.iter().sum();
        for (i, share) in shares.iter().enumerate() {
            let size = SIZE_STEP.powi(i as i32);
            let smaller = (i > 0).then(|| self.smaller(size));
            let small = smaller.as_ref().unwrap_or(self);
            if small.w.min(small.h) < 60 {
                break;
            }
            let wanted = (count as f32 * share / total) as usize;
            small.corners_here(wanted.max(8), size / self.w as f32, &mut all);
        }
        Corners {
            all,
            tall: self.h as f64 / self.w as f64,
        }
    }

    fn corners_here(&self, count: usize, scale: f32, out: &mut Vec<Corner>) {
        let soft = self.smoothed();
        let (w, h) = (soft.w, soft.h);
        let n = w * h;
        let (mut gx, mut gy) = (vec![0.0f32; n], vec![0.0f32; n]);
        for y in 1..h - 1 {
            for k in y * w + 1..(y + 1) * w - 1 {
                gx[k] = soft.px[k + 1] - soft.px[k - 1];
                gy[k] = soft.px[k + w] - soft.px[k - w];
            }
        }
        let spread = |f: &dyn Fn(usize) -> f32| {
            let px = (0..n).map(f).collect();
            Picture { w, h, px }.smoothed().smoothed().px
        };
        let xx = spread(&|k| gx[k] * gx[k]);
        let yy = spread(&|k| gy[k] * gy[k]);
        let xy = spread(&|k| gx[k] * gy[k]);
        // How much there is to see across the weaker direction: none along an edge.
        let clear: Vec<f32> = (0..n)
            .map(|k| {
                let half = (xx[k] - yy[k]) / 2.0;
                (xx[k] + yy[k]) / 2.0 - (half * half + xy[k] * xy[k]).sqrt()
            })
            .collect();
        let edge = REACH as usize + 1;
        let mut found = Vec::new();
        for y in edge..h - edge {
            for x in edge..w - edge {
                let k = y * w + x;
                let v = clear[k];
                let best = v >= LEAST_CORNER
                    && v >= clear[k - 1]
                    && v >= clear[k + 1]
                    && v >= clear[k - w]
                    && (y - 4..=y + 4).all(|j| {
                        clear[j * w + x - 4..=j * w + x + 4]
                            .iter()
                            .all(|&other| other <= v)
                    });
                if best {
                    found.push((v, x, y));
                }
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        // No part of the picture may have them all: foam has a great many.
        const ACROSS: usize = 10;
        const DOWN: usize = 6;
        let most = (count / 24).max(3);
        let mut taken = [0usize; ACROSS * DOWN];
        let mut left = count;
        for (_, x, y) in found {
            let part = &mut taken[y * DOWN / h * ACROSS + x * ACROSS / w];
            if *part >= most {
                continue;
            }
            if left == 0 {
                break;
            }
            *part += 1;
            left -= 1;
            // The top of the hill through this pixel and its neighbours.
            let k = y * w + x;
            let top = |before: f32, after: f32| {
                let bend = before - 2.0 * clear[k] + after;
                if bend < 0.0 {
                    (0.5 * (before - after) / bend).clamp(-0.5, 0.5)
                } else {
                    0.0
                }
            };
            out.push(Corner {
                x: (x as f32 + top(clear[k - 1], clear[k + 1])) * scale,
                y: (y as f32 + top(clear[k - w], clear[k + w])) * scale,
                look: describe(&gx, &gy, w, x, y),
            });
        }
    }
}

/// How much a pixel of a description's part of the picture counts for which of
/// its places.
struct Share {
    /// From the corner.
    x: i32,
    y: i32,
    places: [(u8, f32); 4],
}

static SHARES: LazyLock<Vec<Share>> = LazyLock::new(|| {
    let along = |i: i32| {
        let u = (i + REACH) as f32 / 5.0 - 0.5;
        [0, 1].map(|p| (u.floor() as i32 + p, 1.0 - (u - u.floor() - p as f32).abs()))
    };
    let mut all = Vec::new();
    for y in -REACH..REACH {
        for x in -REACH..REACH {
            let near = (-((x * x + y * y) as f32) / 150.0).exp();
            let mut places = [(0, 0.0); 4];
            for (q, (v, down)) in along(y).into_iter().enumerate() {
                for (p, (u, right)) in along(x).into_iter().enumerate() {
                    if (0..4).contains(&u) && (0..4).contains(&v) {
                        places[q * 2 + p] = ((v * 4 + u) as u8, near * down * right);
                    }
                }
            }
            all.push(Share { x, y, places });
        }
    }
    all
});

/// How strong the edges round `(x, y)` are, by place and direction.
fn describe(gx: &[f32], gy: &[f32], w: usize, x: usize, y: usize) -> Look {
    let mut look = [0.0f32; NUMBERS];
    for s in SHARES.iter() {
        let k = (y as i32 + s.y) as usize * w + (x as i32 + s.x) as usize;
        let (a, b) = (gx[k], gy[k]);
        let strength = (a * a + b * b).sqrt();
        if strength <= 0.0 {
            continue;
        }
        let turn = eighths(a, b);
        let t0 = turn as usize;
        let next = turn - t0 as f32;
        for &(place, share) in &s.places {
            let base = usize::from(place) * 8;
            look[base + t0 % 8] += strength * share * (1.0 - next);
            look[base + (t0 + 1) % 8] += strength * share * next;
        }
    }
    // Only the shares count, so that light and shade do not.
    let sum = look.iter().sum::<f32>() + 1e-6;
    look.map(|v| ((v / sum).sqrt() * ONE) as u8)
}

/// The direction of `(a, b)` in eighths of a turn, close enough and quick.
fn eighths(a: f32, b: f32) -> f32 {
    let (x, y) = (a.abs(), b.abs());
    let t = x.min(y) / x.max(y).max(1e-9);
    let half = t * (1.273 - 0.273 * t);
    let first = if y > x { 2.0 - half } else { half };
    let upper = if a < 0.0 { 4.0 - first } else { first };
    if b < 0.0 { 8.0 - upper } else { upper }
}

/// 1 for the same look, less for others.
#[inline(always)]
fn alike(a: &Look, b: &Look) -> f32 {
    let sum: i32 = (a.iter().zip(b))
        .map(|(a, b)| i32::from(i16::from(*a)) * i32::from(i16::from(*b)))
        .sum();
    sum as f32 / (ONE * ONE)
}

/// For every corner of one picture: how well the best and the second best of the
/// other match it, and which the best is. Then for every one of the other: how
/// well it was matched at best, and by which.
type Nearest = (Vec<(f32, f32, usize)>, Vec<(f32, usize)>);

/// This takes most of the time there is, so newer processors do it with their
/// wide registers, two or three times as quickly.
fn nearest(these: &[Corner], others: &[Corner]) -> Nearest {
    #[cfg(target_arch = "x86_64")]
    {
        #[target_feature(enable = "avx2")]
        fn wide(these: &[Corner], others: &[Corner]) -> Nearest {
            compare_all(these, others)
        }
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: this processor was just found to have what `wide` needs.
            return unsafe { wide(these, others) };
        }
    }
    compare_all(these, others)
}

#[inline(always)]
fn compare_all(these: &[Corner], others: &[Corner]) -> Nearest {
    /// Nearer than this, in picture widths, is the same corner at another size.
    const SAME: f32 = 0.01;
    let mut back = vec![(0.0f32, 0usize); others.len()];
    let mut best = Vec::with_capacity(these.len());
    for (i, c) in these.iter().enumerate() {
        let (mut first, mut second, mut at) = (0.0f32, 0.0f32, 0usize);
        for (j, o) in others.iter().enumerate() {
            let s = alike(&c.look, &o.look);
            if s > back[j].0 {
                back[j] = (s, i);
            }
            if s > second {
                let k = &others[at];
                let same = (o.x - k.x).abs() < SAME && (o.y - k.y).abs() < SAME;
                if s > first {
                    if !same {
                        second = first;
                    }
                    (first, at) = (s, j);
                } else if !same {
                    second = s;
                }
            }
        }
        best.push((first, second, at));
    }
    (best, back)
}

/// Two places of the same thing, in picture widths.
pub type Pair = ((f64, f64), (f64, f64));
/// A corner of one picture and the one of another that looks the same. There
/// are never more than [`super::CORNERS`].
pub type Match = (u16, u16);
/// Where a corner is, in picture widths.
pub type Spot = (f32, f32);

impl Corners {
    pub fn tall(&self) -> f64 {
        self.tall
    }

    /// The corners of both that look the same.
    pub fn matches(&self, other: &Self) -> Vec<Match> {
        if other.all.is_empty() {
            return Vec::new();
        }
        let (best, back) = nearest(&self.all, &other.all);
        let apart = |s: f32| (2.0 - 2.0 * s).max(0.0).sqrt();
        (best.iter().enumerate())
            .filter(|(i, (first, second, at))| {
                back[*at].1 == *i && apart(*first) < CLEARLY_BEST * apart(*second)
            })
            .map(|(i, (_, _, at))| (i as u16, *at as u16))
            .collect()
    }

    pub fn spots(&self) -> Vec<Spot> {
        self.all.iter().map(|c| (c.x, c.y)).collect()
    }
}

/// Where the corners of these matches are in either picture.
pub fn places(one: &[Spot], other: &[Spot], matches: &[Match]) -> Vec<Pair> {
    let place = |&(x, y): &Spot| (f64::from(x), f64::from(y));
    (matches.iter())
        .map(|&(i, j)| (place(&one[usize::from(i)]), place(&other[usize::from(j)])))
        .collect()
}
