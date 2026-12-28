//! Moving through the source video: seek, step, scrub and the J / K / L shuttle.

use std::time::Instant;

use super::*;
use crate::app::clock::{PlayClock, Strain, advance, passes};
use crate::app::note_play::LOOK_AGAIN;
use crate::app::sound_ui::Owner;
use crate::app::speed_ui::frame_time;

impl Controller {
    pub(in crate::app) fn seek_editor(&self, frame: i64) {
        self.notes_stop(Owner::Editor);
        self.show_editor_frame(frame, false);
    }

    /// `rolling`: the video got there by playing.
    fn show_editor_frame(&self, frame: i64, rolling: bool) {
        {
            let mut st = self.state.borrow_mut();
            let Some(last) = st
                .editor
                .active
                .and_then(|id| st.project.source(id))
                .map(|s| s.last_frame())
            else {
                return;
            };
            st.editor.frame = frame.clamp(0, last as i64) as u64;
            st.editor.rolling = rolling;
        }
        self.refresh_editor();
        self.request_editor_frame();
    }

    pub(in crate::app) fn step_editor(&self, delta: i64) {
        let current = self.state.borrow().editor.frame as i64;
        self.seek_editor(current + delta);
    }

    pub(super) fn scrub_editor(&self, pos: f32) {
        let last = {
            let st = self.state.borrow();
            st.editor
                .active
                .and_then(|id| st.project.source(id))
                .map_or(0, |s| s.last_frame())
        };
        self.seek_editor((f64::from(pos) * last as f64).round() as i64);
    }

    pub(in crate::app) fn stop_editor_playback(&self) {
        self.editor_timer.stop();
        self.sound_stop(Owner::Editor);
        let was = std::mem::take(&mut self.state.borrow_mut().editor.shuttle);
        if was != 0 {
            let frame = self.state.borrow().editor.frame;
            self.notes_pause(Owner::Editor, frame as i64);
        }
        self.with_ui(|ui| ui.global::<EditorBridge>().set_playing(false));
    }

    /// Keeps the video's sound with the picture while playing forwards at
    /// normal speed with the editor on screen.
    #[cfg(feature = "ffmpeg")]
    fn editor_sound(&self) {
        use crate::sound::{Plan, spans};
        let pace = self.pace_of(Owner::Editor);
        let real = self.speed_here_of(Owner::Editor) == 1.0;
        let looped = self.editor_loop();
        let on_screen = self.current_tab() == 0;
        let st = self.state.borrow();
        let Some(video) = st
            .editor
            .active
            .and_then(|id| st.project.source(id))
            .filter(|_| on_screen && real && st.editor.shuttle == 1)
        else {
            drop(st);
            self.sound_stop(Owner::Editor);
            return;
        };
        let (fps, at) = (video.fps.as_f64().max(1.0), st.editor.frame);
        self.sound_step(
            Owner::Editor,
            &video.file_path,
            Some(at as f64 / fps),
            || {
                let end = looped.map_or(video.last_frame() as i64, |l| l.1);
                // Up to where the picture gets slower or faster.
                let turn = pace.turn(at as i64, false);
                let end = turn.map_or(end, |t| end.min(t - 1)).max(0) as u64;
                Plan {
                    path: video.file_path.clone(),
                    lead: spans((at..=end).map(Some), fps),
                    repeat: looped
                        .filter(|(a, b)| pace.is_even(*a, *b))
                        .map(|(a, b)| spans((a as u64..=b as u64).map(Some), fps))
                        .unwrap_or_default(),
                }
            },
        );
    }

    #[cfg(not(feature = "ffmpeg"))]
    fn editor_sound(&self) {}

    /// Frames looped playback repeats: In to Out, or the whole video while
    /// they are not set. `None` when looping is off.
    fn editor_loop(&self) -> Option<(i64, i64)> {
        let on = self
            .ui
            .upgrade()
            .is_some_and(|ui| ui.global::<EditorBridge>().get_loop_enabled());
        let st = self.state.borrow();
        let last = st.project.source(st.editor.active?)?.last_frame();
        let (lo, hi) = (
            st.editor.mark_in.unwrap_or(0),
            st.editor.mark_out.unwrap_or(last),
        );
        on.then_some((lo as i64, hi.min(last) as i64))
    }

    /// J/K/L shuttle: `shuttle` frames per source frame period, against a real
    /// clock, so a busy window skips frames instead of playing slowly.
    pub(super) fn set_editor_shuttle(self: &Rc<Self>, shuttle: i32) {
        let fps = {
            let mut st = self.state.borrow_mut();
            let Some(fps) = st
                .editor
                .active
                .and_then(|id| st.project.source(id))
                .map(|s| s.fps)
            else {
                return;
            };
            if shuttle != 0 {
                let ed = &mut st.editor;
                ed.shuttle = shuttle;
                let fresh = shuttle != 1 || !ed.rolling;
                self.notes_start(Owner::Editor, ed.frame as i64, fresh);
            }
            fps
        };
        if shuttle == 0 {
            self.stop_editor_playback();
            self.refresh_editor();
            return;
        }
        let fps = fps.as_f64();
        let mut speed = self.speed_here_of(Owner::Editor);
        let mut interval = frame_time(fps, speed);
        let weak = Rc::downgrade(self);
        let mut clock = PlayClock::new(Instant::now(), interval);
        let mut strain = Strain::default();
        self.editor_timer
            .start(TimerMode::Repeated, interval, move || {
                let Some(c) = weak.upgrade() else { return };
                let now = Instant::now();
                if c.notes_wait(Owner::Editor, now) {
                    clock = PlayClock::new(now, interval);
                    c.editor_timer.set_interval(LOOK_AGAIN.min(interval));
                    return;
                }
                let due = clock.frames_due(now);
                c.editor_timer.set_interval(clock.wait(now));
                if due == 0 {
                    return;
                }
                // Faster than it was filmed, pictures may be left out.
                if speed <= 1.0 && strain.tick(now, due, c.engine.is_behind()) {
                    let video = {
                        let st = c.state.borrow();
                        let source = st.editor.active.and_then(|id| st.project.source(id));
                        source.map(|s| s.file_path.clone())
                    };
                    c.ease_playback(video.as_slice());
                }
                let (frame, fresh, last, step) = {
                    let st = c.state.borrow();
                    let last = st
                        .editor
                        .active
                        .and_then(|id| st.project.source(id))
                        .map_or(0, |s| s.last_frame());
                    (
                        st.editor.frame as i64,
                        !st.editor.rolling,
                        last as i64,
                        i64::from(st.editor.shuttle),
                    )
                };
                let looped = c.editor_loop();
                let (mut next, mut ended) = advance(frame, due * step, (0, last), looped);
                // Where another speed begins, none of it is skipped.
                let turn = c.pace_of(Owner::Editor).turn(frame, step < 0);
                if let Some(turn) = turn.filter(|t| passes(frame, next, *t, looped)) {
                    (next, ended) = (turn, false);
                }
                if step == 1 {
                    let stop = c.notes_on_way(Owner::Editor, (frame, fresh), next, looped);
                    if let Some(at) = stop {
                        (next, ended) = (at, false);
                    }
                    ended = ended && !c.notes_speak_on(Owner::Editor);
                }
                if ended {
                    c.stop_editor_playback();
                }
                c.show_editor_frame(next, true);
                let here = c.speed_here_of(Owner::Editor);
                if here != speed {
                    (speed, interval) = (here, frame_time(fps, here));
                    clock = PlayClock::new(now, interval);
                    c.editor_timer.set_interval(interval);
                }
                c.editor_sound();
            });
        self.refresh_editor();
        self.editor_sound();
    }
}
