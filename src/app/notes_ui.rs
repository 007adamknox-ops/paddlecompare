//! Notes at moments of a run: writing them, jumping to them, showing them.

use std::rc::Rc;

use slint::{ComponentHandle, Model};

use super::compare::{COMPARE_TAB, CompareOpts};
use super::convert::{color, model, rgb, same_rows, tick};
use super::{Controller, EditorSession, format_seconds, row, to_i32, with_controller};
use crate::model::{ClipCut, ClipId, LayerSample, MomentNote, Project, SourceId, notes_playing};
use crate::overlay::{VNote, VNotes};
use crate::{
    AppBridge, AppWindow, NoteArea, NoteItem, NoteRun, NoteText, NotesBridge, TimelineTick,
};

/// Which notes are drawn over the video.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NotesShown {
    #[default]
    Off,
    /// Those of the frames shown.
    Here,
    /// Those just gone by as well.
    Playing,
}

impl NotesShown {
    /// The same for a video, which is always playing.
    pub fn in_video(self) -> Self {
        match self {
            Self::Off => Self::Off,
            Self::Here | Self::Playing => Self::Playing,
        }
    }
}

/// The note being written: where the field was opened.
pub(super) struct Writing {
    /// Frame of the comparison; `None` in the Clip Editor.
    master: Option<i64>,
    /// `None` for a clip that is not saved yet.
    clip: Option<ClipId>,
    source: SourceId,
    frame: u64,
    /// What the field held then.
    before: String,
}

impl Writing {
    fn is_about(&self, note: &NoteItem) -> bool {
        to_i32(self.clip.map_or(0, |id| id.0)) == note.clip && to_i32(self.frame) == note.frame
    }
}

/// The tick of a note on a timeline.
pub(super) fn note_tick(pos: f64) -> Option<TimelineTick> {
    tick(pos, 11)
}

/// What layer `i` is called: by its paddler, or by its clip if the same
/// paddler is there twice.
fn full_name(p: &Project, i: usize) -> String {
    let clip = |i: usize| p.comparison.get(i).and_then(|l| p.clip(l.clip_id));
    let Some(this) = clip(i) else {
        return "?".to_owned();
    };
    let paddler = |c: &ClipCut| c.run.paddler_name.trim().to_owned();
    let who = paddler(this);
    let twice = (0..p.comparison.len())
        .filter(|&k| k != i)
        .filter_map(clip)
        .any(|c| paddler(c) == who);
    if who.is_empty() || twice {
        this.name.clone()
    } else {
        who
    }
}

/// The same where notes are shown, with room for the note itself.
fn run_name(p: &Project, i: usize) -> String {
    let name = full_name(p, i);
    if name.chars().count() > 24 {
        name.chars().take(23).chain(['…']).collect()
    } else {
        name
    }
}

/// The notes to draw for layer `i` at comparison frame `master`.
pub(super) fn drawn_notes(
    p: &Project,
    i: usize,
    sample: &LayerSample,
    master: i64,
    opts: &CompareOpts,
) -> Vec<VNote> {
    let playing = match opts.notes {
        NotesShown::Off => return Vec::new(),
        NotesShown::Here => false,
        NotesShown::Playing => true,
    };
    let [r, g, b] = p.layer_rgb(i);
    p.layer_notes(&p.comparison[i], sample, master, opts.timing, playing)
        .into_iter()
        .map(|n| VNote {
            who: run_name(p, i),
            text: n.text.clone(),
            color: [r, g, b, 255],
        })
        .collect()
}

/// Rows that draw `notes`.
pub(super) fn note_rows(notes: &[VNotes]) -> Vec<NoteArea> {
    notes
        .iter()
        .map(|n| NoteArea {
            x: n.area.x,
            y: n.area.y,
            w: n.area.w,
            h: n.area.h,
            notes: model(
                n.notes
                    .iter()
                    .map(|n| NoteText {
                        who: n.who.as_str().into(),
                        text: n.text.as_str().into(),
                        color: color(n.color),
                    })
                    .collect(),
            ),
        })
        .collect()
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let b = ui.global::<NotesBridge>();
    on!(ctrl, b, on_go, |c, n: NoteItem| c.go_to_note(&n));
    on!(ctrl, b, on_change, |c, n: NoteItem| c.change_note(&n));
    on!(ctrl, b, on_remove, |c, n: NoteItem| {
        let clip = u64::try_from(n.clip).ok().filter(|id| *id > 0).map(ClipId);
        if c.set_note(clip, u64::try_from(n.frame).unwrap_or(0), "") {
            c.set_status(format!(
                "Note removed ({} brings it back)",
                crate::sys::ctrl!("Z")
            ));
        }
        // The keyboard may have been on a button of the row that is gone.
        c.focus_view();
    });
    on!(ctrl, b, on_step, |c, d: i32| match c.current_tab() {
        0 => c.step_note(d),
        COMPARE_TAB => c.step_compared_note(d),
        _ => {}
    });
    on!(ctrl, b, on_write, |c| c.write_note(None));
    on!(ctrl, b, on_choose_run, |c, i: i32| {
        c.choose_run(i);
        c.focus_note();
    });
    on!(ctrl, b, on_done, |c| c.keep_open_note());
    on!(ctrl, b, on_leave, |c| c.close_note());
}

impl Controller {
    /// Opens the field for a note of a list.
    fn change_note(&self, note: &NoteItem) {
        if self.end_replay() {
            return;
        }
        self.go_to_note(note);
        let open = |w: &Writing| w.is_about(note);
        if self.writing.borrow().as_ref().is_some_and(open) {
            self.focus_note();
        } else {
            self.note_written();
            self.write_note(Some(note));
        }
    }

    /// Opens the field for a note at the frame shown, with the one that is
    /// there already. `known` is a note of a list, gone to just now.
    fn write_note(&self, known: Option<&NoteItem>) {
        if self.end_replay() {
            return;
        }
        // What is being written goes on, wherever the video is by now.
        if self.writing.borrow().is_some() {
            self.focus_note();
            return;
        }
        match self.current_tab() {
            0 => self.write_clip_note(),
            COMPARE_TAB => self.write_compared_note(known),
            _ => {}
        }
    }

    fn write_clip_note(&self) {
        self.stop_editor_playback();
        let found = {
            let st = self.state.borrow();
            let ed = &st.editor;
            let source = ed.active.and_then(|id| st.project.source(id));
            source.map(|s| {
                let here = ed.draft.moment_notes.iter().find(|n| n.frame == ed.frame);
                let inside =
                    (ed.mark_in.unwrap_or(0)..=ed.mark_out.unwrap_or(u64::MAX)).contains(&ed.frame);
                (here.is_some() || inside).then(|| {
                    let writing = Writing {
                        master: None,
                        clip: ed.editing,
                        source: s.id,
                        frame: ed.frame,
                        before: here.map(|n| n.text.clone()).unwrap_or_default(),
                    };
                    let sync = ed.mark_sync.or(ed.mark_in).unwrap_or(0);
                    let t = s.fps.frame_to_seconds(ed.frame as i64 - sync as i64);
                    (writing, format_seconds(t))
                })
            })
        };
        match found {
            None => self.set_status("Select a source video first"),
            Some(None) => self.set_status("Notes must lie between In and Out"),
            Some(Some((writing, moment))) => self.open_note(writing, &moment, Vec::new(), 0),
        }
    }

    fn write_compared_note(&self, known: Option<&NoteItem>) {
        self.pause_compare();
        let timing = self.compare_opts().timing;
        let chosen = self
            .ui
            .upgrade()
            .and_then(|ui| row(ui.global::<NotesBridge>().get_run()));
        let found = {
            let st = self.state.borrow();
            let p = &st.project;
            let master = st.compare.master;
            let samples = p.layer_samples(master, timing);
            let runs: Vec<NoteRun> = samples
                .iter()
                .enumerate()
                .map(|(i, s)| NoteRun {
                    name: full_name(p, i).into(),
                    color: rgb(p.layer_rgb(i)),
                    can: s.is_some_and(|s| !s.held),
                })
                .collect();
            // The run chosen last time, else the first one on screen.
            let can = |i: &usize| runs.get(*i).is_some_and(|r| r.can);
            let known = known.and_then(|n| Some((row(n.layer)?, u64::try_from(n.frame).ok()?)));
            let run = known
                .map(|k| k.0)
                .filter(|i| *i < runs.len())
                .or(chosen.filter(can).filter(|i| p.comparison[*i].visible))
                .or_else(|| (0..runs.len()).find(|i| can(i) && p.comparison[*i].visible))
                .or_else(|| (0..runs.len()).find(can));
            run.and_then(|i| {
                let writing = compared_note(p, i, master, timing, known.map(|k| k.1))?;
                let t = p.master_fps().frame_to_seconds(master);
                Some((writing, format_seconds(t), runs, i))
            })
            .ok_or(p.comparison.is_empty())
        };
        match found {
            Ok((writing, moment, runs, run)) => self.open_note(writing, &moment, runs, run),
            Err(true) => self.set_status("Add a clip to the comparison first"),
            Err(false) => self.set_status("No run is on the river at this moment"),
        }
    }

    /// The note being written is about run `i` instead.
    fn choose_run(&self, i: i32) {
        let Some(ui) = self.ui.upgrade() else { return };
        let b = ui.global::<NotesBridge>();
        let timing = self.compare_opts().timing;
        let mut open = self.writing.borrow_mut();
        let (Some(was), Some(run)) = (open.as_mut(), row(i)) else {
            return;
        };
        let Some(master) = was.master else { return };
        let other = {
            let st = self.state.borrow();
            compared_note(&st.project, run, master, timing, None)
        };
        let Some(other) = other else { return };
        // What was typed so far stays.
        if b.get_text().trim() == was.before {
            b.set_text(other.before.as_str().into());
        }
        b.set_changing(!other.before.is_empty());
        b.set_run(i);
        *was = other;
    }

    fn open_note(&self, writing: Writing, moment: &str, runs: Vec<NoteRun>, run: usize) {
        self.with_ui(|ui| {
            let b = ui.global::<NotesBridge>();
            b.set_moment(moment.into());
            b.set_text(writing.before.as_str().into());
            b.set_changing(!writing.before.is_empty());
            if writing.master.is_some() {
                b.set_runs(model(runs));
                b.set_run(to_i32(run));
            } else {
                b.set_runs(model(Vec::new()));
            }
            b.set_writing(i32::from(writing.master.is_some()));
        });
        *self.writing.borrow_mut() = Some(writing);
        self.focus_note();
    }

    /// Gives the keyboard to the open field.
    fn focus_note(&self) {
        self.with_ui(|ui| {
            let b = ui.global::<NotesBridge>();
            b.set_focus_request(b.get_focus_request().wrapping_add(1));
        });
    }

    /// Gives the keyboard to the view on screen, for its keys.
    fn focus_view(&self) {
        self.with_ui(|ui| {
            let app = ui.global::<AppBridge>();
            app.set_focus_request(app.get_focus_request().wrapping_add(1));
        });
    }

    /// Puts the field away with what is in it, and the keyboard back to the
    /// video.
    pub(super) fn close_note(&self) {
        self.end_writing();
        self.focus_view();
    }

    /// Writes the note in the open field where it belongs, as Enter does, and
    /// puts the field away: what was typed is only thrown away by Esc or
    /// Cancel. Call this before the clip or the view of the note goes away.
    /// `true` if there was something to write and it is written.
    pub(super) fn keep_open_note(&self) -> bool {
        if self.writing.borrow().is_none() {
            return false;
        }
        let written = self.note_written();
        self.focus_view();
        written
    }

    /// Whether a note is being written, for `clip` or for any.
    pub(super) fn is_writing(&self, clip: Option<ClipId>) -> bool {
        let open = self.writing.borrow();
        (open.as_ref()).is_some_and(|w| clip.is_none() || w.clip == clip)
    }

    fn end_writing(&self) -> Option<Writing> {
        let writing = self.writing.borrow_mut().take()?;
        self.with_ui(|ui| ui.global::<NotesBridge>().set_writing(-1));
        if !self.track_queue.borrow().is_empty() {
            // Not now: that opens another clip.
            let _ = slint::invoke_from_event_loop(|| with_controller(|c| c.go_on_tracking()));
        }
        Some(writing)
    }

    fn note_written(&self) -> bool {
        let text = self
            .ui
            .upgrade()
            .map(|ui| ui.global::<NotesBridge>().get_text().trim().to_owned());
        let (Some(text), Some(w)) = (text, self.end_writing()) else {
            return false;
        };
        if text == w.before {
            return false;
        }
        let there = w.clip.is_some() || {
            let ed = &self.state.borrow().editor;
            ed.editing.is_none() && ed.active == Some(w.source)
        };
        if there && self.set_note(w.clip, w.frame, &text) {
            self.set_status(match (w.before.is_empty(), text.is_empty()) {
                (true, _) => "Note written",
                (false, true) => "Note removed",
                (false, false) => "Note changed",
            });
            // What comes next can be undone without losing it.
            self.end_undo_step();
            return true;
        }
        if !text.is_empty() {
            self.set_error(format!(
                "A note could not be written, because its clip is not there any more: “{text}”"
            ));
        }
        false
    }

    /// Writes a note of a clip (`None`: the one being cut) and shows it
    /// everywhere. `false` if there is no such clip.
    fn set_note(&self, clip: Option<ClipId>, frame: u64, text: &str) -> bool {
        {
            let mut st = self.state.borrow_mut();
            let st = &mut *st;
            // The clip open in the Clip Editor is a copy that is written back.
            let open = st.editor.editing == clip;
            if open {
                st.editor.draft.set_note(frame, text);
            }
            match clip.and_then(|id| st.project.clip_mut(id)) {
                Some(c) => c.set_note(frame, text),
                None if open && clip.is_none() => {}
                None => return false,
            }
        }
        if clip.is_some() {
            self.mark_dirty();
        }
        self.refresh_editor();
        self.refresh_compare_structure();
        self.refresh_compare_frame();
        true
    }

    // As any use of the controls, this only ends a voice-over being played.
    fn go_to_note(&self, note: &NoteItem) {
        if self.end_replay() {
            return;
        }
        if note.layer < 0 {
            self.stop_editor_playback();
            self.seek_editor(i64::from(note.frame));
        } else {
            self.pause_compare();
            self.seek_master(i64::from(note.at));
        }
    }

    /// Goes to the next (1) or previous (-1) note in the Clip Editor.
    fn step_note(&self, direction: i32) {
        if self.end_replay() {
            return;
        }
        let to = {
            let st = self.state.borrow();
            let notes = st.editor.draft.moment_notes.iter();
            let places: Vec<_> = notes.map(|n| n.frame as i64).collect();
            self.note_beyond(st.editor.frame as i64, &places, direction)
        };
        if let Some(to) = to {
            self.stop_editor_playback();
            self.seek_editor(to);
        }
    }

    /// The same in the comparison, also from the pop-out viewer.
    pub(super) fn step_compared_note(&self, direction: i32) {
        if self.end_replay() {
            return;
        }
        let timing = self.compare_opts().timing;
        let to = {
            let st = self.state.borrow();
            let notes = st.project.compared_notes(timing);
            let places: Vec<_> = notes.iter().map(|n| n.0).collect();
            self.note_beyond(st.compare.master, &places, direction)
        };
        if let Some(to) = to {
            self.pause_compare();
            self.seek_master(to);
        }
    }

    /// The next (1) or previous (-1) of `places` from `here`. Says so if there
    /// is none.
    fn note_beyond(&self, here: i64, places: &[i64], direction: i32) -> Option<i64> {
        let found = if direction > 0 {
            places.iter().find(|p| **p > here)
        } else {
            places.iter().rev().find(|p| **p < here)
        };
        if found.is_none() {
            self.set_status(match (places.is_empty(), direction > 0) {
                (true, _) => "There are no notes yet: press A to write one",
                (false, true) => "That was the last note",
                (false, false) => "That was the first note",
            });
        }
        found.copied()
    }

    /// The list of the clip in the Clip Editor. Puts the field away if that
    /// is another clip now, for example after an undo.
    pub(super) fn refresh_clip_notes(&self) {
        let (items, here, gone) = {
            let st = self.state.borrow();
            let ed = &st.editor;
            let fps = ed
                .active
                .and_then(|id| st.project.source(id))
                .map(|s| s.fps)
                .unwrap_or_default();
            let sync = ed.mark_sync.or(ed.mark_in).unwrap_or(0) as i64;
            let inside = ed.mark_in.unwrap_or(0)..=ed.mark_out.unwrap_or(u64::MAX);
            let items: Vec<NoteItem> = ed
                .draft
                .moment_notes
                .iter()
                .map(|n| NoteItem {
                    clip: to_i32(ed.editing.map_or(0, |id| id.0)),
                    frame: to_i32(n.frame),
                    layer: -1,
                    at: -1,
                    time: format_seconds(fps.frame_to_seconds(n.frame as i64 - sync)).into(),
                    text: n.text.as_str().into(),
                    outside: !inside.contains(&n.frame),
                    ..NoteItem::default()
                })
                .collect();
            let here = ed.draft.moment_notes.iter().any(|n| n.frame == ed.frame);
            let gone = self.writing.borrow().as_ref().is_some_and(|w| {
                w.master.is_none() && (w.clip != ed.editing || ed.active != Some(w.source))
            });
            (items, here, gone)
        };
        if gone && self.keep_open_note() {
            return; // the list was made again with it
        }
        self.with_ui(|ui| {
            let b = ui.global::<NotesBridge>();
            b.set_clip_note_here(here);
            if !same_rows(&b.get_clip_notes(), &items) {
                b.set_clip_notes(model(items));
            }
        });
    }

    /// The list of all compared runs' notes, and what of them is on the
    /// timeline: comparison frames. Puts the field away if the runs to choose
    /// from are not those any more.
    pub(super) fn refresh_compared_notes(&self, opts: &CompareOpts) -> Vec<i64> {
        let (items, names) = {
            let st = self.state.borrow();
            let p = st.shown();
            let fps = p.master_fps();
            let items: Vec<NoteItem> = p
                .compared_notes(opts.timing)
                .into_iter()
                .map(|(at, i, n)| NoteItem {
                    clip: to_i32(p.comparison[i].clip_id.0),
                    frame: to_i32(n.frame),
                    layer: to_i32(i),
                    at: to_i32(at),
                    who: run_name(p, i).into(),
                    color: rgb(p.layer_rgb(i)),
                    time: format_seconds(fps.frame_to_seconds(at)).into(),
                    text: n.text.as_str().into(),
                    outside: false,
                })
                .collect();
            let names = (0..p.comparison.len()).map(|i| full_name(p, i));
            (items, names.collect::<Vec<_>>())
        };
        let places = items.iter().map(|n| i64::from(n.at)).collect();
        let open = self.writing.borrow().as_ref().map(|w| w.master.is_some());
        self.with_ui(|ui| {
            let b = ui.global::<NotesBridge>();
            if open == Some(true) && !b.get_runs().iter().map(|r| r.name).eq(names) {
                // Not now: whoever calls this is reading the project.
                let keep = |c: &Rc<Controller>| {
                    c.keep_open_note();
                };
                let _ = slint::invoke_from_event_loop(move || with_controller(keep));
            }
            if !same_rows(&b.get_compared_notes(), &items) {
                b.set_compared_notes(model(items));
            }
        });
        places
    }
}

/// A note for layer `i` where the comparison is at `master`: the one that is
/// there (`frame` says which, if that is known), or a new one.
fn compared_note(
    p: &Project,
    i: usize,
    master: i64,
    timing: crate::model::Timing,
    frame: Option<u64>,
) -> Option<Writing> {
    let layer = p.comparison.get(i)?;
    let clip = p.clip(layer.clip_id)?;
    let sample = p.layer_sample(layer, master, timing)?;
    let there: Option<&MomentNote> = match frame {
        Some(f) => clip.moment_notes.iter().find(|n| n.frame == f),
        None => p
            .layer_notes(layer, &sample, master, timing, false)
            .into_iter()
            .next(),
    };
    Some(Writing {
        master: Some(master),
        clip: Some(clip.id),
        source: sample.source,
        frame: there.map_or(sample.frame, |n| n.frame),
        before: there.map(|n| n.text.clone()).unwrap_or_default(),
    })
}

/// The notes to draw over the Clip Editor's picture.
pub(super) fn editor_notes(ed: &EditorSession, project: &Project) -> Vec<VNote> {
    let Some(fps) = ed.active.and_then(|id| project.source(id)).map(|s| s.fps) else {
        return Vec::new();
    };
    let all = ed.draft.moment_notes.iter();
    let shown = if ed.rolling {
        notes_playing(all, ed.frame as f64, fps)
    } else {
        all.filter(|n| n.frame == ed.frame).collect()
    };
    shown
        .into_iter()
        .map(|n| VNote {
            who: String::new(),
            text: n.text.clone(),
            color: crate::overlay::NOTE_COLOR,
        })
        .collect()
}
