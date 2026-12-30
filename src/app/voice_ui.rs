//! Voice-overs: recording, replaying and exporting spoken comments.
//!
//! While one is recorded the comparison works as always, and every change of
//! it is noted with the time in the recording. A replay is a project of its
//! own on screen (see [`Replayed`]): the user's is not touched, and is back as
//! soon as the replay ends.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::ComponentHandle;

use super::Controller;
use crate::model::{Project, TalkView};
use crate::voice::files;
use crate::{AppWindow, VoiceBridge};

/// What the comparison shows while a voice-over is replayed.
#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
pub(super) struct Replayed {
    /// The user's, with the layers of the recording.
    pub project: Project,
    pub view: TalkView,
    /// The picture is another one than a moment ago.
    pub moving: bool,
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    ui.global::<VoiceBridge>()
        .set_available(cfg!(feature = "ffmpeg"));
    #[cfg(feature = "ffmpeg")]
    ffmpeg::bind(ctrl, ui);
    let alone = !super::session::others_running(ctrl.recovery.borrow().as_ref());
    if let Some(data) = crate::dirs::data().filter(|_| alone) {
        files::tidy(&data);
    }
}

impl Controller {
    /// Puts the sound of the voice-overs and voice notes beside the project file about to be
    /// saved at `path`. The project and every step of undo know it there.
    pub(super) async fn bring_voices(&self, path: &Path) -> anyhow::Result<()> {
        let sounds = || -> Vec<PathBuf> { self.state.borrow().project.sounds().cloned().collect() };
        let project_no = self.project_no.get();
        loop {
            let here = sounds();
            if here.is_empty() {
                return Ok(());
            }
            let (from, to) = (here.clone(), path.to_path_buf());
            let (tx, rx) = futures_channel::oneshot::channel();
            std::thread::spawn(move || {
                let _ = tx.send(files::bring(&from, &to));
            });
            let brought = rx.await??;
            if self.project_no.get() != project_no {
                return Ok(());
            }
            // Once more if a recording was finished meanwhile: left where it
            // is, it would be tidied away some day.
            if brought.is_empty() && sounds() == here {
                return Ok(());
            }
            {
                let st = &mut *self.state.borrow_mut();
                // The clip open in the Clip Editor is a copy.
                let draft = st.editor.draft.note_sounds_mut();
                for v in st.project.sounds_mut().chain(draft) {
                    files::follow(&brought, v.sound);
                }
            }
            self.history.borrow_mut().voices_moved(&brought);
        }
    }
}

/// "1:05".
pub(super) fn length(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The recovered copy of a recording is as old as the last autosave; what was
/// said after that is in the sound file all the same.
pub(super) fn whole_voices(project: &mut Project) {
    #[cfg(feature = "ffmpeg")]
    for v in &mut project.voice_overs {
        v.seconds = v
            .seconds
            .max(crate::voice::length(&v.sound).unwrap_or_default());
    }
    #[cfg(not(feature = "ffmpeg"))]
    let _ = project;
}

#[cfg(feature = "ffmpeg")]
pub(super) use ffmpeg::{TOO_SHORT, Voice, meter};

/// Without FFmpeg there are no recordings: nothing to end or to take part in.
#[cfg(not(feature = "ffmpeg"))]
mod without {
    use crate::app::Controller;
    use crate::model::{Annotation, Project};

    impl Controller {
        pub(in crate::app) fn voice_recording(&self) -> bool {
            false
        }
        pub(in crate::app) fn end_voice(&self) {}
        pub(in crate::app) fn note_recording(&self) -> bool {
            false
        }
        pub(in crate::app) fn leave_note_voice(&self) {}
        pub(in crate::app) fn end_replay(&self) -> bool {
            false
        }
        pub(in crate::app) fn note_for_voice(&self) {}
        pub(in crate::app) fn voice_pen_down(&self) {}
        pub(in crate::app) fn voice_drew(&self, drawing: Annotation) -> Option<Annotation> {
            Some(drawing)
        }
        pub(in crate::app) fn voice_wipe(&self, _all: bool) -> bool {
            false
        }
        pub(in crate::app) fn add_voice_so_far(&self, _project: &mut Project) {}
        pub(in crate::app) fn refresh_voices(&self) {}
    }
}

#[cfg(feature = "ffmpeg")]
mod ffmpeg {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use slint::{ComponentHandle, SharedString, Timer, TimerMode};

    use super::{Replayed, length};
    use crate::app::compare::CompareOpts;
    use crate::app::convert::{model, same_rows};
    use crate::app::export_ui::{export_frame, export_path, file_stem};
    use crate::app::{Controller, with_controller};
    use crate::export::{ExportFrame, ExportJob, ExportKind};
    use crate::model::{Annotation, FrameRate, Project, TalkView, VoiceOver};
    use crate::sound::spoken::{End, Spoken};
    use crate::voice::{Recorder, files, microphone};
    use crate::{AppWindow, SettingsBridge, VoiceBridge, VoiceItem};

    /// How often the time and level are shown while recording.
    const SHOWN_EVERY: Duration = Duration::from_millis(50);
    /// How often a recording goes into the crash-recovery copy.
    const KEPT_EVERY: Duration = Duration::from_secs(10);
    /// Shorter than this it was a mistake, in seconds.
    pub const TOO_SHORT: f64 = 0.3;
    /// How often in a row a replay starts again on another sound output, and
    /// how long it has to play for that to have worked.
    const TRIES: u32 = 3;
    const LASTED: f64 = 2.0;

    #[derive(Default)]
    pub struct Voice {
        recording: RefCell<Option<Recording>>,
        replay: RefCell<Option<Replay>>,
        timer: Timer,
    }

    /// A voice-over being recorded.
    struct Recording {
        recorder: Recorder,
        /// What there is of it so far.
        talk: VoiceOver,
        /// When the pen went down for the drawing in progress.
        pen: f64,
        kept: Instant,
    }

    impl Recording {
        fn now(&self) -> f64 {
            self.recorder.clock().unwrap_or(0.0)
        }
    }

    /// A voice-over being replayed; what is on screen of it is [`Replayed`].
    struct Replay {
        /// Tells the last words of an earlier one from this one's.
        run: u64,
        talk: VoiceOver,
        voice: Spoken,
        /// Where the sound was started last, and how often in a row it has
        /// broken off since.
        from: f64,
        tries: u32,
        /// Where the comparison was before.
        master: i64,
    }

    pub fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
        let b = ui.global::<VoiceBridge>();
        on!(ctrl, b, on_record, |c| c.record_voice());
        on!(ctrl, b, on_stop, |c| c.end_voice());
        on!(ctrl, b, on_play, |c, id: i32| c.replay(id));
        on!(ctrl, b, on_rename, |c, id: i32, name: SharedString| c
            .rename_voice(id, name.trim()));
        on!(ctrl, b, on_remove, |c, id: i32| c.remove_voice(id));
        on!(ctrl, b, on_export_video, |c, id: i32, phone: bool| c
            .spawn(move |c| c.export_voice(id, phone)));
    }

    /// How far a level meter goes for a sound: loudness is heard in steps, not
    /// in proportion. From −60 dB on.
    pub fn meter(level: f32) -> f32 {
        (1.0 + 20.0 * level.max(1e-6).log10() / 60.0).clamp(0.0, 1.0)
    }

    /// "Voice-over 3", the first that is not taken.
    fn new_name(project: &Project) -> String {
        let all = &project.voice_overs;
        (all.len() + 1..)
            .map(|n| format!("Voice-over {n}"))
            .find(|name| all.iter().all(|v| v.name != *name))
            .unwrap_or_default()
    }

    /// What is on screen at one moment of a voice-over.
    pub struct Moment {
        pub view: TalkView,
        pub master: i64,
        /// The runs are over, or not on yet: the picture waits at their end.
        pub held: bool,
    }

    /// Gives `project` the layers and drawings that `talk` shows `at` seconds
    /// into it, and says what else there is to see.
    pub fn moment(project: &mut Project, talk: &VoiceOver, at: f64) -> Moment {
        let (layers, view) = talk.shown_at(at);
        if project.comparison != layers {
            project.comparison = layers.to_vec();
        }
        let (lo, hi) = project.comparison_range(view.timing());
        let master = project.master_fps().seconds_to_frame(talk.picture_at(at));
        let drawings = talk.drawings_at(at).map(|(d, done)| Annotation {
            shape: d.shape.part(done),
            clip: d.clip,
        });
        project.annotations = drawings.collect();
        let there = master.clamp(lo, hi);
        Moment {
            view: *view,
            master: there,
            held: there != master,
        }
    }

    impl Controller {
        // ── Recording ──────────────────────────────────────────────────────

        pub(in crate::app) fn voice_recording(&self) -> bool {
            self.voice.recording.borrow().is_some()
        }

        fn record_voice(self: &Rc<Self>) {
            self.end_replay();
            if self.voice_recording() {
                return;
            }
            // There is one microphone.
            if self.note_recording() {
                self.keep_open_note();
            }
            self.notes_stop(crate::app::sound_ui::Owner::Compare);
            self.notes_stop(crate::app::sound_ui::Owner::Editor);
            if self.state.borrow().project.comparison.is_empty() {
                self.set_status("Add at least one layer before recording");
                return;
            }
            let sound = match files::new_file() {
                Ok(path) => path,
                Err(e) => {
                    self.set_error(format!("The recording could not start: {e:#}"));
                    return;
                }
            };
            // The microphone would hear it.
            self.sound.borrow_mut().take();
            let mut talk = VoiceOver {
                id: 0,
                name: String::new(),
                sound: sound.clone(),
                relative_path: None,
                seconds: 0.0,
                layers: Vec::new(),
                view: TalkView::default(),
                changes: Vec::new(),
                picture: Vec::new(),
                drawings: Vec::new(),
                clips: Vec::new(),
                clip_gone: false,
            };
            {
                // What is drawn already is part of the picture. From here on
                // drawings are the recording's.
                let mut st = self.state.borrow_mut();
                let there = st.project.annotations.clone();
                for d in &there {
                    talk.drew(0.0, 0.0, d.clone());
                }
                st.compare.drawings = Some(there);
            }
            self.drop_unfinished_drawing();
            *self.voice.recording.borrow_mut() = Some(Recording {
                recorder: Recorder::start(microphone, sound),
                talk,
                pen: 0.0,
                kept: Instant::now(),
            });
            self.voice_timer(SHOWN_EVERY, Self::recording_step);
            self.with_ui(|ui| {
                let b = ui.global::<VoiceBridge>();
                b.set_recording(true);
                b.set_waiting(true);
            });
            self.recording_step();
            self.set_status("Recording: speak, play and draw. Stop when you are done");
        }

        fn voice_timer(self: &Rc<Self>, every: Duration, step: impl Fn(&Self) + 'static) {
            let weak = Rc::downgrade(self);
            self.voice.timer.start(TimerMode::Repeated, every, move || {
                if let Some(c) = weak.upgrade() {
                    step(&c);
                }
            });
        }

        /// Shows how the recording goes, and ends it if the microphone is gone.
        fn recording_step(&self) {
            self.note_for_voice();
            let ended = {
                let slot = self.voice.recording.borrow();
                let Some(r) = slot.as_ref() else { return };
                let clock = r.recorder.clock();
                self.with_ui(|ui| {
                    let b = ui.global::<VoiceBridge>();
                    b.set_waiting(clock.is_none());
                    b.set_time(length(clock.unwrap_or(0.0)).into());
                    b.set_level(meter(r.recorder.level()));
                    b.set_silent(r.recorder.is_silent());
                });
                r.recorder.ended()
            };
            if let Some(ended) = ended {
                self.keep_voice(Some(ended));
                return;
            }
            let wanted = self
                .ui
                .upgrade()
                .is_some_and(|ui| ui.global::<SettingsBridge>().get_autosave_minutes() > 0);
            let due = self.voice.recording.borrow_mut().as_mut().is_some_and(|r| {
                let due = wanted && r.kept.elapsed() > KEPT_EVERY;
                if due {
                    r.kept = Instant::now();
                }
                due
            });
            if due {
                self.autosave();
            }
        }

        /// Something may have changed on screen: notes it for the recording.
        pub(in crate::app) fn note_for_voice(&self) {
            if !self.voice_recording() {
                return;
            }
            let view = self.compare_opts().view();
            let speed = self.compare_speed();
            let mut slot = self.voice.recording.borrow_mut();
            // Before the first sound there is no time to note it for.
            let Some((r, at)) = slot.as_mut().and_then(|r| {
                let at = r.recorder.clock()?;
                Some((r, at))
            }) else {
                return;
            };
            let st = self.state.borrow();
            let frame = 1.0 / st.project.master_fps().as_f64().max(1.0);
            // The picture moves in frames, and the screen is not always in time.
            let slack = if speed == 0.0 {
                0.5 * frame
            } else {
                frame + (2.0 * frame).max(0.06) * speed.abs()
            };
            let time = st.project.master_fps().frame_to_seconds(st.compare.master);
            r.talk.shows(at, &st.project.comparison, view);
            r.talk.picture_is(at, time, speed, slack);
        }

        pub(in crate::app) fn voice_pen_down(&self) {
            if let Some(r) = self.voice.recording.borrow_mut().as_mut() {
                r.pen = r.now();
            }
        }

        /// Gives a finished drawing to the recording; back if there is none.
        pub(in crate::app) fn voice_drew(&self, drawing: Annotation) -> Option<Annotation> {
            {
                let mut slot = self.voice.recording.borrow_mut();
                let Some(r) = slot.as_mut() else {
                    return Some(drawing);
                };
                r.talk.drew(r.pen, r.now(), drawing);
            }
            self.show_spoken_drawings();
            None
        }

        /// Undo and Clear while recording. `false` if nothing is recorded.
        pub(in crate::app) fn voice_wipe(&self, all: bool) -> bool {
            {
                let mut slot = self.voice.recording.borrow_mut();
                let Some(r) = slot.as_mut() else { return false };
                let now = r.now();
                r.talk.wipe(now, all);
            }
            self.show_spoken_drawings();
            self.refresh_compare_frame();
            true
        }

        fn show_spoken_drawings(&self) {
            let drawn = {
                let slot = self.voice.recording.borrow();
                slot.as_ref().map(|r| r.talk.drawn())
            };
            self.state.borrow_mut().compare.drawings = drawn;
        }

        /// The recording as it is now, for the crash-recovery copy.
        pub(in crate::app) fn add_voice_so_far(&self, project: &mut Project) {
            let slot = self.voice.recording.borrow();
            if let Some((r, seconds)) = slot
                .as_ref()
                .and_then(|r| Some((r, r.recorder.clock()?)))
                .filter(|(_, s)| *s > TOO_SHORT)
            {
                let mut talk = r.talk.clone();
                talk.seconds = seconds;
                add(project, talk);
            }
        }

        /// Ends the recording and puts it into the project. `ended` if it has
        /// ended by itself.
        fn keep_voice(&self, ended: Option<crate::voice::Ended>) {
            self.note_for_voice();
            let Some(r) = self.voice.recording.borrow_mut().take() else {
                return;
            };
            self.voice.timer.stop();
            let Recording {
                recorder, mut talk, ..
            } = r;
            let ended = ended.unwrap_or_else(|| recorder.finish());
            self.with_ui(|ui| {
                let b = ui.global::<VoiceBridge>();
                b.set_recording(false);
                b.set_waiting(false);
                b.set_silent(false);
                b.set_level(0.0);
            });
            self.state.borrow_mut().compare.drawings = None;
            // Finished later it would be one of the comparison's own.
            self.drop_unfinished_drawing();
            if ended.seconds < TOO_SHORT {
                let _ = std::fs::remove_file(&talk.sound);
                match ended.why {
                    Some(why) => self.set_error(format!("Nothing was recorded. {why}")),
                    None => self.set_status("Nothing was recorded"),
                }
            } else {
                talk.seconds = ended.seconds;
                let name = add(&mut self.state.borrow_mut().project, talk);
                self.mark_dirty();
                self.set_status(format!("Recorded {name} ({})", length(ended.seconds)));
                if let Some(why) = ended.why {
                    self.set_error(format!("{why} What was said up to then is kept."));
                }
            }
            self.refresh_voices();
            self.refresh_compare_frame();
        }

        fn drop_unfinished_drawing(&self) {
            {
                let c = &mut self.state.borrow_mut().compare;
                c.tele_points.clear();
                c.tele_draft = None;
            }
            self.update_tele_hint();
        }

        /// Stops whatever goes on: a recording is kept, a replay is over.
        pub(in crate::app) fn end_voice(&self) {
            // That of a note stays in its field.
            self.finish_note_voice(None);
            self.keep_voice(None);
            self.end_replay();
        }

        // ── The list ───────────────────────────────────────────────────────

        pub(in crate::app) fn refresh_voices(&self) {
            let items: Vec<VoiceItem> = self
                .state
                .borrow()
                .project
                .voice_overs
                .iter()
                .map(|v| VoiceItem {
                    id: v.id as i32,
                    name: v.name.as_str().into(),
                    length: length(v.seconds).into(),
                })
                .collect();
            self.with_ui(|ui| {
                let b = ui.global::<VoiceBridge>();
                if !same_rows(&b.get_recordings(), &items) {
                    b.set_recordings(model(items));
                }
            });
        }

        fn voice_over(&self, id: i32) -> Option<VoiceOver> {
            let st = self.state.borrow();
            let all = &st.project.voice_overs;
            all.iter().find(|v| v.id as i32 == id).cloned()
        }

        fn rename_voice(&self, id: i32, name: &str) {
            {
                let mut st = self.state.borrow_mut();
                let mut all = st.project.voice_overs.iter_mut();
                let Some(v) = all.find(|v| v.id as i32 == id && v.name != name) else {
                    return;
                };
                if name.is_empty() {
                    drop(st);
                    // The field shows the name it still has.
                    self.with_ui(|ui| ui.global::<VoiceBridge>().set_recordings(model(vec![])));
                    self.refresh_voices();
                    return;
                }
                name.clone_into(&mut v.name);
            }
            self.mark_changed();
            self.refresh_voices();
        }

        fn remove_voice(&self, id: i32) {
            let Some(v) = self.voice_over(id) else { return };
            self.ask(
                &format!("Remove \"{}\"?", v.name),
                "The recording goes from the project with everything drawn in it. Undo brings it back.",
                "Remove",
                move |c| {
                    c.end_replay();
                    c.state
                        .borrow_mut()
                        .project
                        .voice_overs
                        .retain(|v| v.id as i32 != id);
                    c.mark_dirty();
                    c.refresh_voices();
                    c.set_status(format!("Removed {}", v.name));
                },
            );
        }

        /// The voice-over `id`, unless its sound is not there any more.
        pub(in crate::app) fn voice_to_hear(&self, id: i32) -> Option<VoiceOver> {
            let v = self.voice_over(id)?;
            if v.sound.is_file() {
                return Some(v);
            }
            self.set_error(format!(
                "The sound of {} is not where it was: {}",
                v.name,
                v.sound.display()
            ));
            None
        }

        async fn export_voice(self: Rc<Self>, id: i32, phone: bool) {
            if self.exporting() {
                self.set_status("An export is already running");
                return;
            }
            self.pause_compare();
            let Some(talk) = self.voice_to_hear(id) else {
                return;
            };
            // As it is now, whatever is done while the file window is open.
            let project = self.state.borrow().project.clone();
            let (opts, volumes) = (self.export_opts(), self.volumes());
            let name = file_stem(&talk.name);
            let (title, name) = if phone {
                ("Export voice-over for phones", format!("{name}-phone.mp4"))
            } else {
                ("Export voice-over", format!("{name}.mp4"))
            };
            let Some((path, unasked)) = export_path(title, ("MP4 video", "mp4"), &name).await
            else {
                return;
            };
            let kind = if phone {
                ExportKind::PhoneMp4(path)
            } else {
                ExportKind::Mp4(path)
            };
            let mut job = talk_job(kind, project, talk, opts);
            job.volumes = volumes;
            self.start_exports(vec![job], unasked).await;
        }

        // ── Replaying ──────────────────────────────────────────────────────

        fn replay(self: &Rc<Self>, id: i32) {
            self.keep_open_note();
            if self.voice_recording() {
                return;
            }
            // Playing, or an earlier replay.
            self.pause_compare();
            let Some(talk) = self.voice_to_hear(id) else {
                return;
            };
            // Sound of another view.
            self.sound.borrow_mut().take();
            let run = self.next_run();
            let voice = start(run, talk.sound.clone(), 0.0, talk.seconds);
            {
                let mut st = self.state.borrow_mut();
                let mut project = st.project.clone();
                project.mark_as_spoken(&talk);
                let first = moment(&mut project, &talk, 0.0);
                let master = st.compare.master;
                st.compare.replay = Some(Replayed {
                    project,
                    view: first.view,
                    moving: false,
                });
                st.compare.master = first.master;
                *self.voice.replay.borrow_mut() = Some(Replay {
                    run,
                    talk: talk.clone(),
                    voice,
                    from: 0.0,
                    tries: 0,
                    master,
                });
            }
            self.drop_unfinished_drawing();
            self.with_ui(|ui| {
                let b = ui.global::<VoiceBridge>();
                b.set_playing(id);
                b.set_title(talk.name.as_str().into());
                b.set_time(times(0.0, talk.seconds));
            });
            self.voice_timer(Duration::from_millis(10), Self::replay_step);
            self.refresh_compare_structure();
            self.refresh_compare_frame();
            self.set_status(if talk.clip_gone {
                format!(
                    "Playing {}, without a clip that is no longer in the project",
                    talk.name
                )
            } else {
                format!("Playing {}", talk.name)
            });
        }

        /// Shows what belongs to the word being heard.
        fn replay_step(&self) {
            let mut slot = self.voice.replay.borrow_mut();
            let Some(r) = slot.as_mut() else { return };
            let at = r.voice.position().min(r.talk.seconds);
            match r.voice.end() {
                None => {}
                Some(End::BrokeOff) if at < r.talk.seconds => {
                    // Headphones were plugged in or taken out: on, from here,
                    // on the output there is now.
                    r.tries = if at - r.from < LASTED { r.tries + 1 } else { 1 };
                    if r.tries > TRIES {
                        let run = r.run;
                        drop(slot);
                        self.replay_failed(run, "The sound output keeps stopping.");
                        return;
                    }
                    r.from = at;
                    r.voice = start(r.run, r.talk.sound.clone(), at, r.talk.seconds);
                }
                Some(_) => {
                    drop(slot);
                    self.end_replay();
                    return;
                }
            }
            let (moved, changed) = {
                let mut st = self.state.borrow_mut();
                let c = &mut st.compare;
                let Some(shown) = c.replay.as_mut() else {
                    return;
                };
                let layers = shown.project.comparison.clone();
                let drawings = std::mem::take(&mut shown.project.annotations);
                let now = moment(&mut shown.project, &r.talk, at);
                let changed = now.view != shown.view || layers != shown.project.comparison;
                shown.moving = changed || c.master != now.master;
                shown.view = now.view;
                c.master = now.master;
                let moved = shown.moving || drawings != shown.project.annotations;
                (moved, changed)
            };
            let time = times(at, r.talk.seconds);
            drop(slot);
            self.with_ui(|ui| ui.global::<VoiceBridge>().set_time(time));
            if changed {
                self.refresh_compare_structure();
            }
            if moved {
                self.refresh_compare_frame();
            }
        }

        fn replay_failed(&self, run: u64, why: &str) {
            let ours = |r: &Replay| r.run == run;
            if self.voice.replay.borrow().as_ref().is_some_and(ours) {
                self.end_replay();
                self.set_error(format!("The recording could not be played. {why}"));
            }
        }

        /// Brings the comparison back as it was before the replay. `false` if
        /// there is none.
        pub(in crate::app) fn end_replay(&self) -> bool {
            let Some(r) = self.voice.replay.borrow_mut().take() else {
                return false;
            };
            self.voice.timer.stop();
            {
                let mut st = self.state.borrow_mut();
                st.compare.replay = None;
                st.compare.master = r.master;
            }
            self.with_ui(|ui| ui.global::<VoiceBridge>().set_playing(-1));
            self.show_waiting_step();
            self.refresh_compare_structure();
            self.refresh_compare_frame();
            self.set_status(format!("{} ended", r.talk.name));
            true
        }
    }

    /// A job writing `talk` as a video.
    fn talk_job(
        kind: ExportKind,
        mut project: Project,
        talk: VoiceOver,
        opts: CompareOpts,
    ) -> ExportJob {
        let mut sources = project.source_paths();
        sources.push(talk.sound.clone());
        project.mark_as_spoken(&talk);
        moment(&mut project, &talk, 0.0);
        let mut fps = project.master_fps().standardize();
        // More pictures than a screen shows would only make the file bigger.
        while fps.as_f64() > 60.5 {
            fps = FrameRate::new(fps.num, fps.den * 2).standardize();
        }
        let rate = fps.as_f64().max(1.0);
        let views = std::iter::once(&talk.view).chain(talk.changes.iter().map(|c| &c.view));
        ExportJob {
            kind,
            output: opts.output,
            sources,
            count: (talk.seconds * rate).ceil() as usize,
            fps,
            ghost_reach: views
                .filter_map(|v| v.ghosts)
                .map(|(count, spacing)| u64::from(count) * u64::from(spacing))
                .max()
                .unwrap_or(0),
            volumes: Default::default(),
            voice: Some(talk.sound.clone()),
            said: Vec::new(),
            // Only ever asked by the one export thread.
            frame: {
                let stage = RefCell::new(project);
                Box::new(move |i| talk_frame(&mut stage.borrow_mut(), &talk, i as f64 / rate, opts))
            },
        }
    }

    fn talk_frame(
        project: &mut Project,
        talk: &VoiceOver,
        at: f64,
        opts: CompareOpts,
    ) -> ExportFrame {
        let now = moment(project, talk, at);
        let mut opts = opts.with_view(&now.view);
        if let Some(solid) = &mut opts.solid {
            // Nothing is learned in the background here.
            solid.wait = true;
        }
        if let Some(banks) = &mut opts.banks {
            banks.wait = true;
        }
        let heard = || {
            let layer = project.comparison.first()?;
            let video = project.clip_source(project.clip(layer.clip_id)?)?;
            let sample = project
                .layer_sample(layer, now.master, opts.timing)
                .filter(|s| !s.held && s.paused_remaining.is_none())?;
            let time = video.fps.frame_to_seconds(sample.frame as i64);
            Some((video.file_path.clone(), time))
        };
        let runs = talk.speed_at(at) == 1.0 && !now.held;
        let heard = runs.then(heard).flatten();
        ExportFrame {
            heard,
            ..export_frame(project, now.master, &opts)
        }
    }

    /// Adds a finished recording to `project`; returns what it is called.
    fn add(project: &mut Project, mut talk: VoiceOver) -> String {
        talk.id = project.alloc_id();
        talk.name = new_name(project);
        talk.keep_marks(project);
        let name = talk.name.clone();
        project.voice_overs.push(talk);
        name
    }

    /// "0:12 / 1:03".
    fn times(at: f64, all: f64) -> SharedString {
        format!("{} / {}", length(at), length(all)).into()
    }

    fn start(run: u64, sound: PathBuf, from: f64, seconds: f64) -> Spoken {
        Spoken::start(sound, from, seconds, move |why| {
            let _ = slint::invoke_from_event_loop(move || {
                with_controller(|c| c.replay_failed(run, &why))
            });
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_meter_shows_quiet_voices_too() {
            assert_eq!(meter(0.0), 0.0);
            assert_eq!(meter(1.0), 1.0);
            assert!((meter(0.1) - 0.667).abs() < 0.01);
            assert!(meter(0.003) > 0.1);
        }

        /// A run of four seconds with its sync point after one, and a
        /// recording in which it plays from there on.
        fn a_talk(fps: FrameRate) -> (Project, VoiceOver) {
            let mut p = Project::new();
            let second = fps.as_f64().round() as u64;
            let source = p.add_source(crate::model::SourceVideo {
                id: crate::model::SourceId(0),
                file_path: "/v/run.mp4".into(),
                display_name: "run.mp4".into(),
                total_frames: 4 * second,
                fps,
                width: 640,
                height: 360,
                rotation: 0,
                lens: None,
                relative_path: None,
            });
            let mut c = crate::model::ClipCut::new(p.new_clip_id(), source);
            (c.out_frame, c.sync_frame) = (4 * second - 1, second);
            p.comparison
                .push(crate::model::ComparisonLayer::new(c.id, 1.0));
            p.upsert_clip(c);
            let mut talk = crate::model::coaching::tests::empty();
            talk.layers = p.comparison.clone();
            talk.picture_is(0.0, 0.0, 1.0, 0.0);
            talk.seconds = 10.0;
            add(&mut p, talk);
            let talk = p.voice_overs[0].clone();
            (p, talk)
        }

        fn as_video(p: &Project, talk: VoiceOver) -> ExportJob {
            let kind = ExportKind::Mp4("/v/talk.mp4".into());
            talk_job(kind, p.clone(), talk, CompareOpts::default())
        }

        #[test]
        fn a_video_has_no_more_pictures_than_a_screen_shows() {
            for (from, to) in [
                ((25, 1), (25, 1)),
                ((60, 1), (60, 1)),
                ((100, 1), (50, 1)),
                ((120000, 1001), (60000, 1001)),
                ((240, 1), (60, 1)),
            ] {
                let (p, talk) = a_talk(FrameRate::new(from.0, from.1));
                let job = as_video(&p, talk);
                assert_eq!(job.fps, FrameRate::new(to.0, to.1), "{from:?}");
                let seconds = job.count as f64 / job.fps.as_f64();
                assert!((10.0..10.1).contains(&seconds), "{from:?}: {seconds}");
                // The picture still runs at its own speed.
                let two = (2.0 * job.fps.as_f64()).round() as usize;
                let frame = (job.frame)(two).spec.layers[0].frame as f64;
                let time = frame / p.sources[0].fps.as_f64();
                assert!((time - 3.0).abs() < 0.03, "{from:?}: {time}");
            }
        }

        #[test]
        fn the_video_is_silent_once_the_run_is_over() {
            let (p, talk) = a_talk(FrameRate::new(25, 1));
            let job = as_video(&p, talk);
            let heard = |at: f64| (job.frame)((at * 25.0) as usize).heard.map(|h| h.1);
            assert_eq!(heard(0.0), Some(1.0));
            assert_eq!(heard(2.0), Some(3.0));
            for at in [3.0, 5.0, 9.0] {
                assert_eq!(heard(at), None, "{at}");
            }
        }

        /// The clip's marks are moved after the recording was made.
        #[test]
        fn a_video_shows_the_pictures_that_were_spoken_about() {
            let (mut p, talk) = a_talk(FrameRate::new(25, 1));
            let frame = |p: &Project| (as_video(p, talk.clone()).frame)(25).spec.layers[0].frame;
            assert_eq!(frame(&p), 50);
            let c = &mut p.clips[0];
            (c.in_frame, c.out_frame, c.sync_frame) = (60, 80, 70);
            assert_eq!(frame(&p), 50);
        }

        #[test]
        fn times_are_told_in_minutes() {
            assert_eq!(length(0.4), "0:00");
            assert_eq!(times(65.9, 600.0), "1:05 / 10:00");
        }
    }
}
