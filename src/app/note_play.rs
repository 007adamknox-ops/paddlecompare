//! Notes while a video plays: it waits at those that say so, and those that
//! were spoken are heard. Where and for how long is for [`crate::model`] to
//! say, the same as in an exported video.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use slint::ComponentHandle;

use super::Controller;
use super::sound_ui::Owner;
use crate::model::{MomentNote, NoteStop, NoteVoice, note_stops, stops_on_way};

/// How often a video that waits looks whether it may go on.
pub(super) const LOOK_AGAIN: Duration = Duration::from_millis(15);

/// Something said, or still to be said.
struct Line {
    voice: NoteVoice,
    /// The video waits until it is over.
    waits: bool,
    /// Seconds into it to go on from.
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    from: f64,
    /// How often in a row it broke off.
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    tries: u32,
}

/// What goes on in one view.
#[derive(Default)]
pub(super) struct NotePlay {
    /// Since when the video waits.
    since: Option<Instant>,
    /// When what is drawn there was last brought up to date.
    drawn: Option<Instant>,
    /// The video waits until then, for what is written.
    until: Option<Instant>,
    /// What is being said, and then what is next.
    lines: VecDeque<Line>,
    #[cfg(feature = "ffmpeg")]
    heard: Option<crate::sound::spoken::Spoken>,
    /// The video is over, and only waits for the last word.
    over: bool,
    /// The frame at which playing was stopped.
    paused_at: Option<i64>,
}

impl NotePlay {
    /// Goes on with what is said. `false` when it was all said.
    #[cfg(feature = "ffmpeg")]
    fn speak(&mut self) -> bool {
        use crate::sound::spoken::{End, Spoken};
        /// As for a voice-over: another output is tried this often in a row,
        /// unless the voice was heard for so long, in seconds.
        const TRIES: u32 = 3;
        const LASTED: f64 = 2.0;
        while let Some(line) = self.lines.front_mut() {
            let end = self.heard.as_ref().map(|h| (h.position(), h.end()));
            match end {
                Some((_, None)) => return true,
                Some((at, Some(End::BrokeOff))) if at < line.voice.seconds => {
                    line.tries = if at - line.from < LASTED {
                        line.tries + 1
                    } else {
                        1
                    };
                    line.from = at;
                    if line.tries > TRIES {
                        self.lines.clear();
                    }
                }
                Some(_) => {
                    self.lines.pop_front();
                }
                None => {
                    let failed = |why: String| {
                        let _ = slint::invoke_from_event_loop(move || {
                            super::with_controller(|c| c.note_voice_failed(&why));
                        });
                    };
                    let (sound, seconds) = (line.voice.sound.clone(), line.voice.seconds);
                    self.heard = Some(Spoken::start(sound, line.from, seconds, failed));
                    return true;
                }
            }
            self.heard = None;
        }
        self.heard = None;
        false
    }

    #[cfg(not(feature = "ffmpeg"))]
    fn speak(&mut self) -> bool {
        self.lines.clear();
        false
    }

    /// Whether the video has to wait now.
    fn waits(&mut self, now: Instant) -> bool {
        self.until = self.until.filter(|until| now < *until);
        let speaks = self.speak();
        self.over &= speaks;
        let waits = self.until.is_some() || self.over || self.lines.iter().any(|l| l.waits);
        if !waits {
            self.since = None;
        }
        waits
    }

    /// The video came to this stop.
    fn stop_at(&mut self, stop: &NoteStop, now: Instant) {
        if stop.waits() {
            self.since = Some(now);
        }
        if stop.wait > 0.0 {
            self.until = Some(now + Duration::from_secs_f64(stop.wait));
        }
        for (voice, waits) in &stop.voices {
            // Played in a loop that is shorter, it is not said twice.
            if self.lines.iter().any(|l| l.voice == *voice) {
                continue;
            }
            self.lines.push_back(Line {
                voice: voice.clone(),
                waits: *waits,
                from: 0.0,
                tries: 0,
            });
        }
    }

    /// Falls silent, to go on from there.
    fn pause(&mut self, frame: i64) {
        self.until = None;
        self.paused_at = Some(frame);
        #[cfg(feature = "ffmpeg")]
        if let (Some(heard), Some(line)) = (self.heard.take(), self.lines.front_mut()) {
            line.from = heard.position().min(line.voice.seconds);
        }
    }
}

impl Controller {
    fn note_play(&self, owner: Owner) -> std::cell::RefMut<'_, NotePlay> {
        self.note_play[owner as usize].borrow_mut()
    }

    /// Whether something is being recorded: any sound would be heard in it.
    pub(super) fn microphone_on(&self) -> bool {
        self.voice_recording() || self.note_recording()
    }

    /// Where the video of a view waits or something is said.
    fn stops(&self, owner: Owner) -> Vec<NoteStop> {
        // The switch that hides notes there.
        let shown = self.ui.upgrade().is_some_and(|ui| match owner {
            Owner::Compare => ui.global::<crate::NotesBridge>().get_show(),
            Owner::Editor => ui.global::<crate::EditorBridge>().get_show_overlays(),
        });
        let seen = owner == Owner::Compare || self.current_tab() == 0;
        if !shown || !seen || self.microphone_on() {
            return Vec::new();
        }
        match owner {
            Owner::Compare => {
                let timing = self.compare_opts().timing;
                self.state.borrow().project.note_stops(timing)
            }
            Owner::Editor => {
                let st = self.state.borrow();
                let notes = st.editor.draft.moment_notes.iter();
                note_stops(notes.map(|n| (n.frame as i64, n)))
            }
        }
    }

    /// Playing begins at `frame`. What was being said when it was stopped
    /// there goes on, unless the user went there (`fresh`).
    pub(super) fn notes_start(&self, owner: Owner, frame: i64, fresh: bool) {
        let mut play = self.note_play(owner);
        if fresh || play.paused_at.is_some_and(|at| at != frame) {
            *play = NotePlay::default();
        }
        play.paused_at = None;
    }

    pub(super) fn notes_pause(&self, owner: Owner, frame: i64) {
        self.note_play(owner).pause(frame);
    }

    /// The user went somewhere else: nothing of it matters any more.
    pub(super) fn notes_stop(&self, owner: Owner) {
        *self.note_play(owner) = NotePlay::default();
    }

    /// Whether the video has to wait now. Asked at every step of playing.
    pub(super) fn notes_wait(&self, owner: Owner, now: Instant) -> bool {
        let waits = self.note_play(owner).waits(now);
        if waits {
            self.sound_stop(owner);
            self.draw_on(owner, now);
        }
        waits
    }

    /// While the video waits at a note, what is drawn in it goes on.
    fn draw_on(&self, owner: Owner, now: Instant) {
        /// Pictures a second are enough for a line.
        const EVERY: Duration = Duration::from_millis(33);
        let waited = {
            let mut play = self.note_play(owner);
            let due = play
                .drawn
                .is_none_or(|t| now.saturating_duration_since(t) >= EVERY);
            let Some(since) = play.since.filter(|_| due) else {
                return;
            };
            play.drawn = Some(now);
            now.saturating_duration_since(since).as_secs_f64()
        };
        // Once more when it is all there.
        let goes_on = |n: &MomentNote| n.freeze && n.is_drawing(waited - 0.1);
        match owner {
            Owner::Editor => {
                let drawing = {
                    let ed = &self.state.borrow().editor;
                    let mut notes = ed.draft.moment_notes.iter();
                    notes.any(|n| n.frame == ed.frame && goes_on(n))
                };
                if drawing {
                    self.refresh_editor_overlay();
                }
            }
            Owner::Compare => {
                let timing = self.compare_opts().timing;
                let drawing = {
                    let st = self.state.borrow();
                    let mut notes = st.project.compared_notes(timing).into_iter();
                    notes.any(|(at, _, n)| at == st.compare.master && goes_on(n))
                };
                if drawing {
                    self.refresh_compare_frame();
                }
            }
        }
    }

    /// For how many seconds the video has been waiting where it is. Once it is
    /// stopped there is all the time in the world.
    pub(super) fn notes_waited(&self, owner: Owner) -> f64 {
        let play = self.note_play(owner);
        if play.paused_at.is_some() {
            return f64::INFINITY;
        }
        play.since.map_or(0.0, |s| s.elapsed().as_secs_f64())
    }

    /// Playing forwards goes on from `from`, which was not played to yet if it
    /// is `fresh`, to `to`. Returns the frame at which it has to wait instead.
    pub(super) fn notes_on_way(
        &self,
        owner: Owner,
        (from, fresh): (i64, bool),
        to: i64,
        looped: Option<(i64, i64)>,
    ) -> Option<i64> {
        let stops = self.stops(owner);
        let now = Instant::now();
        let mut play = self.note_play(owner);
        let again = looped.filter(|_| to < from);
        for stop in stops_on_way(&stops, from - i64::from(fresh), to, again) {
            play.stop_at(stop, now);
            if stop.waits() {
                return Some(stop.at);
            }
        }
        None
    }

    /// The video is over. `true` if somebody is still speaking.
    pub(super) fn notes_speak_on(&self, owner: Owner) -> bool {
        let mut play = self.note_play(owner);
        play.over = !play.lines.is_empty();
        play.over
    }

    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub(super) fn notes_speaking(&self, owner: Owner) -> bool {
        !self.note_play(owner).lines.is_empty()
    }

    #[cfg(feature = "ffmpeg")]
    fn note_voice_failed(&self, why: &str) {
        for owner in [Owner::Editor, Owner::Compare] {
            let mut play = self.note_play(owner);
            play.lines.clear();
            play.heard = None;
        }
        self.set_error(format!("A voice note could not be played. {why}"));
    }
}
