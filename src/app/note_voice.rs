//! Speaking a note instead of writing it: recording a voice for the note in
//! the open field, and hearing it there.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Timer, TimerMode};

use super::voice_ui::{TOO_SHORT, length, meter};
use super::{Controller, with_controller};
use crate::model::NoteVoice;
use crate::sound::spoken::Spoken;
use crate::voice::{Ended, Recorder, files, microphone};
use crate::{AppWindow, NotesBridge};

const SHOWN_EVERY: Duration = Duration::from_millis(50);

#[derive(Default)]
pub struct NoteMic {
    recording: RefCell<Option<(Recorder, PathBuf)>>,
    listening: RefCell<Option<Spoken>>,
    timer: Timer,
}

pub fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let b = ui.global::<NotesBridge>();
    on!(ctrl, b, on_record, |c| c.record_note());
    on!(ctrl, b, on_stop_recording, |c| {
        c.finish_note_voice(None);
        c.focus_note();
    });
    on!(ctrl, b, on_listen, |c| c.listen_to_note());
    on!(ctrl, b, on_remove_voice, |c| {
        c.stop_listening();
        c.set_written_voice(None);
        c.focus_note();
    });
}

impl Controller {
    pub(super) fn note_recording(&self) -> bool {
        self.note_mic.recording.borrow().is_some()
    }

    fn record_note(self: &Rc<Self>) {
        if self.note_recording() || !self.is_writing(None) {
            return;
        }
        if self.voice_recording() {
            self.set_status("A voice-over is being recorded: stop it first");
            return;
        }
        self.stop_listening();
        // The microphone would hear it.
        self.pause_compare();
        self.stop_editor_playback();
        let sound = match files::new_file() {
            Ok(path) => path,
            Err(e) => {
                self.set_error(format!("The recording could not start: {e:#}"));
                return;
            }
        };
        let recorder = Recorder::start(microphone, sound.clone());
        *self.note_mic.recording.borrow_mut() = Some((recorder, sound));
        self.with_ui(|ui| {
            let b = ui.global::<NotesBridge>();
            b.set_recording(true);
            b.set_waiting(true);
        });
        self.note_mic_timer(Self::note_recording_step);
        self.set_status("Speak your note. Stop when you are done");
    }

    fn note_mic_timer(self: &Rc<Self>, step: fn(&Self)) {
        let weak = Rc::downgrade(self);
        self.note_mic
            .timer
            .start(TimerMode::Repeated, SHOWN_EVERY, move || {
                if let Some(c) = weak.upgrade() {
                    step(&c);
                }
            });
    }

    fn note_recording_step(&self) {
        let (clock, ended) = {
            let slot = self.note_mic.recording.borrow();
            let Some((r, _)) = slot.as_ref() else { return };
            let clock = r.clock();
            self.with_ui(|ui| {
                let b = ui.global::<NotesBridge>();
                b.set_waiting(clock.is_none());
                b.set_clock(length(clock.unwrap_or(0.0)).into());
                b.set_level(meter(r.level()));
                b.set_silent(r.is_silent());
            });
            (clock, r.ended())
        };
        if ended.is_some() {
            self.finish_note_voice(ended);
        } else if clock.is_some_and(|s| s >= NoteVoice::LONGEST) {
            self.finish_note_voice(None);
            self.set_status("A voice note can be five minutes long. Record a voice-over for more");
        }
    }

    /// Ends the recording, if there is one, and gives it to the note in the
    /// open field. `ended` if it has ended by itself.
    pub(super) fn finish_note_voice(&self, ended: Option<Ended>) {
        let Some((recorder, sound)) = self.note_mic.recording.borrow_mut().take() else {
            return;
        };
        self.note_mic.timer.stop();
        let ended = ended.unwrap_or_else(|| recorder.finish());
        self.with_ui(|ui| {
            let b = ui.global::<NotesBridge>();
            b.set_recording(false);
            b.set_waiting(false);
            b.set_silent(false);
            b.set_level(0.0);
        });
        if ended.seconds < TOO_SHORT {
            let _ = std::fs::remove_file(&sound);
            match ended.why {
                Some(why) => self.set_error(format!("Nothing was recorded. {why}")),
                None => self.set_status("Nothing was recorded"),
            }
            return;
        }
        self.set_written_voice(Some(NoteVoice {
            sound,
            relative_path: None,
            seconds: ended.seconds.min(NoteVoice::LONGEST),
        }));
        self.set_status(format!("Recorded {}", length(ended.seconds)));
        if let Some(why) = ended.why {
            self.set_error(format!("{why} What was said up to then is kept."));
        }
    }

    /// Ends everything that goes on in the field.
    pub(super) fn leave_note_voice(&self) {
        self.finish_note_voice(None);
        self.stop_listening();
    }

    fn stop_listening(&self) {
        if self.note_mic.listening.borrow_mut().take().is_some() {
            self.note_mic.timer.stop();
            self.with_ui(|ui| ui.global::<NotesBridge>().set_listening(false));
        }
    }

    /// Plays the voice of the note in the open field, or stops it.
    fn listen_to_note(self: &Rc<Self>) {
        if self.note_mic.listening.borrow().is_some() {
            self.stop_listening();
            return;
        }
        let voice = self.writing.borrow().as_ref().and_then(|w| w.voice.clone());
        let Some(voice) = voice.filter(|_| !self.microphone_on()) else {
            return;
        };
        if !voice.sound.is_file() {
            self.set_error(format!(
                "The sound of this note is not where it was: {}",
                voice.sound.display()
            ));
            return;
        }
        self.pause_compare();
        self.stop_editor_playback();
        let failed = |why: String| {
            let _ = slint::invoke_from_event_loop(move || {
                with_controller(|c| {
                    c.stop_listening();
                    c.set_error(format!("The recording could not be played. {why}"));
                });
            });
        };
        let heard = Spoken::start(voice.sound, 0.0, voice.seconds, failed);
        *self.note_mic.listening.borrow_mut() = Some(heard);
        self.with_ui(|ui| ui.global::<NotesBridge>().set_listening(true));
        self.note_mic_timer(|c| {
            let over = |h: &Spoken| h.end().is_some();
            if c.note_mic.listening.borrow().as_ref().is_some_and(over) {
                c.stop_listening();
            }
        });
    }
}
