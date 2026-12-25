//! What notes do while the video plays: where it waits for them, and when
//! which voice is heard. The same on screen and in an exported video.

use super::{ClipCut, MomentNote, NoteVoice, Project, Timing};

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

/// How an exported video goes on with the notes in it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NotePlan {
    /// Where the video waits: the picture there, counted without any waiting,
    /// and for how many pictures more.
    waits: Vec<(usize, usize)>,
    pub said: Vec<Said>,
}

impl NotePlan {
    /// For the frames from `lo` to `hi`, of which the video shows `rate` a
    /// second.
    pub fn new(stops: &[NoteStop], (lo, hi): (i64, i64), rate: f64) -> Self {
        let mut plan = Self::default();
        let mut added = 0;
        // When the last voice is over.
        let mut quiet = 0.0f64;
        let mut wait = |plan: &mut Self, picture: usize, until: f64| {
            let now = (picture + added) as f64 / rate;
            let n = ((until - now) * rate - 1e-6).ceil().max(0.0) as usize;
            if n > 0 {
                plan.waits.push((picture, n));
                added += n;
            }
            now
        };
        for stop in stops.iter().filter(|s| (lo..=hi).contains(&s.at)) {
            let picture = (stop.at - lo) as usize;
            let now = wait(&mut plan, picture, 0.0);
            let mut until = now + stop.wait;
            for (voice, waits) in &stop.voices {
                // Two at once could not be understood.
                let from = now.max(quiet);
                quiet = from + voice.seconds;
                plan.said.push(Said {
                    from,
                    voice: voice.clone(),
                });
                if *waits {
                    until = until.max(quiet);
                }
            }
            wait(&mut plan, picture, until);
        }
        // Nobody is cut short at the end.
        if hi >= lo && !plan.said.is_empty() {
            wait(&mut plan, (hi - lo) as usize, quiet);
        }
        plan
    }

    /// How many pictures more the video has.
    pub fn added(&self) -> usize {
        self.waits.iter().map(|w| w.1).sum()
    }

    /// Which picture, counted without any waiting, is the `i`th of the video.
    pub fn picture(&self, i: usize) -> usize {
        let mut added = 0;
        for (at, n) in &self.waits {
            if i <= at + added {
                break;
            }
            if i <= at + added + n {
                return *at;
            }
            added += n;
        }
        i - added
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

    /// Each picture of a video, as pairs of a picture and how often it comes.
    fn pictures(plan: &NotePlan, count: usize) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        for i in 0..count + plan.added() {
            let p = plan.picture(i);
            match out.last_mut() {
                Some((last, n)) if *last == p => *n += 1,
                _ => out.push((p, 1)),
            }
        }
        assert!(out.iter().map(|o| o.0).eq(0..count), "all, in order");
        out.retain(|o| o.1 > 1);
        out
    }

    #[test]
    fn a_video_waits_for_what_is_written_and_said() {
        // Ten pictures a second, from frame 100 to 149.
        let plan = |notes: &[(i64, MomentNote)]| NotePlan::new(&stops(notes), (100, 149), 10.0);
        let from = |p: &NotePlan| p.said.iter().map(|s| s.from).collect::<Vec<_>>();

        let p = plan(&[(110, note("late", true, None))]);
        assert_eq!(pictures(&p, 50), [(10, 31)]);
        assert!(p.said.is_empty());

        // One voice while the video goes on, which the next one waits for.
        let p = plan(&[
            (100, note("", false, Some(2.0))),
            (110, note("", true, Some(1.5))),
            (140, note("", false, Some(0.5))),
        ]);
        assert_eq!(from(&p), [0.0, 2.0, 6.5]);
        assert_eq!(pictures(&p, 50), [(10, 26)]);

        // The last word is heard to its end.
        let p = plan(&[(145, note("", false, Some(2.0)))]);
        assert_eq!(pictures(&p, 50), [(49, 17)]);

        // Outside of what is exported there is nothing.
        let p = plan(&[(99, note("a", true, None)), (150, note("b", true, None))]);
        assert_eq!(p, NotePlan::default());
        // No picture at all.
        assert_eq!(NotePlan::new(&[], (0, -1), 25.0).added(), 0);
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
