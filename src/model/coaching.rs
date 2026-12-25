//! What a coach adds to the runs: notes at a moment, spoken comments with
//! drawings, and the official times from the race.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{Annotation, ClipId, ComparisonLayer};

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
    /// The comparison as it was, bottom-most layer first.
    #[serde(default)]
    pub layers: Vec<ComparisonLayer>,
    /// What the picture did, in order.
    #[serde(default)]
    pub picture: Vec<PictureCue>,
    #[serde(default)]
    pub drawings: Vec<SpokenDrawing>,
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

    /// Leaves out clips that are gone. `false` if nothing is left to show.
    pub(super) fn keep_clips(&mut self, there: impl Fn(ClipId) -> bool) -> bool {
        self.layers.retain(|l| there(l.clip_id));
        self.drawings.retain(|d| d.drawing.clip.is_none_or(&there));
        !self.layers.is_empty()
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
        p.remove_clip(ClipId(2));
        assert_eq!(p.voice_overs[0].layers.len(), 1);
        assert_eq!(p.voice_overs[0].drawings.len(), 1);
        p.remove_clip(ClipId(1));
        assert!(p.voice_overs.is_empty());
    }
}
