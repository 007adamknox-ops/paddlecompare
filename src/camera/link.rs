//! The same place in two videos: pictures of both that show it, and how the
//! second camera looked at it compared with the first.

use rayon::prelude::*;

use super::banks::Clicked;
use super::corners::places;
use super::turn::Turn;
use super::{NEAR, Path, middle};
use crate::model::Warp;

/// Pictures of each video that are compared with all of the other to begin with.
const LOOKS: usize = 60;
/// Two cameras never stood in quite the same place, so that near things lie a
/// little differently: corners may be this much further off than in one video.
const LOOSE: f64 = 1.5;
/// A link counts for this many pictures to either side of it.
const ROUND: f64 = 25.0;
/// What every link counts for, however far away it is.
const ANYWHERE: f64 = 1e-3;

/// One place seen in both videos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tie {
    /// Pictures of the first and the second video, by number from the first.
    a: usize,
    b: usize,
    /// From the first camera's view to the second's.
    turn: Turn,
    weight: f64,
}

/// How the pictures of one video lie over those of another.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Link {
    ties: Vec<Tie>,
}

impl Link {
    /// With these ties as well; `None` if there are none at all.
    pub fn with(mut self, more: Vec<Tie>) -> Option<Self> {
        self.ties.extend(more);
        (!self.ties.is_empty()).then_some(self)
    }

    /// Finds the same places in both videos, whenever each camera looked there.
    /// `None` when there are none.
    pub fn find(a: &Path, b: &Path) -> Option<Self> {
        let tall = (a.tall, b.tall);
        let tie = |i: usize, j: usize| {
            let ((fa, ca), (fb, cb)) = (&a.kept[i], &b.kept[j]);
            let pairs = places(&ca.spots(), &cb.spots(), &ca.matches(cb));
            let found = Turn::explaining(&pairs, a.poses[*fa].lens, tall, LOOSE * NEAR)?;
            Some(Tie {
                a: *fa,
                b: *fb,
                turn: found.turn,
                weight: found.count as f64,
            })
        };
        let some = |n: usize| {
            let count = n.min(LOOKS);
            (0..count).map(move |i| i * (n - 1) / (count - 1).max(1))
        };
        let looks: Vec<_> = (some(a.kept.len()))
            .flat_map(|i| some(b.kept.len()).map(move |j| (i, j)))
            .collect();
        let first: Vec<Tie> = looks
            .into_par_iter()
            .filter_map(|(i, j)| tie(i, j))
            .collect();
        let link = Self { ties: first }.without_strays(a, b)?;
        // Now that it is roughly known who looked where, every kept picture is
        // compared with the one of the other video that shows most of the same.
        let mut link = link;
        for _ in 0..2 {
            let shows_same = |i: usize| -> Vec<(usize, usize)> {
                let from = a.kept[i].0;
                let apart = |j: usize| {
                    let to = b.kept[j].0;
                    let turn = link.turn(a, b, from as f64, to as f64);
                    turn.across(a.poses[from].lens).hypot(0.5 * turn.zoom)
                };
                let mut all: Vec<_> = (0..b.kept.len()).map(|j| (j, apart(j))).collect();
                all.sort_by(|x, y| x.1.total_cmp(&y.1));
                let good = all.iter().filter(|x| x.1 < 0.8);
                // Every other one of the best few: those next to each other
                // look the same.
                good.step_by(2).take(3).map(|x| (i, x.0)).collect()
            };
            let pairs: Vec<_> = (0..a.kept.len())
                .into_par_iter()
                .flat_map_iter(shows_same)
                .collect();
            let new: Vec<Tie> = pairs
                .into_par_iter()
                .filter_map(|(i, j)| tie(i, j))
                .collect();
            let mut ties = link.ties;
            for t in new {
                if !ties.iter().any(|o| (o.a, o.b) == (t.a, t.b)) {
                    ties.push(t);
                }
            }
            link = Self { ties }.without_strays(a, b)?;
        }
        Some(link)
    }

    /// Leaves out ties that no others bear out. Only those nearby in both videos
    /// are asked, as a path is a little off after a long way.
    fn without_strays(self, a: &Path, b: &Path) -> Option<Self> {
        /// This far apart, in pictures, ties can still be compared.
        const NEARBY: usize = 90;
        const AGREE: f64 = 0.03;
        /// What a path may be off by after each picture.
        const DRIFT: f64 = 0.0004;
        /// Ties that agree need this many corners between them.
        const CORNERS: f64 = 70.0;
        let n = self.ties.len();
        let agrees = |i: usize, j: usize| {
            let (t, o) = (&self.ties[i], &self.ties[j]);
            let (da, db) = (t.a.abs_diff(o.a), t.b.abs_diff(o.b));
            da.max(db) <= NEARBY
                && a.is_followed_at(t.a as f64, o.a as f64)
                && b.is_followed_at(t.b as f64, o.b as f64)
                && transported(t, a, b, o.a as f64, o.b as f64)
                    .away_from(&o.turn, a.poses[o.a].lens)
                    < AGREE + DRIFT * (da + db) as f64
        };
        let near: Vec<Vec<usize>> = (0..n)
            .into_par_iter()
            .map(|i| (0..n).filter(|&j| j != i && agrees(i, j)).collect())
            .collect();
        // Those that agree with each other, directly or through others, belong
        // together.
        let mut group = vec![usize::MAX; n];
        let mut sizes = Vec::new();
        for start in 0..n {
            if group[start] != usize::MAX {
                continue;
            }
            let (mut open, mut count, mut corners) = (vec![start], 0, 0.0);
            group[start] = sizes.len();
            while let Some(i) = open.pop() {
                count += 1;
                corners += self.ties[i].weight;
                for &j in &near[i] {
                    if group[j] == usize::MAX {
                        group[j] = sizes.len();
                        open.push(j);
                    }
                }
            }
            sizes.push(count >= 3 && corners >= CORNERS);
        }
        let ties: Vec<Tie> = (self.ties.iter().zip(&group))
            .filter(|(_, g)| sizes[**g])
            .map(|(t, _)| *t)
            .collect();
        (!ties.is_empty()).then_some(Self { ties })
    }

    /// The movement from picture `at` of the first video to `to` of the second.
    fn turn(&self, a: &Path, b: &Path, at: f64, to: f64) -> Turn {
        let here = a.pose_at(at);
        let poses = self.ties.iter().map(|t| {
            let (da, db) = ((t.a as f64 - at).abs(), (t.b as f64 - to).abs());
            let near = if t.is_followed(a, b, at, to) {
                (-(da * da + db * db) / (ROUND * ROUND)).exp()
            } else {
                0.0
            };
            let far = ANYWHERE / (1.0 + ((da + db) / ROUND).powi(2));
            (
                here.after(&transported(t, a, b, at, to)),
                t.weight * (near + far),
            )
        });
        middle(poses).map_or_else(Turn::default, |p| here.to(&p))
    }

    /// Where the things in frame `from` of the first video are in frame `to` of
    /// the second.
    pub fn warp(&self, a: &Path, b: &Path, from: u64, to: u64) -> Warp {
        let (at, to) = (a.place(from), b.place(to));
        let tall = (a.tall, b.tall);
        self.turn(a, b, at, to)
            .warp(a.pose_at(at).lens, tall)
            .normalised(tall)
    }

    /// How well it is known where frame `from` of the first video lies over
    /// `to` of the second: 1 and more is good, near 0 is a guess.
    pub fn sureness(&self, a: &Path, b: &Path, from: u64, to: u64) -> f64 {
        const WIDE: f64 = 3.0 * ROUND;
        const GOOD: f64 = 40.0;
        let (at, to) = (a.place(from), b.place(to));
        let near = |t: &Tie| {
            let (da, db) = (t.a as f64 - at, t.b as f64 - to);
            (-(da * da + db * db) / (WIDE * WIDE)).exp()
        };
        (self.ties.iter())
            .filter(|t| t.is_followed(a, b, at, to))
            .fold(0.0, |sum, t| sum + t.weight / GOOD * near(t))
    }
}

impl Tie {
    /// From points that somebody clicked in both, and how far off the worst of
    /// them is.
    pub fn by_hand(a: &Path, b: &Path, clicked: &Clicked<'_>) -> Option<(Self, f64)> {
        /// Counts for more than whatever was found nearby.
        const WEIGHT: f64 = 2000.0;
        let tall = (a.tall, b.tall);
        let (at, to) = (a.place(clicked.under), b.place(clicked.over));
        let (at, to) = (at.round() as usize, to.round() as usize);
        let wide = |p: crate::model::Pt, tall: f64| (f64::from(p.x), f64::from(p.y) * tall);
        let pairs: Vec<_> = (clicked.points.iter())
            .map(|(p, q)| (wide(*p, tall.0), wide(*q, tall.1)))
            .collect();
        let (turn, off) = Turn::through(&pairs, a.poses[at].lens, tall)?;
        let tie = Self {
            a: at,
            b: to,
            turn,
            weight: WEIGHT,
        };
        Some((tie, off))
    }

    /// Whether both cameras could be followed from here to these pictures.
    fn is_followed(&self, a: &Path, b: &Path, at: f64, to: f64) -> bool {
        a.is_followed_at(self.a as f64, at) && b.is_followed_at(self.b as f64, to)
    }
}

/// What a tie says of two other pictures: back to where it is in the first
/// video, across, and on to the picture in the second.
fn transported(t: &Tie, a: &Path, b: &Path, at: f64, to: f64) -> Turn {
    let start = a.pose_at(at);
    let there = start.after(&start.to(&a.poses[t.a])).after(&t.turn);
    let on = b.poses[t.b].to(&b.pose_at(to));
    start.to(&there.after(&on))
}
