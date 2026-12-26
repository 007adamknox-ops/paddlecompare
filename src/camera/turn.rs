//! Where a camera that stays in one place looks, and how it got there.

use super::corners::Pair;
use crate::model::Warp;

/// Fewer pairs than this that agree may do so by chance.
pub const FEWEST: usize = 14;
/// Nobody zooms further than this between two pictures.
const MOST_ZOOM: f64 = 4.0;

type Matrix = [f64; 9];

/// Where the camera looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// Directions out there to directions as the camera sees them.
    turned: Matrix,
    /// How long the lens is, in picture widths: a phone has about 0.7 held
    /// flat, and more as it zooms in.
    pub lens: f64,
}

/// A movement of the camera: turned about its three axes, in radians, and
/// zoomed in by a factor (as a logarithm).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Turn {
    /// Down, right and clockwise.
    pub about: [f64; 3],
    pub zoom: f64,
}

/// A movement and which pairs agree on it.
#[derive(Debug, Clone)]
pub struct Found {
    pub turn: Turn,
    pub agree: Vec<bool>,
    pub count: usize,
}

fn times(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|i| (0..3).map(|k| a[i / 3 * 3 + k] * b[k * 3 + i % 3]).sum())
}

fn flipped(a: &Matrix) -> Matrix {
    std::array::from_fn(|i| a[i % 3 * 3 + i / 3])
}

/// The turn about `v`, as far as it is long.
fn rotation(v: [f64; 3]) -> Matrix {
    let angle = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    // Good for tiny angles too.
    let (a, b) = if angle < 1e-6 {
        (1.0, 0.5)
    } else {
        (angle.sin() / angle, (1.0 - angle.cos()) / (angle * angle))
    };
    let k = [0.0, -v[2], v[1], v[2], 0.0, -v[0], -v[1], v[0], 0.0];
    let kk = times(&k, &k);
    std::array::from_fn(|i| f64::from(u8::from(i % 4 == 0)) + a * k[i] + b * kk[i])
}

/// The other way round: which turn this is.
fn turn_of(m: &Matrix) -> [f64; 3] {
    let angle = ((m[0] + m[4] + m[8] - 1.0) / 2.0).clamp(-1.0, 1.0).acos();
    let k = if angle < 1e-6 {
        0.5
    } else {
        angle / (2.0 * angle.sin()).max(1e-9)
    };
    [m[7] - m[5], m[2] - m[6], m[3] - m[1]].map(|v| v * k)
}

impl Pose {
    pub fn straight(lens: f64) -> Self {
        Self {
            turned: rotation([0.0; 3]),
            lens,
        }
    }

    pub fn after(&self, turn: &Turn) -> Self {
        Self {
            turned: times(&rotation(turn.about), &self.turned),
            lens: self.lens * turn.zoom.exp(),
        }
    }

    /// The movement from here to `other`.
    pub fn to(&self, other: &Self) -> Turn {
        Turn {
            about: turn_of(&times(&other.turned, &flipped(&self.turned))),
            zoom: (other.lens / self.lens).ln(),
        }
    }

    /// Where the things in this camera's picture are in that of `other`. `tall`
    /// is how high the two pictures are for their width.
    pub fn warp_to(&self, other: &Self, tall: (f64, f64)) -> Warp {
        let turned = times(&other.turned, &flipped(&self.turned));
        warp(&turned, (self.lens, other.lens), tall).normalised(tall)
    }
}

/// From picture to picture, in picture widths.
fn warp(turned: &Matrix, (from, to): (f64, f64), tall: (f64, f64)) -> Warp {
    let ray = [
        1.0 / from,
        0.0,
        -0.5 / from,
        0.0,
        1.0 / from,
        -0.5 * tall.0 / from,
        0.0,
        0.0,
        1.0,
    ];
    let picture = [to, 0.0, 0.5, 0.0, to, 0.5 * tall.1, 0.0, 0.0, 1.0];
    Warp::new(times(&times(&picture, turned), &ray))
}

impl Turn {
    pub fn reversed(&self) -> Self {
        // Turning back about the same axis; exact, as the axis stays put.
        Self {
            about: self.about.map(|v| -v),
            zoom: -self.zoom,
        }
    }

    /// So much of this movement, up to 1 for all of it.
    pub fn part(&self, share: f64) -> Self {
        Self::from_numbers(self.numbers().map(|n| n * share))
    }

    pub(super) fn numbers(&self) -> [f64; 4] {
        [self.about[0], self.about[1], self.about[2], self.zoom]
    }

    pub(super) fn from_numbers(n: [f64; 4]) -> Self {
        Self {
            about: [n[0], n[1], n[2]],
            zoom: n[3],
        }
    }

    /// How far things move in the picture, in picture widths.
    pub fn across(&self, lens: f64) -> f64 {
        self.about[0].hypot(self.about[1]) * lens
    }

    /// How differently the two move things in the picture, in picture widths.
    pub fn away_from(&self, other: &Self, lens: f64) -> f64 {
        let (a, b) = (self.numbers(), other.numbers());
        let turned = (a[0] - b[0]).hypot(a[1] - b[1]) * lens;
        // At the edge of the picture, for the other two.
        turned.hypot(0.5 * (a[2] - b[2]).hypot(a[3] - b[3]))
    }

    /// About the same movement in the picture with a lens so many times shorter.
    pub fn with_lens(&self, shorter: f64) -> Self {
        let [down, right, roll] = self.about;
        Self {
            about: [down * shorter, right * shorter, roll],
            ..*self
        }
    }

    /// Between pictures taken with a lens as long as `lens` in the first.
    pub fn warp(&self, lens: f64, tall: (f64, f64)) -> Warp {
        warp(&rotation(self.about), (lens, lens * self.zoom.exp()), tall)
    }

    /// The movement that takes the first of each pair to the second, starting
    /// from this one. Pairs that are far off count little.
    fn refined(
        self,
        pairs: &[Pair],
        lens: f64,
        tall: (f64, f64),
        near: f64,
        rounds: usize,
    ) -> Option<Self> {
        const NUDGE: f64 = 1e-5;
        let mut now = self;
        for _ in 0..rounds {
            let numbers = now.numbers();
            let here = now.warp(lens, tall);
            let nudged: [Warp; 4] = std::array::from_fn(|k| {
                let mut n = numbers;
                n[k] += NUDGE;
                Self::from_numbers(n).warp(lens, tall)
            });
            let mut m = [[0.0f64; 5]; 4];
            for &((x, y), (u, v)) in pairs {
                let Some((px, py)) = here.at(x, y) else {
                    continue;
                };
                let off = (u - px, v - py);
                let weight = 1.0 / (1.0 + (off.0 * off.0 + off.1 * off.1) / (near * near));
                let mut slope = [(0.0, 0.0); 4];
                for (s, w) in slope.iter_mut().zip(&nudged) {
                    let Some((qx, qy)) = w.at(x, y) else { continue };
                    *s = ((qx - px) / NUDGE, (qy - py) / NUDGE);
                }
                for i in 0..4 {
                    for j in 0..4 {
                        m[i][j] += weight * (slope[i].0 * slope[j].0 + slope[i].1 * slope[j].1);
                    }
                    m[i][4] += weight * (slope[i].0 * off.0 + slope[i].1 * off.1);
                }
            }
            for (i, row) in m.iter_mut().enumerate() {
                row[i] += 1e-9;
            }
            let step = solve(m)?;
            now = Self::from_numbers(std::array::from_fn(|k| numbers[k] + step[k]));
            if !now.is_likely() {
                return None;
            }
        }
        Some(now)
    }

    /// Whether somebody holding a camera may have moved it like that between
    /// two pictures that show some of the same things.
    fn is_likely(&self) -> bool {
        self.numbers().iter().all(|n| n.is_finite())
            && self.zoom.abs() < MOST_ZOOM.ln()
            && self.about[0].abs() < 1.0
            && self.about[1].abs() < 1.5
            && self.about[2].abs() < 0.6
    }

    fn agree(&self, pairs: &[Pair], lens: f64, tall: (f64, f64), near: f64) -> Vec<bool> {
        let warp = self.warp(lens, tall);
        let fits = |(from, to): &Pair| {
            let at = warp.at(from.0, from.1);
            at.is_some_and(|(x, y)| (x - to.0).hypot(y - to.1) < near)
        };
        pairs.iter().map(fits).collect()
    }

    /// How far off the pairs are in the middle, those beyond `near` counting as
    /// `near`: to tell which lens fits best.
    pub fn misfit(&self, pairs: &[Pair], lens: f64, tall: (f64, f64), near: f64) -> f64 {
        let warp = self.warp(lens, tall);
        let off = |(from, to): &Pair| {
            let at = warp.at(from.0, from.1);
            at.map_or(near, |(x, y)| (x - to.0).hypot(y - to.1).min(near))
        };
        pairs.iter().map(|p| off(p).powi(2)).sum::<f64>()
    }

    /// The movement that takes the first of each of a few pairs, all of them
    /// right, to the second, and how far off the worst is.
    pub fn through(pairs: &[Pair], lens: f64, tall: (f64, f64)) -> Option<(Self, f64)> {
        let apart = |p: &Pair, q: &Pair| (p.0.0 - q.0.0).hypot(p.0.1 - q.0.1);
        let two = (pairs.iter())
            .flat_map(|p| pairs.iter().map(move |q| [*p, *q]))
            .max_by(|a, b| apart(&a[0], &a[1]).total_cmp(&apart(&b[0], &b[1])))?;
        let turn = Self::roughly(&two, lens, tall)?.refined(pairs, lens, tall, 1.0, 8)?;
        let warp = turn.warp(lens, tall);
        let off = |(from, to): &Pair| {
            let at = warp.at(from.0, from.1);
            at.map_or(f64::MAX, |(x, y)| (x - to.0).hypot(y - to.1))
        };
        Some((turn, pairs.iter().map(off).fold(0.0, f64::max)))
    }

    /// The movement that fits exactly these pairs best.
    pub fn fitted(self, pairs: &[Pair], lens: f64, tall: (f64, f64), near: f64) -> Option<Self> {
        self.refined(pairs, lens, tall, near, 6)
    }

    /// The movement of a camera with a lens of `lens` that explains the most of
    /// `pairs`, and which ones. `near` is how close, in picture widths, a
    /// corner must come to where the movement puts it.
    pub fn explaining(pairs: &[Pair], lens: f64, tall: (f64, f64), near: f64) -> Option<Found> {
        if pairs.len() < FEWEST {
            return None;
        }
        // The same pairs give the same answer every time.
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut any = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            pairs[(seed % pairs.len() as u64) as usize]
        };
        let count = |agree: &[bool]| agree.iter().filter(|a| **a).count();
        let spread = |agree: &[bool]| spread(pairs, agree, tall.0);
        let mut best: Option<(Self, f64)> = None;
        let (mut tries, mut done) = (600, 0);
        while done < tries {
            done += 1;
            let two = [any(), any()];
            let Some(turn) =
                Self::roughly(&two, lens, tall).and_then(|t| t.refined(&two, lens, tall, 1.0, 2))
            else {
                continue;
            };
            let agree = turn.agree(pairs, lens, tall, 1.5 * near);
            let (n, wide) = (count(&agree), spread(&agree));
            if best.is_none_or(|b| wide > b.1) {
                best = Some((turn, wide));
                // Many right pairs are found soon.
                if 2 * n > pairs.len() {
                    tries = tries.min(done + 60);
                }
            }
        }
        let (mut turn, _) = best?;
        for slack in [2.0, 1.5, 1.0, 1.0] {
            let agree = turn.agree(pairs, lens, tall, slack * near);
            let good: Vec<Pair> = (pairs.iter().zip(&agree))
                .filter(|(_, a)| **a)
                .map(|(p, _)| *p)
                .collect();
            if good.len() < FEWEST {
                return None;
            }
            turn = turn.refined(&good, lens, tall, near, 3)?;
        }
        let agree = turn.agree(pairs, lens, tall, near);
        let count = count(&agree);
        (count >= FEWEST).then_some(Found { turn, agree, count })
    }

    /// From two pairs, as if the lens were very long.
    fn roughly(two: &[Pair; 2], lens: f64, tall: (f64, f64)) -> Option<Self> {
        let [((x0, y0), (u0, v0)), ((x1, y1), (u1, v1))] = *two;
        let (from, to) = ((x1 - x0, y1 - y0), (u1 - u0, v1 - v0));
        let size = from.0.hypot(from.1);
        // Two corners close together say nothing of zoom and roll.
        if size < 0.03 {
            return None;
        }
        let zoom = to.0.hypot(to.1) / size;
        let roll = to.1.atan2(to.0) - from.1.atan2(from.0);
        let roll = roll.sin().atan2(roll.cos());
        // Where the middle of the first picture goes.
        let (dx, dy) = (0.5 - x0, 0.5 * tall.0 - y0);
        let (s, c) = roll.sin_cos();
        let (mx, my) = (
            u0 + zoom * (c * dx - s * dy) - 0.5,
            v0 + zoom * (s * dx + c * dy) - 0.5 * tall.1,
        );
        let far = lens * zoom;
        let turn = Self {
            about: [-(my / far).atan(), (mx / far).atan(), roll],
            zoom: zoom.ln(),
        };
        turn.is_likely().then_some(turn)
    }
}

/// How much of the picture agrees. A camera that follows a boat keeps it in one
/// place, and it may have more corners than the bank; but the bank is all over
/// the picture.
fn spread(pairs: &[Pair], agree: &[bool], tall: f64) -> f64 {
    const ACROSS: usize = 12;
    const DOWN: usize = 9;
    let mut parts = [0u32; ACROSS * DOWN];
    for ((x, y), _) in pairs.iter().zip(agree).filter(|(_, a)| **a).map(|(p, _)| p) {
        let i = ((x * ACROSS as f64) as usize).min(ACROSS - 1);
        let j = ((y / tall * DOWN as f64) as usize).min(DOWN - 1);
        parts[j * ACROSS + i] += 1;
    }
    parts.iter().map(|&n| f64::from(n).sqrt()).sum()
}

/// Four equations with four unknowns.
fn solve(mut m: [[f64; 5]; 4]) -> Option<[f64; 4]> {
    for i in 0..4 {
        let largest = (i..4).max_by(|a, b| m[*a][i].abs().total_cmp(&m[*b][i].abs()))?;
        m.swap(i, largest);
        let lead = m[i];
        if lead[i].abs() < 1e-14 {
            return None;
        }
        for (r, row) in m.iter_mut().enumerate() {
            if r != i {
                let f = row[i] / lead[i];
                for (v, l) in row.iter_mut().zip(lead) {
                    *v -= f * l;
                }
            }
        }
    }
    Some(std::array::from_fn(|i| m[i][4] / m[i][i]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TALL: (f64, f64) = (0.56, 0.56);

    /// Points all over a picture and where they are after `turn`.
    fn points(turn: &Turn, lens: f64) -> Vec<Pair> {
        let warp = turn.warp(lens, TALL);
        (0..60)
            .map(|i| (f64::from(i * 37 % 60) / 60.0, 0.56 * f64::from(i) / 60.0))
            .filter_map(|p| Some((p, warp.at(p.0, p.1)?)))
            .collect()
    }

    const MOVED: Turn = Turn {
        about: [0.05, -0.3, 0.02],
        zoom: 0.25,
    };

    fn close(a: &Turn, b: &Turn) {
        for (a, b) in a.numbers().iter().zip(b.numbers()) {
            assert!((a - b).abs() < 1e-3, "{a} {b}");
        }
    }

    #[test]
    fn a_turn_is_found_among_wrong_pairs() {
        for lens in [0.8, 3.0] {
            let mut pairs = points(&MOVED, lens);
            for i in 0..40 {
                let t = f64::from(i) / 40.0;
                pairs.push(((t, 0.3), (1.0 - t, 0.5 * t)));
            }
            let found = Turn::explaining(&pairs, lens, TALL, 0.004).expect("found");
            close(&found.turn, &MOVED);
            assert!(found.count >= 60 && found.agree[..60].iter().all(|a| *a));
        }
    }

    #[test]
    fn pairs_without_a_common_movement_give_none() {
        let pairs: Vec<Pair> = (0..60u32)
            .map(|i| {
                let r = |k: u32| f64::from((i * k * 7919 + k * 104_729) % 997) / 997.0;
                ((r(3), r(5)), (r(7), r(11)))
            })
            .collect();
        assert!(Turn::explaining(&pairs, 1.0, TALL, 0.004).is_none());
        assert!(Turn::explaining(&pairs[..5], 1.0, TALL, 0.004).is_none());
    }

    #[test]
    fn a_pose_goes_there_and_back() {
        let start = Pose::straight(0.8);
        let there = start.after(&MOVED);
        close(&start.to(&there), &MOVED);
        close(&there.to(&start), &MOVED.reversed());
        let warp = start.warp_to(&there, TALL);
        let back = there.warp_to(&start, TALL);
        let (x, y) = warp.at(0.4, 0.4).expect("in front");
        let (x, y) = back.at(x, y).expect("in front");
        assert!((x - 0.4).hypot(y - 0.4) < 1e-9);
    }
}
