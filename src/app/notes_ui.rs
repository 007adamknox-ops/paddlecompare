//! Notes at moments of a run: writing them, jumping to them, showing them.

use std::rc::Rc;

use slint::{ComponentHandle, Model};

use super::compare::{COMPARE_TAB, CompareOpts};
use super::convert::{color, model, rgb, same_rows};
use super::{Controller, EditorSession, format_seconds, row, to_i32, with_controller};
use crate::model::{
    ClipCut, ClipId, LayerSample, MomentNote, NoteSize, NoteVoice, NoteWords, NotesPlaying, Pace,
    PenPace, Project, Pt, SeenNote, SourceId, TelestratorShape, all_there, notes_playing,
};
use crate::overlay::{VNote, VNotes};
use crate::{AppBridge, AppWindow, NoteArea, NoteItem, NoteRun, NoteText, NotesBridge};

/// Which notes are drawn over the video.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum NotesShown {
    #[default]
    Off,
    /// Those of the frames shown, where the picture stands still.
    Here,
    /// The same while it goes on: they draw themselves.
    Playing(NotesPlaying),
}

impl NotesShown {
    /// Under a voice-over, where the picture does what it did for the speaker.
    pub const SPOKEN_OVER: NotesPlaying = NotesPlaying {
        speed: 1.0,
        paces: false,
        freezes: false,
        waited: 0.0,
    };

    /// The same for a video, which is always playing.
    pub fn in_video(self, how: NotesPlaying) -> Self {
        match self {
            Self::Off => Self::Off,
            Self::Here | Self::Playing(_) => Self::Playing(how),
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
    /// What was there then, maybe nothing.
    before: MomentNote,
    /// The spoken part, as it is now.
    pub voice: Option<NoteVoice>,
    /// What is drawn in it.
    drawings: Vec<TelestratorShape>,
    /// Its texts, and which of them is in the field. What is typed there is
    /// newer than what is here.
    texts: Vec<NoteWords>,
    chosen: usize,
    /// Recorded in this field, so that nothing else knows it yet.
    recorded: bool,
}

impl Writing {
    fn new(
        master: Option<i64>,
        clip: Option<ClipId>,
        source: SourceId,
        before: MomentNote,
    ) -> Self {
        Self {
            master,
            clip,
            source,
            voice: before.voice.clone(),
            drawings: before.drawings.clone(),
            texts: before.texts(),
            chosen: 0,
            before,
            recorded: false,
        }
    }

    /// Its texts with the one in the field as it is there now.
    fn texts_now(&self, b: &NotesBridge) -> Vec<NoteWords> {
        let mut texts = self.texts.clone();
        if let Some(t) = texts.get_mut(self.chosen) {
            t.text = b.get_text().into();
            t.size = NoteSize::from_index(b.get_text_size() - 1);
        }
        texts
    }

    /// The note as it is in the field now, also with texts that are empty yet.
    fn note(&self, b: &NotesBridge) -> MomentNote {
        let note = MomentNote {
            frame: self.before.frame,
            seconds: chosen_time(&b.get_seconds()),
            freeze: b.get_freeze(),
            voice: self.voice.clone(),
            drawings: self.drawings.clone(),
            // Without a drawing there is nothing to remember it for.
            pen: if self.drawings.is_empty() {
                self.before.pen
            } else {
                chosen_pen(b)
            },
            ..MomentNote::default()
        };
        note.with_texts(self.texts_now(b))
    }

    /// Takes the voice away, and its sound if that was recorded just now.
    fn forget_voice(&mut self) {
        if let Some(v) = self.voice.take().filter(|_| self.recorded) {
            let _ = std::fs::remove_file(&v.sound);
        }
        self.recorded = false;
    }

    /// Whether this is worth keeping, and new.
    fn is_changed(&self, note: &MomentNote) -> bool {
        *note != self.before && !(note.is_empty() && self.before.is_empty())
    }

    fn is_about(&self, note: &NoteItem) -> bool {
        to_i32(self.clip.map_or(0, |id| id.0)) == note.clip
            && to_i32(self.before.frame) == note.frame
    }
}

/// The note in the open field, shown as it is there where its video stands.
pub(super) struct OpenNote {
    /// Frame of the comparison; `None` in the Clip Editor.
    pub master: Option<i64>,
    pub clip: Option<ClipId>,
    pub note: MomentNote,
}

/// How fast the field says that its drawings come up.
fn chosen_pen(b: &NotesBridge) -> PenPace {
    PenPace::from_index(b.get_pen_pace()).unwrap_or_default()
}

/// The seconds in the field; `None` for those that come by themselves.
fn chosen_time(typed: &str) -> Option<f64> {
    let (least, most) = crate::model::coaching::NOTE_TIMES;
    let s: f64 = typed.trim().replace(',', ".").parse().ok()?;
    (s.is_finite() && s > 0.0).then(|| (s.clamp(least, most) * 10.0).round() / 10.0)
}

/// "3" or "3.5".
fn seconds_text(s: f64) -> String {
    let s = format!("{s:.1}");
    s.strip_suffix(".0").map_or(s.clone(), str::to_owned)
}

/// What else there is to know of a note in a list.
fn about(n: &MomentNote) -> String {
    let time = seconds_text(n.shown_for());
    let time = match (n.freeze, n.seconds.is_some()) {
        (true, _) => Some(format!("freezes {time} s")),
        (false, true) => Some(format!("shows {time} s")),
        (false, false) => None,
    };
    let voice = n.voice.as_ref();
    let voice = voice.map(|v| format!("voice {}", super::voice_ui::length(v.seconds)));
    let drawn = (!n.drawings.is_empty()).then(|| "drawing".to_owned());
    let all: Vec<_> = voice.into_iter().chain(drawn).chain(time).collect();
    all.join(" · ")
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
pub(super) fn run_name(p: &Project, i: usize) -> String {
    let name = full_name(p, i);
    if name.chars().count() > 24 {
        name.chars().take(23).chain(['…']).collect()
    } else {
        name
    }
}

/// The notes to show for layer `i` at comparison frame `master`, with the one
/// that is being written.
pub(super) fn seen_notes<'a>(
    p: &'a Project,
    i: usize,
    sample: &LayerSample,
    master: i64,
    opts: &CompareOpts,
    open: Option<&'a OpenNote>,
) -> Vec<SeenNote<'a>> {
    let layer = &p.comparison[i];
    let standing = !matches!(opts.notes, NotesShown::Playing(_));
    let still = NotesPlaying {
        paces: opts.paces,
        ..NotesPlaying::AS_FILMED
    };
    let how = match opts.notes {
        NotesShown::Off => None,
        NotesShown::Here => Some(still),
        NotesShown::Playing(how) => Some(how),
    };
    let mut seen = how.map_or_else(Vec::new, |how| {
        p.layer_notes(layer, sample, master, opts.timing, how, standing)
    });
    let open =
        open.filter(|o| standing && o.clip == Some(layer.clip_id) && o.master == Some(master));
    if let Some(OpenNote { note, .. }) = open {
        seen.retain(|s| s.note.frame != note.frame);
        let since = f64::INFINITY;
        seen.push(SeenNote { note, since });
    }
    seen
}

/// The texts of `notes` about layer `i`.
pub(super) fn note_texts(p: &Project, i: usize, notes: &[SeenNote], usual: NoteSize) -> Vec<VNote> {
    let [r, g, b] = p.layer_rgb(i);
    let clip = Some(p.comparison[i].clip_id);
    let mut all = Vec::new();
    for n in notes {
        for (k, text) in texts_of(n.note, clip, usual).into_iter().enumerate() {
            // The colour says whose the others are.
            let who = if k == 0 {
                run_name(p, i)
            } else {
                String::new()
            };
            all.push(VNote {
                who,
                color: [r, g, b, 255],
                ..text
            });
        }
    }
    all
}

/// What is written in a note.
fn texts_of(n: &MomentNote, clip: Option<ClipId>, usual: NoteSize) -> Vec<VNote> {
    let texts = n.texts().into_iter().enumerate();
    let texts = texts.filter(|(_, t)| !t.text.trim().is_empty());
    texts
        .map(|(part, t)| VNote {
            text: t.text.trim().to_owned(),
            size: t.size.unwrap_or(usual),
            place: t.place,
            clip,
            frame: n.frame,
            part,
            ..VNote::default()
        })
        .collect()
}

/// What is drawn of `notes` now, in the frame of their clip.
pub(super) fn note_drawings(notes: &[SeenNote]) -> Vec<TelestratorShape> {
    let drawn = notes.iter().flat_map(|n| n.note.drawn(n.since));
    drawn.collect()
}

/// Rows that draw `notes`.
pub(super) fn note_rows(notes: &[VNotes]) -> Vec<NoteArea> {
    notes
        .iter()
        .map(|n| {
            let row = |n: &VNote| {
                let at = n.place.unwrap_or(Pt::new(0.5, 1.0));
                NoteText {
                    who: n.who.as_str().into(),
                    text: n.text.as_str().into(),
                    color: color(n.color),
                    factor: n.size.factor(),
                    x: at.x,
                    y: at.y,
                    clip: to_i32(n.clip.map_or(0, |id| id.0)),
                    frame: to_i32(n.frame),
                    part: to_i32(n.part),
                }
            };
            let rows = |placed: bool| {
                let rows = n.notes.iter().filter(|n| n.place.is_some() == placed);
                model(rows.map(row).collect())
            };
            NoteArea {
                x: n.area.x,
                y: n.area.y,
                w: n.area.w,
                h: n.area.h,
                notes: rows(false),
                placed: rows(true),
            }
        })
        .collect()
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let b = ui.global::<NotesBridge>();
    on!(ctrl, b, on_go, |c, n: NoteItem| c.go_to_note(&n));
    on!(ctrl, b, on_change, |c, n: NoteItem| c.change_note(&n));
    on!(ctrl, b, on_remove, |c, n: NoteItem| {
        let clip = u64::try_from(n.clip).ok().filter(|id| *id > 0).map(ClipId);
        let nothing = MomentNote {
            frame: u64::try_from(n.frame).unwrap_or(0),
            ..MomentNote::default()
        };
        if c.put_note(clip, nothing) {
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
    b.on_time_by_itself(|text, others, voice, pen| {
        let voice = (voice > 0.0).then_some(f64::from(voice));
        let letters = text.trim().chars().count() + usize::try_from(others).unwrap_or(0);
        seconds_text(MomentNote::time_by_itself(letters, voice, f64::from(pen))).into()
    });
    on!(ctrl, b, on_choose_text, |c, i: i32| {
        if let Some(i) = row(i) {
            c.change_texts(|w| w.chosen = i);
        }
    });
    on!(ctrl, b, on_add_text, |c| c.change_texts(|w| {
        // Somewhere else than the last one, to be dragged where it belongs.
        let down = (w.texts.len() - 1) % 5;
        w.texts.push(NoteWords {
            place: Some(Pt::new(0.5, 0.2 + 0.15 * down as f32)),
            ..NoteWords::default()
        });
        w.chosen = w.texts.len() - 1;
    }));
    on!(ctrl, b, on_remove_text, |c| c.change_texts(|w| {
        if w.texts.len() > 1 {
            w.texts.remove(w.chosen);
            w.chosen = w.chosen.min(w.texts.len() - 1);
        }
    }));
    on!(ctrl, b, on_edited, |c| c.refresh_note_view());
    on!(ctrl, b, on_pen_pace_chosen, |c| {
        // The next note that is drawn in begins with it.
        c.with_ui(|ui| {
            let b = ui.global::<NotesBridge>();
            b.set_usual_pen_pace(b.get_pen_pace());
            super::settings::save(ui);
        });
        let open = c.writing.borrow();
        if let Some(w) = open.as_ref() {
            c.with_ui(|ui| show_drawn(&ui.global::<NotesBridge>(), &w.drawings));
        }
        drop(open);
        c.focus_note();
    });
    on!(ctrl, b, on_usual_size_chosen, |c| {
        c.with_ui(super::settings::save);
        c.refresh_editor_overlay();
        c.refresh_compare_frame();
    });
    on!(ctrl, b, on_text_moved, |c, n: NoteText, x: f32, y: f32| c
        .place_note(&n, Some(Pt::new(x, y))));
    on!(ctrl, b, on_to_bottom, |c| {
        c.change_texts(|w| w.texts[w.chosen].place = None);
    });
    on!(ctrl, b, on_choose_pen, |c, tool| c.choose_note_pen(tool));
    on!(ctrl, b, on_undo_drawing, |c| {
        c.take_back_in_note(false);
        c.focus_note();
    });
    on!(ctrl, b, on_clear_drawing, |c| {
        c.take_back_in_note(true);
        c.focus_note();
    });
    #[cfg(feature = "ffmpeg")]
    super::note_voice::bind(ctrl, ui);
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
                    let before = here.cloned().unwrap_or(MomentNote {
                        frame: ed.frame,
                        ..MomentNote::default()
                    });
                    let writing = Writing::new(None, ed.editing, s.id, before);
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
        let opts = self.compare_opts();
        let chosen = self
            .ui
            .upgrade()
            .and_then(|ui| row(ui.global::<NotesBridge>().get_run()));
        let found = {
            let st = self.state.borrow();
            let p = &st.project;
            let master = st.compare.master;
            let samples = p.layer_samples(master, opts.timing, opts.framed());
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
                let writing = compared_note(p, i, master, opts.timing, known.map(|k| k.1))?;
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
        let Some(mut other) = other else { return };
        b.set_changing(!other.before.is_empty());
        b.set_run(i);
        // What was typed and said so far stays.
        if was.is_changed(&was.note(&b).tidied()) || self.note_recording() {
            if was.voice.is_some() {
                (other.voice, other.recorded) = (was.voice.take(), was.recorded);
            }
            if !was.drawings.is_empty() {
                other.drawings = std::mem::take(&mut was.drawings);
            } else if !other.drawings.is_empty() {
                b.set_pen_pace(other.before.pen.index());
            }
            let place = other.texts[0].place;
            (other.texts, other.chosen) = (was.texts_now(&b), was.chosen);
            other.texts[0].place = other.texts[0].place.or(place);
            show_voice(&b, other.voice.as_ref());
            show_drawn(&b, &other.drawings);
        } else {
            show_note(&b, &other.before);
        }
        show_texts(&b, &other);
        *was = other;
        drop(open);
        self.refresh_note_view();
    }

    fn open_note(&self, writing: Writing, moment: &str, runs: Vec<NoteRun>, run: usize) {
        self.with_ui(|ui| {
            let b = ui.global::<NotesBridge>();
            b.set_moment(moment.into());
            show_note(&b, &writing.before);
            show_texts(&b, &writing);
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
        self.refresh_note_view();
    }

    /// Shows the note of the open field as it is there now.
    pub(super) fn refresh_note_view(&self) {
        if self.current_tab() == 0 {
            self.refresh_editor_overlay();
        } else {
            self.refresh_compare_frame();
        }
    }

    /// The note in the open field, with what is being drawn just now.
    pub(super) fn open_note_shown(&self) -> Option<OpenNote> {
        let open = self.writing.borrow();
        let (w, ui) = (open.as_ref()?, self.ui.upgrade()?);
        let mut note = w.note(&ui.global::<NotesBridge>());
        note.drawings
            .extend(self.state.borrow().compare.tele_draft.clone());
        Some(OpenNote {
            master: w.master,
            clip: w.clip,
            note,
        })
    }

    /// Changes the texts of the note being written, or which one is in the
    /// field.
    fn change_texts(&self, change: impl FnOnce(&mut Writing)) {
        let Some(ui) = self.ui.upgrade() else { return };
        let b = ui.global::<NotesBridge>();
        if let Some(w) = self.writing.borrow_mut().as_mut() {
            w.texts = w.texts_now(&b);
            change(w);
            w.chosen = w.chosen.min(w.texts.len() - 1);
            show_texts(&b, w);
        }
        self.refresh_note_view();
        self.focus_note();
    }

    /// The text of a note was dragged to `at` in its part of the picture.
    fn place_note(&self, n: &NoteText, at: Option<Pt>) {
        let clip = u64::try_from(n.clip).ok().filter(|id| *id > 0).map(ClipId);
        let frame = u64::try_from(n.frame).unwrap_or(0);
        let at = at.map(|p| Pt::new(p.x.clamp(0.0, 1.0), p.y.clamp(0.0, 1.0)));
        let part = row(n.part).unwrap_or(0);
        let open = |w: &Writing| w.clip == clip && w.before.frame == frame;
        if self.writing.borrow().as_ref().is_some_and(open) {
            // The one that was dragged is the one to go on with.
            self.change_texts(|w| {
                if let Some(t) = w.texts.get_mut(part) {
                    t.place = at;
                    w.chosen = part;
                }
            });
            return;
        }
        if let Some(note) = self.note_at(clip, frame) {
            let mut texts = note.texts();
            if let Some(t) = texts.get_mut(part) {
                t.place = at;
            }
            self.put_note(clip, note.with_texts(texts));
            self.end_undo_step();
        }
    }

    /// The note of a clip (`None`: the one being cut) at a frame of its video.
    fn note_at(&self, clip: Option<ClipId>, frame: u64) -> Option<MomentNote> {
        let st = self.state.borrow();
        let cut = match clip {
            Some(id) => st.project.clip(id)?,
            None => &st.editor.draft,
        };
        cut.moment_notes.iter().find(|n| n.frame == frame).cloned()
    }

    /// A note was dragged along the timeline to `to`, a frame of its video.
    pub(super) fn move_note(&self, clip: Option<ClipId>, frame: u64, to: u64) {
        self.keep_open_note();
        if to == frame {
            return;
        }
        let Some(note) = self.note_at(clip, frame) else {
            return;
        };
        let free = {
            let st = self.state.borrow();
            let cut = match clip {
                Some(id) => st.project.clip(id),
                None => Some(&st.editor.draft),
            };
            cut.and_then(|c| c.free_note_frame(frame, to))
        };
        let Some(to) = free else { return };
        let nothing = MomentNote {
            frame,
            ..MomentNote::default()
        };
        self.put_note(clip, nothing);
        self.put_note(clip, MomentNote { frame: to, ..note });
        self.end_undo_step();
        self.set_status(format!(
            "Note moved ({} brings it back)",
            crate::sys::ctrl!("Z")
        ));
    }

    /// Whether a note is being written in the view on screen: what is drawn
    /// belongs to it.
    pub(super) fn draws_in_note(&self) -> bool {
        let open = self.writing.borrow();
        let editor = self.current_tab() == 0;
        open.as_ref().is_some_and(|w| w.master.is_none() == editor)
    }

    /// Where the note being written belongs: its clip, and the frame at which
    /// its video has to stand.
    pub(super) fn written_at(&self) -> Option<(Option<ClipId>, i64)> {
        let open = self.writing.borrow();
        let w = open.as_ref()?;
        Some((w.clip, w.master.unwrap_or(w.before.frame as i64)))
    }

    /// Takes up a pen for the note being written, or puts it down.
    fn choose_note_pen(&self, tool: crate::TeleTool) {
        if self.current_tab() == 0 {
            let pen = |ui: &AppWindow| ui.global::<NotesBridge>().get_pen();
            let same = self.ui.upgrade().is_some_and(|ui| pen(&ui) == tool);
            self.set_tool(super::Tool::Off);
            let tool = if same { crate::TeleTool::None } else { tool };
            self.with_ui(|ui| ui.global::<NotesBridge>().set_pen(tool));
            self.pen_changed();
        } else {
            self.select_tele_tool(tool);
        }
    }

    /// Something was drawn for the note being written.
    pub(super) fn draw_in_note(&self, shape: TelestratorShape) {
        self.change_drawings(|all| all.push(shape));
        // The next letter typed is for the text again.
        self.focus_note();
    }

    /// Takes back the last thing drawn in the note being written, or `all`.
    /// `false` if there is nothing.
    pub(super) fn take_back_in_note(&self, all: bool) -> bool {
        let empty = |w: &Writing| w.drawings.is_empty();
        if self.writing.borrow().as_ref().is_none_or(empty) {
            return false;
        }
        self.change_drawings(|drawn| {
            if all {
                drawn.clear();
            } else {
                drawn.pop();
            }
        });
        true
    }

    fn change_drawings(&self, change: impl FnOnce(&mut Vec<TelestratorShape>)) {
        if let Some(w) = self.writing.borrow_mut().as_mut() {
            change(&mut w.drawings);
            self.with_ui(|ui| show_drawn(&ui.global::<NotesBridge>(), &w.drawings));
        }
        self.refresh_note_view();
    }

    /// The note in the open field has this voice now, recorded just before, or
    /// none.
    #[cfg(feature = "ffmpeg")]
    pub(super) fn set_written_voice(&self, voice: Option<NoteVoice>) {
        let mut open = self.writing.borrow_mut();
        let Some(w) = open.as_mut() else { return };
        self.with_ui(|ui| show_voice(&ui.global::<NotesBridge>(), voice.as_ref()));
        w.forget_voice();
        (w.recorded, w.voice) = (voice.is_some(), voice);
    }

    /// Gives the keyboard to the open field.
    pub(super) fn focus_note(&self) {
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
        self.leave_note_voice();
        if let Some(mut w) = self.end_writing() {
            w.forget_voice();
        }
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
        self.with_ui(|ui| {
            let b = ui.global::<NotesBridge>();
            b.set_writing(-1);
            b.set_pen(crate::TeleTool::None);
            // What is drawn from now on does not belong to it.
            let compare = ui.global::<crate::CompareBridge>();
            if writing.master.is_some() {
                compare.set_active_tele_tool(crate::TeleTool::None);
            }
        });
        self.pen_changed();
        if !self.track_queue.borrow().is_empty() {
            // Not now: that opens another clip.
            let _ = slint::invoke_from_event_loop(|| with_controller(|c| c.go_on_tracking()));
        }
        Some(writing)
    }

    fn note_written(&self) -> bool {
        self.leave_note_voice();
        let (Some(ui), Some(w)) = (self.ui.upgrade(), self.end_writing()) else {
            return false;
        };
        let note = w.note(&ui.global::<NotesBridge>()).tidied();
        if !w.is_changed(&note) {
            return false;
        }
        let (text, gone) = (note.all_text(), note.is_empty());
        let there = w.clip.is_some() || {
            let ed = &self.state.borrow().editor;
            ed.editing.is_none() && ed.active == Some(w.source)
        };
        if there && self.put_note(w.clip, note) {
            self.set_status(match (w.before.is_empty(), gone) {
                (true, _) => "Note written",
                (false, true) => "Note removed",
                (false, false) => "Note changed",
            });
            // What comes next can be undone without losing it.
            self.end_undo_step();
            return true;
        }
        if !gone {
            self.set_error(format!(
                "A note could not be written, because its clip is not there any more: “{text}”"
            ));
        }
        false
    }

    /// Writes a note of a clip (`None`: the one being cut) and shows it
    /// everywhere. `false` if there is no such clip.
    fn put_note(&self, clip: Option<ClipId>, note: MomentNote) -> bool {
        {
            let mut st = self.state.borrow_mut();
            let st = &mut *st;
            // The clip open in the Clip Editor is a copy that is written back.
            let open = st.editor.editing == clip;
            if open {
                st.editor.draft.put_note(note.clone());
            }
            match clip.and_then(|id| st.project.clip_mut(id)) {
                Some(c) => c.put_note(note),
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
        let paces = self.uses_paces();
        let (items, here, gone, frame) = {
            let st = self.state.borrow();
            let ed = &st.editor;
            let fps = ed
                .active
                .and_then(|id| st.project.source(id))
                .map(|s| s.fps)
                .unwrap_or_default();
            let sync = ed.mark_sync.or(ed.mark_in).unwrap_or(0) as i64;
            let pace = if paces {
                ed.draft.pace()
            } else {
                Pace::default()
            };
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
                    text: n.all_text().into(),
                    about: about(n).into(),
                    color: color(crate::overlay::NOTE_COLOR),
                    until: to_i32(n.gone_at(n.frame as i64, &pace, fps)),
                    outside: !inside.contains(&n.frame),
                    ..NoteItem::default()
                })
                .collect();
            let here = ed.draft.moment_notes.iter().any(|n| n.frame == ed.frame);
            let gone = self.writing.borrow().as_ref().is_some_and(|w| {
                w.master.is_none() && (w.clip != ed.editing || ed.active != Some(w.source))
            });
            (items, here, gone, ed.frame)
        };
        if gone && self.keep_open_note() {
            return; // the list was made again with it
        }
        self.with_ui(|ui| {
            let b = ui.global::<NotesBridge>();
            b.set_clip_note_here(here);
            b.set_clip_now(to_i32(frame));
            if !same_rows(&b.get_clip_notes(), &items) {
                b.set_clip_notes(model(items));
            }
        });
    }

    /// The list of all compared runs' notes. Puts the field away if the runs to choose
    /// from are not those any more.
    pub(super) fn refresh_compared_notes(&self, opts: &CompareOpts) {
        let (items, names) = {
            let st = self.state.borrow();
            let p = st.shown();
            let fps = p.master_fps();
            let pace = if opts.paces {
                p.pace(opts.timing)
            } else {
                Pace::default()
            };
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
                    text: n.all_text().into(),
                    about: about(n).into(),
                    until: to_i32(n.gone_at(at, &pace, fps)),
                    outside: false,
                })
                .collect();
            let names = (0..p.comparison.len()).map(|i| full_name(p, i));
            (items, names.collect::<Vec<_>>())
        };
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
        None => p.note_here(layer, &sample, master, timing),
    };
    let before = there.cloned().unwrap_or(MomentNote {
        frame: sample.frame,
        ..MomentNote::default()
    });
    Some(Writing::new(
        Some(master),
        Some(clip.id),
        sample.source,
        before,
    ))
}

/// Puts a note into the field.
fn show_note(b: &NotesBridge, note: &MomentNote) {
    b.set_freeze(note.freeze);
    b.set_seconds(note.seconds.map(seconds_text).unwrap_or_default().into());
    b.set_pen_pace(if note.drawings.is_empty() {
        b.get_usual_pen_pace()
    } else {
        note.pen.index()
    });
    show_drawn(b, &note.drawings);
    show_voice(b, note.voice.as_ref());
}

/// Puts the chosen text of a note into the field, and the others beside it.
fn show_texts(b: &NotesBridge, w: &Writing) {
    /// Letters of a text that tell which one it is.
    const MOST: usize = 12;
    let name = |(i, t): (usize, &NoteWords)| -> slint::SharedString {
        let line = t.text.trim().lines().next().unwrap_or_default();
        if line.is_empty() {
            format!("Text {}", i + 1).into()
        } else if line.chars().count() > MOST {
            let start: String = line.chars().take(MOST - 1).collect();
            format!("{}…", start.trim_end()).into()
        } else {
            line.into()
        }
    };
    let Some(chosen) = w.texts.get(w.chosen) else {
        return;
    };
    b.set_texts(model(w.texts.iter().enumerate().map(name).collect()));
    b.set_text_index(to_i32(w.chosen));
    let others = w.texts.iter().enumerate().filter(|(i, _)| *i != w.chosen);
    let letters = others.map(|(_, t)| t.text.trim().chars().count());
    b.set_other_letters(to_i32(letters.sum::<usize>()));
    b.set_text(chosen.text.as_str().into());
    b.set_text_size(chosen.size.map_or(0, |s| s.index() + 1));
    b.set_placed(chosen.place.is_some());
}

fn show_drawn(b: &NotesBridge, drawings: &[TelestratorShape]) {
    b.set_drawn(to_i32(drawings.len()));
    let seconds = chosen_pen(b).seconds(drawings);
    b.set_drawing_seconds(seconds as f32);
}

fn show_voice(b: &NotesBridge, voice: Option<&NoteVoice>) {
    let seconds = voice.map_or(0.0, |v| v.seconds);
    b.set_voice_seconds(seconds as f32);
    b.set_voice_length(super::voice_ui::length(seconds).into());
}

/// The notes to show over the Clip Editor's picture, with the one that is
/// being written.
pub(super) fn editor_notes<'a>(
    ed: &'a EditorSession,
    project: &Project,
    paces: bool,
    waited: f64,
    open: Option<&'a OpenNote>,
) -> Vec<SeenNote<'a>> {
    let Some(fps) = ed.active.and_then(|id| project.source(id)).map(|s| s.fps) else {
        return Vec::new();
    };
    let all = ed.draft.moment_notes.iter();
    let all = all.map(|n| (n.frame as i64, n));
    let here = ed.frame as i64;
    let pace = if paces {
        ed.draft.pace()
    } else {
        Pace::default()
    };
    // Where one is being written the video stands still, also if it was stopped
    // there just now.
    let open = open.filter(|o| o.master.is_none() && o.note.frame == ed.frame);
    if ed.rolling && (open.is_none() || ed.shuttle != 0) {
        let how = NotesPlaying {
            paces,
            freezes: (0..=1).contains(&ed.shuttle),
            waited,
            ..NotesPlaying::AS_FILMED
        };
        return notes_playing(all, here, fps, &pace, how);
    }
    let all = all.filter(|(at, _)| open.is_none() || *at != here);
    let mut seen = notes_playing(all, here, fps, &pace, NotesPlaying::AS_FILMED);
    seen.extend(open.map(|o| SeenNote {
        note: &o.note,
        since: 0.0,
    }));
    all_there(&mut seen);
    seen
}

/// Their texts.
pub(super) fn editor_note_texts(
    ed: &EditorSession,
    notes: &[SeenNote],
    usual: NoteSize,
) -> Vec<VNote> {
    let texts = notes.iter();
    texts
        .flat_map(|n| texts_of(n.note, ed.editing, usual))
        .map(|n| VNote {
            color: crate::overlay::NOTE_COLOR,
            ..n
        })
        .collect()
}
