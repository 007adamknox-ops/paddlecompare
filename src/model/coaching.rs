//! What a coach adds to the runs: notes at a moment, spoken comments with
//! drawings, and the official times from the race.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{
    Annotation, ClipCut, ClipId, ComparisonLayer, FrameRate, LayerSample, Pace, Project, Pt,
    Shapes, SourceId, TelestratorShape, Timing,
};

/// A remark at one frame of a clip's own video, so that it stays with the
/// moment whatever the clip is lined up on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MomentNote {
    pub frame: u64,
    pub text: String,
    /// How long it stays on screen, in seconds. By itself as long as it takes
    /// to read, or to hear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    /// The video waits here for that long.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub freeze: bool,
    /// Spoken as well, or instead of written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<NoteVoice>,
    /// Drawn on the clip's own picture, in the order in which it was drawn.
    /// It draws itself again while the note shows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drawings: Vec<TelestratorShape>,
    /// How fast it does that.
    #[serde(default, skip_serializing_if = "PenPace::is_by_hand")]
    pub pen: PenPace,
    /// How large its text is; `None` = as the user has all notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<NoteSize>,
    /// Where the middle of its text is in the picture that is shown, `0..=1`;
    /// `None` = at the bottom.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Pt>,
    /// More texts, each with a size and a place of its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more: Vec<NoteWords>,
}

/// One of the texts of a note.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NoteWords {
    pub text: String,
    /// As those of the note itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<NoteSize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Pt>,
}

/// How large the text of a note is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteSize {
    Small,
    #[default]
    Medium,
    Large,
    VeryLarge,
}

impl NoteSize {
    pub const ALL: [Self; 4] = [Self::Small, Self::Medium, Self::Large, Self::VeryLarge];

    /// By its position in the lists of the window.
    pub fn from_index(i: i32) -> Option<Self> {
        Self::ALL.get(usize::try_from(i).ok()?).copied()
    }

    pub fn index(self) -> i32 {
        self as i32
    }

    /// How many times as large as a medium one.
    pub fn factor(self) -> f32 {
        match self {
            Self::Small => 0.75,
            Self::Medium => 1.0,
            Self::Large => 1.5,
            Self::VeryLarge => 2.1,
        }
    }
}

/// How fast what is drawn in a note comes up again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PenPace {
    /// All of it together with the note.
    AtOnce,
    Quarter,
    Half,
    /// About as fast as it is drawn by hand.
    #[default]
    ByHand,
    Double,
    Fourfold,
}

impl PenPace {
    pub const ALL: [Self; 6] = [
        Self::AtOnce,
        Self::Quarter,
        Self::Half,
        Self::ByHand,
        Self::Double,
        Self::Fourfold,
    ];

    /// By its position in the list of the window.
    pub fn from_index(i: i32) -> Option<Self> {
        Self::ALL.get(usize::try_from(i).ok()?).copied()
    }

    pub fn index(self) -> i32 {
        self as i32
    }

    fn is_by_hand(&self) -> bool {
        *self == Self::ByHand
    }

    /// How many times as fast as by hand; `None` = at once.
    fn speed(self) -> Option<f64> {
        match self {
            Self::AtOnce => None,
            Self::Quarter => Some(0.25),
            Self::Half => Some(0.5),
            Self::ByHand => Some(1.0),
            Self::Double => Some(2.0),
            Self::Fourfold => Some(4.0),
        }
    }

    /// How long drawing `shapes` takes, in seconds.
    pub fn seconds(self, shapes: &[TelestratorShape]) -> f64 {
        let by_hand: f64 = shapes.iter().map(TelestratorShape::pen_seconds).sum();
        self.speed().map_or(0.0, |s| by_hand / s)
    }
}

/// The spoken part of a note.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NoteVoice {
    /// The sound file, which belongs to the app and not to the user's videos.
    pub sound: PathBuf,
    /// Where it is relative to the project file: only filled in when saving.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative_path: Option<PathBuf>,
    pub seconds: f64,
}

impl NoteVoice {
    /// A note is a remark and not a talk, in seconds.
    pub const LONGEST: f64 = 300.0;
}

/// A sound file that belongs to a project, wherever in it that is.
pub struct SoundFile<'a> {
    pub sound: &'a mut PathBuf,
    pub relative_path: &'a mut Option<PathBuf>,
    /// What the user knows it as.
    pub name: String,
}

/// The shortest and longest time a note can be given, in seconds.
pub const NOTE_TIMES: (f64, f64) = (0.5, 60.0);
/// How many notes of a run show at once, so that they never cover the picture.
const NOTES_AT_ONCE: usize = 3;

/// How the video goes on while notes are to be seen in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NotesPlaying {
    /// Seconds of the run per second, apart from slow and fast parts.
    pub speed: f64,
    /// Whether there are slow and fast parts.
    pub paces: bool,
    /// Whether it waits at the notes that say so.
    pub freezes: bool,
    /// For how many seconds it has been waiting where it is.
    pub waited: f64,
}

/// A note that is to be seen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeenNote<'a> {
    pub note: &'a MomentNote,
    /// For how long it has shown, in seconds; infinite where the video stands
    /// still, and everything of the note is there.
    pub since: f64,
}

impl NotesPlaying {
    /// As it is played by itself, at normal speed.
    pub const AS_FILMED: Self = Self {
        speed: 1.0,
        paces: true,
        freezes: true,
        waited: 0.0,
    };
}

impl MomentNote {
    /// All of it is drawn after this share of the time it shows.
    const DRAWN_BY: f64 = 0.7;

    #[cfg(test)]
    pub fn written(frame: u64, text: &str) -> Self {
        Self {
            frame,
            text: text.to_owned(),
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.letters() == 0 && self.voice.is_none() && self.drawings.is_empty()
    }

    /// All its texts, the first one first. There is always one, maybe empty.
    pub fn texts(&self) -> Vec<NoteWords> {
        let first = NoteWords {
            text: self.text.clone(),
            size: self.size,
            place: self.place,
        };
        std::iter::once(first).chain(self.more.clone()).collect()
    }

    /// The note with these texts instead.
    pub fn with_texts(mut self, texts: Vec<NoteWords>) -> Self {
        let mut texts = texts.into_iter();
        let first = texts.next().unwrap_or_default();
        (self.text, self.size, self.place) = (first.text, first.size, first.place);
        self.more = texts.collect();
        self
    }

    /// The note without empty texts, and without space around the others.
    pub fn tidied(self) -> Self {
        let mut texts = self.texts();
        for t in &mut texts {
            t.text = t.text.trim().to_owned();
        }
        // The first one stays if there is nothing else.
        let first = texts.first().cloned();
        texts.retain(|t| !t.text.is_empty());
        if texts.is_empty() {
            texts.extend(first);
        }
        self.with_texts(texts)
    }

    /// Everything that is written in it.
    pub fn all_text(&self) -> String {
        let texts = std::iter::once(&self.text).chain(self.more.iter().map(|t| &t.text));
        let texts = texts.map(|t| t.trim()).filter(|t| !t.is_empty());
        texts.collect::<Vec<_>>().join("\n")
    }

    /// How many letters that is.
    pub fn letters(&self) -> usize {
        let texts = std::iter::once(&self.text).chain(self.more.iter().map(|t| &t.text));
        texts.map(|t| t.trim().chars().count()).sum()
    }

    /// How long drawing all of it takes, in seconds.
    pub fn pen_seconds(&self) -> f64 {
        self.pen.seconds(&self.drawings)
    }

    /// What is drawn of it `since` seconds after it came up. All of it is there
    /// well before the note goes.
    pub fn drawn(&self, since: f64) -> Vec<TelestratorShape> {
        let Some(speed) = self.pen.speed() else {
            return self.drawings.clone();
        };
        let all = self.pen_seconds();
        let quicker = (all / (Self::DRAWN_BY * self.shown_for()).max(0.1)).max(1.0);
        let mut left = since * quicker * speed;
        let mut out = Vec::new();
        for shape in &self.drawings {
            if left <= 0.0 {
                break;
            }
            let takes = shape.pen_seconds();
            out.push(shape.part(left / takes));
            left -= takes;
        }
        out
    }

    /// Whether the picture of the note still changes `since` seconds after it
    /// came up.
    pub fn is_drawing(&self, since: f64) -> bool {
        self.pen != PenPace::AtOnce && !self.drawings.is_empty() && since < self.shown_for()
    }

    /// How long it stays on screen if nothing else was chosen: as long as the
    /// voice speaks, else long enough to notice and read it. With something
    /// drawn, which takes `pen` seconds, there is time to look at that.
    pub fn time_by_itself(letters: usize, voice: Option<f64>, pen: f64) -> f64 {
        /// Letters read in a second, slowly.
        const READ: f64 = 14.0;
        /// For the finished drawing, in seconds.
        const LOOK: f64 = 2.0;
        // In halves, as it can be chosen.
        let halves = |s: f64| (s * 2.0).ceil() / 2.0;
        let looked = if pen > 0.0 {
            halves((pen + LOOK).max(pen / Self::DRAWN_BY)).min(30.0)
        } else {
            0.0
        };
        let read = 1.5 + letters as f64 / READ;
        voice
            .unwrap_or_else(|| halves(read).clamp(3.0, 15.0))
            .max(looked)
    }

    /// The frame at which it is gone again if it comes at frame `at` of
    /// something that goes on like `pace`.
    pub fn gone_at(&self, at: i64, pace: &Pace, fps: FrameRate) -> i64 {
        if self.freeze {
            at + 1
        } else {
            pace.after(at, self.shown_for(), fps).max(at + 1)
        }
    }

    /// How long it stays on screen, in seconds. Never less than it is spoken.
    pub fn shown_for(&self) -> f64 {
        let voice = self.voice.as_ref().map(|v| v.seconds);
        match self.seconds {
            Some(s) => s
                .clamp(NOTE_TIMES.0, NOTE_TIMES.1)
                .max(voice.unwrap_or(0.0)),
            None => Self::time_by_itself(self.letters(), voice, self.pen_seconds()),
        }
    }
}

impl ClipCut {
    /// The notes within the clip, from In to Out.
    pub fn kept_notes(&self) -> impl Iterator<Item = &MomentNote> {
        self.moment_notes
            .iter()
            .filter(|n| (self.in_frame..=self.out_frame).contains(&n.frame))
    }

    /// Where a note is, in seconds from the main sync point.
    pub fn note_seconds(&self, note: &MomentNote, fps: FrameRate) -> f64 {
        fps.frame_to_seconds(note.frame as i64 - self.sync_frame as i64)
    }

    /// The sound files of its notes.
    pub fn note_sounds_mut(&mut self) -> impl Iterator<Item = SoundFile<'_>> {
        let name = &self.name;
        self.moment_notes
            .iter_mut()
            .filter_map(|n| n.voice.as_mut())
            .map(move |v| SoundFile {
                sound: &mut v.sound,
                relative_path: &mut v.relative_path,
                name: format!("a voice note of {name}"),
            })
    }
}

impl Project {
    /// All sound files that belong to the project.
    pub fn sounds_mut(&mut self) -> impl Iterator<Item = SoundFile<'_>> {
        let talks = self.voice_overs.iter_mut().map(|v| SoundFile {
            sound: &mut v.sound,
            relative_path: &mut v.relative_path,
            name: v.name.clone(),
        });
        talks.chain(self.clips.iter_mut().flat_map(ClipCut::note_sounds_mut))
    }

    /// Where they are.
    pub fn sounds(&self) -> impl Iterator<Item = &PathBuf> {
        let notes = self.clips.iter().flat_map(|c| &c.moment_notes);
        let notes = notes.filter_map(|n| n.voice.as_ref()).map(|v| &v.sound);
        self.voice_overs.iter().map(|v| &v.sound).chain(notes)
    }
}

/// Those of `notes`, each with the frame at which it comes, to be seen while
/// playing at `here`. `pace` and `fps` are those of the same frames.
pub fn notes_playing<'a>(
    notes: impl Iterator<Item = (i64, &'a MomentNote)>,
    here: i64,
    fps: FrameRate,
    pace: &Pace,
    how: NotesPlaying,
) -> Vec<SeenNote<'a>> {
    let mut shown: Vec<_> = notes
        .filter_map(|(at, note)| {
            if note.freeze && how.freezes {
                let since = how.waited;
                return (at == here).then_some(SeenNote { note, since });
            }
            let since = pace.seconds(at, here, fps, how.speed);
            (0.0..note.shown_for())
                .contains(&since)
                .then_some(SeenNote { note, since })
        })
        .collect();
    shown.drain(..shown.len().saturating_sub(NOTES_AT_ONCE));
    shown
}

/// The picture stands still: nothing of these is still being drawn.
pub fn all_there(seen: &mut [SeenNote]) {
    for note in seen {
        note.since = f64::INFINITY;
    }
}

impl Project {
    /// The comparison frame at which `layer` comes to a note of its clip.
    pub(super) fn note_master(
        &self,
        layer: &ComparisonLayer,
        note: &MomentNote,
        timing: Timing,
    ) -> Option<i64> {
        let clip = self.clip(layer.clip_id)?;
        let fps = self.clip_source(clip)?.fps;
        self.master_frame_for(layer, clip.note_seconds(note, fps), timing)
    }

    /// The notes of all compared clips in the order in which they come, each
    /// with its comparison frame and layer.
    pub fn compared_notes(&self, timing: Timing) -> Vec<(i64, usize, &MomentNote)> {
        let mut all = Vec::new();
        for (i, layer) in self.comparison.iter().enumerate() {
            let notes = self.clip(layer.clip_id).into_iter();
            for note in notes.flat_map(ClipCut::kept_notes) {
                all.extend(
                    self.note_master(layer, note, timing)
                        .map(|at| (at, i, note)),
                );
            }
        }
        all.sort_by_key(|(at, i, _)| (*at, *i));
        all
    }

    /// The notes of `layer` to be seen at comparison frame `master`, where it
    /// shows `sample`: those of that moment, and those that came a little
    /// before. Where the picture is `standing`, all of them is there.
    pub fn layer_notes(
        &self,
        layer: &ComparisonLayer,
        sample: &LayerSample,
        master: i64,
        timing: Timing,
        how: NotesPlaying,
        standing: bool,
    ) -> Vec<SeenNote<'_>> {
        let Some(clip) = self.clip(layer.clip_id) else {
            return Vec::new();
        };
        let pace = match clip.kept_notes().next() {
            Some(_) if how.paces => self.pace(timing),
            _ => Pace::default(),
        };
        let notes = clip.kept_notes().filter_map(|n| {
            let here = standing && self.is_note_of(layer, n, sample, master, timing);
            let at = if here {
                master
            } else {
                self.note_master(layer, n, timing)?
            };
            Some((at, n))
        });
        let mut seen = notes_playing(notes, master, self.master_fps(), &pace, how);
        if standing {
            all_there(&mut seen);
        }
        seen
    }

    /// The note of exactly this moment.
    pub fn note_here(
        &self,
        layer: &ComparisonLayer,
        sample: &LayerSample,
        master: i64,
        timing: Timing,
    ) -> Option<&MomentNote> {
        let mut notes = self.clip(layer.clip_id)?.kept_notes();
        notes.find(|n| self.is_note_of(layer, n, sample, master, timing))
    }

    /// Between clips of different frame rates, a note's own frame may never be
    /// shown: it is then at the comparison frame nearest to it.
    fn is_note_of(
        &self,
        layer: &ComparisonLayer,
        note: &MomentNote,
        sample: &LayerSample,
        master: i64,
        timing: Timing,
    ) -> bool {
        (note.frame == sample.frame && !sample.held)
            || self.note_master(layer, note, timing) == Some(master)
    }
}

impl Project {
    /// Gives the clips the marks they had when `talk` was recorded. For a copy
    /// of the project that shows it.
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub fn mark_as_spoken(&mut self, talk: &VoiceOver) {
        let gates = talk.clips.iter().filter_map(|c| c.gates.as_ref());
        let gates: Vec<u64> = gates.flat_map(|g| g.keys().copied()).collect();
        for marks in &talk.clips {
            if let Some(clip) = self.clip_mut(marks.clip) {
                marks.mark(clip, &gates);
            }
        }
        // Also those that were taken off the course since.
        self.locked_gates = talk
            .clips
            .iter()
            .any(|c| c.gates.is_some())
            .then_some(gates);
    }

    /// Changes the marks that voice-overs keep of these `clips` along with the
    /// clips' own.
    pub(super) fn change_spoken(&mut self, clips: &[ClipId], how: impl Fn(&mut ClipCut)) {
        let marks = self.voice_overs.iter_mut().flat_map(|v| &mut v.clips);
        for c in marks.filter(|c| clips.contains(&c.clip)) {
            c.change(&how);
        }
    }
}

/// A spoken comment on the comparison: the voice, and what the picture did
/// and what was drawn meanwhile. All times in it are seconds into the
/// recording.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceOver {
    pub id: u64,
    pub name: String,
    /// The sound file, which belongs to the app and not to the user's videos.
    pub sound: PathBuf,
    /// Where it is relative to the project file: only filled in when saving.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative_path: Option<PathBuf>,
    pub seconds: f64,
    /// The comparison as it was at the start, bottom-most layer first.
    #[serde(default)]
    pub layers: Vec<ComparisonLayer>,
    /// How it was shown then.
    #[serde(default)]
    pub view: TalkView,
    /// Changes to the layers or the view while speaking, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<ViewCue>,
    /// What the picture did, in order.
    #[serde(default)]
    pub picture: Vec<PictureCue>,
    #[serde(default)]
    pub drawings: Vec<SpokenDrawing>,
    /// The marks of the clips it shows, as they were: times in `picture` count
    /// from them. A clip without any here is shown by the marks it has now.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<SpokenClip>,
    /// A clip it shows was removed from the project since.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clip_gone: bool,
}

/// How the comparison is shown: everything beside the layers that shapes the
/// picture. Lists are given by position, as in the window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TalkView {
    pub layout: i32,
    pub sync: usize,
    pub pauses: bool,
    pub gate_lock: bool,
    /// Where the split-screen line is, `0..=1`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wipe: Option<f32>,
    pub wipe_vertical: bool,
    pub zoom_inset: bool,
    pub stabilize: bool,
    /// Strobe ghosts: how many, and how many frames apart.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ghosts: Option<(u32, u32)>,
    /// Solid boats, with their sensitivity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub solid: Option<f32>,
    /// Match backgrounds.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub banks: bool,
    /// The picture shapes of the runs.
    #[serde(skip_serializing_if = "Shapes::is_own")]
    pub shapes: Shapes,
    pub trails: bool,
    pub line_gap: bool,
    pub hull: bool,
    pub hud: bool,
    pub markers: bool,
    pub gates: bool,
    pub water: bool,
    pub notes: bool,
    pub drawings: bool,
    pub mirror_drawings: bool,
}

impl TalkView {
    pub fn timing(&self) -> Timing {
        Timing {
            pauses: self.pauses,
            gate_lock: self.gate_lock,
            sync: self.sync.min(ClipCut::SYNC_SLOTS - 1),
        }
    }
}

/// The layers and view from `at` on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewCue {
    pub at: f64,
    pub layers: Vec<ComparisonLayer>,
    #[serde(default)]
    pub view: TalkView,
}

/// From `at` on, the comparison runs from `time` (seconds from the sync
/// point) at `speed`, until the next one. Speed 0 holds the picture.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PictureCue {
    pub at: f64,
    pub time: f64,
    pub speed: f64,
}

/// What decides which picture of a clip is seen at a moment of a voice-over.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpokenClip {
    pub clip: ClipId,
    pub in_frame: u64,
    pub out_frame: u64,
    pub sync_frame: u64,
    #[serde(default, skip_serializing_if = "super::clip::no_extra_syncs")]
    pub extra_syncs: [Option<u64>; 2],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pause_frames: Vec<u64>,
    /// Where it crosses the gates that gate-lock goes by, in frames. `None` =
    /// the voice-over has no gate-lock in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gates: Option<BTreeMap<u64, f64>>,
}

impl SpokenClip {
    fn of(clip: &ClipCut, gates: Option<&[u64]>) -> Self {
        let crossed = |ids: &[u64]| {
            let at = |&id: &u64| Some((id, clip.crossing(id)?));
            ids.iter().filter_map(at).collect()
        };
        Self {
            clip: clip.id,
            in_frame: clip.in_frame,
            out_frame: clip.out_frame,
            sync_frame: clip.sync_frame,
            extra_syncs: clip.extra_syncs,
            pause_frames: clip.pause_frames.clone(),
            gates: gates.map(crossed),
        }
    }

    /// Gives `clip` these marks. `gates` are all that gate-lock goes by.
    fn mark(&self, clip: &mut ClipCut, gates: &[u64]) {
        (clip.in_frame, clip.out_frame, clip.sync_frame) =
            (self.in_frame, self.out_frame, self.sync_frame);
        clip.extra_syncs = self.extra_syncs;
        clip.pause_frames.clone_from(&self.pause_frames);
        for id in gates {
            clip.gate_frames.remove(id);
            clip.gate_exact.remove(id);
        }
        for (&id, &at) in self.gates.iter().flatten() {
            clip.gate_frames.insert(id, at.round() as u64);
            clip.gate_exact.insert(id, at);
        }
    }

    /// A clip with these marks and nothing else.
    pub(super) fn as_clip(&self) -> ClipCut {
        let mut clip = ClipCut::new(self.clip, SourceId(0));
        self.mark(&mut clip, &[]);
        clip
    }

    /// Changes the marks in the way those of a clip are changed.
    pub(super) fn change(&mut self, how: impl FnOnce(&mut ClipCut)) {
        let mut clip = self.as_clip();
        how(&mut clip);
        let gates: Option<Vec<u64>> = self.gates.as_ref().map(|g| g.keys().copied().collect());
        *self = Self::of(&clip, gates.as_deref());
    }
}

/// A drawing made while speaking.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpokenDrawing {
    /// When the pen went down, and for how long it drew.
    pub at: f64,
    #[serde(default)]
    pub took: f64,
    /// When it was wiped away; `None` = it stays to the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<f64>,
    pub drawing: Annotation,
}

impl VoiceOver {
    /// Where the comparison is `at` seconds into the recording.
    pub fn picture_at(&self, at: f64) -> f64 {
        let n = self.picture.partition_point(|c| c.at <= at);
        match self.picture.get(n.saturating_sub(1)) {
            Some(c) => c.time + (at - c.at).max(0.0) * c.speed,
            None => 0.0,
        }
    }

    /// The drawings to be seen `at` seconds into the recording, each with how
    /// much of it is drawn by then (0 to 1).
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub fn drawings_at(&self, at: f64) -> impl Iterator<Item = (&Annotation, f64)> {
        self.drawings
            .iter()
            .filter(move |d| d.at <= at && d.until.is_none_or(|u| at < u))
            .map(move |d| {
                let done = if d.took > 0.0 {
                    ((at - d.at) / d.took).min(1.0)
                } else {
                    1.0
                };
                (&d.drawing, done)
            })
    }

    /// The layers and view `at` seconds into the recording.
    pub fn shown_at(&self, at: f64) -> (&[ComparisonLayer], &TalkView) {
        let n = self.changes.partition_point(|c| c.at <= at);
        match n.checked_sub(1).and_then(|i| self.changes.get(i)) {
            Some(c) => (&c.layers, &c.view),
            None => (&self.layers, &self.view),
        }
    }

    /// How fast the picture runs then.
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub fn speed_at(&self, at: f64) -> f64 {
        let n = self.picture.partition_point(|c| c.at <= at);
        n.checked_sub(1)
            .and_then(|i| self.picture.get(i))
            .map_or(0.0, |c| c.speed)
    }

    /// Every stack of layers it shows.
    fn stacks(&mut self) -> impl Iterator<Item = &mut Vec<ComparisonLayer>> {
        std::iter::once(&mut self.layers).chain(self.changes.iter_mut().map(|c| &mut c.layers))
    }

    pub(super) fn layers_mut(&mut self) -> impl Iterator<Item = &mut ComparisonLayer> {
        self.stacks().flatten()
    }

    /// Every clip it shows, some of them more than once.
    fn shows_clips(&self) -> impl Iterator<Item = ClipId> {
        let changed = self.changes.iter().flat_map(|c| &c.layers);
        self.layers.iter().chain(changed).map(|l| l.clip_id)
    }

    pub(super) fn shows_only(&self, these: impl Fn(ClipId) -> bool) -> bool {
        self.shows_clips().all(these)
    }

    /// Keeps the marks its clips have in `project` now, so that the same
    /// pictures are seen whatever becomes of the marks.
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub fn keep_marks(&mut self, project: &Project) {
        let mut ids: Vec<ClipId> = self.shows_clips().collect();
        ids.sort_unstable();
        ids.dedup();
        let clips = || ids.iter().filter_map(|id| project.clip(*id));
        let mut views = std::iter::once(&self.view).chain(self.changes.iter().map(|c| &c.view));
        let gates: Option<Vec<u64>> = views.any(|v| v.gate_lock).then(|| {
            let gates = clips().flat_map(|c| &project.setup_for(c).gates);
            gates.map(|g| g.id).collect()
        });
        let marks = clips().map(|c| SpokenClip::of(c, gates.as_deref()));
        self.clips = marks.collect();
    }

    /// Leaves out clips that are gone. `false` if nothing is left to show.
    pub(super) fn keep_clips(&mut self, there: impl Fn(ClipId) -> bool) -> bool {
        let (mut left, mut gone) = (0, false);
        for layers in self.stacks() {
            let before = layers.len();
            layers.retain(|l| there(l.clip_id));
            left += layers.len();
            gone |= layers.len() < before;
        }
        self.clip_gone |= gone;
        self.drawings.retain(|d| d.drawing.clip.is_none_or(&there));
        self.clips.retain(|c| there(c.clip));
        left > 0
    }
}

/// Taking notes of what happens on screen while somebody speaks. Times never
/// go back: what is told late counts from the latest time known.
#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
impl VoiceOver {
    /// The picture is at `time` and goes on at `speed`. Only noted if that is
    /// further than `slack` from where it is expected.
    pub fn picture_is(&mut self, at: f64, time: f64, speed: f64, slack: f64) {
        let last = self.picture.last().copied();
        let at = last.map_or(0.0, |c| at.max(c.at));
        if last.is_some_and(|c| c.speed == speed && (self.picture_at(at) - time).abs() <= slack) {
            return;
        }
        // The playhead dragged about: only where it was at each moment counts.
        self.picture.pop_if(|c| c.at == at);
        self.picture.push(PictureCue { at, time, speed });
    }

    /// The comparison is shown like this now.
    pub fn shows(&mut self, at: f64, layers: &[ComparisonLayer], view: TalkView) {
        /// A slider that is being moved is noted this often.
        const EVERY: f64 = 0.1;
        if self.picture.is_empty() {
            (self.layers, self.view) = (layers.to_vec(), view);
            return;
        }
        let latest = self.changes.last().map_or(0.0, |c| c.at);
        let at = at.max(latest);
        if self.shown_at(at) == (layers, &view) {
            return;
        }
        let layers = layers.to_vec();
        match self.changes.last_mut().filter(|c| at - c.at < EVERY) {
            Some(c) => (c.layers, c.view) = (layers, view),
            None => self.changes.push(ViewCue { at, layers, view }),
        }
    }

    /// A drawing begun at `from` is finished at `at`.
    pub fn drew(&mut self, from: f64, at: f64, drawing: Annotation) {
        self.drawings.push(SpokenDrawing {
            at: from.min(at),
            took: (at - from).max(0.0),
            until: None,
            drawing,
        });
    }

    /// The drawings that are not wiped away.
    pub fn drawn(&self) -> Vec<Annotation> {
        let there = self.drawings.iter().filter(|d| d.until.is_none());
        there.map(|d| d.drawing.clone()).collect()
    }

    /// Wipes the last drawing away, or `all` of them.
    pub fn wipe(&mut self, at: f64, all: bool) {
        let there = self.drawings.iter_mut().filter(|d| d.until.is_none());
        for d in there.rev().take(if all { usize::MAX } else { 1 }) {
            d.until = Some(at);
        }
        // Gone again before anything was to be seen.
        self.drawings.retain(|d| d.until.is_none_or(|u| u > d.at));
    }
}

/// How a run ended by the official results.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfficialStatus {
    #[default]
    Finished,
    DidNotFinish,
    DidNotStart,
    Disqualified,
}

/// One run by the official results. Only what belongs to this boat: the other
/// names in a results list are not kept.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OfficialResult {
    /// The race, as the list calls it.
    pub event: String,
    /// The class there, such as "MK1".
    pub class: String,
    /// First or second run.
    pub run: u32,
    pub status: OfficialStatus,
    /// Start to finish, without penalties.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub penalty_seconds: Option<f64>,
    /// Place in the class, of how many, and seconds behind its winner.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub behind: Option<f64>,
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::model::{Framed, Project, Pt, SourceId, TelestratorShape};

    fn line(at: f64, took: f64, until: Option<f64>, clip: Option<ClipId>) -> SpokenDrawing {
        SpokenDrawing {
            at,
            took,
            until,
            drawing: Annotation {
                shape: TelestratorShape::Point {
                    at: Pt::new(0.5, 0.5),
                    color: [255, 0, 0],
                },
                clip,
            },
        }
    }

    fn talk() -> VoiceOver {
        let cue = |at, time, speed| PictureCue { at, time, speed };
        VoiceOver {
            id: 900,
            name: "Gate 3".into(),
            sound: "/talks/gate 3.m4a".into(),
            relative_path: None,
            seconds: 12.0,
            layers: vec![
                ComparisonLayer::new(ClipId(1), 1.0),
                ComparisonLayer::new(ClipId(2), 0.5),
            ],
            view: TalkView::default(),
            changes: Vec::new(),
            clips: Vec::new(),
            clip_gone: false,
            picture: vec![cue(0.0, 2.0, 1.0), cue(3.0, 5.0, 0.0), cue(8.0, 5.0, 0.5)],
            drawings: vec![
                line(4.0, 2.0, Some(9.0), None),
                line(6.0, 0.0, None, Some(ClipId(2))),
            ],
        }
    }

    #[test]
    fn a_comment_replays_what_the_picture_did_and_what_was_drawn() {
        let v = talk();
        for (at, time) in [(0.0, 2.0), (1.5, 3.5), (3.0, 5.0), (7.9, 5.0), (10.0, 6.0)] {
            assert!((v.picture_at(at) - time).abs() < 1e-9, "{at}");
        }
        let seen = |at| v.drawings_at(at).map(|(_, done)| done).collect::<Vec<_>>();
        assert!(seen(3.9).is_empty());
        assert_eq!(seen(5.0), [0.5]);
        assert_eq!(seen(7.0), [1.0, 1.0]);
        assert_eq!(seen(9.0), [1.0], "the first was wiped away");
    }

    #[test]
    fn notes_are_one_a_frame_and_in_order() {
        let mut c = crate::model::ClipCut::new(ClipId(1), SourceId(2));
        for (frame, text) in [(40, "late"), (10, " early "), (40, "too late"), (20, "x")] {
            c.set_note(frame, text);
        }
        c.set_note(20, "  ");
        c.set_note(21, "");
        let all: Vec<_> = c
            .moment_notes
            .iter()
            .map(|n| (n.frame, n.text.as_str()))
            .collect();
        assert_eq!(all, [(10, "early"), (40, "too late")]);
    }

    /// A run at 25 and one at 50 pictures a second, with their sync points at
    /// frames 10 and 20.
    fn two_runs() -> Project {
        let mut p = Project::new();
        for (n, rate) in [(1, 25), (2, 50)] {
            let source = p.add_source(crate::model::SourceVideo {
                id: SourceId(0),
                file_path: format!("/tmp/{n}.mp4").into(),
                display_name: String::new(),
                total_frames: 1000,
                fps: FrameRate::new(rate, 1),
                width: 640,
                height: 360,
                rotation: 0,
                lens: None,
                relative_path: None,
            });
            let mut c = ClipCut::new(p.new_clip_id(), source);
            (c.in_frame, c.out_frame, c.sync_frame) = (0, 200 * n, 10 * n);
            p.comparison.push(ComparisonLayer::new(c.id, 1.0));
            p.clips.push(c);
        }
        p
    }

    #[test]
    fn notes_come_in_the_order_of_the_comparison() {
        let mut p = two_runs();
        p.clips[0].set_note(60, "late");
        p.clips[0].set_note(900, "after the end of the clip");
        p.clips[1].set_note(70, "early");
        p.clips[1].set_note(121, "between two frames of the first");
        let order = |p: &Project, timing| {
            p.compared_notes(timing)
                .iter()
                .map(|(at, i, n)| (*at, *i, n.frame))
                .collect::<Vec<_>>()
        };
        let plain = Timing::default();
        assert_eq!(
            order(&p, plain),
            [(25, 1, 70), (50, 0, 60), (51, 1, 121)],
            "half a comparison frame goes up"
        );
        // A pause before it and an offset put a note later.
        p.clips[1].pause_frames = vec![30];
        p.comparison[1].frame_offset = 10;
        let at: Vec<i64> = order(&p, Timing::pauses(true))
            .iter()
            .map(|n| n.0)
            .collect();
        assert_eq!(at, [50, 80, 106]);
    }

    #[test]
    fn a_note_shows_from_its_moment_on_for_as_long_as_it_lasts() {
        const REAL: NotesPlaying = NotesPlaying::AS_FILMED;
        let mut p = two_runs();
        p.clips[0].set_note(200, "at the last frame");
        p.clips[1].set_note(121, "between two frames of the first");
        let timing = Timing::default();
        let seen = |i: usize, master, standing| {
            let layer = &p.comparison[i];
            let sample = p.layer_sample(layer, master, timing).expect("sample");
            let seen = p.layer_notes(layer, &sample, master, timing, REAL, standing);
            assert!(seen.iter().all(|s| s.since.is_infinite() == standing));
            seen.len()
        };
        for (_, i, note) in p.compared_notes(timing) {
            let at = p.note_master(&p.comparison[i], note, timing).expect("at");
            let gone = note.gone_at(at, &Pace::default(), p.master_fps());
            // Also where the clip has ended and its last frame is held.
            let last = at + (note.shown_for() * 25.0) as i64;
            assert!((last..=last + 1).contains(&gone));
            for standing in [false, true] {
                let shown = [at - 1, at, gone - 1, gone].map(|m| seen(i, m, standing));
                assert_eq!(shown, [0, 1, 1, 0], "layer {i}");
            }
        }
        // Written close together, only the latest are shown.
        let many: Vec<MomentNote> = (0..10)
            .map(|frame| MomentNote::written(frame, "x"))
            .collect();
        let all = || many.iter().map(|n| (n.frame as i64, n));
        let (fps, even) = (FrameRate::new(25, 1), Pace::default());
        let shown = notes_playing(all(), 8, fps, &even, REAL);
        let frames: Vec<u64> = shown.iter().map(|n| n.note.frame).collect();
        assert_eq!(frames, [6, 7, 8]);
        assert_eq!([shown[0].since, shown[2].since], [2.0 / 25.0, 0.0]);

        // In a slow part it is gone after as long, but fewer frames.
        p.clips[0].set_note(60, "late");
        p.clips[0].add_speed_part(60, 100, 0.25);
        let seen = |master, playing| {
            let layer = &p.comparison[0];
            let sample = p.layer_sample(layer, master, timing).expect("sample");
            (p.layer_notes(layer, &sample, master, timing, playing, false)).len()
        };
        let plain = NotesPlaying {
            paces: false,
            ..REAL
        };
        assert_eq!([50, 68, 69].map(|m| seen(m, REAL)), [1, 1, 0]);
        assert_eq!([50, 69, 124, 125].map(|m| seen(m, plain)), [1, 1, 1, 0]);
    }

    #[test]
    fn what_is_drawn_in_a_note_draws_itself() {
        let color = [255, 0, 0];
        let (from, to) = (Pt::new(0.1, 0.1), Pt::new(0.5, 0.1));
        let mut n = MomentNote::written(5, "");
        assert!(n.is_empty());
        n.drawings = vec![
            TelestratorShape::Line { from, to, color },
            TelestratorShape::Point { at: to, color },
            TelestratorShape::Arrow { from, to, color },
        ];
        assert!(!n.is_empty());
        // 0.7 s, 0.3 s and 0.7 s, and then time to look at it.
        assert_eq!(n.shown_for(), 4.0);
        assert!(n.drawn(0.0).is_empty());
        let end = |shapes: &[TelestratorShape]| match shapes.last() {
            Some(TelestratorShape::Line { to, .. } | TelestratorShape::Arrow { to, .. }) => to.x,
            _ => 0.0,
        };
        let half = n.drawn(0.35);
        assert!(
            half.len() == 1 && (end(&half) - 0.3).abs() < 1e-3,
            "{half:?}"
        );
        let last = n.drawn(1.35);
        assert!(
            last.len() == 3 && (end(&last) - 0.3).abs() < 1e-3,
            "{last:?}"
        );
        for since in [1.71, 4.0, f64::INFINITY] {
            assert_eq!(n.drawn(since), n.drawings);
        }
        assert!(n.is_drawing(0.5) && !n.is_drawing(f64::INFINITY));
        // Shown for a moment only, it is quicker: all is there in time.
        n.seconds = Some(1.0);
        assert!(n.drawn(0.5).len() == 3 && n.drawn(0.71) == n.drawings);
        // It can be drawn slower or faster, or be there at once.
        n.seconds = None;
        n.pen = PenPace::Double;
        assert!((n.pen_seconds() - 0.85).abs() < 1e-9 && n.shown_for() == 3.0);
        assert!((end(&n.drawn(0.175)) - 0.3).abs() < 1e-3);
        assert_eq!(n.drawn(0.86), n.drawings);
        n.pen = PenPace::Quarter;
        assert!((end(&n.drawn(1.4)) - 0.3).abs() < 1e-3);
        assert!(n.shown_for() == 10.0 && n.drawn(6.7).len() == 3);
        assert_eq!(n.drawn(6.81), n.drawings);
        n.pen = PenPace::AtOnce;
        assert_eq!((n.drawn(0.0), n.shown_for()), (n.drawings.clone(), 3.0));
        assert!(!n.is_drawing(0.5));
        for (i, pen) in PenPace::ALL.into_iter().enumerate() {
            assert_eq!(pen.index(), i as i32);
        }
        // It is seen as long as somebody speaks, and the other way round.
        assert_eq!(MomentNote::time_by_itself(0, Some(9.0), 1.7), 9.0);
        assert_eq!(MomentNote::time_by_itself(0, Some(1.0), 1.7), 4.0);
    }

    #[test]
    fn older_versions_can_open_what_they_understand() {
        let dir = std::env::temp_dir().join(format!("rvc-coaching-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("talks")).expect("dir");
        std::fs::write(dir.join("talks/gate 3.m4a"), "sound").expect("sound");
        let file = dir.join("day.vcproj.json");
        let version = |p: &Project| {
            p.save(&file).expect("saved");
            let text = std::fs::read_to_string(&file).expect("text");
            serde_json::from_str::<serde_json::Value>(&text).expect("json")["version"].clone()
        };
        let mut p = Project::new();
        for id in [1, 2] {
            p.clips
                .push(crate::model::ClipCut::new(ClipId(id), SourceId(3)));
        }
        assert_eq!(version(&p), 3);
        p.clips[0].set_note(5, "paddle left");
        assert_eq!(version(&p), 4);
        // What came with 0.2.1 would be lost in 0.2.0.
        let sound = dir.join("talks/gate 3.m4a");
        let voice = NoteVoice {
            sound: sound.clone(),
            seconds: 2.0,
            ..NoteVoice::default()
        };
        for change in [
            |n: &mut MomentNote, _: &NoteVoice| n.freeze = true,
            |n: &mut MomentNote, _: &NoteVoice| n.seconds = Some(5.0),
            |n: &mut MomentNote, v: &NoteVoice| n.voice = Some(v.clone()),
        ] {
            let plain = p.clips[0].moment_notes[0].clone();
            change(&mut p.clips[0].moment_notes[0], &voice);
            assert_eq!(version(&p), 5);
            let there = Project::load(&file).expect("opens");
            assert_eq!(there.clips[0].moment_notes.len(), 1);
            p.clips[0].moment_notes[0] = plain;
        }
        // And what came with 0.4.0 in 0.3.0.
        for change in [
            |n: &mut MomentNote| n.size = Some(NoteSize::Large),
            |n: &mut MomentNote| n.place = Some(Pt::new(0.2, 0.3)),
            |n: &mut MomentNote| {
                n.drawings.push(TelestratorShape::Point {
                    at: Pt::new(0.2, 0.3),
                    color: [1, 2, 3],
                });
            },
        ] {
            let plain = p.clips[0].moment_notes[0].clone();
            change(&mut p.clips[0].moment_notes[0]);
            assert_eq!((version(&p), p.app_needed()), (7.into(), "0.4.0"));
            let there = Project::load(&file).expect("opens");
            assert_eq!(there.clips[0].moment_notes, p.clips[0].moment_notes);
            p.clips[0].moment_notes[0] = plain;
        }
        p.clips[0].out_frame = 90;
        p.clips[0].add_speed_part(3, 40, 0.25);
        assert_eq!(version(&p), 7);
        let there = Project::load(&file).expect("opens");
        assert_eq!(there.clips[0].speed_parts, p.clips[0].speed_parts);
        p.clips[0].speed_parts.clear();
        p.clips[0].moment_notes.clear();
        p.clips[1].run.official = Some(OfficialResult {
            seconds: Some(52.87),
            ..OfficialResult::default()
        });
        assert_eq!(version(&p), 4);
        p.clips[1].run.official = None;
        let mut v = talk();
        v.sound = dir.join("talks/gate 3.m4a");
        p.voice_overs.push(v.clone());
        assert_eq!(version(&p), 4);
        // Backgrounds that are matched came with 0.3.0.
        p.voice_overs[0].view.banks = true;
        assert_eq!((version(&p), p.app_needed()), (6.into(), "0.3.0"));
        assert!(
            Project::load(&file).expect("opens").voice_overs[0]
                .view
                .banks
        );
        p.voice_overs[0].view.banks = false;
        p.clicked_banks.push(crate::model::ClickedBanks {
            a: SourceId(3),
            b: SourceId(4),
            frame_a: 1,
            frame_b: 2,
            points: vec![(Pt::new(0.1, 0.2), Pt::new(0.3, 0.4))],
        });
        assert_eq!(version(&p), 6);
        let there = Project::load(&file).expect("opens");
        assert_eq!(there.clicked_banks, p.clicked_banks);
        p.clicked_banks.clear();
        assert_eq!(version(&p), 4);
        p.clips[0].put_note(MomentNote {
            frame: 7,
            voice: Some(voice),
            ..MomentNote::default()
        });
        assert_eq!(version(&p), 5);

        // The folder is moved as a whole: the sound is found again.
        let moved = dir.with_extension("moved");
        let _ = std::fs::remove_dir_all(&moved);
        std::fs::rename(&dir, &moved).expect("moved");
        let mut there = Project::load(&moved.join("day.vcproj.json")).expect("opens");
        assert_eq!(there.find_beside(&moved), 0, "only videos are counted");
        v.sound = moved.join("talks/gate 3.m4a");
        assert_eq!(there.voice_overs, [v.clone()]);
        let spoken = there.clips[0].moment_notes[0].voice.as_ref();
        assert_eq!(spoken.map(|s| &s.sound), Some(&v.sound));
        assert!(there.alloc_id() > 900);
        let _ = std::fs::remove_dir_all(&moved);
    }

    #[test]
    fn a_comment_goes_with_the_last_of_its_clips() {
        let mut p = Project::new();
        for id in [1, 2] {
            p.clips
                .push(crate::model::ClipCut::new(ClipId(id), SourceId(3)));
        }
        p.voice_overs.push(talk());
        assert!(!p.voice_overs[0].clip_gone);
        p.remove_clip(ClipId(2));
        assert_eq!(p.voice_overs[0].layers.len(), 1);
        assert_eq!(p.voice_overs[0].drawings.len(), 1);
        assert!(p.voice_overs[0].clip_gone);
        p.remove_clip(ClipId(1));
        assert!(p.voice_overs.is_empty());
    }

    pub fn empty() -> VoiceOver {
        VoiceOver {
            layers: Vec::new(),
            picture: Vec::new(),
            drawings: Vec::new(),
            ..talk()
        }
    }

    /// Steady playback is one note, whatever the screen does between frames.
    #[test]
    fn only_what_the_coach_does_to_the_picture_is_noted() {
        let mut v = empty();
        let frame = |t: f64| (t * 25.0).floor() / 25.0;
        // Plays from 1 s at half speed, is held at 4 s, dragged back and held.
        for k in 0..=400 {
            let at = f64::from(k) * 0.01;
            v.picture_is(at, frame(1.0 + at * 0.5), 0.5, 0.08);
        }
        v.picture_is(4.003, 3.0, 0.0, 0.02);
        v.picture_is(4.5, 3.0, 0.0, 0.02);
        for (at, time) in [(5.0, 2.5), (5.0, 2.2), (5.1, 1.4)] {
            v.picture_is(at, time, 0.0, 0.02);
        }
        // Told late: never before what is known already.
        v.picture_is(5.05, 1.4, 1.0, 0.08);
        let cues: Vec<_> = v.picture.iter().map(|c| (c.at, c.time, c.speed)).collect();
        assert_eq!(
            cues,
            [
                (0.0, 1.0, 0.5),
                (4.003, 3.0, 0.0),
                (5.0, 2.2, 0.0),
                (5.1, 1.4, 1.0)
            ]
        );
    }

    /// Whatever becomes of the clips' marks afterwards.
    #[test]
    fn a_comment_shows_the_pictures_it_was_made_with() {
        use crate::model::{CameraSetup, GateKind, LineSeg, TriggerGate};
        let mut p = two_runs();
        let gate = |id| TriggerGate {
            id,
            name: String::new(),
            kind: GateKind::Split,
            line: LineSeg::new(Pt::new(0.0, 0.0), Pt::new(0.0, 1.0)),
            distance_m: None,
        };
        p.setup.gates = vec![gate(50), gate(51), gate(52)];
        for (c, [a, b]) in p.clips.iter_mut().zip([[40, 90], [120, 230]]) {
            c.gate_frames = [(50, a), (51, b)].into();
            c.gate_exact = [(50, a as f64 + 0.25)].into();
            (c.extra_syncs, c.pause_frames) = ([Some(a), None], vec![a + 10]);
        }
        // The last gate was crossed by one of them only.
        p.clips[0].gate_frames.insert(52, 150);
        let changed = |gates: bool| {
            let mut p = p.clone();
            let (first, second) = p.clips.split_at_mut(1);
            for c in [&mut first[0], &mut second[0]] {
                (c.in_frame, c.out_frame, c.sync_frame) = (60, 80, 70);
                (c.extra_syncs, c.pause_frames) = ([None, Some(75)], Vec::new());
                if gates {
                    c.gate_frames = [(50, 61), (52, 79)].into();
                    c.setup_override = Some(CameraSetup::default());
                }
            }
            p
        };
        let seen = |p: &Project, timing| {
            let at = |m| {
                let samples = p
                    .layer_samples(m, timing, Framed::default())
                    .into_iter()
                    .flatten();
                samples.map(|s| (s.frame, s.held)).collect::<Vec<_>>()
            };
            let pictures: Vec<_> = (-60..260).map(at).collect();
            (pictures, p.comparison_range(timing))
        };
        for n in 0..8 {
            let mut v = empty();
            v.layers = p.comparison.clone();
            v.view = TalkView {
                sync: n & 1,
                pauses: n & 2 != 0,
                gate_lock: n & 4 != 0,
                ..TalkView::default()
            };
            v.keep_marks(&p);
            let json = serde_json::to_string(&v).expect("json");
            let v: VoiceOver = serde_json::from_str(&json).expect("read");
            assert!(
                v.clips
                    .iter()
                    .all(|c| c.gates.is_some() == v.view.gate_lock)
            );
            let timing = v.view.timing();
            let mut now = changed(v.view.gate_lock);
            assert_ne!(seen(&now, timing), seen(&p, timing), "{n}");
            now.mark_as_spoken(&v);
            assert_eq!(seen(&now, timing), seen(&p, timing), "{n}");
        }
        // One from before they were kept: by the marks there are now.
        let mut old = empty();
        old.layers = p.comparison.clone();
        let mut now = p.clone();
        now.mark_as_spoken(&old);
        assert_eq!(now, p);
        // The marks of a deleted clip are not kept.
        old.keep_marks(&p);
        p.voice_overs = vec![old];
        p.remove_clip(p.clips[0].id);
        let kept: Vec<ClipId> = p.voice_overs[0].clips.iter().map(|c| c.clip).collect();
        assert_eq!(kept, [p.clips[0].id]);
    }

    /// The video turns out to have another frame rate, or to be shorter; a
    /// file somebody changed by hand has marks that contradict each other.
    #[test]
    fn the_marks_of_a_comment_change_with_those_of_its_clip() {
        let mut p = two_runs();
        for c in &mut p.clips {
            c.extra_syncs = [Some(60), Some(150)];
            c.pause_frames = vec![50, 180];
        }
        let mut v = empty();
        v.layers = p.comparison.clone();
        v.keep_marks(&p);
        p.voice_overs = vec![v];
        let same = |p: &Project| {
            let mut fresh = p.voice_overs[0].clone();
            fresh.keep_marks(p);
            assert_eq!(p.voice_overs[0].clips, fresh.clips);
        };
        let id = p.sources[0].id;
        let before = p.voice_overs[0].clips.clone();
        assert!(p.match_source(id, FrameRate::new(50, 1), 2000).retimed);
        same(&p);
        assert_ne!(p.voice_overs[0].clips[0], before[0]);
        assert_eq!(p.voice_overs[0].clips[1], before[1], "from another video");
        assert_eq!(
            p.match_source(id, FrameRate::new(50, 1), 200).shortened,
            1,
            "clips are counted, not recordings"
        );
        same(&p);
        assert_eq!(p.voice_overs[0].clips[0].out_frame, 199);
        let marks = &mut p.voice_overs[0].clips[0];
        (marks.in_frame, marks.out_frame) = (199, 0);
        marks.pause_frames.reverse();
        assert_eq!(p.repair(), 0);
        same(&p);
    }

    #[test]
    fn layers_and_view_change_in_a_recording() {
        let mut v = empty();
        let stack = |n: u64| -> Vec<_> {
            (1..=n)
                .map(|id| ComparisonLayer::new(ClipId(id), 1.0))
                .collect()
        };
        let side = TalkView {
            layout: 1,
            ..TalkView::default()
        };
        // Until the picture is known it is still the beginning.
        v.shows(0.0, &stack(1), TalkView::default());
        v.shows(0.0, &stack(2), TalkView::default());
        v.picture_is(0.3, 0.0, 0.0, 0.1);
        v.shows(1.0, &stack(2), TalkView::default());
        assert_eq!((v.layers.len(), v.changes.len()), (2, 0));
        v.shows(2.0, &stack(2), side);
        for k in 0..10 {
            let mut faded = stack(2);
            faded[1].opacity = 1.0 - 0.05 * k as f32;
            v.shows(3.0 + 0.02 * f64::from(k), &faded, side);
        }
        assert_eq!(v.changes.len(), 3, "{:?}", v.changes);
        let at = |t| {
            let (layers, view) = v.shown_at(t);
            (
                layers.len(),
                view.layout,
                (layers[1].opacity * 100.0).round(),
            )
        };
        assert_eq!(at(1.9), (2, 0, 100.0));
        assert_eq!(at(2.0), (2, 1, 100.0));
        assert_eq!(at(9.0), (2, 1, 55.0));
        assert!(v.shows_only(|c| c.0 < 3) && !v.shows_only(|c| c == ClipId(1)));
        // A clip goes from all of it.
        assert!(v.keep_clips(|c| c != ClipId(2)) && v.clip_gone);
        assert!(v.changes.iter().all(|c| c.layers.len() == 1));
        assert!(!v.keep_clips(|_| false));
    }

    #[test]
    fn drawings_can_be_wiped_away_while_speaking() {
        let mut v = empty();
        let dot = |x: f32| Annotation {
            shape: TelestratorShape::Point {
                at: Pt::new(x, 0.5),
                color: [255, 0, 0],
            },
            clip: None,
        };
        // One there before the first word, drawn away again at once.
        v.drew(0.0, 0.0, dot(0.1));
        v.wipe(0.0, false);
        assert!(v.drawings.is_empty());
        for (from, to) in [(1.0, 2.0), (3.0, 3.0), (4.0, 4.5)] {
            v.drew(from, to, dot(from as f32 / 10.0));
        }
        v.wipe(5.0, false);
        assert_eq!(v.drawn(), [dot(0.1), dot(0.3)]);
        v.drew(6.0, 7.0, dot(0.6));
        v.wipe(8.0, true);
        v.wipe(9.0, true);
        assert!(v.drawn().is_empty());
        let count = |at| v.drawings_at(at).count();
        assert_eq!(
            [0.5, 1.5, 4.2, 5.5, 7.5, 8.5].map(count),
            [0, 1, 3, 2, 3, 0]
        );
    }
}
