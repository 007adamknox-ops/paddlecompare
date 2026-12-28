//! Moving through the comparison: seek, step, play and the J / K / L shuttle.

use std::time::Instant;

use super::*;
use crate::app::clock::{PlayClock, Strain, advance, passes};
use crate::app::note_play::LOOK_AGAIN;
use crate::app::speed_ui::frame_time;

const SPEEDS: [f64; 4] = [0.1, 0.25, 0.5, 1.0];

impl Controller {
    // Transport entry points shared by the compare tab, theatre mode and the
    // pop-out viewer.
    pub(in crate::app) fn compare_scrub(&self, p: f32) {
        if self.end_replay() {
            return;
        }
        let (lo, hi) = self.compare_range();
        self.seek_master(lo + (f64::from(p) * (hi - lo) as f64).round() as i64);
    }

    pub(in crate::app) fn compare_step(&self, d: i32) {
        if self.end_replay() {
            return;
        }
        self.pause_compare();
        let master = self.state.borrow().compare.master;
        self.seek_master(master + i64::from(d));
    }

    pub(in crate::app) fn compare_toggle_play(self: &Rc<Self>) {
        if self.end_replay() {
            return;
        }
        let next = if self.state.borrow().compare.shuttle != 0 {
            0
        } else {
            1
        };
        self.set_compare_shuttle(next);
    }

    pub(in crate::app) fn compare_shuttle_key(self: &Rc<Self>, k: i32) {
        if self.end_replay() {
            return;
        }
        let next = next_shuttle(self.state.borrow().compare.shuttle, k);
        self.set_compare_shuttle(next);
    }

    pub(in crate::app) fn compare_range(&self) -> (i64, i64) {
        let timing = self.compare_opts().timing;
        self.state.borrow().shown().comparison_range(timing)
    }

    /// The speed chosen for playback.
    pub(in crate::app) fn chosen_speed(&self) -> f64 {
        let index = self
            .ui
            .upgrade()
            .map_or(3, |ui| ui.global::<CompareBridge>().get_speed_index());
        row(index)
            .and_then(|i| SPEEDS.get(i))
            .copied()
            .unwrap_or(1.0)
    }

    /// How fast the picture runs now: seconds of the comparison per second,
    /// negative backwards and 0 when it is held.
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub(in crate::app) fn compare_speed(&self) -> f64 {
        let shuttle = f64::from(self.state.borrow().compare.shuttle);
        if shuttle == 0.0 {
            return 0.0;
        }
        shuttle * self.speed_here_of(Owner::Compare)
    }

    pub(in crate::app) fn seek_master(&self, frame: i64) {
        self.end_replay();
        let (lo, hi) = self.compare_range();
        {
            let mut st = self.state.borrow_mut();
            st.compare.master = frame.clamp(lo, hi);
            st.compare.played_to = None;
        }
        self.notes_stop(Owner::Compare);
        self.refresh_compare_frame();
    }

    pub(in crate::app) fn pause_compare(&self) {
        self.end_replay();
        self.compare_timer.stop();
        self.sound_stop(Owner::Compare);
        self.show_waiting_step();
        let was = std::mem::take(&mut self.state.borrow_mut().compare.shuttle);
        if was != 0 {
            let master = self.state.borrow().compare.master;
            self.notes_pause(Owner::Compare, master);
        }
        self.with_ui(|ui| ui.global::<CompareBridge>().set_playing(false));
        self.note_for_voice();
    }

    /// Playback / J-K-L shuttle at the chosen speed, against a real clock: a
    /// busy window or slow decoding skips frames, never slows the race clock.
    pub(super) fn set_compare_shuttle(self: &Rc<Self>, shuttle: i32) {
        if shuttle == 0 || self.state.borrow().project.comparison.is_empty() {
            self.pause_compare();
            return;
        }
        let (lo, hi) = self.compare_range();
        let looping = self.loop_section();
        if looping.is_none() {
            let mut st = self.state.borrow_mut();
            // Restart from the opposite end if parked at the end of travel.
            if shuttle > 0 && st.compare.master >= hi {
                st.compare.master = lo;
            } else if shuttle < 0 && st.compare.master <= lo {
                st.compare.master = hi;
            }
        }
        {
            let mut st = self.state.borrow_mut();
            let c = &mut st.compare;
            c.shuttle = shuttle;
            let fresh = shuttle != 1 || c.played_to != Some(c.master);
            self.notes_start(Owner::Compare, c.master, fresh);
        }
        let fps = self.state.borrow().project.master_fps().as_f64();
        let mut speed = self.speed_here_of(Owner::Compare);
        let mut interval = frame_time(fps, speed);

        let weak = Rc::downgrade(self);
        let mut clock = PlayClock::new(Instant::now(), interval);
        let mut strain = Strain::default();
        self.compare_timer
            .start(TimerMode::Repeated, interval, move || {
                let Some(c) = weak.upgrade() else { return };
                let now = Instant::now();
                if c.notes_wait(Owner::Compare, now) {
                    // Whatever time that takes, no picture is due.
                    clock = PlayClock::new(now, interval);
                    c.compare_timer.set_interval(LOOK_AGAIN.min(interval));
                    return;
                }
                let due = clock.frames_due(now);
                c.compare_timer.set_interval(clock.wait(now));
                if due == 0 {
                    return;
                }
                // Faster than it was filmed, pictures may be left out.
                if speed <= 1.0 && strain.tick(now, due, c.engine.is_behind()) {
                    c.ease_playback(&c.compared_videos());
                }
                let (range, section) = (c.compare_range(), c.loop_section());
                let (master, shuttle, fresh) = {
                    let c = &c.state.borrow().compare;
                    (c.master, c.shuttle, c.played_to != Some(c.master))
                };
                let (mut next, mut at_end) =
                    advance(master, due * i64::from(shuttle), range, section);
                // Where another speed begins, none of it is skipped.
                let turn = c.pace_of(Owner::Compare).turn(master, shuttle < 0);
                if let Some(turn) = turn.filter(|t| passes(master, next, *t, section)) {
                    (next, at_end) = (turn, false);
                }
                if shuttle == 1 {
                    let stop = c.notes_on_way(Owner::Compare, (master, fresh), next, section);
                    if let Some(at) = stop {
                        (next, at_end) = (at, false);
                    }
                    at_end = at_end && !c.notes_speak_on(Owner::Compare);
                }
                {
                    let c = &mut c.state.borrow_mut().compare;
                    c.master = next;
                    c.played_to = Some(next);
                }
                if at_end {
                    c.pause_compare();
                }
                let here = c.speed_here_of(Owner::Compare);
                if here != speed {
                    (speed, interval) = (here, frame_time(fps, here));
                    clock = PlayClock::new(now, interval);
                    c.compare_timer.set_interval(interval);
                }
                c.refresh_compare_frame();
                c.compare_sound();
            });
        self.with_ui(|ui| ui.global::<CompareBridge>().set_playing(true));
        self.note_for_voice();
        self.compare_sound();
    }

    /// The videos on screen in the comparison.
    fn compared_videos(&self) -> Vec<std::path::PathBuf> {
        let st = self.state.borrow();
        let p = &st.project;
        p.comparison
            .iter()
            .filter(|l| l.visible)
            .filter_map(|l| Some(p.clip_source(p.clip(l.clip_id)?)?.file_path.clone()))
            .collect()
    }

    /// Keeps the sound of layer 1 with the picture while playing forwards.
    #[cfg(feature = "ffmpeg")]
    fn compare_sound(&self) {
        use crate::sound::{Plan, spans};
        let pace = self.pace_of(Owner::Compare);
        let real = self.compare_speed() == 1.0;
        let (timing, range, looped) = (
            self.compare_opts().timing,
            self.compare_range(),
            self.loop_section(),
        );
        let st = self.state.borrow();
        let (p, master) = (&st.project, st.compare.master);
        let base = p
            .comparison
            .first()
            .and_then(|l| Some((l, p.clip_source(p.clip(l.clip_id)?)?)));
        let Some((layer, video)) = base.filter(|_| real) else {
            drop(st);
            self.sound_stop(Owner::Compare);
            return;
        };
        let fps = video.fps.as_f64().max(1.0);
        // Simulated pauses and frames held at the ends are silent.
        let shown = |m: i64| {
            p.layer_sample(layer, m, timing)
                .filter(|s| !s.held && s.paused_remaining.is_none())
                .map(|s| s.frame)
        };
        self.sound_step(
            Owner::Compare,
            &video.file_path,
            shown(master).map(|f| f as f64 / fps),
            || {
                let end = looped.map_or(range.1, |l| l.1);
                // Up to where the picture gets slower or faster.
                let end = pace.turn(master, false).map_or(end, |t| end.min(t - 1));
                Plan {
                    path: video.file_path.clone(),
                    lead: spans((master..=end).map(shown), fps),
                    repeat: looped
                        .filter(|(a, b)| pace.is_even(*a, *b))
                        .map(|(a, b)| spans((a..=b).map(shown), fps))
                        .unwrap_or_default(),
                }
            },
        );
    }

    #[cfg(not(feature = "ffmpeg"))]
    fn compare_sound(&self) {}

    /// Master frames playback repeats, or `None` when looping is off.
    pub(in crate::app) fn loop_section(&self) -> Option<(i64, i64)> {
        let on = self
            .ui
            .upgrade()
            .is_some_and(|ui| ui.global::<CompareBridge>().get_loop_enabled());
        on.then(|| self.marked_section())
    }

    /// The section marked for looping: the whole comparison unless narrowed.
    fn marked_section(&self) -> (i64, i64) {
        let range = self.compare_range();
        let st = self.state.borrow();
        section(range, st.compare.loop_in, st.compare.loop_out)
    }

    /// Starts (or ends) the looped section at the playhead and turns looping on.
    pub(super) fn mark_loop(&self, start: bool) {
        if self.end_replay() || self.state.borrow().project.comparison.is_empty() {
            return;
        }
        {
            let mut st = self.state.borrow_mut();
            let c = &mut st.compare;
            let m = c.master;
            // The other end gives way when the two would cross.
            if start {
                c.loop_in = Some(m);
                c.loop_out = c.loop_out.filter(|&o| o > m);
            } else {
                c.loop_out = Some(m);
                c.loop_in = c.loop_in.filter(|&i| i < m);
            }
        }
        self.with_ui(|ui| ui.global::<CompareBridge>().set_loop_enabled(true));
        self.refresh_loop();
        let (lo, hi) = self.marked_section();
        let fps = self.state.borrow().project.master_fps();
        let t = |f| format_seconds(fps.frame_to_seconds(f));
        self.set_status(format!("Looping {} to {}", t(lo), t(hi)));
    }

    /// Loops the stretch between the two gates of layer 1 around the playhead.
    pub(super) fn loop_gate(&self) {
        self.end_replay();
        let timing = self.compare_opts().timing;
        let found = {
            let st = self.state.borrow();
            let p = &st.project;
            let gates = p
                .comparison
                .first()
                .and_then(|l| Some((l, p.clip(l.clip_id)?)))
                .map_or_else(Vec::new, |(l, clip)| {
                    let mut g: Vec<(i64, String)> = p
                        .setup_for(clip)
                        .gates
                        .iter()
                        .filter_map(|g| {
                            Some((crossing_master(p, l, g.id, timing)?, g.name.clone()))
                        })
                        .collect();
                    g.sort();
                    g
                });
            // Before the first gate take the first stretch, after the last the last.
            let next = gates
                .iter()
                .position(|g| g.0 > st.compare.master)
                .unwrap_or(gates.len())
                .clamp(1, gates.len().max(2) - 1);
            gates.get(next - 1).cloned().zip(gates.get(next).cloned())
        };
        let Some(((lo, from), (hi, to))) = found else {
            self.set_status("Looping between gates needs two gate crossings on layer 1");
            return;
        };
        {
            let mut st = self.state.borrow_mut();
            (st.compare.loop_in, st.compare.loop_out) = (Some(lo), Some(hi));
        }
        self.with_ui(|ui| ui.global::<CompareBridge>().set_loop_enabled(true));
        self.refresh_loop();
        self.set_status(format!("Looping from {from} to {to}"));
    }

    /// Goes back to looping the whole comparison.
    pub(super) fn clear_loop(&self) {
        {
            let mut st = self.state.borrow_mut();
            (st.compare.loop_in, st.compare.loop_out) = (None, None);
        }
        self.refresh_loop();
    }

    /// Shows the looped section on the timelines (nothing while looping is off).
    pub(in crate::app) fn refresh_loop(&self) {
        let (lo, hi) = self.compare_range();
        let span = (hi - lo).max(1) as f32;
        let marked = {
            let st = self.state.borrow();
            st.compare.loop_in.is_some() || st.compare.loop_out.is_some()
        };
        let shown = self
            .loop_section()
            .filter(|_| marked)
            .map_or((-1.0, -1.0), |(a, b)| {
                ((a - lo) as f32 / span, (b - lo) as f32 / span)
            });
        self.with_ui(|ui| {
            let b = ui.global::<CompareBridge>();
            b.set_loop_start(shown.0);
            b.set_loop_end(shown.1);
            b.set_loop_marked(marked);
        });
        self.sync_viewer();
    }
}

/// `range` narrowed to optional in and out points.
pub(in crate::app) fn section(
    (lo, hi): (i64, i64),
    from: Option<i64>,
    to: Option<i64>,
) -> (i64, i64) {
    let a = from.map_or(lo, |f| f.clamp(lo, hi));
    let b = to.map_or(hi, |f| f.clamp(lo, hi));
    (a.min(b), a.max(b))
}
