//! Parts of a clip that are shown slower or faster, and how fast the
//! comparison runs because of them. Only the showing changes: the clock of the
//! race and the split times stay what they are.

use serde::{Deserialize, Serialize};

use super::{ClipCut, FrameRate, Project, Timing};

/// The speeds a part can have.
pub const SPEEDS: [f64; 6] = [0.1, 0.25, 0.5, 1.0, 2.0, 4.0];
/// Slower than this, a video looks like it stopped: a slow part played in slow
/// motion goes no further.
const SLOWEST: f64 = 0.05;

/// The frames of a clip's own video from `from` up to, and without, `to`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpeedPart {
    pub from: u64,
    pub to: u64,
    /// 0.5 = half as fast.
    pub speed: f64,
}

/// Puts parts right that a damaged or hand-edited project file can hold: in
/// order, not over each other, at a speed that can be chosen.
pub(super) fn repair(parts: &mut Vec<SpeedPart>) {
    parts.retain(|p| p.from < p.to && p.speed.is_finite());
    for p in parts.iter_mut() {
        let off = |s: &f64| (s - p.speed).abs();
        let nearest = SPEEDS.into_iter().min_by(|a, b| off(a).total_cmp(&off(b)));
        p.speed = nearest.unwrap_or(1.0);
    }
    parts.sort_by_key(|p| p.from);
    let mut end = 0;
    parts.retain(|p| {
        let free = p.from >= end;
        if free {
            end = p.to;
        }
        free
    });
}

impl ClipCut {
    /// A new part from `frame` on, `length` frames long if there is room.
    /// `None` if there is a part already, or the clip is over.
    pub fn add_speed_part(&mut self, frame: u64, length: u64, speed: f64) -> Option<usize> {
        let at = self.speed_parts.partition_point(|p| p.from <= frame);
        let taken = at > 0 && self.speed_parts[at - 1].to > frame;
        let next = self.speed_parts.get(at).map_or(self.out_frame, |p| p.from);
        let to = (frame + length.max(1)).min(next);
        if taken || to <= frame {
            return None;
        }
        let part = SpeedPart {
            from: frame,
            to,
            speed,
        };
        self.speed_parts.insert(at, part);
        Some(at)
    }

    /// All of it from In to Out has this speed, instead of the parts there were.
    pub fn set_whole_speed(&mut self, speed: f64) {
        self.speed_parts.clear();
        if speed != 1.0 && self.in_frame < self.out_frame {
            self.speed_parts.push(SpeedPart {
                from: self.in_frame,
                to: self.out_frame,
                speed,
            });
        }
    }

    /// Moves the start or the end of part `i` to `frame`, as far as the part
    /// itself, the ones beside it and In and Out allow.
    pub fn resize_speed_part(&mut self, i: usize, start: bool, frame: u64) {
        let before = i.checked_sub(1).and_then(|k| self.speed_parts.get(k));
        let least = before.map_or(self.in_frame, |p| p.to.max(self.in_frame));
        let after = self.speed_parts.get(i + 1);
        let most = after.map_or(self.out_frame, |p| p.from.min(self.out_frame));
        let Some(part) = self.speed_parts.get_mut(i) else {
            return;
        };
        if start {
            part.from = frame.max(least).min(part.to - 1);
        } else {
            part.to = frame.min(most).max(part.from + 1);
        }
    }

    /// How fast the frames of its own video are shown.
    pub fn pace(&self) -> Pace {
        let parts = self.speed_parts.iter();
        Pace::new(parts.map(|p| (p.from as i64, p.to as i64, p.speed)))
    }
}

/// How fast a video or the comparison runs at each of its frames.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pace {
    /// First frame, the one after the last, and the speed: in order, not over
    /// each other, and only where it is not 1.
    parts: Vec<(i64, i64, f64)>,
}

impl Pace {
    /// Where several parts lie over each other the slowest counts: somebody
    /// wants to look closely there.
    fn new(all: impl Iterator<Item = (i64, i64, f64)>) -> Self {
        let all: Vec<_> = all.filter(|(a, b, _)| a < b).collect();
        let mut cuts: Vec<i64> = all.iter().flat_map(|(a, b, _)| [*a, *b]).collect();
        cuts.sort_unstable();
        cuts.dedup();
        let mut parts: Vec<(i64, i64, f64)> = Vec::new();
        for w in cuts.windows(2) {
            let here = all.iter().filter(|(a, b, _)| *a <= w[0] && *b >= w[1]);
            let Some(speed) = here.map(|p| p.2).reduce(f64::min) else {
                continue;
            };
            match parts.last_mut() {
                Some(last) if last.1 == w[0] && last.2 == speed => last.1 = w[1],
                _ => parts.push((w[0], w[1], speed)),
            }
        }
        parts.retain(|p| p.2 != 1.0);
        Self { parts }
    }

    /// The speed at `frame` of what is played at `chosen` speed.
    pub fn speed(&self, frame: i64, chosen: f64) -> f64 {
        let part = self.parts.iter().find(|p| (p.0..p.1).contains(&frame));
        part.map_or(chosen, |p| (p.2 * chosen).max(SLOWEST.min(chosen)))
    }

    /// The next frame after `frame` where another speed may begin; going
    /// backwards, the last one before it.
    pub fn turn(&self, frame: i64, backwards: bool) -> Option<i64> {
        let ends = self.parts.iter().flat_map(|p| [p.0, p.1]);
        if backwards {
            // The frame before a boundary is the first of the other speed.
            ends.map(|f| f - 1).filter(|f| *f < frame).max()
        } else {
            ends.filter(|f| *f > frame).min()
        }
    }

    /// Whether everything from `a` to `b` runs at its own speed.
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub fn is_even(&self, a: i64, b: i64) -> bool {
        self.parts.iter().all(|p| p.1 <= a || p.0 > b)
    }

    /// The stretches of one speed from frame `a` up to, and without, `b`.
    pub(super) fn stretches(&self, a: i64, b: i64, chosen: f64) -> Vec<(i64, i64, f64)> {
        let mut out = Vec::new();
        let mut at = a;
        while at < b {
            let to = self.turn(at, false).map_or(b, |t| t.min(b));
            out.push((at, to, self.speed(at, chosen)));
            at = to;
        }
        out
    }

    /// The first frame that comes `seconds` or more after frame `a`.
    pub fn after(&self, a: i64, seconds: f64, fps: FrameRate) -> i64 {
        // In frames at normal speed.
        let mut left = seconds * fps.as_f64().max(1.0);
        let mut at = a;
        loop {
            let speed = self.speed(at, 1.0);
            match self.turn(at, false) {
                Some(turn) if (turn - at) as f64 <= left * speed => {
                    left -= (turn - at) as f64 / speed;
                    at = turn;
                }
                _ => return at + (left * speed - 1e-6).ceil().max(0.0) as i64,
            }
        }
    }

    /// How long playing from frame `a` to `b` takes, in seconds; negative if
    /// `b` is before `a`.
    pub fn seconds(&self, a: i64, b: i64, fps: FrameRate, chosen: f64) -> f64 {
        let stretches = self.stretches(a.min(b), a.max(b), chosen);
        let frames: f64 = stretches.iter().map(|(a, b, s)| (b - a) as f64 / s).sum();
        let seconds = frames / fps.as_f64().max(1.0);
        if b < a { -seconds } else { seconds }
    }
}

impl Project {
    /// How fast the comparison runs. All runs go on together, so that they
    /// stay in step: a part of one is slow for all. Those of hidden runs are
    /// not seen, and change nothing.
    pub fn pace(&self, timing: Timing) -> Pace {
        let mut all = Vec::new();
        for layer in self.comparison.iter().filter(|l| l.visible) {
            let Some(clip) = self.clip(layer.clip_id) else {
                continue;
            };
            for i in 0..clip.speed_parts.len() {
                all.extend(self.part_in_comparison(layer, i, timing));
            }
        }
        Pace::new(all.into_iter())
    }

    /// Where part `i` of a layer's clip is in the comparison, as far as it is
    /// between In and Out, and its speed.
    pub fn part_in_comparison(
        &self,
        layer: &super::ComparisonLayer,
        i: usize,
        timing: Timing,
    ) -> Option<(i64, i64, f64)> {
        let clip = self.clip(layer.clip_id)?;
        let part = clip.speed_parts.get(i)?;
        let fps = self.clip_source(clip)?.fps;
        let (from, to) = (part.from.max(clip.in_frame), part.to.min(clip.out_frame));
        if from >= to {
            return None;
        }
        let place = |frame: u64| {
            let seconds = fps.frame_to_seconds(frame as i64 - clip.sync_frame as i64);
            self.master_frame_for(layer, seconds, timing)
        };
        Some((place(from)?, place(to)?, part.speed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ClipId, SourceId};

    fn clip(parts: &[(u64, u64, f64)]) -> ClipCut {
        let mut c = ClipCut::new(ClipId(1), SourceId(1));
        (c.in_frame, c.out_frame, c.sync_frame) = (10, 200, 20);
        let parts = parts.iter();
        c.speed_parts = parts
            .map(|&(from, to, speed)| SpeedPart { from, to, speed })
            .collect();
        c
    }

    fn places(c: &ClipCut) -> Vec<(u64, u64)> {
        c.speed_parts.iter().map(|p| (p.from, p.to)).collect()
    }

    #[test]
    fn a_time_later_is_the_frame_that_comes_then() {
        let fps = FrameRate::new(25, 1);
        let pace = clip(&[(50, 100, 0.5), (100, 140, 4.0)]).pace();
        for (a, seconds) in [(20, 0.5), (20, 3.0), (49, 4.04), (60, 9.0), (120, 0.1)] {
            let to = pace.after(a, seconds, fps);
            let takes = |b| pace.seconds(a, b, fps, 1.0);
            assert!(
                takes(to) >= seconds - 1e-6 && takes(to - 1) < seconds,
                "{a}, {seconds}: {to}"
            );
        }
        assert_eq!(Pace::default().after(10, 2.0, fps), 60);
    }

    #[test]
    fn parts_never_lie_over_each_other() {
        let mut c = clip(&[(50, 100, 0.5)]);
        assert_eq!(c.add_speed_part(60, 10, 0.25), None, "there is one");
        assert_eq!(c.add_speed_part(30, 40, 0.25), Some(0));
        assert_eq!(c.add_speed_part(100, 500, 2.0), Some(2));
        assert_eq!(places(&c), [(30, 50), (50, 100), (100, 200)]);
        assert_eq!(c.add_speed_part(200, 5, 0.5), None, "the clip is over");
        // Neither do they when an end is dragged, nor do they vanish.
        c.resize_speed_part(1, true, 5);
        c.resize_speed_part(1, false, 70);
        c.resize_speed_part(2, true, 60);
        c.resize_speed_part(2, false, 999);
        c.resize_speed_part(0, true, 0);
        assert_eq!(places(&c), [(10, 50), (50, 70), (70, 200)]);
        c.resize_speed_part(1, false, 20);
        c.resize_speed_part(0, true, 90);
        assert_eq!(places(&c), [(49, 50), (50, 51), (70, 200)]);
        c.resize_speed_part(7, true, 90);
        // All of it at once, and back.
        let mut all = c.clone();
        all.set_whole_speed(0.5);
        let whole = SpeedPart {
            from: all.in_frame,
            to: all.out_frame,
            speed: 0.5,
        };
        assert_eq!(all.speed_parts, [whole]);
        all.set_whole_speed(1.0);
        assert!(all.speed_parts.is_empty());
    }

    #[test]
    fn a_damaged_file_is_put_right() {
        let mut parts = clip(&[
            (90, 95, 0.3),
            (40, 40, 0.5),
            (50, 80, f64::NAN),
            (10, 60, 0.0),
            (55, 70, 0.5),
        ])
        .speed_parts;
        repair(&mut parts);
        let left: Vec<_> = parts.iter().map(|p| (p.from, p.to, p.speed)).collect();
        assert_eq!(left, [(10, 60, 0.1), (90, 95, 0.25)]);
    }

    #[test]
    fn the_slowest_part_counts_for_all() {
        let pace = Pace::new([(0, 10, 0.5), (5, 20, 2.0), (30, 40, 1.0), (8, 9, 0.1)].into_iter());
        let at = |f| pace.speed(f, 1.0);
        assert_eq!([at(-1), at(0), at(5), at(8)], [1.0, 0.5, 0.5, 0.1]);
        assert_eq!([at(9), at(10), at(20), at(35)], [0.5, 2.0, 1.0, 1.0]);
        // Slow motion of a slow part does not stand still.
        assert_eq!((pace.speed(8, 0.1), pace.speed(1, 0.5)), (0.05, 0.25));
        // Where the next speed begins, both ways.
        assert_eq!(
            [pace.turn(-5, false), pace.turn(0, false)],
            [Some(0), Some(8)]
        );
        assert_eq!(pace.turn(20, false), None);
        assert_eq!(
            [pace.turn(25, true), pace.turn(19, true)],
            [Some(19), Some(9)]
        );
        assert_eq!(pace.turn(-1, true), None);
        assert!(pace.is_even(20, 90) && pace.is_even(-9, -1));
        assert!(!pace.is_even(-9, 0) && !pace.is_even(19, 90));
    }

    #[test]
    fn slow_parts_take_longer() {
        let pace = Pace::new([(10, 20, 0.5), (20, 60, 4.0)].into_iter());
        let fps = FrameRate::new(10, 1);
        assert_eq!(pace.seconds(0, 10, fps, 1.0), 1.0);
        assert_eq!(pace.seconds(0, 70, fps, 1.0), 1.0 + 2.0 + 1.0 + 1.0);
        assert_eq!(pace.seconds(15, 10, fps, 1.0), -1.0);
        assert_eq!(pace.seconds(10, 20, fps, 0.5), 4.0);
    }
}
