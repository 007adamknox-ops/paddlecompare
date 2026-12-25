//! What a coach adds to the runs: notes at a moment, spoken comments with
//! drawings, and the official times from the race.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{Annotation, ClipCut, ClipId, ComparisonLayer, Timing};

/// A remark at one frame of a clip's own video, so that it stays with the
/// moment whatever the clip is lined up on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MomentNote {
    pub frame: u64,
    pub text: String,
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
    pub trails: bool,
    pub line_gap: bool,
    pub hull: bool,
    pub hud: bool,
    pub markers: bool,
    pub gates: bool,
    pub water: bool,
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

    pub(super) fn shows_only(&self, these: impl Fn(ClipId) -> bool) -> bool {
        let changed = self.changes.iter().flat_map(|c| &c.layers);
        self.layers.iter().chain(changed).all(|l| these(l.clip_id))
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
mod tests {
    use super::*;
    use crate::model::{Project, Pt, SourceId, TelestratorShape};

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

        // The folder is moved as a whole: the sound is found again.
        let moved = dir.with_extension("moved");
        let _ = std::fs::remove_dir_all(&moved);
        std::fs::rename(&dir, &moved).expect("moved");
        let mut there = Project::load(&moved.join("day.vcproj.json")).expect("opens");
        assert_eq!(there.find_beside(&moved), 0, "only videos are counted");
        v.sound = moved.join("talks/gate 3.m4a");
        assert_eq!(there.voice_overs, [v]);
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

    fn empty() -> VoiceOver {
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
