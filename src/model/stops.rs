//! What notes do while the video plays: where it waits for them, and when
//! which voice is heard. The same on screen and in an exported video.

use super::{ClipCut, MomentNote, NoteVoice, Pace, Project, Timing};

/// What happens when playback comes to a frame with notes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NoteStop {
    /// The frame of the comparison, or of the video in the Clip Editor.
    pub at: i64,
    /// How long the video waits at least, in seconds.
    pub wait: f64,
    /// What is said, one after the other, and whether the video waits until
    /// that is over.
    pub voices: Vec<(NoteVoice, bool)>,
}

/// The stops for notes at these frames, in order. Notes that only show while
/// the video goes on make none.
pub fn note_stops<'a>(notes: impl Iterator<Item = (i64, &'a MomentNote)>) -> Vec<NoteStop> {
    let mut all: Vec<_> = notes
        .filter(|(_, n)| n.freeze || n.voice.is_some())
        .collect();
    all.sort_by_key(|(at, _)| *at);
    let mut stops: Vec<NoteStop> = Vec::new();
    for (at, note) in all {
        let same = stops.last().is_some_and(|s| s.at == at);
        if !same {
            stops.push(NoteStop {
                at,
                ..NoteStop::default()
            });
        }
        let Some(stop) = stops.last_mut() else {
            continue;
        };
        if note.freeze {
            stop.wait = stop.wait.max(note.shown_for());
        }
        let voice = note.voice.iter().cloned();
        stop.voices.extend(voice.map(|v| (v, note.freeze)));
    }
    stops
}

impl NoteStop {
    /// Whether the video waits here at all.
    pub fn waits(&self) -> bool {
        self.wait > 0.0 || self.voices.iter().any(|v| v.1)
    }
}

/// Those of `stops` that playback comes to on its way from `from` on to `to`,
/// in this order. With `again` it has started over, at the first of these
/// frames, after the second.
pub fn stops_on_way(
    stops: &[NoteStop],
    from: i64,
    to: i64,
    again: Option<(i64, i64)>,
) -> impl Iterator<Item = &NoteStop> {
    let between = move |a: i64, b: i64| stops.iter().filter(move |s| s.at >= a && s.at <= b);
    let (end, start) = again.map_or((to, i64::MAX), |(start, end)| (end, start));
    between(from + 1, end).chain(between(start, to))
}

/// A voice in an exported video.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    /// Seconds into the video.
    pub from: f64,
    pub voice: NoteVoice,
}

/// One picture of an exported video.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Picture {
    /// The frame of the comparison it shows.
    pub frame: i64,
    /// While the video waits there: for how many seconds it has.
    pub waited: Option<f64>,
    /// It goes on as fast as it was filmed, and so can be heard.
    pub real: bool,
}

/// Pictures of an exported video that go on at one speed, or stand still.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shot {
    /// The first of them in the video, and how many there are.
    at: usize,
    count: usize,
    frame: i64,
    /// `None` = it stands still.
    speed: Option<f64>,
}

/// An exported video: which picture comes when, with the slow and fast parts
/// and the notes in it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reel {
    shots: Vec<Shot>,
    /// Pictures a second.
    rate: f64,
    pub said: Vec<Said>,
}

impl Reel {
    /// Of the frames from `lo` to `hi`, of which the video would show `rate` a
    /// second, played at `chosen` speed.
    pub fn new(
        stops: &[NoteStop],
        pace: &Pace,
        (lo, hi): (i64, i64),
        rate: f64,
        chosen: f64,
    ) -> Self {
        let mut reel = Self {
            rate,
            ..Self::default()
        };
        let mut from = lo;
        // When the last voice is over.
        let mut quiet = 0.0f64;
        for stop in stops.iter().filter(|s| (lo..=hi).contains(&s.at)) {
            reel.play(pace, from, stop.at, chosen);
            from = stop.at;
            let now = reel.seconds();
            let mut until = now + stop.wait;
            for (voice, waits) in &stop.voices {
                // Two at once could not be understood.
                let from = now.max(quiet);
                quiet = from + voice.seconds;
                reel.said.push(Said {
                    from,
                    voice: voice.clone(),
                });
                if *waits {
                    until = until.max(quiet);
                }
            }
            reel.wait(stop.at, until);
        }
        if hi >= lo {
            reel.play(pace, from, hi + 1, chosen);
            // Nobody is cut short at the end.
            reel.wait(hi, quiet);
        }
        reel
    }

    /// How many pictures it has.
    pub fn len(&self) -> usize {
        self.shots.last().map_or(0, |s| s.at + s.count)
    }

    fn seconds(&self) -> f64 {
        self.len() as f64 / self.rate
    }

    fn add(&mut self, count: usize, frame: i64, speed: Option<f64>) {
        if count > 0 {
            let at = self.len();
            self.shots.push(Shot {
                at,
                count,
                frame,
                speed,
            });
        }
    }

    /// Goes on from frame `a` up to, and without, `b`.
    fn play(&mut self, pace: &Pace, a: i64, b: i64, chosen: f64) {
        for (a, b, speed) in pace.stretches(a, b, chosen) {
            let count = ((b - a) as f64 / speed - 1e-6).ceil() as usize;
            self.add(count, a, Some(speed));
        }
    }

    /// Stands still at `frame` until so many seconds into the video.
    fn wait(&mut self, frame: i64, until: f64) {
        let count = ((until - self.seconds()) * self.rate - 1e-6)
            .ceil()
            .max(0.0);
        self.add(count as usize, frame, None);
    }

    /// The `i`th picture.
    pub fn picture(&self, i: usize) -> Picture {
        let next = self.shots.partition_point(|s| s.at <= i);
        let Some(shot) = next.checked_sub(1).and_then(|k| self.shots.get(k)) else {
            return Picture {
                frame: 0,
                waited: None,
                real: false,
            };
        };
        let k = (i - shot.at).min(shot.count - 1) as f64;
        match shot.speed {
            Some(speed) => Picture {
                frame: shot.frame + (k * speed + 1e-6) as i64,
                waited: None,
                real: speed == 1.0,
            },
            None => Picture {
                frame: shot.frame,
                waited: Some(k / self.rate),
                real: false,
            },
        }
    }
}

impl Project {
    /// The stops in the comparison. Notes of hidden runs are not seen, and
    /// make none.
    pub fn note_stops(&self, timing: Timing) -> Vec<NoteStop> {
        let mut all = Vec::new();
        for layer in self.comparison.iter().filter(|l| l.visible) {
            let notes = self.clip(layer.clip_id).into_iter();
            let notes = notes.flat_map(ClipCut::kept_notes);
            // Asked while playing: only what is needed is worked out.
            for note in notes.filter(|n| n.freeze || n.voice.is_some()) {
                all.extend(self.note_master(layer, note, timing).map(|at| (at, note)));
            }
        }
        note_stops(all.into_iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(text: &str, freeze: bool, voice: Option<f64>) -> MomentNote {
        MomentNote {
            text: text.into(),
            freeze,
            voice: voice.map(|seconds| NoteVoice {
                seconds,
                ..NoteVoice::default()
            }),
            ..MomentNote::default()
        }
    }

    fn stops(notes: &[(i64, MomentNote)]) -> Vec<NoteStop> {
        note_stops(notes.iter().map(|(at, n)| (*at, n)))
    }

    #[test]
    fn only_notes_that_wait_or_speak_make_a_stop() {
        let all = stops(&[
            (30, note("late", true, None)),
            (10, note("early", false, None)),
            (20, note("", false, Some(2.0))),
            (30, note("low", true, Some(4.0))),
        ]);
        let short: Vec<_> = all.iter().map(|s| (s.at, s.wait, s.voices.len())).collect();
        assert_eq!(short, [(20, 0.0, 1), (30, 4.0, 1)]);
    }

    #[test]
    fn playback_comes_to_each_stop_once() {
        let all = stops(&[(10, note("a", true, None)), (20, note("b", true, None))]);
        let way = |from, to, again| {
            let way = stops_on_way(&all, from, to, again);
            way.map(|s| s.at).collect::<Vec<_>>()
        };
        assert_eq!(way(5, 9, None), [0; 0]);
        assert_eq!(way(5, 30, None), [10, 20], "never jumped over");
        assert_eq!(way(10, 11, None), [0; 0], "it was there");
        assert_eq!(way(10, 20, None), [20]);
        // Started over: what is left before the end, then from the start.
        assert_eq!(way(18, 12, Some((8, 25))), [20, 10]);
        assert_eq!(way(20, 12, Some((8, 25))), [10]);
        assert_eq!(way(20, 9, Some((8, 25))), [0; 0]);
    }

    /// The frames of a video, as pairs of a frame and how often it comes.
    fn frames(reel: &Reel) -> Vec<(i64, usize)> {
        let mut out: Vec<(i64, usize)> = Vec::new();
        for i in 0..reel.len() {
            let p = reel.picture(i).frame;
            match out.last_mut() {
                Some((last, n)) if *last == p => *n += 1,
                _ => out.push((p, 1)),
            }
        }
        out
    }

    /// The frames that come more than once.
    fn repeated(reel: &Reel, all: std::ops::RangeInclusive<i64>) -> Vec<(i64, usize)> {
        let mut out = frames(reel);
        assert!(out.iter().map(|o| o.0).eq(all), "all, in order");
        out.retain(|o| o.1 > 1);
        out
    }

    #[test]
    fn a_video_waits_for_what_is_written_and_said() {
        // Ten pictures a second, from frame 100 to 149.
        let reel = |notes: &[(i64, MomentNote)]| {
            Reel::new(&stops(notes), &Pace::default(), (100, 149), 10.0, 1.0)
        };
        let repeated = |r: &Reel| repeated(r, 100..=149);
        let from = |r: &Reel| r.said.iter().map(|s| s.from).collect::<Vec<_>>();

        let r = reel(&[(110, note("late", true, None))]);
        assert_eq!(repeated(&r), [(110, 31)]);
        assert!(r.said.is_empty());
        // It tells for how long, and then goes on.
        let waited = |i| r.picture(i).waited;
        assert_eq!([waited(9), waited(10)], [None, Some(0.0)]);
        assert_eq!([waited(39), waited(40)], [Some(2.9), None]);
        assert!(!r.picture(20).real && r.picture(40).real);

        // One voice while the video goes on, which the next one waits for.
        let r = reel(&[
            (100, note("", false, Some(2.0))),
            (110, note("", true, Some(1.5))),
            (140, note("", false, Some(0.5))),
        ]);
        assert_eq!(from(&r), [0.0, 2.0, 6.5]);
        assert_eq!(repeated(&r), [(110, 26)]);

        // The last word is heard to its end.
        let r = reel(&[(145, note("", false, Some(2.0)))]);
        assert_eq!(repeated(&r), [(149, 16)]);

        // Outside of what is exported there is nothing.
        let r = reel(&[(99, note("a", true, None)), (150, note("b", true, None))]);
        assert_eq!((repeated(&r), r.said.len()), (vec![], 0));
        // No picture at all.
        assert_eq!(
            Reel::new(&[], &Pace::default(), (0, -1), 25.0, 1.0).len(),
            0
        );
    }

    #[test]
    fn a_video_goes_slowly_and_quickly_where_it_says_so() {
        let mut c = ClipCut::new(crate::model::ClipId(1), crate::model::SourceId(1));
        c.out_frame = 100;
        c.add_speed_part(10, 5, 0.25);
        c.add_speed_part(20, 40, 4.0);
        let pace = c.pace();
        let reel = |stops: &[NoteStop], chosen| Reel::new(stops, &pace, (8, 62), 10.0, chosen);
        let r = reel(&[], 1.0);
        let slow = (10..15).map(|f| (f, 4));
        let fast = (20..60).step_by(4).map(|f| (f, 1));
        let want: Vec<_> = [(8, 1), (9, 1)]
            .into_iter()
            .chain(slow)
            .chain((15..20).map(|f| (f, 1)))
            .chain(fast)
            .chain((60..=62).map(|f| (f, 1)))
            .collect();
        assert_eq!(frames(&r), want);
        // Only what goes on as it was filmed is heard.
        let real: Vec<_> = (0..r.len()).map(|i| r.picture(i)).collect();
        assert!(
            real.iter()
                .all(|p| p.real == (pace.speed(p.frame, 1.0) == 1.0))
        );

        // All of it in slow motion.
        let r = reel(&[], 0.5);
        assert_eq!(frames(&r)[..3], [(8, 2), (9, 2), (10, 8)]);
        assert!((0..r.len()).all(|i| !r.picture(i).real || r.picture(i).frame >= 20));

        // A note in the slow part is there for as long as anywhere.
        let r = reel(&stops(&[(12, note("late", true, None))]), 1.0);
        assert_eq!(frames(&r)[4], (12, 34));
    }

    #[test]
    fn a_note_stays_as_long_as_it_takes() {
        let time = |t: &str, v| note(t, false, v).shown_for();
        assert_eq!(time("late", None), 3.0);
        assert_eq!(time(&"x".repeat(70), None), 6.5);
        assert_eq!(time(&"x".repeat(900), None), 15.0);
        assert_eq!(time("late", Some(1.2)), 1.2);
        let chosen = |seconds, voice| {
            let n = MomentNote {
                seconds: Some(seconds),
                ..note("late", true, voice)
            };
            n.shown_for()
        };
        assert_eq!(chosen(1.0, None), 1.0);
        assert_eq!(chosen(1.0, Some(4.0)), 4.0, "never cut short");
        assert_eq!(chosen(1e9, None), 60.0);
    }
}
