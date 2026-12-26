//! How a camera turned and zoomed: found from things that stand still, such as
//! banks, trees and gate poles.
//!
//! From one picture to the next the waves of a river outnumber the bank and
//! move together, so that they seem to be what stands still. Half a second
//! later they have changed, and only what really stands still is where the
//! camera's movement puts it. So corners are first compared over longer times,
//! and only those that passed are used from picture to picture.
//!
//! That only works for a camera that turns and zooms but stays where it is:
//! things near it shift against those far away otherwise.

mod banks;
mod corners;
mod learn;
mod link;
mod turn;

use rayon::prelude::*;

pub use banks::{Banks, Clicked, Laid, Pair as BankPair, forget_failures, match_banks, matched};
pub use corners::{Corners, LONG_SIDE, Picture};
pub use learn::learn;
pub use link::Link;
pub use turn::{Pose, Turn};

use crate::model::Warp;
use crate::video::RgbaFrame;
use corners::{Match, Pair, Spot, places};

/// Corners looked for in every picture of a clip.
pub const CORNERS: usize = 700;
/// How close, in picture widths, a corner must come to where the camera's
/// movement puts it.
pub const NEAR: f64 = 0.004;
/// The longer times, in pictures, over which corners are compared.
const FAR: [usize; 3] = [10, 15, 22];
/// Every so many pictures, the corners are kept to find the same place in
/// another video; fewer in a long one.
const KEEP_EVERY: usize = 6;
const MOST_KEPT: usize = 150;
/// The camera is looked at about this often a second; between that it moved on
/// evenly. The longer times above are for this.
const RATE: f64 = 30.0;
/// The lens is looked for between these, in picture widths: wider than any
/// phone, and zoomed in as far as one goes.
const LENSES: (f64, f64) = (0.5, 12.0);

/// Where the camera looked in each picture of a stretch of a video.
#[derive(Clone)]
pub struct Path {
    /// The number of its first frame, and how many frames on each next picture
    /// looked at is.
    first: u64,
    step: u64,
    /// How high the pictures are for their width.
    tall: f64,
    poses: Vec<Pose>,
    /// For each picture, the first from which on the camera was followed
    /// without a gap. Across a gap it is only guessed where it went.
    since: Vec<usize>,
    /// The corners of some of the pictures, by number from the first.
    kept: Vec<(usize, Corners)>,
}

/// Every how many frames of a video with this many a second to look at.
pub fn step_for(fps: f64) -> u64 {
    (fps / RATE).round().max(1.0) as u64
}

/// The corners of a clip, compared as its pictures come in.
#[derive(Default)]
pub struct Watch {
    tall: f64,
    /// Where the corners of each picture were.
    spots: Vec<Vec<Spot>>,
    /// Those of the latest pictures, the last one at the end.
    latest: Vec<Corners>,
    compared: Vec<Compared>,
    kept: Vec<(usize, Corners)>,
    /// Every how many pictures they are kept, doubled now and then.
    keep_every: usize,
}

/// Two pictures of a clip whose corners were compared. There are thousands of
/// them in a long clip, so this is kept small.
struct Compared {
    from: usize,
    to: usize,
    matches: Vec<Match>,
    /// The movement that explains the most of them, and which ones, …
    found: Option<turn::Found>,
    /// … for a lens this long in the first picture.
    lens: f64,
}

/// A movement on to another picture.
#[derive(Clone, Copy)]
struct Way {
    from: usize,
    turn: Turn,
    /// The lens it was measured for. With another one the same shift in the
    /// picture is another angle.
    lens: f64,
    weight: f64,
}

impl Compared {
    /// Where the matching corners are in either picture.
    fn pairs(&self, spots: &[Vec<Spot>]) -> Vec<Pair> {
        places(&spots[self.from], &spots[self.to], &self.matches)
    }

    fn explain(&mut self, spots: &[Vec<Spot>], poses: &[Pose], tall: f64) {
        self.lens = poses[self.from].lens;
        self.found = Turn::explaining(&self.pairs(spots), self.lens, (tall, tall), NEAR);
    }

    /// Leaves out the corners that did not stand still.
    fn only(&mut self, still: &[Vec<bool>]) {
        let (from, to) = (&still[self.from], &still[self.to]);
        self.matches
            .retain(|&(i, j)| from[usize::from(i)] && to[usize::from(j)]);
    }
}

impl Watch {
    /// The next pictures of the clip; a few dozen at a time are quickest.
    pub fn add(&mut self, pictures: &[RgbaFrame]) {
        let new: Vec<Corners> = pictures
            .par_iter()
            .map(|f| Picture::new(f).corners(CORNERS))
            .collect();
        let before = self.spots.len() - self.latest.len();
        let start = self.spots.len();
        self.keep_every = self.keep_every.max(KEEP_EVERY);
        for (i, c) in new.iter().enumerate() {
            self.tall = c.tall();
            self.spots.push(c.spots());
            if (start + i).is_multiple_of(self.keep_every) {
                self.kept.push((start + i, c.clone()));
            }
            if self.kept.len() > MOST_KEPT {
                self.keep_every *= 2;
                let every = self.keep_every;
                self.kept.retain(|(i, _)| i.is_multiple_of(every));
            }
        }
        self.latest.extend(new);
        let all = &self.latest;
        let gaps = || std::iter::once(1).chain(FAR);
        let wanted: Vec<(usize, usize)> = (start - before..all.len())
            .flat_map(|j| gaps().filter_map(move |gap| Some((j.checked_sub(gap)?, j))))
            .collect();
        self.compared
            .par_extend(wanted.into_par_iter().map(|(i, j)| {
                let mut matches = all[i].matches(&all[j]);
                matches.shrink_to_fit();
                Compared {
                    from: before + i,
                    to: before + j,
                    matches,
                    found: None,
                    lens: 1.0,
                }
            }));
        let old = self.latest.len().saturating_sub(FAR[FAR.len() - 1]);
        self.latest.drain(..old);
    }

    /// The camera's path through all pictures so far: frame `first` and every
    /// `step`th after it.
    pub fn finish(self, first: u64, step: u64) -> Option<Path> {
        let Self {
            tall,
            spots,
            compared,
            kept,
            ..
        } = self;
        let n = spots.len();
        if n == 0 {
            return None;
        }
        let (mut steps, mut far): (Vec<_>, Vec<_>) =
            compared.into_iter().partition(|c| c.to == c.from + 1);
        // Any lens will do to begin with; which one it is shows in how things
        // spread as the camera turns.
        let mut path = Path {
            first,
            step: step.max(1),
            tall,
            poses: vec![Pose::straight(1.5); n],
            since: vec![0; n],
            kept,
        };
        for _ in 0..2 {
            far.par_iter_mut()
                .for_each(|c| c.explain(&spots, &path.poses, tall));
            path.follow(&far);
            path.find_lens(&far, &spots);
        }
        far.par_iter_mut()
            .for_each(|c| c.explain(&spots, &path.poses, tall));
        let mut still: Vec<Vec<bool>> = spots.iter().map(|s| vec![false; s.len()]).collect();
        for c in &far {
            let Some(found) = &c.found else { continue };
            for (&(i, j), _) in c.matches.iter().zip(&found.agree).filter(|(_, a)| **a) {
                still[c.from][usize::from(i)] = true;
                still[c.to][usize::from(j)] = true;
            }
        }
        steps.par_iter_mut().for_each(|c| {
            c.only(&still);
            c.explain(&spots, &path.poses, tall);
        });
        far.append(&mut steps);
        path.follow(&far);
        Some(path)
    }
}

impl Path {
    /// Works out every pose from the movements between them.
    fn follow(&mut self, compared: &[Compared]) {
        let n = self.poses.len();
        // The ways that lead to each picture.
        let mut to: Vec<Vec<Way>> = vec![Vec::new(); n];
        for c in compared {
            if let Some(f) = &c.found {
                let weight = f.count.min(80) as f64;
                to[c.to].push(Way {
                    from: c.from,
                    turn: f.turn,
                    lens: c.lens,
                    weight,
                });
                to[c.from].push(Way {
                    from: c.to,
                    turn: f.turn.reversed(),
                    lens: c.lens * f.turn.zoom.exp(),
                    weight,
                });
            }
        }
        for (i, ways) in to.iter().enumerate().skip(1) {
            let before: Vec<_> = ways.iter().filter(|w| w.from < i).copied().collect();
            if let Some(pose) = self.agreed(&before) {
                self.poses[i] = pose;
                // Seen from where the camera was followed longest.
                self.since[i] = before.iter().map(|w| self.since[w.from]).max().unwrap_or(i);
            } else {
                // It goes on as it did, for as long as nothing is known.
                let last = if i > 1 && self.since[i - 1] < i - 1 {
                    self.poses[i - 2].to(&self.poses[i - 1])
                } else {
                    Turn::default()
                };
                self.poses[i] = self.poses[i - 1].after(&last);
                self.since[i] = i;
            }
        }
        // Then all of them at once, each from those on both sides.
        for _ in 0..40 {
            for (i, ways) in to.iter().enumerate().skip(1) {
                if let Some(pose) = self.agreed(ways) {
                    self.poses[i] = pose;
                }
            }
        }
    }

    /// The pose that fits best with these movements from other poses.
    fn agreed(&self, ways: &[Way]) -> Option<Pose> {
        middle(ways.iter().map(|w| {
            let from = &self.poses[w.from];
            let turn = w.turn.with_lens(w.lens / from.lens);
            (from.after(&turn), w.weight)
        }))
    }

    /// Tells the lens from how things spread as the camera turned.
    fn find_lens(&mut self, far: &[Compared], spots: &[Vec<Spot>]) {
        let known: Vec<_> = far
            .iter()
            .filter_map(|c| Some((c, c.found.as_ref()?)))
            .collect();
        // Those with the largest turns say the most.
        let mut most: Vec<_> = known
            .iter()
            .map(|&(c, f)| (f.turn.across(c.lens), c, f))
            .filter(|m| m.0 > 0.1 && m.2.count >= 40)
            .collect();
        most.sort_by(|a, b| b.0.total_cmp(&a.0));
        most.truncate(60);
        if most.len() < 5 {
            return;
        }
        let most: Vec<_> = (most.into_iter())
            .map(|(_, c, f)| (c, f, c.pairs(spots)))
            .collect();
        let misfit = |scale: f64| {
            let one = |(c, f, pairs): &(&Compared, &turn::Found, Vec<Pair>)| {
                let lens = self.poses[c.from].lens * scale;
                let start = f.turn.with_lens(c.lens / lens);
                let tall = (self.tall, self.tall);
                let turn = start.fitted(pairs, lens, tall, NEAR);
                let turn = turn.unwrap_or(start);
                turn.misfit(pairs, lens, tall, 3.0 * NEAR)
            };
            most.par_iter().map(one).sum::<f64>()
        };
        let mut lenses: Vec<f64> = self.poses.iter().map(|p| p.lens).collect();
        lenses.sort_by(f64::total_cmp);
        let (least, greatest) = (lenses[0], lenses[lenses.len() - 1]);
        let scales = (-24..=24).map(|k| 1.12f64.powi(k));
        let best = scales
            .filter(|s| least * s >= LENSES.0 && greatest * s <= LENSES.1)
            .map(|s| (s, misfit(s)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((scale, _)) = best {
            for p in &mut self.poses {
                p.lens *= scale;
            }
        }
    }

    /// How many pictures on from the first `frame` is; the nearest one that was
    /// looked at if it is outside.
    fn place(&self, frame: u64) -> f64 {
        let on = frame.saturating_sub(self.first) as f64 / self.step as f64;
        on.min((self.poses.len() - 1) as f64)
    }

    pub(super) fn pose_at(&self, place: f64) -> Pose {
        let i = place as usize;
        let (pose, on) = (self.poses[i], place - i as f64);
        match self.poses.get(i + 1) {
            Some(next) if on > 0.0 => pose.after(&pose.to(next).part(on)),
            _ => pose,
        }
    }

    fn is_followed_at(&self, a: f64, b: f64) -> bool {
        self.since[a.max(b).ceil() as usize] as f64 <= a.min(b)
    }

    /// Every how many frames of the video the camera was looked at.
    pub fn step(&self) -> u64 {
        self.step
    }

    /// Whether the camera could be followed all the way between two frames.
    pub fn is_followed(&self, a: u64, b: u64) -> bool {
        self.is_followed_at(self.place(a), self.place(b))
    }

    /// Where the things in frame `from` are in frame `to`.
    pub fn warp(&self, from: u64, to: u64) -> Warp {
        let (from, to) = (self.pose_at(self.place(from)), self.pose_at(self.place(to)));
        from.warp_to(&to, (self.tall, self.tall))
    }

    /// Whether the camera hardly moved, so that nothing needs lining up.
    #[cfg(test)]
    pub fn is_still(&self) -> bool {
        const LITTLE: f64 = 0.01;
        let first = self.poses[0];
        let moved = |p: &Pose| first.to(p).away_from(&Turn::default(), first.lens);
        self.poses.iter().all(|p| moved(p) < LITTLE)
    }

    /// How much of the clip the camera could be followed through, up to 1.
    #[cfg(test)]
    pub fn followed(&self) -> f64 {
        let n = self.poses.len();
        let gaps = (1..n).filter(|&i| self.since[i] == i).count();
        1.0 - gaps as f64 / n as f64
    }
}

/// The middle of several poses that ought to be the same, by weight. Those far
/// from the others count little.
fn middle(poses: impl Iterator<Item = (Pose, f64)>) -> Option<Pose> {
    let poses: Vec<(Pose, f64)> = poses.collect();
    let start = poses.iter().max_by(|a, b| a.1.total_cmp(&b.1))?.0;
    let away: Vec<(Turn, f64)> = poses.iter().map(|(p, w)| (start.to(p), *w)).collect();
    let mut mean = Turn::default();
    for _ in 0..3 {
        let (mut sum, mut all) = ([0.0; 4], 0.0);
        for (turn, weight) in &away {
            let off = turn.away_from(&mean, start.lens);
            let w = weight / (1.0 + (off / NEAR).powi(2));
            for (s, v) in sum.iter_mut().zip(turn.numbers()) {
                *s += w * v;
            }
            all += w;
        }
        mean = Turn::from_numbers(sum.map(|s| s / all));
    }
    Some(start.after(&mean))
}

#[cfg(test)]
pub(crate) mod tests;
