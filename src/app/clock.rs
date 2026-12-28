//! Playback clock: which frame is due now. UI timers restart from the moment
//! they fire, so counting their ticks plays slower than real time whenever the
//! window is busy.

use std::time::{Duration, Instant};

/// Being this far behind means the app was held up (a dialog, a suspended
/// laptop): carry on from here instead of jumping ahead.
const HELD_UP: Duration = Duration::from_millis(500);

pub(super) struct PlayClock {
    started: Instant,
    interval: Duration,
    /// Frames handed out since `started`.
    frames: u64,
}

impl PlayClock {
    pub(super) fn new(now: Instant, interval: Duration) -> Self {
        Self {
            started: now,
            interval: interval.max(Duration::from_millis(1)),
            frames: 0,
        }
    }

    /// Frames to move on by, usually one; more when the window fell behind.
    pub(super) fn frames_due(&mut self, now: Instant) -> i64 {
        let elapsed = now.saturating_duration_since(self.started);
        let shown = self.interval.mul_f64(self.frames as f64);
        if elapsed.saturating_sub(shown) > HELD_UP.max(self.interval * 2) {
            *self = Self::new(now, self.interval);
            return 1;
        }
        let total = (elapsed.as_secs_f64() / self.interval.as_secs_f64()) as u64;
        let due = total.saturating_sub(self.frames);
        self.frames += due;
        due as i64
    }

    /// Time until the next frame is due.
    pub(super) fn wait(&self, now: Instant) -> Duration {
        let next = self.started + self.interval.mul_f64((self.frames + 1) as f64);
        next.saturating_duration_since(now)
            .max(Duration::from_millis(1))
    }
}

/// Notices when playback cannot keep up: too few of the pictures that were due
/// reached the screen, for two seconds on end.
#[derive(Default)]
pub(super) struct Strain {
    since: Option<Instant>,
    last: Option<Instant>,
    due: i64,
    shown: u32,
}

impl Strain {
    /// Opening the videos takes a moment that says nothing about playing them.
    const START: Duration = Duration::from_millis(500);
    const WATCHED: Duration = Duration::from_secs(2);
    /// No screen needs more; 240 frames per second are not all shown anywhere.
    const ENOUGH: f64 = 60.0;
    const SHARE: f64 = 0.8;

    /// Call when `due` frames were due. `behind` = the picture asked for last
    /// time has not even been started. `true` once every two seconds in which
    /// playback did not keep up.
    pub(super) fn tick(&mut self, now: Instant, due: i64, behind: bool) -> bool {
        let held_up = self
            .last
            .replace(now)
            .is_some_and(|t| now.saturating_duration_since(t) > HELD_UP);
        let since = match self.since {
            Some(since) if !held_up => since,
            _ => return self.watch_from(now + Self::START),
        };
        // Still starting up.
        let Some(watched) = now.checked_duration_since(since) else {
            return false;
        };
        self.due += due;
        self.shown += u32::from(!behind);
        if watched < Self::WATCHED {
            return false;
        }
        let per_second = |n: f64| n / watched.as_secs_f64();
        let wanted = per_second(self.due as f64).min(Self::ENOUGH);
        let strained = per_second(f64::from(self.shown)) < wanted * Self::SHARE;
        self.watch_from(now);
        strained
    }

    fn watch_from(&mut self, since: Instant) -> bool {
        (self.since, self.due, self.shown) = (Some(since), 0, 0);
        false
    }
}

/// Where playback goes from `at` when it moves on by `by` frames (negative =
/// backwards) inside `range`: the new position and whether playback ends.
/// With `section` it starts over at the other end of that section instead.
pub(super) fn advance(
    at: i64,
    by: i64,
    range: (i64, i64),
    section: Option<(i64, i64)>,
) -> (i64, bool) {
    let next = at + by;
    if let Some((lo, hi)) = section.filter(|(lo, hi)| hi > lo) {
        let len = hi - lo + 1;
        let next = if by >= 0 && next > hi {
            // From past the section, start at its beginning.
            if at > hi {
                lo
            } else {
                lo + (next - hi - 1) % len
            }
        } else if by < 0 && next < lo {
            if at < lo {
                hi
            } else {
                hi - (lo - next - 1) % len
            }
        } else {
            next
        };
        return (next, false);
    }
    let clamped = next.clamp(range.0, range.1);
    (
        clamped,
        if by >= 0 {
            next >= range.1
        } else {
            next <= range.0
        },
    )
}

/// Whether playback from `at` to `next`, as [`advance`] gave it, goes past the
/// frame `turn`, which lies ahead.
pub(super) fn passes(at: i64, next: i64, turn: i64, section: Option<(i64, i64)>) -> bool {
    let (lo, hi) = section.unwrap_or((i64::MIN, i64::MAX));
    if turn > at {
        // It may have started over.
        next > turn || (next < at && turn <= hi)
    } else {
        next < turn || (next > at && turn >= lo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(40);

    /// Plays for ten seconds with every tick `late` and counts the frames.
    fn frames_in_ten_seconds(late: Duration) -> i64 {
        let start = Instant::now();
        let mut clock = PlayClock::new(start, FRAME);
        let (mut now, mut frames) = (start, 0);
        while now < start + Duration::from_secs(10) {
            now += clock.wait(now) + late;
            frames += clock.frames_due(now);
        }
        frames
    }

    #[test]
    fn late_ticks_do_not_slow_playback() {
        for late in [0, 5, 15, 39, 90] {
            let frames = frames_in_ten_seconds(Duration::from_millis(late));
            assert!(
                (249..=253).contains(&frames),
                "{late} ms late: {frames} frames"
            );
        }
    }

    #[test]
    fn carries_on_from_here_after_a_hold_up() {
        let start = Instant::now();
        let mut clock = PlayClock::new(start, FRAME);
        let later = start + Duration::from_secs(60);
        assert_eq!(clock.frames_due(later), 1);
        assert_eq!(clock.frames_due(later), 0);
        assert_eq!(clock.frames_due(later + clock.wait(later)), 1);
    }

    #[test]
    fn slow_motion_waits_for_each_frame() {
        let start = Instant::now();
        let mut clock = PlayClock::new(start, Duration::from_millis(400));
        assert_eq!(clock.frames_due(start + Duration::from_millis(399)), 0);
        assert_eq!(clock.frames_due(start + Duration::from_millis(401)), 1);
    }

    /// Plays `seconds` at `fps` where only every `nth` picture is ready in
    /// time and says whether that counts as falling behind.
    fn strained(fps: f64, nth: u32, seconds: f64) -> bool {
        let start = Instant::now();
        let (mut strain, mut any) = (Strain::default(), false);
        for i in 0..(seconds * fps) as u32 {
            let now = start + Duration::from_secs_f64(f64::from(i) / fps);
            any |= strain.tick(now, 1, !i.is_multiple_of(nth));
        }
        any
    }

    #[test]
    fn notices_when_playback_falls_behind() {
        assert!(!strained(30.0, 1, 20.0));
        assert!(strained(30.0, 2, 3.0));
        assert!(!strained(30.0, 2, 1.5), "too early to tell");
        // Every fourth picture of 240 a second is still 60.
        assert!(!strained(240.0, 4, 20.0));
        assert!(strained(240.0, 8, 3.0));
        // Slow motion has few pictures, but all of them.
        assert!(!strained(3.0, 1, 20.0));
    }

    #[test]
    fn ticks_that_come_too_late_count_as_missed_pictures() {
        let start = Instant::now();
        let mut strain = Strain::default();
        let late = (0..40).any(|i| strain.tick(start + Duration::from_millis(i * 100), 3, false));
        assert!(late, "one picture where three were due");
    }

    #[test]
    fn one_hold_up_is_not_falling_behind() {
        let start = Instant::now();
        let mut strain = Strain::default();
        let mut at = start;
        for i in 0..600 {
            // Once a second something else takes a tenth of a second.
            let busy = i % 30 == 0;
            at += Duration::from_millis(if busy { 100 } else { 33 });
            assert!(
                !strain.tick(at, if busy { 3 } else { 1 }, false),
                "tick {i}"
            );
            // A dialog or a sleeping computer starts the watch afresh.
            if i % 200 == 199 {
                at += Duration::from_secs(60);
            }
        }
    }

    #[test]
    fn a_section_plays_over_and_over() {
        let all = (0, 100);
        assert_eq!(advance(10, 1, all, None), (11, false));
        assert_eq!(advance(99, 3, all, None), (100, true));
        assert_eq!(advance(1, -4, all, None), (0, true));
        let part = Some((20, 29));
        assert_eq!(advance(28, 1, all, part), (29, false));
        assert_eq!(advance(29, 1, all, part), (20, false));
        // Frames skipped by a slow computer are not lost at the seam.
        assert_eq!(advance(28, 4, all, part), (22, false));
        assert_eq!(advance(28, 24, all, part), (22, false));
        assert_eq!(advance(21, -2, all, part), (29, false));
        // Before the section it plays into it; after it, it goes to its start.
        assert_eq!(advance(5, 1, all, part), (6, false));
        assert_eq!(advance(60, 1, all, part), (20, false));
        // A section of one frame cannot be played.
        assert_eq!(advance(20, 1, all, Some((20, 20))), (21, false));
    }

    #[test]
    fn no_other_speed_is_skipped() {
        let part = Some((20, 29));
        assert!(passes(10, 14, 12, None) && passes(14, 10, 12, None));
        assert!(!passes(10, 12, 12, None) && !passes(10, 11, 12, None));
        // Starting over, only what is in the section was gone past.
        assert!(passes(26, 21, 28, part) && !passes(26, 21, 40, part));
        assert!(passes(22, 28, 20, part) && !passes(22, 28, 5, part));
    }
}
