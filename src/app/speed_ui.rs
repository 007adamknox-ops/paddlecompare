//! Slow and fast parts of clips, and what can be dragged along the timelines:
//! their ends, and the notes.

use std::rc::Rc;
use std::time::Duration;

use slint::ComponentHandle;

use super::compare::CompareOpts;
use super::convert::{color, model, rgb, same_rows};
use super::sound_ui::Owner;
use super::{Controller, format_seconds, row, to_i32};
use crate::export::Volumes;
use crate::model::{ClipCut, ClipId, NoteSize, Pace, SPEEDS};
use crate::{
    AppWindow, NotesBridge, SettingsBridge, SpeedBridge, SpeedPartItem, TimelineBand, TimelineGrip,
};

/// How long a new part is, in seconds of the video.
const NEW_PART: f64 = 2.0;
/// What a [`TimelineGrip`] is.
const NOTE: i32 = 0;
const START: i32 = 1;
const END: i32 = 2;

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let b = ui.global::<SpeedBridge>();
    on!(ctrl, b, on_toggled, |c| c.speeds_changed());
    on!(ctrl, b, on_add, |c, speed| c.speed_here(speed));
    on!(ctrl, b, on_whole, |c, speed| c.whole_speed(speed));
    on!(ctrl, b, on_edge, |c, start| c.end_part_here(start));
    on!(ctrl, b, on_remove_here, |c| {
        if let Some((clip, i)) = c.part_here() {
            c.remove_part(clip, i);
        }
    });
    on!(ctrl, b, on_set_speed, |c, part: SpeedPartItem, speed| {
        if let Some(i) = row(part.part) {
            c.set_part_speed(clip_of(part.clip), i, speed);
        }
    });
    on!(ctrl, b, on_remove, |c, part: SpeedPartItem| {
        if let Some(i) = row(part.part) {
            c.remove_part(clip_of(part.clip), i);
        }
    });
    on!(ctrl, b, on_go, |c, part: SpeedPartItem| {
        if part.layer < 0 {
            c.stop_editor_playback();
            c.seek_editor(i64::from(part.at));
        } else {
            c.pause_compare();
            c.seek_master(i64::from(part.at));
        }
    });
    on!(ctrl, b, on_drop_grip, |c, grip: TimelineGrip, pos: f32| c
        .drop_grip(&grip, f64::from(pos)));
}

/// The clip of a row; `None` = the one being cut.
fn clip_of(id: i32) -> Option<ClipId> {
    u64::try_from(id).ok().filter(|id| *id > 0).map(ClipId)
}

fn speed_index(speed: f64) -> i32 {
    to_i32(SPEEDS.iter().position(|s| *s == speed).unwrap_or(3))
}

fn band(from: f64, to: f64, speed: f64, names: &[slint::SharedString]) -> TimelineBand {
    let name = row(speed_index(speed)).and_then(|i| names.get(i)).cloned();
    TimelineBand {
        from: from as f32,
        to: to as f32,
        slow: speed < 1.0,
        label: name.unwrap_or_default(),
    }
}

/// Parts of several runs that lie over each other say their speed once, on the
/// longest.
fn say_once(bands: &mut [TimelineBand]) {
    let Some((new, before)) = bands.split_last_mut() else {
        return;
    };
    for b in before {
        if b.label == new.label && b.from < new.to && new.from < b.to {
            let shorter = if new.to - new.from > b.to - b.from {
                b
            } else {
                &mut *new
            };
            shorter.label = slint::SharedString::default();
        }
    }
}

/// The part of `clip` at `frame`.
fn part_at(clip: &ClipCut, frame: u64) -> Option<usize> {
    let parts = clip.speed_parts.iter();
    parts
        .into_iter()
        .position(|p| (p.from..p.to).contains(&frame))
}

/// How long one frame of `fps` shows at `speed`.
pub(super) fn frame_time(fps: f64, speed: f64) -> Duration {
    Duration::from_secs_f64(1.0 / (fps.max(1.0) * speed.abs().max(0.001)))
}

impl Controller {
    /// Whether playing and exports go slower and faster where a clip says so.
    pub(super) fn uses_paces(&self) -> bool {
        (self.ui.upgrade()).is_some_and(|ui| ui.global::<SpeedBridge>().get_on())
    }

    /// How large the text of notes is, unless they say so themselves.
    pub(super) fn usual_note_size(&self) -> NoteSize {
        (self.ui.upgrade())
            .and_then(|ui| NoteSize::from_index(ui.global::<NotesBridge>().get_usual_size()))
            .unwrap_or_default()
    }

    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub(super) fn volumes(&self) -> Volumes {
        self.ui.upgrade().map_or_else(Volumes::default, |ui| {
            let s = ui.global::<SettingsBridge>();
            Volumes {
                videos: s.get_video_volume(),
                voices: s.get_voice_volume(),
            }
        })
    }

    /// How fast the frames of a view go by.
    pub(super) fn pace_of(&self, owner: Owner) -> Pace {
        if !self.uses_paces() {
            return Pace::default();
        }
        match owner {
            Owner::Editor => self.state.borrow().editor.draft.pace(),
            Owner::Compare => {
                let timing = self.compare_opts().timing;
                self.state.borrow().project.pace(timing)
            }
        }
    }

    /// How fast the picture of a view goes on where it is, with the speed
    /// chosen for playback.
    pub(super) fn speed_here_of(&self, owner: Owner) -> f64 {
        let pace = self.pace_of(owner);
        match owner {
            Owner::Editor => pace.speed(self.state.borrow().editor.frame as i64, 1.0),
            Owner::Compare => {
                let chosen = self.chosen_speed();
                pace.speed(self.state.borrow().compare.master, chosen)
            }
        }
    }

    fn speeds_changed(&self) {
        self.refresh_editor();
        self.refresh_compare_structure();
        self.refresh_compare_frame();
    }

    /// Changes the clip (`None`: the one being cut) wherever it is held.
    fn change_parts(&self, clip: Option<ClipId>, change: impl Fn(&mut ClipCut)) {
        self.change_all_parts(&[clip], change);
    }

    /// The same for several, in one step that can be undone.
    fn change_all_parts(&self, clips: &[Option<ClipId>], change: impl Fn(&mut ClipCut)) {
        for &clip in clips {
            let mut st = self.state.borrow_mut();
            let st = &mut *st;
            if st.editor.editing == clip {
                let ed = &mut st.editor;
                let source = ed.active.and_then(|id| st.project.source(id));
                let last = source.map_or(0, |s| s.last_frame());
                // It has its In and Out only when it is added.
                let draft = &mut ed.draft;
                let kept = (draft.in_frame, draft.out_frame);
                draft.in_frame = ed.mark_in.unwrap_or(0);
                draft.out_frame = ed.mark_out.unwrap_or(last);
                change(draft);
                (draft.in_frame, draft.out_frame) = kept;
            }
            if let Some(c) = clip.and_then(|id| st.project.clip_mut(id)) {
                change(c);
            }
        }
        if clips.iter().any(Option::is_some) {
            self.mark_dirty();
        }
        self.speeds_changed();
        self.end_undo_step();
    }

    fn with_clip<T>(&self, clip: Option<ClipId>, f: impl FnOnce(&ClipCut) -> T) -> Option<T> {
        let st = self.state.borrow();
        let found = match clip {
            Some(id) if st.editor.editing != Some(id) => st.project.clip(id)?,
            _ => &st.editor.draft,
        };
        Some(f(found))
    }

    /// Every clip of the view on screen, with its frame at the playhead.
    fn clips_here(&self) -> Vec<(Option<ClipId>, u64)> {
        if self.current_tab() == 0 {
            let ed = &self.state.borrow().editor;
            return ed
                .active
                .map(|_| (ed.editing, ed.frame))
                .into_iter()
                .collect();
        }
        let timing = self.compare_opts().timing;
        let st = self.state.borrow();
        let p = &st.project;
        let shown = p.comparison.iter().filter(|l| l.visible);
        shown
            .filter_map(|l| {
                let sample = p.layer_sample(l, st.compare.master, timing)?;
                (!sample.held).then_some((Some(l.clip_id), sample.frame))
            })
            .collect()
    }

    /// The part at the playhead: of several the slowest, which is the one that
    /// counts.
    fn part_here(&self) -> Option<(Option<ClipId>, usize)> {
        let here = self.clips_here().into_iter();
        let parts = here.filter_map(|(clip, frame)| {
            let found = |c: &ClipCut| part_at(c, frame).map(|i| (i, c.speed_parts[i].speed));
            let (i, speed) = self.with_clip(clip, found)??;
            Some((clip, i, speed))
        });
        parts
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(clip, i, _)| (clip, i))
    }

    /// The part at the playhead gets this speed, or a new one begins there.
    fn speed_here(&self, speed: i32) {
        if self.end_replay() {
            return;
        }
        if let Some((clip, i)) = self.part_here() {
            self.set_part_speed(clip, i, speed);
            return;
        }
        let Some(speed) = row(speed).and_then(|i| SPEEDS.get(i)).copied() else {
            return;
        };
        let added = self.clips_here().into_iter().find_map(|(clip, frame)| {
            let length = {
                let st = self.state.borrow();
                let source = self.source_of(&st, clip)?;
                (source.fps.as_f64() * NEW_PART).round() as u64
            };
            let count = |c: &ClipCut| c.speed_parts.len();
            let before = self.with_clip(clip, count)?;
            self.change_parts(clip, |c| {
                c.add_speed_part(frame, length, speed);
            });
            (self.with_clip(clip, count)? > before).then_some(())
        });
        self.set_status(match added {
            Some(()) => "New part of 2 seconds: drag its ends on the timeline",
            None => "There is no run here to slow down: go to a moment inside it",
        });
    }

    /// All of the clip in the Clip Editor, or of the compared runs, has this
    /// speed, instead of the parts that were there.
    fn whole_speed(&self, speed: i32) {
        if self.end_replay() {
            return;
        }
        let Some(speed) = row(speed).and_then(|i| SPEEDS.get(i)).copied() else {
            return;
        };
        let editor = self.current_tab() == 0;
        let mut clips: Vec<Option<ClipId>> = {
            let st = self.state.borrow();
            if editor {
                st.editor.active.iter().map(|_| st.editor.editing).collect()
            } else {
                let shown = st.project.comparison.iter().filter(|l| l.visible);
                shown.map(|l| Some(l.clip_id)).collect()
            }
        };
        clips.sort_unstable();
        clips.dedup();
        if clips.is_empty() {
            self.set_status("There is no run here to slow down");
            return;
        }
        let parts = |c: &ClipCut| c.speed_parts.len();
        let before = clips.iter().filter_map(|c| self.with_clip(*c, parts));
        let replaced = before.sum::<usize>() > 0;
        self.change_all_parts(&clips, |c| c.set_whole_speed(speed));
        let what = match (editor, clips.len()) {
            (true, _) => "The whole clip has",
            (false, 1) => "The whole run has",
            (false, _) => "All of the runs have",
        };
        let undo = crate::sys::ctrl!("Z");
        self.set_status(if replaced {
            format!("{what} this speed now, instead of the parts before ({undo} brings them back)")
        } else {
            format!("{what} this speed now")
        });
    }

    fn source_of<'a>(
        &self,
        st: &'a super::AppState,
        clip: Option<ClipId>,
    ) -> Option<&'a crate::model::SourceVideo> {
        match clip {
            Some(id) => st.project.clip_source(st.project.clip(id)?),
            None => st.project.source(st.editor.active?),
        }
    }

    fn set_part_speed(&self, clip: Option<ClipId>, i: usize, speed: i32) {
        let Some(speed) = row(speed).and_then(|i| SPEEDS.get(i)).copied() else {
            return;
        };
        self.change_parts(clip, |c| {
            if let Some(part) = c.speed_parts.get_mut(i) {
                part.speed = speed;
            }
        });
    }

    fn remove_part(&self, clip: Option<ClipId>, i: usize) {
        self.change_parts(clip, |c| {
            if i < c.speed_parts.len() {
                c.speed_parts.remove(i);
            }
        });
        self.set_status(format!(
            "Part removed ({} brings it back)",
            crate::sys::ctrl!("Z")
        ));
    }

    /// The nearest part begins (or ends) at the playhead.
    fn end_part_here(&self, start: bool) {
        if self.end_replay() {
            return;
        }
        let clips = self.clips_here().into_iter();
        let nearest = clips
            .filter_map(|(clip, frame)| {
                self.with_clip(clip, |c| {
                    let parts = c.speed_parts.iter().enumerate();
                    let far = |(i, p): (usize, &crate::model::SpeedPart)| {
                        (if start { p.from } else { p.to }.abs_diff(frame), i)
                    };
                    parts.map(far).min().map(|(far, i)| (far, clip, i, frame))
                })?
            })
            .min_by_key(|n| n.0);
        let Some((_, clip, i, frame)) = nearest else {
            self.set_status("There is no slow or fast part yet: choose a speed first");
            return;
        };
        self.change_parts(clip, |c| c.resize_speed_part(i, start, frame));
    }

    /// Something on a timeline was dragged to `pos` (0..1).
    fn drop_grip(&self, grip: &TimelineGrip, pos: f64) {
        if self.end_replay() {
            return;
        }
        let clip = clip_of(grip.clip);
        let frame = if grip.layer < 0 {
            let st = self.state.borrow();
            let last = self.source_of(&st, None).map_or(0, |s| s.last_frame());
            Some((pos * last as f64).round().max(0.0) as u64)
        } else {
            let (lo, hi) = self.compare_range();
            let at = lo + (pos * (hi - lo) as f64).round() as i64;
            let timing = self.compare_opts().timing;
            let p = &self.state.borrow().project;
            let layer = row(grip.layer).and_then(|i| p.comparison.get(i));
            let layer = layer.filter(|l| Some(l.clip_id) == clip);
            layer
                .and_then(|l| p.layer_sample(l, at, timing))
                .map(|s| s.frame)
        };
        let Some(frame) = frame else { return };
        if grip.kind == NOTE {
            if let Ok(from) = u64::try_from(grip.item) {
                self.move_note(clip, from, frame);
            }
        } else if let Some(i) = row(grip.item) {
            self.change_parts(clip, |c| c.resize_speed_part(i, grip.kind == START, frame));
        }
    }

    /// The Clip Editor's list, and what is on its timeline. `last` = the last
    /// frame of the video.
    pub(super) fn refresh_clip_parts(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let pace = self.pace_of(Owner::Editor);
        let b = ui.global::<SpeedBridge>();
        let names: Vec<_> = slint::Model::iter(&b.get_speeds()).collect();
        let (items, bands, grips, here) = {
            let st = self.state.borrow();
            let ed = &st.editor;
            let source = ed.active.and_then(|id| st.project.source(id));
            let last = source.map_or(1, |s| s.last_frame()).max(1) as f64;
            let fps = source.map(|s| s.fps).unwrap_or_default();
            let sync = ed.mark_sync.or(ed.mark_in).unwrap_or(0) as i64;
            let time = |f: u64| format_seconds(fps.frame_to_seconds(f as i64 - sync));
            let clip = to_i32(ed.editing.map_or(0, |id| id.0));
            let here = part_at(&ed.draft, ed.frame);
            let grip = |frame: u64, kind: i32, item: i32, label: String| TimelineGrip {
                pos: (frame as f64 / last) as f32,
                kind,
                clip,
                item,
                layer: -1,
                label: label.into(),
                ..TimelineGrip::default()
            };
            let (mut items, mut bands, mut grips) = (Vec::new(), Vec::new(), Vec::new());
            for (i, p) in ed.draft.speed_parts.iter().enumerate() {
                items.push(SpeedPartItem {
                    clip,
                    part: to_i32(i),
                    layer: -1,
                    time: format!("{} – {}", time(p.from), time(p.to)).into(),
                    speed: speed_index(p.speed),
                    at: to_i32(p.from),
                    here: here == Some(i),
                    ..SpeedPartItem::default()
                });
                bands.push(band(
                    p.from as f64 / last,
                    p.to as f64 / last,
                    p.speed,
                    &names,
                ));
                grips.push(grip(p.from, START, to_i32(i), START_TIP.into()));
                grips.push(grip(p.to, END, to_i32(i), END_TIP.into()));
            }
            for n in &ed.draft.moment_notes {
                let gone = n.gone_at(n.frame as i64, &pace, fps) as f64 / last;
                grips.push(TimelineGrip {
                    color: color(crate::overlay::NOTE_COLOR),
                    until: if n.freeze { -1.0 } else { gone.min(1.0) as f32 },
                    ..grip(n.frame, NOTE, to_i32(n.frame), note_tip("", &n.all_text()))
                });
            }
            let speed = here.map_or(-1, |i| speed_index(ed.draft.speed_parts[i].speed));
            (items, bands, grips, speed)
        };
        b.set_clip_here(here);
        // Kept while nothing changed: one of them may be held just now.
        if !same_rows(&b.get_clip_parts(), &items) {
            b.set_clip_parts(model(items));
        }
        if !same_rows(&b.get_clip_bands(), &bands) {
            b.set_clip_bands(model(bands));
        }
        if !same_rows(&b.get_clip_grips(), &grips) {
            b.set_clip_grips(model(grips));
        }
    }

    /// The same for the comparison.
    pub(super) fn refresh_compared_grips(&self, opts: &CompareOpts) {
        let Some(ui) = self.ui.upgrade() else { return };
        let b = ui.global::<SpeedBridge>();
        let names: Vec<_> = slint::Model::iter(&b.get_speeds()).collect();
        let (items, bands, grips) = {
            let st = self.state.borrow();
            let p = st.shown();
            let (lo, hi) = p.comparison_range(opts.timing);
            let norm = |m: i64| (m - lo) as f64 / (hi - lo).max(1) as f64;
            let time = |m: i64| format_seconds(p.master_fps().frame_to_seconds(m));
            let grip = |at: i64, kind, i: usize, item, label: String| TimelineGrip {
                pos: norm(at) as f32,
                kind,
                clip: to_i32(p.comparison[i].clip_id.0),
                item,
                layer: to_i32(i),
                label: label.into(),
                ..TimelineGrip::default()
            };
            let pace = if opts.paces {
                p.pace(opts.timing)
            } else {
                Pace::default()
            };
            let who = |i: usize| super::notes_ui::run_name(p, i);
            let (mut items, mut bands, mut grips) = (Vec::new(), Vec::new(), Vec::new());
            for (i, layer) in p.comparison.iter().enumerate().filter(|(_, l)| l.visible) {
                let count = p.clip(layer.clip_id).map_or(0, |c| c.speed_parts.len());
                for k in 0..count {
                    let Some((from, to, speed)) = p.part_in_comparison(layer, k, opts.timing)
                    else {
                        continue;
                    };
                    items.push(SpeedPartItem {
                        clip: to_i32(layer.clip_id.0),
                        part: to_i32(k),
                        layer: to_i32(i),
                        who: who(i).into(),
                        color: rgb(p.layer_rgb(i)),
                        time: format!("{} – {}", time(from), time(to)).into(),
                        speed: speed_index(speed),
                        at: to_i32(from),
                        here: false,
                    });
                    bands.push(band(norm(from), norm(to), speed, &names));
                    say_once(&mut bands);
                    let tip = |t: &str| format!("{}: {t}", who(i));
                    grips.push(grip(from, START, i, to_i32(k), tip(START_TIP)));
                    grips.push(grip(to, END, i, to_i32(k), tip(END_TIP)));
                }
            }
            for (at, i, n) in p.compared_notes(opts.timing) {
                let tip = note_tip(&who(i), &n.all_text());
                let gone = norm(n.gone_at(at, &pace, p.master_fps()));
                grips.push(TimelineGrip {
                    color: rgb(p.layer_rgb(i)),
                    until: if n.freeze { -1.0 } else { gone.min(1.0) as f32 },
                    ..grip(at, NOTE, i, to_i32(n.frame), tip)
                });
            }
            (items, bands, grips)
        };
        if !same_rows(&b.get_compared_bands(), &bands) {
            b.set_compared_bands(model(bands));
        }
        if !same_rows(&b.get_compared_grips(), &grips) {
            b.set_compared_grips(model(grips));
        }
        let old = b.get_compared_parts();
        let plain = slint::Model::iter(&old).map(|p| SpeedPartItem { here: false, ..p });
        if plain.collect::<Vec<_>>() != items {
            b.set_compared_parts(model(items));
        }
    }

    /// Marks the parts of the comparison the playhead is in.
    pub(super) fn show_part_here(&self) {
        use slint::Model;
        let Some(ui) = self.ui.upgrade() else { return };
        let b = ui.global::<SpeedBridge>();
        let parts = b.get_compared_parts();
        let mut slowest = -1;
        if parts.row_count() > 0 {
            let samples = self.state.borrow().compare.samples.clone();
            for (k, part) in parts.iter().enumerate() {
                let sample = row(part.layer).and_then(|i| samples.get(i).copied().flatten());
                let here = sample.is_some_and(|s| {
                    let i = row(part.part).unwrap_or(usize::MAX);
                    let clip = clip_of(part.clip);
                    !s.held
                        && self.with_clip(clip, |c| part_at(c, s.frame) == Some(i)) == Some(true)
                });
                if here && (slowest < 0 || part.speed < slowest) {
                    slowest = part.speed;
                }
                if here != part.here {
                    parts.set_row_data(k, SpeedPartItem { here, ..part });
                }
            }
        }
        b.set_compared_here(slowest);
        let now = self.state.borrow().compare.master;
        ui.global::<NotesBridge>().set_compared_now(to_i32(now));
    }
}

const START_TIP: &str = "The part starts here: drag to change it";
const END_TIP: &str = "The part ends here: drag to change it";

fn note_tip(who: &str, text: &str) -> String {
    /// Letters of the note that are shown.
    const MOST: usize = 40;
    // On one line, and not taken for markup.
    let text: String = (text.chars().take(MOST))
        .map(|c| {
            if "*_`[]<>\\#~\n\r".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let name = [who.trim(), text.trim()]
        .into_iter()
        .filter(|t| !t.is_empty());
    let name = name.collect::<Vec<_>>().join(": ");
    if name.is_empty() {
        "Note: drag it to another moment".to_owned()
    } else {
        format!("{name} (drag it to another moment)")
    }
}
