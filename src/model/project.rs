use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::timeline::{clip_to_master, master_to_clip};
use super::{
    Annotation, CameraSetup, ClickedBanks, ClipCut, ClipId, FrameRate, Framed, Framing, GateKind,
    Lens, LineSeg, Moved, NormRect, Part, Pt, Shape, Shapes, SourceId, SourceVideo, TalkView,
    TriggerGate, TriggerMarker, VoiceOver, part_shown,
};

/// v2: camera setups, run metadata, pauses. v3: point/line trigger markers,
/// gate distances, line/point telestrator shapes (older builds can't read them).
/// v4: notes at a moment, voice-overs, official times. v5: notes that are
/// spoken, for which the video waits, or that say how long they stay. v6:
/// backgrounds that are matched, straightened videos, picture shapes. v7:
/// slow and fast parts, notes with drawings, a size or a place of their own.
/// v8: arcs, notes with several texts.
pub const PROJECT_FORMAT_VERSION: u32 = 8;
/// The newest ones that versions before 0.5.0, 0.4.0, 0.3.0, 0.2.1 and 0.2.0 open.
const BEFORE_ARCS: u32 = 7;
const BEFORE_SPEEDS: u32 = 6;
const BEFORE_BANKS: u32 = 5;
const BEFORE_NOTE_TIMES: u32 = 4;
const BEFORE_COACHING: u32 = 3;

/// How the master clock maps onto each layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Timing {
    /// Simulate the marked 2 s slalom pauses.
    pub pauses: bool,
    /// Re-sync every layer to the base layer at each shared split gate.
    pub gate_lock: bool,
    /// Which sync point lines the layers up at `t = 0` (0 = the main sync).
    /// A layer without that sync point falls back to its main sync.
    pub sync: usize,
}

impl Timing {
    #[cfg(test)]
    pub fn pauses(pauses: bool) -> Self {
        Self {
            pauses,
            gate_lock: false,
            sync: 0,
        }
    }
}

/// Piecewise-linear map through `anchors` (`(from, to)`, increasing), slope 1
/// outside the anchored span.
fn warp(anchors: &[(f64, f64)], x: f64) -> f64 {
    let (Some(&(f0, t0)), Some(&(fl, tl))) = (anchors.first(), anchors.last()) else {
        return x;
    };
    if x <= f0 {
        return x + (t0 - f0);
    }
    if x >= fl {
        return x + (tl - fl);
    }
    let k = anchors.partition_point(|&(f, _)| f <= x).max(1);
    let ((fa, ta), (fb, tb)) = (anchors[k - 1], anchors[k]);
    ta + (x - fa) * (tb - ta) / (fb - fa)
}

fn unwarp(anchors: &[(f64, f64)], y: f64) -> f64 {
    let swapped: Vec<(f64, f64)> = anchors.iter().map(|&(a, b)| (b, a)).collect();
    warp(&swapped, y)
}

/// `path` as seen from `folder` (both absolute), with `..` where needed.
fn relative_to(path: &Path, folder: &Path) -> Option<PathBuf> {
    if !path.is_absolute() || !folder.is_absolute() {
        return None;
    }
    let (p, f): (Vec<_>, Vec<_>) = (path.components().collect(), folder.components().collect());
    let shared = p.iter().zip(&f).take_while(|(a, b)| a == b).count();
    let up = std::iter::repeat_n(Component::ParentDir, f.len() - shared);
    Some(up.chain(p[shared..].iter().copied()).collect())
}

/// FNV-1a: the same in every version of the app, as recovery files keep it.
pub fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// `path` with `/` between its parts, which every system reads.
fn portable(path: PathBuf) -> PathBuf {
    match path.to_str() {
        Some(text) => text.replace(std::path::MAIN_SEPARATOR, "/").into(),
        None => path,
    }
}

/// `path` from a project saved on Windows by version 0.1.0 (`runs\run1.mp4`),
/// or the place of a video there (`C:\runs\run1.mp4`), as a Mac or Linux
/// reads it. `None` if it is no such path. A `\` may also be part of a name.
fn from_windows(path: &Path) -> Option<PathBuf> {
    let text = path.to_str()?;
    (cfg!(not(windows)) && !path.is_absolute() && text.contains('\\'))
        .then(|| text.replace('\\', "/").into())
}

/// The name of the video file at `path`, on whatever system that was.
pub fn video_file_name(path: &Path) -> Option<PathBuf> {
    from_windows(path)
        .unwrap_or_else(|| path.to_path_buf())
        .file_name()
        .map(PathBuf::from)
}

/// Points `file`, if it is not there, at its copy in or around `folder`.
/// `true` if there is one.
fn look_beside(file: &mut PathBuf, relative: Option<PathBuf>, folder: &Path) -> bool {
    if file.exists() {
        return false;
    }
    let other = relative.as_deref().and_then(from_windows);
    let here = [relative, other, video_file_name(file)]
        .into_iter()
        .flatten()
        .map(|p| tidy(&folder.join(p)))
        .find(|p| p.exists());
    let found = here.is_some();
    if let Some(path) = here {
        *file = path;
    }
    found
}

/// `path` with its `..` parts worked out.
fn tidy(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

/// Installs a migrated v1 trigger: a line replaces the start gate, a point
/// becomes the first alignment marker.
fn apply_legacy(setup: &mut CameraSetup, trigger: Result<TriggerGate, TriggerMarker>) {
    match trigger {
        Ok(gate) => {
            setup.gates.retain(|g| g.kind != GateKind::Start);
            setup.gates.insert(0, gate);
        }
        Err(marker) => setup.markers.insert(0, marker),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    /// Per-channel `|A - B|`.
    Difference,
    /// Luminance of `|A - B|` mapped through a false-colour ramp.
    Heatmap,
}

impl BlendMode {
    pub const ALL: [BlendMode; 3] = [Self::Normal, Self::Difference, Self::Heatmap];

    pub fn index(self) -> i32 {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(0) as i32
    }

    pub fn from_index(index: i32) -> Self {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComparisonLayer {
    pub clip_id: ClipId,
    pub visible: bool,
    pub opacity: f32,
    pub frame_offset: i64,
    #[serde(default)]
    pub blend_mode: BlendMode,
    /// This layer's zoom-follow path frames every layer (only one layer at a
    /// time; see [`Project::layer_samples`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub zoomed: bool,
    /// Colour chosen for this layer's track line, HUD text and graph; `None`
    /// = automatic by position in the stack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
}

impl ComparisonLayer {
    pub fn new(clip_id: ClipId, opacity: f32) -> Self {
        Self {
            clip_id,
            visible: true,
            opacity: opacity.clamp(0.0, 1.0),
            frame_offset: 0,
            blend_mode: BlendMode::Normal,
            zoomed: false,
            color: None,
        }
    }
}

/// A named set of clips, for swapping which runs are in the comparison.
/// A clip may belong to any number of groups.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipGroup {
    pub id: u64,
    pub name: String,
    pub clips: Vec<ClipId>,
}

/// How a layer is framed while one layer's zoom is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomView {
    /// No layer is zoomed.
    Off,
    /// This is the zoomed layer.
    Leader,
    /// Same camera spot: seen through the leader's window.
    Follows,
    /// Different camera: follows its own zoom path.
    Own,
    /// Different camera and no zoom path of its own: shown whole.
    Whole,
}

/// What one layer shows at a given master-clock position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerSample {
    pub source: SourceId,
    pub frame: u64,
    /// The part of the picture that is shown; `None` = all of it. Only known
    /// from [`Project::layer_samples`].
    pub crop: Option<NormRect>,
    /// That part moves with the boat.
    pub follows: bool,
    /// Clip time (seconds relative to sync) after pause mapping.
    pub clip_seconds: f64,
    /// Remaining freeze time if this layer is inside a simulated pause.
    pub paused_remaining: Option<f64>,
    /// The layer is outside its clip and holding its first/last frame.
    pub held: bool,
}

/// What [`Project::match_source`] changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Matched {
    /// The frame rate, and the marks with it.
    pub retimed: bool,
    /// Clips that reached past the end of the video and now stop there.
    pub shortened: usize,
}

/// v1 single trigger: a line becomes the start gate, a point becomes a point marker.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum LegacyTrigger {
    Line { x1: f32, y1: f32, x2: f32, y2: f32 },
    Point { x: f32, y: f32 },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub version: u32,
    pub sources: Vec<SourceVideo>,
    pub clips: Vec<ClipCut>,
    /// Global tripod setup shared by clips without an override.
    #[serde(default)]
    pub setup: CameraSetup,
    /// Bottom-most layer first; layer 0 is the base canvas.
    #[serde(default)]
    pub comparison: Vec<ComparisonLayer>,
    /// Telestrator drawings, in one clip frame's normalised coordinates.
    #[serde(default)]
    pub annotations: Vec<Annotation>,
    /// Named sets of clips for quickly swapping the comparison layers.
    #[serde(default)]
    pub groups: Vec<ClipGroup>,
    /// Spoken comments on the comparison.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub voice_overs: Vec<VoiceOver>,
    /// Fixed things clicked in two videos, to match their backgrounds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clicked_banks: Vec<ClickedBanks>,
    /// The gates gate-lock goes by, in a copy that shows a voice-over. Else
    /// they are those of the course.
    #[serde(skip)]
    pub(super) locked_gates: Option<Vec<u64>>,
    next_id: u64,
    #[serde(default, skip_serializing)]
    global_trigger: Option<LegacyTrigger>,
}

impl Project {
    pub fn new() -> Self {
        Self {
            version: PROJECT_FORMAT_VERSION,
            next_id: 1,
            ..Default::default()
        }
    }

    /// Takes over the frame rate and length its file has now. They differ
    /// after a rate was mis-detected on import, or when another video took the
    /// file's place.
    ///
    /// At another rate every frame mark on its clips moves to the same moment
    /// in the video. A mark at old index `i` showed the first frame whose time
    /// rounded to at least `i` at the old rate, so it maps to that frame's
    /// true index at the new rate.
    pub fn match_source(&mut self, id: SourceId, fps: FrameRate, total_frames: u64) -> Matched {
        /// A length worked out from the playing time can be this much off.
        const ROUNDING: u64 = 2;
        let Some(source) = self.sources.iter_mut().find(|s| s.id == id) else {
            return Matched::default();
        };
        let old = source.fps;
        let old_last = source.last_frame();
        let resized = source.total_frames != total_frames;
        if old.num == 0 || fps.num == 0 || total_frames == 0 || (old == fps && !resized) {
            return Matched::default();
        }
        source.fps = fps;
        source.total_frames = total_frames;
        let last = source.last_frame();
        if old == fps {
            return Matched {
                retimed: false,
                shortened: self.fit_clips(id, last),
            };
        }
        let remap = |i: u64| -> u64 {
            if i == 0 {
                return 0;
            }
            let t = (i as f64 - 0.5) / old.as_f64();
            let f = (t * fps.as_f64() - 1e-6).ceil().max(0.0) as u64;
            // With as many frames as before it is the same video, and nothing
            // was marked after its end.
            if resized && f > last + ROUNDING {
                f
            } else {
                f.min(last)
            }
        };
        let retime = |clip: &mut ClipCut| {
            clip.in_frame = remap(clip.in_frame);
            // An out point on the old last frame meant "to the end of the video".
            let to_end = clip.out_frame >= old_last;
            clip.out_frame = remap(clip.out_frame)
                .max(if to_end { last } else { 0 })
                .max(clip.in_frame);
            clip.sync_frame = remap(clip.sync_frame).clamp(clip.in_frame, clip.out_frame);
            for f in clip.extra_syncs.iter_mut().flatten() {
                *f = remap(*f);
            }
            clip.clamp_extra_syncs();
            for f in &mut clip.pause_frames {
                *f = remap(*f);
            }
            clip.pause_frames.dedup();
            for f in clip.gate_frames.values_mut() {
                *f = remap(*f);
            }
            clip.gate_exact.clear();
            for f in &mut clip.strokes {
                *f = remap(*f);
            }
            clip.strokes.dedup();
            for n in &mut clip.moment_notes {
                n.frame = remap(n.frame);
            }
            clip.moment_notes.dedup_by(|next, n| {
                let same = next.frame == n.frame;
                if same {
                    let both = [n.text.as_str(), next.text.as_str()];
                    let both = both.into_iter().filter(|t| !t.is_empty());
                    n.text = both.collect::<Vec<_>>().join("; ");
                    n.freeze |= next.freeze;
                    n.voice = n.voice.take().or_else(|| next.voice.take());
                    n.more.append(&mut next.more);
                    if n.drawings.is_empty() {
                        n.pen = next.pen;
                    }
                    n.drawings.append(&mut next.drawings);
                }
                same
            });
            for p in &mut clip.speed_parts {
                (p.from, p.to) = (remap(p.from), remap(p.to));
            }
            super::speed::repair(&mut clip.speed_parts);
            for k in &mut clip.hull_keys {
                k.frame = remap(k.frame);
            }
            clip.hull_keys.dedup_by_key(|k| k.frame);
        };
        let mut retimed = Vec::new();
        for clip in self.clips.iter_mut().filter(|c| c.source_video_id == id) {
            retime(clip);
            retimed.push(clip.id);
        }
        self.change_spoken(&retimed, retime);
        for c in &mut self.clicked_banks {
            for (_, frame) in [(c.a, &mut c.frame_a), (c.b, &mut c.frame_b)]
                .into_iter()
                .filter(|(video, _)| *video == id)
            {
                *frame = remap(*frame);
            }
        }
        let ratio = fps.as_f64() / old.as_f64();
        let spoken = self.voice_overs.iter_mut().flat_map(VoiceOver::layers_mut);
        for layer in self
            .comparison
            .iter_mut()
            .chain(spoken)
            .filter(|l| retimed.contains(&l.clip_id))
        {
            layer.frame_offset = (layer.frame_offset as f64 * ratio).round() as i64;
        }
        Matched {
            retimed: true,
            shortened: self.fit_clips(id, last),
        }
    }

    /// Keeps the clips of a video before its end. Returns how many changed.
    fn fit_clips(&mut self, id: SourceId, last: u64) -> usize {
        let (mut fitted, mut changed) = (Vec::new(), 0);
        for c in self.clips.iter_mut().filter(|c| c.source_video_id == id) {
            changed += usize::from(c.fit(last));
            fitted.push(c.id);
        }
        self.change_spoken(&fitted, |c| {
            c.fit(last);
        });
        changed
    }

    /// Takes over how pictures are turned and sized when shown, given as
    /// `(source, clockwise degrees, width, height)`, and turns everything
    /// older builds placed on them (they showed phone videos the way they are
    /// stored) so it stays on the same spots. Returns how many changed.
    pub fn turn_sources(&mut self, shown: &[(SourceId, u16, u32, u32)]) -> usize {
        let mut turns: Vec<(SourceId, Moved)> = Vec::new();
        for &(id, rotation, width, height) in shown {
            if let Some(s) = self.sources.iter_mut().find(|s| s.id == id)
                && s.rotation != rotation
            {
                let by = (rotation + 360 - s.rotation % 360) % 360;
                turns.push((id, Moved::Turned(by)));
                (s.rotation, s.width, s.height) = (rotation, width, height);
            }
        }
        self.move_marks(&turns);
        turns.len()
    }

    /// Takes the bend of these lenses out of the pictures of these videos, or
    /// with `None` leaves them as filmed. Everything marked on them stays on the
    /// same spots. Returns how many changed.
    pub fn set_lenses(&mut self, lenses: &[(SourceId, Option<Lens>)]) -> usize {
        let mut moves: Vec<(SourceId, Moved)> = Vec::new();
        for &(id, to) in lenses {
            if let Some(s) = self.sources.iter_mut().find(|s| s.id == id)
                && s.lens != to
            {
                let from = std::mem::replace(&mut s.lens, to);
                let aspect = f64::from(s.width) / f64::from(s.height.max(1));
                moves.push((id, Moved::Lens { from, to, aspect }));
            }
        }
        self.move_marks(&moves);
        moves.len()
    }

    /// Moves everything marked on these videos' pictures with them.
    fn move_marks(&mut self, moves: &[(SourceId, Moved)]) {
        if moves.is_empty() {
            return;
        }
        let move_of = |id: SourceId| moves.iter().find(|m| m.0 == id).map(|m| m.1);
        // The shared setup moves too when all the clips it is used for do;
        // otherwise each clip that does gets a copy of its own.
        let mut users: Vec<Option<Moved>> = self
            .clips
            .iter()
            .filter(|c| c.setup_override.is_none())
            .map(|c| move_of(c.source_video_id))
            .collect();
        if users.is_empty() {
            users = self.sources.iter().map(|s| move_of(s.id)).collect();
        }
        let first = users.first().copied().flatten();
        let together = first.filter(|by| users.iter().all(|u| u.as_ref() == Some(by)));
        let shared = self.setup.clone();
        if let Some(by) = together {
            self.setup = shared.clone().moved(by);
        }
        // What others see through this very lens is already where it belongs,
        // as with a second video from the same spot that is only straightened now.
        let lens_of = |id: SourceId| self.sources.iter().find(|s| s.id == id).map(|s| s.lens);
        let made_for: Vec<Option<Lens>> = (self.clips.iter())
            .filter(|c| c.setup_override.is_none() && move_of(c.source_video_id).is_none())
            .filter_map(|c| lens_of(c.source_video_id))
            .collect();
        let fits = |by: Moved| matches!(by, Moved::Lens { to, .. } if made_for.contains(&to));
        let mut clips: Vec<(ClipId, Moved)> = Vec::new();
        for clip in &mut self.clips {
            let Some(by) = move_of(clip.source_video_id) else {
                continue;
            };
            clips.push((clip.id, by));
            for k in &mut clip.hull_keys {
                (k.bow, k.stern) = (by.of(k.bow), by.of(k.stern));
            }
            let drawn = clip.moment_notes.iter_mut().flat_map(|n| &mut n.drawings);
            drawn.for_each(|d| d.move_with(by));
            if let Some(f) = &mut clip.framing {
                let at = by.of(f.at);
                f.at = Pt::new(at.x.clamp(0.0, 1.0), at.y.clamp(0.0, 1.0));
            }
            if let Some(own) = clip.setup_override.take() {
                clip.setup_override = Some(own.moved(by));
            } else if together.is_none() && shared != CameraSetup::default() && !fits(by) {
                clip.setup_override = Some(shared.clone().moved(by));
            }
        }
        let spoken = self.voice_overs.iter_mut().flat_map(|v| &mut v.drawings);
        for a in self
            .annotations
            .iter_mut()
            .chain(spoken.map(|d| &mut d.drawing))
        {
            let by = match a.clip {
                Some(id) => clips.iter().find(|c| c.0 == id).map(|c| c.1),
                None => together,
            };
            if let Some(by) = by {
                a.shape.move_with(by);
            }
        }
        for c in &mut self.clicked_banks {
            let (a, b) = (move_of(c.a), move_of(c.b));
            for (p, q) in &mut c.points {
                *p = a.map_or(*p, |by| by.of(*p));
                *q = b.map_or(*q, |by| by.of(*q));
            }
        }
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path)
            .with_context(|| format!("reading project {}", path.display()))?;
        let mut value: serde_json::Value = serde_json::from_str(&text)
            .with_context(|| format!("parsing project {}", path.display()))?;
        let version = value
            .get("version")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(1);
        if version > u64::from(PROJECT_FORMAT_VERSION) {
            bail!("project format v{version} is newer than this build supports");
        }
        // v1 clips carried `trigger_override`; lift them into per-clip setups.
        let mut legacy_clip_triggers = Vec::new();
        if let Some(clips) = value
            .get_mut("clips")
            .and_then(serde_json::Value::as_array_mut)
        {
            for clip in clips {
                let legacy = clip
                    .as_object_mut()
                    .and_then(|o| o.remove("trigger_override"));
                legacy_clip_triggers
                    .push(legacy.and_then(|v| serde_json::from_value::<LegacyTrigger>(v).ok()));
            }
        }
        let mut project: Self = serde_json::from_value(value)
            .with_context(|| format!("reading project {}", path.display()))?;
        project.migrate(legacy_clip_triggers);
        Ok(project)
    }

    fn migrate(&mut self, legacy_clip_triggers: Vec<Option<LegacyTrigger>>) {
        let max_id = self
            .sources
            .iter()
            .map(|s| s.id.0)
            .chain(self.clips.iter().map(|c| c.id.0))
            .chain(self.all_setups().flat_map(CameraSetup::trigger_ids))
            .chain(self.groups.iter().map(|g| g.id))
            .chain(self.voice_overs.iter().map(|v| v.id))
            .max()
            .unwrap_or(0);
        self.next_id = self.next_id.max(max_id + 1);

        if let Some(legacy) = self.global_trigger.take() {
            let trigger = self.legacy_trigger(legacy);
            apply_legacy(&mut self.setup, trigger);
        }
        for (i, legacy) in legacy_clip_triggers.into_iter().enumerate() {
            if let Some(legacy) = legacy
                && i < self.clips.len()
            {
                let trigger = self.legacy_trigger(legacy);
                let mut setup = self.setup.clone();
                apply_legacy(&mut setup, trigger);
                self.clips[i].setup_override = Some(setup);
            }
        }
        self.version = PROJECT_FORMAT_VERSION;
    }

    /// Puts right clips whose marks contradict each other. Returns how many.
    pub fn repair(&mut self) -> usize {
        for c in self.voice_overs.iter_mut().flat_map(|v| &mut v.clips) {
            c.change(|c| {
                c.repair();
            });
        }
        self.clips.iter_mut().map(|c| usize::from(c.repair())).sum()
    }

    fn legacy_trigger(&mut self, legacy: LegacyTrigger) -> Result<TriggerGate, TriggerMarker> {
        let id = self.alloc_id();
        match legacy {
            LegacyTrigger::Line { x1, y1, x2, y2 } => Ok(TriggerGate {
                id,
                name: "Gate 1 · Start".into(),
                kind: GateKind::Start,
                line: LineSeg::new(Pt::new(x1, y1), Pt::new(x2, y2)),
                distance_m: None,
            }),
            LegacyTrigger::Point { x, y } => Err(TriggerMarker::Point {
                id,
                name: "Point 1".into(),
                at: Pt::new(x, y),
            }),
        }
    }

    fn all_setups(&self) -> impl Iterator<Item = &CameraSetup> {
        std::iter::once(&self.setup)
            .chain(self.clips.iter().filter_map(|c| c.setup_override.as_ref()))
    }

    /// Points videos that are not where they were at their copy beside the
    /// project file in `folder`: at the same place relative to it, or right
    /// next to it. Returns how many were found.
    pub fn find_beside(&mut self, folder: &Path) -> usize {
        let mut found = 0;
        for s in &mut self.sources {
            let relative = s.relative_path.take();
            found += usize::from(look_beside(&mut s.file_path, relative, folder));
        }
        for v in self.sounds_mut() {
            let relative = v.relative_path.take();
            look_beside(v.sound, relative, folder);
        }
        found
    }

    /// Fails if `path` is one of the project's videos. Returns the
    /// [`fingerprint`](Self::fingerprint) of what was written.
    pub fn save(&self, path: &Path) -> Result<u64> {
        crate::export::target::refuse_sources(path, &self.source_paths())?;
        // Note where each video is as seen from the project file, so the
        // folder can be moved or copied as a whole.
        let mut out = self.clone();
        let folder = std::path::absolute(path)?
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        for s in &mut out.sources {
            s.relative_path = relative_to(&s.file_path, &folder).map(portable);
        }
        for v in out.sounds_mut() {
            *v.relative_path = relative_to(v.sound, &folder).map(portable);
        }
        out.version = out.version_needed();
        let text = serde_json::to_string_pretty(&out)?;
        // Through a link, the file it points to is the one replaced.
        let file = match path.canonicalize() {
            Ok(file) if path.is_symlink() => file,
            _ => path.to_path_buf(),
        };
        crate::sys::write_safely(&file, &file.with_extension("json.tmp"), &text)
            .with_context(|| format!("writing {}", path.display()))?;
        Ok(fnv1a(text.as_bytes()))
    }

    /// The oldest version of the file format that knows everything in the
    /// project: an older one would open the file and lose the rest.
    pub fn version_needed(&self) -> u32 {
        if self.has_arcs() {
            PROJECT_FORMAT_VERSION
        } else if self.has_speeds() {
            BEFORE_ARCS
        } else if self.has_banks()
            || self.has_shapes()
            || self.sources.iter().any(|s| s.lens.is_some())
        {
            BEFORE_SPEEDS
        } else if self.has_note_times() {
            BEFORE_BANKS
        } else if self.has_coaching() {
            BEFORE_NOTE_TIMES
        } else {
            BEFORE_COACHING
        }
    }

    /// The version of the app that opens it, or any after that.
    pub fn app_needed(&self) -> &'static str {
        match self.version_needed() {
            PROJECT_FORMAT_VERSION => "0.5.0",
            BEFORE_ARCS => "0.4.0",
            BEFORE_SPEEDS => "0.3.0",
            BEFORE_BANKS => "0.2.1",
            BEFORE_NOTE_TIMES => "0.2.0",
            _ => "0.1.2",
        }
    }

    /// Whether there is anything in it that came with 0.5.0.
    fn has_arcs(&self) -> bool {
        let is_arc = |s: &super::TelestratorShape| matches!(s, super::TelestratorShape::Arc { .. });
        let mut notes = self.clips.iter().flat_map(|c| &c.moment_notes);
        let mut spoken = self.voice_overs.iter().flat_map(|v| &v.drawings);
        self.annotations.iter().any(|a| is_arc(&a.shape))
            || spoken.any(|d| is_arc(&d.drawing.shape))
            || notes.any(|n| !n.more.is_empty() || n.drawings.iter().any(is_arc))
    }

    /// Whether there is anything in it that came with 0.4.0.
    fn has_speeds(&self) -> bool {
        let own =
            |n: &super::MomentNote| !n.drawings.is_empty() || n.size.is_some() || n.place.is_some();
        (self.clips.iter()).any(|c| !c.speed_parts.is_empty() || c.moment_notes.iter().any(own))
    }

    /// Whether there is anything of *Match backgrounds* in it, which came with
    /// 0.3.0.
    fn has_banks(&self) -> bool {
        !self.clicked_banks.is_empty() || self.any_view(|v| v.banks)
    }

    /// Whether there are picture shapes in it, which came with 0.3.0.
    fn has_shapes(&self) -> bool {
        self.clips.iter().any(|c| c.framing.is_some()) || self.any_view(|v| !v.shapes.is_own())
    }

    /// Whether a voice-over shows the comparison in such a way.
    fn any_view(&self, how: impl Fn(&TalkView) -> bool) -> bool {
        let views = |v: &VoiceOver| how(&v.view) || v.changes.iter().any(|c| how(&c.view));
        self.voice_overs.iter().any(views)
    }

    /// Whether there is anything in it that came with 0.2.1.
    fn has_note_times(&self) -> bool {
        let mut notes = self.clips.iter().flat_map(|c| &c.moment_notes);
        notes.any(|n| n.freeze || n.seconds.is_some() || n.voice.is_some())
    }

    /// Whether there is anything in it that came with 0.2.0.
    fn has_coaching(&self) -> bool {
        !self.voice_overs.is_empty()
            || self
                .clips
                .iter()
                .any(|c| !c.moment_notes.is_empty() || c.run.official.is_some())
    }

    /// Tells one content of a project file from another. The time of the last
    /// change would not do: programs that keep folders in step touch it too.
    pub fn fingerprint(path: &Path) -> Option<u64> {
        fs::read(path).ok().map(|text| fnv1a(&text))
    }

    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        id
    }

    pub fn new_clip_id(&mut self) -> ClipId {
        ClipId(self.alloc_id())
    }

    pub fn source(&self, id: SourceId) -> Option<&SourceVideo> {
        self.sources.iter().find(|s| s.id == id)
    }

    /// Where the videos are: files the app only ever reads.
    pub fn source_paths(&self) -> Vec<PathBuf> {
        self.sources.iter().map(|s| s.file_path.clone()).collect()
    }

    pub fn clip(&self, id: ClipId) -> Option<&ClipCut> {
        self.clips.iter().find(|c| c.id == id)
    }

    pub fn clip_mut(&mut self, id: ClipId) -> Option<&mut ClipCut> {
        self.clips.iter_mut().find(|c| c.id == id)
    }

    pub fn clip_source(&self, clip: &ClipCut) -> Option<&SourceVideo> {
        self.source(clip.source_video_id)
    }

    /// The camera setup that applies to `clip` (its override, else the global one).
    pub fn setup_for<'a>(&'a self, clip: &'a ClipCut) -> &'a CameraSetup {
        clip.setup_override.as_ref().unwrap_or(&self.setup)
    }

    /// Adds a source unless the same file is already imported; returns its id either way.
    pub fn add_source(&mut self, mut source: SourceVideo) -> SourceId {
        if let Some(existing) = self
            .sources
            .iter()
            .find(|s| s.file_path == source.file_path)
        {
            return existing.id;
        }
        source.id = SourceId(self.alloc_id());
        let id = source.id;
        self.sources.push(source);
        id
    }

    /// Copies the chosen parts of clip `from` to the clips `to`; returns how
    /// many clips took them over.
    pub fn copy_to_clips(&mut self, from: ClipId, to: &[ClipId], parts: super::CopyParts) -> usize {
        let Some(from) = self.clip(from).cloned() else {
            return 0;
        };
        let Some(fps) = self.clip_source(&from).map(|s| s.fps) else {
            return 0;
        };
        let rates: HashMap<SourceId, FrameRate> =
            self.sources.iter().map(|s| (s.id, s.fps)).collect();
        let mut copied = 0;
        for clip in self
            .clips
            .iter_mut()
            .filter(|c| c.id != from.id && to.contains(&c.id))
        {
            if let Some(&own) = rates.get(&clip.source_video_id) {
                clip.take_over(&from, parts, (fps, own));
                copied += 1;
            }
        }
        copied
    }

    pub fn upsert_clip(&mut self, clip: ClipCut) {
        match self.clip_mut(clip.id) {
            Some(existing) => *existing = clip,
            None => self.clips.push(clip),
        }
    }

    /// Removes a clip and every comparison layer that referenced it.
    pub fn remove_clip(&mut self, id: ClipId) -> Option<ClipCut> {
        let index = self.clips.iter().position(|c| c.id == id)?;
        self.comparison.retain(|l| l.clip_id != id);
        for group in &mut self.groups {
            group.clips.retain(|c| *c != id);
        }
        self.annotations.retain(|a| a.clip != Some(id));
        self.voice_overs.retain_mut(|v| v.keep_clips(|c| c != id));
        Some(self.clips.remove(index))
    }

    /// Removes a source together with all clips cut from it.
    pub fn remove_source(&mut self, id: SourceId) {
        let doomed: Vec<ClipId> = self
            .clips
            .iter()
            .filter(|c| c.source_video_id == id)
            .map(|c| c.id)
            .collect();
        for clip in doomed {
            self.remove_clip(clip);
        }
        self.sources.retain(|s| s.id != id);
        self.clicked_banks.retain(|c| c.a != id && c.b != id);
    }

    /// Frame rate of the master comparison clock: that of the base layer's source.
    pub fn master_fps(&self) -> FrameRate {
        self.comparison
            .first()
            .and_then(|l| self.clip(l.clip_id))
            .and_then(|c| self.clip_source(c))
            .map(|s| s.fps)
            .unwrap_or_default()
    }

    /// Deterministic mapping from a master-clock frame (relative to sync, in
    /// base-layer fps) to what a layer shows. Goes through seconds so clips at
    /// different frame rates stay time-aligned, through the pause timeline so
    /// simulated 2 s slalom pauses freeze individual layers, and (with gate
    /// lock) through a piecewise-linear warp that makes every layer reach each
    /// shared split gate on the same master frame as the base layer.
    pub fn layer_sample(
        &self,
        layer: &ComparisonLayer,
        master_rel: i64,
        timing: Timing,
    ) -> Option<LayerSample> {
        let clip = self.clip(layer.clip_id)?;
        let source = self.clip_source(clip)?;
        let master_s = self.master_fps().frame_to_seconds(master_rel);
        let own_s = self.own_clock(layer, master_s, timing);
        let offset_s =
            source.fps.frame_to_seconds(layer.frame_offset) - self.sync_shift(layer, timing);
        let t = master_to_clip(
            own_s - offset_s,
            &clip.pause_times(source.fps),
            timing.pauses,
        );
        let (frame, held) = clip.source_frame_at(source.fps.seconds_to_frame(t.seconds));
        Some(LayerSample {
            source: source.id,
            frame,
            crop: None,
            follows: false,
            clip_seconds: t.seconds,
            paused_remaining: t.paused_remaining,
            held,
        })
    }

    /// What every layer shows at `master_rel`, and which part of its picture.
    ///
    /// When a layer is zoomed, its clip's crop at this moment frames all the
    /// layers, so the other runs are seen through the same window as it follows
    /// that paddler. The window only makes sense for runs filmed from the same
    /// spot: a run with a different camera setup or picture size follows its own
    /// zoom path if it has one, and is otherwise not zoomed (see
    /// [`Self::zoom_view`]).
    pub fn layer_samples(
        &self,
        master_rel: i64,
        timing: Timing,
        how: Framed,
    ) -> Vec<Option<LayerSample>> {
        let mut samples: Vec<Option<LayerSample>> = self
            .comparison
            .iter()
            .map(|l| self.layer_sample(l, master_rel, timing))
            .collect();
        let parts: Vec<Option<Part>> = (0..samples.len())
            .map(|i| self.part_of(i, &samples, how))
            .collect();
        for (sample, part) in samples.iter_mut().zip(parts) {
            if let Some(s) = sample {
                s.crop = part.map(|p| p.rect);
                s.follows = part.is_some_and(|p| p.follows);
            }
        }
        samples
    }

    /// The lowest layer that is shown and has a picture.
    pub fn lowest_shown(&self, samples: &[Option<LayerSample>]) -> Option<usize> {
        let mut layers = self.comparison.iter().zip(samples);
        layers.position(|(l, s)| l.visible && s.is_some())
    }

    /// The part of layer `i` that is shown.
    fn part_of(&self, i: usize, samples: &[Option<LayerSample>], how: Framed) -> Option<Part> {
        let lowest = self.lowest_shown(samples);
        // Runs that lie over each other all show what the lowest one does.
        let shaped = lowest.filter(|_| how.stacked).unwrap_or(i);
        let leader = self.zoom_leader().filter(|_| !how.unzoomed);
        // Whose boat is followed, and whether it is closer in.
        let (run, zoomed) = match leader.map(|l| (l, self.zoom_view(i))) {
            Some((leader, ZoomView::Leader | ZoomView::Follows)) => (leader, true),
            Some((_, ZoomView::Own)) => (i, true),
            _ => (shaped, false),
        };
        let clip = self.clip(self.comparison.get(run)?.clip_id)?;
        let source = self.clip_source(clip)?;
        let framing = self.framing_of(shaped, lowest, how.shapes);
        part_shown(
            clip,
            framing.as_ref(),
            clip.zoom.as_ref().filter(|_| zoomed),
            samples.get(run).copied().flatten()?.frame,
            source.fps.as_f64(),
            (f64::from(source.width), f64::from(source.height)),
        )
    }

    /// The picture shape of layer `i`, among others; `None` = as filmed.
    fn framing_of(&self, i: usize, lowest: Option<usize>, shapes: Shapes) -> Option<Framing> {
        let clip = |i: usize| self.clip(self.comparison.get(i)?.clip_id);
        let own = clip(i)?.framing;
        let shape = match shapes {
            Shapes::Own => return own,
            Shapes::Filmed => return None,
            Shapes::All(shape) => shape,
            Shapes::Lowest => {
                let lowest = clip(lowest.unwrap_or(i))?;
                match lowest.framing {
                    Some(f) => f.shape,
                    None => {
                        let s = self.clip_source(lowest)?;
                        Shape::of_video(s.width.into(), s.height.into())?
                    }
                }
            }
        };
        Some(Framing {
            shape,
            ..own.unwrap_or(Framing::new(shape))
        })
    }

    /// Whether two clips were filmed from the same spot (same camera setup and
    /// picture size), so one's zoom window fits the other.
    pub fn same_camera(&self, a: &ClipCut, b: &ClipCut) -> bool {
        let picture = |c: &ClipCut| (self.clip_source(c)).map(|s| (s.width, s.height, s.lens));
        self.setup_for(a) == self.setup_for(b) && picture(a) == picture(b)
    }

    /// How layer `index` is framed while a zoom is on.
    pub fn zoom_view(&self, index: usize) -> ZoomView {
        let Some(leader) = self.zoom_leader() else {
            return ZoomView::Off;
        };
        if leader == index {
            return ZoomView::Leader;
        }
        let clip = |i: usize| self.comparison.get(i).and_then(|l| self.clip(l.clip_id));
        let (Some(lead), Some(this)) = (clip(leader), clip(index)) else {
            return ZoomView::Off;
        };
        if self.same_camera(lead, this) {
            ZoomView::Follows
        } else if this.zoom.is_some() && this.hull_keys.len() >= 2 {
            ZoomView::Own
        } else {
            ZoomView::Whole
        }
    }

    /// Colour of layer `index`: the one chosen for it, or the automatic one.
    pub fn layer_rgb(&self, index: usize) -> [u8; 3] {
        self.comparison
            .get(index)
            .and_then(|l| l.color)
            .unwrap_or_else(|| crate::overlay::layer_color(index))
    }

    /// The zoomed layer whose path frames the comparison, if any.
    pub fn zoom_leader(&self) -> Option<usize> {
        self.comparison
            .iter()
            .position(|l| l.zoomed && self.clip(l.clip_id).is_some_and(|c| c.zoom.is_some()))
    }

    /// Master-clock frame at which `layer` shows clip time `clip_seconds`.
    pub fn master_frame_for(
        &self,
        layer: &ComparisonLayer,
        clip_seconds: f64,
        timing: Timing,
    ) -> Option<i64> {
        let own = self.own_clock_for_clip_time(layer, clip_seconds, timing)?;
        let master_s = if timing.gate_lock {
            unwarp(&self.gate_anchors(layer, timing), own)
        } else {
            own
        };
        Some(self.master_fps().seconds_to_frame(master_s))
    }

    /// The layer's own (pause-inclusive, offset-shifted) clock in seconds at
    /// master time `master_s`. Real elapsed race time, before any gate-lock warp,
    /// is measured on this clock.
    pub fn own_clock(&self, layer: &ComparisonLayer, master_s: f64, timing: Timing) -> f64 {
        if timing.gate_lock {
            warp(&self.gate_anchors(layer, timing), master_s)
        } else {
            master_s
        }
    }

    /// Whether every layer has sync point `slot`, so the comparison can align on it.
    pub fn sync_available(&self, slot: usize) -> bool {
        !self.comparison.is_empty()
            && self.comparison.iter().all(|l| {
                self.clip(l.clip_id)
                    .is_some_and(|c| c.sync_at(slot).is_some())
            })
    }

    /// How far (own-clock seconds, pauses included) the aligned sync point
    /// lies after the layer's main sync. Zero for sync 1 or a missing point.
    fn sync_shift(&self, layer: &ComparisonLayer, timing: Timing) -> f64 {
        let Some(clip) = self.clip(layer.clip_id) else {
            return 0.0;
        };
        let Some(fps) = self.clip_source(clip).map(|s| s.fps) else {
            return 0.0;
        };
        let Some(at) = clip.sync_at(timing.sync).filter(|_| timing.sync > 0) else {
            return 0.0;
        };
        let clip_s = fps.frame_to_seconds(at as i64 - clip.sync_frame as i64);
        clip_to_master(clip_s, &clip.pause_times(fps), timing.pauses)
    }

    /// Own-clock time (see [`Project::own_clock`]) at which `layer` shows clip time `clip_seconds`.
    pub fn own_clock_for_clip_time(
        &self,
        layer: &ComparisonLayer,
        clip_seconds: f64,
        timing: Timing,
    ) -> Option<f64> {
        let clip = self.clip(layer.clip_id)?;
        let fps = self.clip_source(clip)?.fps;
        Some(
            clip_to_master(clip_seconds, &clip.pause_times(fps), timing.pauses)
                + fps.frame_to_seconds(layer.frame_offset)
                - self.sync_shift(layer, timing),
        )
    }

    /// Own-clock time at which the layer's bow crossed trigger `id`, if recorded.
    pub fn own_crossing(&self, layer: &ComparisonLayer, id: u64, timing: Timing) -> Option<f64> {
        let clip = self.clip(layer.clip_id)?;
        let fps = self.clip_source(clip)?.fps;
        let f = clip.crossing(id)?;
        self.own_clock_for_clip_time(layer, fps.exact_seconds(f - clip.sync_frame as f64), timing)
    }

    /// Gate-lock anchors `(base own-clock s, layer own-clock s)` for every split
    /// gate both runs have a crossing for, strictly increasing in both. Empty
    /// for the base layer.
    pub fn gate_anchors(&self, layer: &ComparisonLayer, timing: Timing) -> Vec<(f64, f64)> {
        let Some(base) = self.comparison.first() else {
            return Vec::new();
        };
        if std::ptr::eq(base, layer) || base == layer {
            return Vec::new();
        }
        let Some(base_clip) = self.clip(base.clip_id) else {
            return Vec::new();
        };
        let of_course = || {
            let gates = &self.setup_for(base_clip).gates;
            gates.iter().map(|g| g.id).collect()
        };
        let gates = self.locked_gates.clone().unwrap_or_else(of_course);
        let mut pairs: Vec<(f64, f64)> = gates
            .into_iter()
            .filter_map(|id| {
                Some((
                    self.own_crossing(base, id, timing)?,
                    self.own_crossing(layer, id, timing)?,
                ))
            })
            .collect();
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out: Vec<(f64, f64)> = Vec::with_capacity(pairs.len());
        for (b, a) in pairs {
            if out.last().is_none_or(|&(pb, pa)| b > pb && a > pa) {
                out.push((b, a));
            }
        }
        out
    }

    /// Union of all layers' ranges in master-clock frames.
    pub fn comparison_range(&self, timing: Timing) -> (i64, i64) {
        self.comparison
            .iter()
            .filter_map(|layer| {
                let clip = self.clip(layer.clip_id)?;
                let fps = self.clip_source(clip)?.fps;
                let lo = fps.frame_to_seconds(clip.in_frame as i64 - clip.sync_frame as i64);
                let hi = fps.frame_to_seconds(clip.out_frame as i64 - clip.sync_frame as i64);
                Some((
                    self.master_frame_for(layer, lo, timing)?,
                    self.master_frame_for(layer, hi, timing)?,
                ))
            })
            .reduce(|(a0, a1), (b0, b1)| (a0.min(b0), a1.max(b1)))
            .unwrap_or((0, 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn a_link_to_a_project_stays_one() {
        let dir = std::env::temp_dir().join(format!("pc-link-{}", std::process::id()));
        fs::create_dir_all(dir.join("real")).expect("dir");
        let (file, link) = (dir.join("real/day.json"), dir.join("day.json"));
        Project::new().save(&file).expect("save");
        std::os::unix::fs::symlink(&file, &link).expect("link");
        let mut p = Project::load(&link).expect("load");
        p.add_source(source("/v/a.mp4", FrameRate::new(25, 1)));
        p.save(&link).expect("save");
        assert!(link.is_symlink());
        assert_eq!(Project::load(&file).expect("load").sources.len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    fn source(path: &str, fps: FrameRate) -> SourceVideo {
        SourceVideo {
            id: SourceId(0),
            file_path: path.into(),
            display_name: path.into(),
            total_frames: 1000,
            fps,
            width: 1920,
            height: 1080,
            rotation: 0,
            lens: None,
            relative_path: None,
        }
    }

    fn clip(p: &mut Project, src: SourceId, sync: u64) -> ClipId {
        let id = p.new_clip_id();
        let mut c = ClipCut::new(id, src);
        (c.in_frame, c.out_frame, c.sync_frame) = (0, 999, sync);
        p.upsert_clip(c);
        id
    }

    #[test]
    fn roundtrip_json_and_cascade_delete() {
        let mut p = Project::new();
        let sid = p.add_source(source("/tmp/a.mp4", FrameRate::new(60, 1)));
        let cid = clip(&mut p, sid, 160);
        p.comparison.push(ComparisonLayer::new(cid, 1.0));
        let json = serde_json::to_string(&p).expect("serialize");
        let back: Project = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back.clips, p.clips);
        p.remove_source(sid);
        assert!(p.clips.is_empty() && p.comparison.is_empty());
    }

    #[test]
    fn mixed_fps_alignment_and_pauses() {
        let mut p = Project::new();
        let a = p.add_source(source("/tmp/a.mp4", FrameRate::new(60, 1)));
        let b = p.add_source(source("/tmp/b.mp4", FrameRate::new(30, 1)));
        let ca = clip(&mut p, a, 200);
        let cb = clip(&mut p, b, 50);
        p.comparison.push(ComparisonLayer::new(ca, 1.0));
        p.comparison.push(ComparisonLayer::new(cb, 0.5));
        // One second after sync: 60 master frames → 30 frames on the 30 fps layer.
        let fa = p
            .layer_sample(&p.comparison[0], 60, Timing::pauses(false))
            .expect("a")
            .frame;
        let fb = p
            .layer_sample(&p.comparison[1], 60, Timing::pauses(false))
            .expect("b")
            .frame;
        assert_eq!((fa, fb), (260, 80));

        // Pause on layer b half a second after sync: at master +1 s it is frozen.
        p.clip_mut(cb).expect("clip").toggle_pause(65);
        let s = p
            .layer_sample(&p.comparison[1], 60, Timing::pauses(true))
            .expect("b");
        assert_eq!(s.frame, 65);
        assert!((s.paused_remaining.expect("paused") - 1.5).abs() < 1e-9);
        // Base layer is unaffected.
        assert_eq!(
            p.layer_sample(&p.comparison[0], 60, Timing::pauses(true))
                .expect("a")
                .frame,
            260
        );
    }

    #[test]
    fn gate_lock_meets_at_every_gate() {
        let mut p = Project::new();
        let s = p.add_source(source("/tmp/a.mp4", FrameRate::new(25, 1)));
        let ca = clip(&mut p, s, 100);
        let cb = clip(&mut p, s, 100);
        let gate = |id, kind| TriggerGate {
            id,
            name: String::new(),
            kind,
            line: LineSeg::new(Pt::new(0.0, 0.0), Pt::new(0.0, 1.0)),
            distance_m: None,
        };
        p.setup.gates = vec![
            gate(1, GateKind::Start),
            gate(2, GateKind::Split),
            gate(3, GateKind::Finish),
        ];
        // Base: start at sync, split after 10 s, finish after 20 s.
        p.clip_mut(ca)
            .expect("a")
            .gate_frames
            .extend([(1, 100), (2, 350), (3, 600)]);
        // Layer: same start, slower first half (12 s), faster second (6 s).
        p.clip_mut(cb)
            .expect("b")
            .gate_frames
            .extend([(1, 100), (2, 400), (3, 550)]);
        p.comparison.push(ComparisonLayer::new(ca, 1.0));
        p.comparison.push(ComparisonLayer::new(cb, 0.5));
        let lock = Timing {
            pauses: false,
            gate_lock: true,
            sync: 0,
        };
        let b = &p.comparison[1];
        // At the base's split (master 250) the layer shows its own split frame.
        assert_eq!(p.layer_sample(b, 250, lock).expect("b").frame, 400);
        assert_eq!(p.layer_sample(b, 500, lock).expect("b").frame, 550);
        // Halfway through segment 1 (master 125 = 5 s) → 6 s into the layer.
        assert_eq!(p.layer_sample(b, 125, lock).expect("b").frame, 250);
        // Without the lock the layer simply runs on the master clock.
        assert_eq!(
            p.layer_sample(b, 250, Timing::default()).expect("b").frame,
            350
        );
        // Inverse mapping agrees.
        assert_eq!(p.master_frame_for(b, 12.0, lock), Some(250));
    }

    #[test]
    fn aligns_on_a_later_sync_point() {
        let mut p = Project::new();
        let s = p.add_source(source("/tmp/a.mp4", FrameRate::new(25, 1)));
        let ca = clip(&mut p, s, 100);
        let cb = clip(&mut p, s, 200);
        p.clip_mut(ca).expect("a").extra_syncs[0] = Some(400);
        p.comparison.push(ComparisonLayer::new(ca, 1.0));
        p.comparison.push(ComparisonLayer::new(cb, 0.5));
        let on2 = Timing {
            sync: 1,
            ..Timing::default()
        };
        // Layer b has no sync 2, so the comparison cannot align on it.
        assert!(p.sync_available(0) && !p.sync_available(1));
        p.clip_mut(cb).expect("b").extra_syncs[0] = Some(350);
        assert!(p.sync_available(1) && !p.sync_available(2));
        // At t = 0 both layers show their sync 2 frame.
        assert_eq!(
            p.layer_sample(&p.comparison[0], 0, on2).expect("a").frame,
            400
        );
        assert_eq!(
            p.layer_sample(&p.comparison[1], 0, on2).expect("b").frame,
            350
        );
        // Clip time still counts from the main sync, and the inverse agrees.
        assert!(
            (p.layer_sample(&p.comparison[1], 0, on2)
                .expect("b")
                .clip_seconds
                - 6.0)
                .abs()
                < 1e-9
        );
        assert_eq!(p.master_frame_for(&p.comparison[1], 6.0, on2), Some(0));
        // Removing a clip drops it from groups.
        p.groups.push(ClipGroup {
            id: 99,
            name: "K1M".into(),
            clips: vec![ca, cb],
        });
        p.remove_clip(ca);
        assert_eq!(p.groups[0].clips, vec![cb]);
    }

    #[test]
    fn one_zoomed_layer_frames_them_all() {
        use crate::model::{HullKeyFrame, ZoomPath};
        let mut p = Project::new();
        let s = p.add_source(source("/tmp/a.mp4", FrameRate::new(25, 1)));
        let ca = clip(&mut p, s, 100);
        let cb = clip(&mut p, s, 200);
        let key = |frame, x: f32| HullKeyFrame {
            frame,
            bow: Pt::new(x + 0.05, 0.5),
            stern: Pt::new(x - 0.05, 0.5),
            score: None,
        };
        let a = p.clip_mut(ca).expect("a");
        a.hull_keys = vec![key(0, 0.2), key(1000, 0.8)];
        a.zoom = Some(ZoomPath::default());
        p.comparison.push(ComparisonLayer::new(ca, 1.0));
        p.comparison.push(ComparisonLayer::new(cb, 0.5));
        let t = Timing::default();
        assert!(
            p.layer_samples(0, t, Framed::default())
                .iter()
                .flatten()
                .all(|s| s.crop.is_none())
        );
        p.comparison[0].zoomed = true;
        assert_eq!(p.zoom_leader(), Some(0));
        let samples = p.layer_samples(0, t, Framed::default());
        let crop = samples[0].expect("a").crop.expect("zoomed");
        assert_eq!(
            samples[1].expect("b").crop,
            Some(crop),
            "b is seen through a's window"
        );
        assert_eq!(p.zoom_view(1), ZoomView::Follows);
        // Filmed from another spot: b is shown whole instead.
        let other = CameraSetup {
            horizon: Some(LineSeg::new(Pt::new(0.0, 0.4), Pt::new(1.0, 0.45))),
            ..CameraSetup::default()
        };
        p.clip_mut(cb).expect("b").setup_override = Some(other);
        assert_eq!(p.zoom_view(1), ZoomView::Whole);
        assert_eq!(
            p.layer_samples(0, t, Framed::default())[1].expect("b").crop,
            None
        );
    }

    #[test]
    fn migrates_v1_trigger() {
        let dir = std::env::temp_dir().join(format!("rvc-mig-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("v1.json");
        let v1 = r#"{"version":1,"sources":[],"clips":[],"next_id":5,
            "global_trigger":{"kind":"line","x1":0.1,"y1":0.2,"x2":0.9,"y2":0.2},"comparison":[]}"#;
        fs::write(&path, v1).expect("write");
        let p = Project::load(&path).expect("load");
        assert_eq!(p.setup.gates.len(), 1);
        assert_eq!(p.setup.gates[0].kind, GateKind::Start);
        assert_eq!(p.version, PROJECT_FORMAT_VERSION);

        // A v1 point trigger now survives as a point alignment marker.
        let v1_point = r#"{"version":1,"sources":[],"clips":[],"next_id":5,
            "global_trigger":{"kind":"point","x":0.25,"y":0.75},"comparison":[]}"#;
        fs::write(&path, v1_point).expect("write");
        let p = Project::load(&path).expect("load");
        assert!(p.setup.gates.is_empty());
        assert!(
            matches!(p.setup.markers.as_slice(), [TriggerMarker::Point { at, .. }] if *at == Pt::new(0.25, 0.75))
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn another_frame_rate_keeps_marks_on_the_same_moment() {
        let mut p = Project::new();
        let sid = p.add_source(SourceVideo {
            id: SourceId(0),
            file_path: "/x.mp4".into(),
            display_name: "x".into(),
            total_frames: 196,
            fps: FrameRate::new(196_000_000, 6_005_999),
            width: 1920,
            height: 1080,
            rotation: 0,
            lens: None,
            relative_path: None,
        });
        let id = p.new_clip_id();
        let mut c = ClipCut::new(id, sid);
        (c.in_frame, c.out_frame, c.sync_frame) = (0, 195, 177);
        c.gate_frames.insert(7, 100);
        c.gate_exact.insert(7, 100.3);
        c.strokes = vec![100, 177];
        p.upsert_clip(c);
        let retimed = Matched {
            retimed: true,
            shortened: 0,
        };
        assert_eq!(
            p.match_source(sid, FrameRate::new(30000, 1001), 196),
            retimed
        );
        let c = p.clip(id).expect("clip");
        // 177 at 32.63 fps ≈ 5.41 s → frame 163 at 29.97 fps.
        assert_eq!((c.in_frame, c.sync_frame, c.out_frame), (0, 163, 195));
        assert_eq!(c.gate_frames[&7], 92);
        assert_eq!(c.crossing(7), Some(92.0));
        assert_eq!(c.strokes, [92, 163], "strokes move with the other marks");
        assert_eq!(
            p.match_source(sid, FrameRate::new(30000, 1001), 196),
            Matched::default()
        );
    }

    #[test]
    fn clips_stop_at_the_end_of_a_video_that_got_shorter() {
        let key =
            |frame| crate::model::HullKeyFrame::manual(frame, Pt::new(0.5, 0.5), Pt::new(0.4, 0.5));
        let build = || {
            let mut p = Project::new();
            let src = p.add_source(source("/v/a.mp4", FrameRate::new(50, 1)));
            p.sources[0].total_frames = 400;
            for (i, s, o) in [(10, 20, 90), (50, 60, 350), (200, 210, 399)] {
                let mut c = ClipCut::new(p.new_clip_id(), src);
                (c.in_frame, c.sync_frame, c.out_frame) = (i, s, o);
                c.extra_syncs = [Some(i + 15), Some(o)];
                c.pause_frames = vec![i + 5, o - 1];
                c.strokes = vec![i + 6, o - 2];
                c.gate_frames = [(1, i + 2), (2, o - 3)].into();
                c.gate_exact = [(1, i as f64 + 1.8), (2, o as f64 - 3.2)].into();
                c.hull_keys = vec![key(i), key(o)];
                p.clips.push(c);
            }
            (p, src)
        };

        // Two seconds instead of eight: the first clip ends before that.
        let (mut p, src) = build();
        let before = p.clips.clone();
        let done = p.match_source(src, FrameRate::new(50, 1), 100);
        assert_eq!((done.retimed, done.shortened), (false, 2));
        assert_eq!(p.sources[0].total_frames, 100);
        assert_eq!(p.clips[0], before[0]);
        let c = &p.clips[1];
        assert_eq!((c.in_frame, c.sync_frame, c.out_frame), (50, 60, 99));
        assert_eq!(c.extra_syncs, [Some(65), None]);
        assert_eq!(
            (c.pause_frames.as_slice(), c.strokes.as_slice()),
            (&[55][..], &[56][..])
        );
        assert_eq!((c.crossing(1), c.crossing(2)), (Some(51.8), None));
        assert_eq!(c.hull_keys, [key(50)]);
        let c = &p.clips[2];
        assert_eq!((c.in_frame, c.sync_frame, c.out_frame), (99, 99, 99));
        assert!(c.is_valid() && c.hull_keys.is_empty() && c.gate_exact.is_empty());
        assert_eq!(
            p.match_source(src, FrameRate::new(50, 1), 100),
            Matched::default()
        );

        // The same at half the frame rate.
        let (mut p, src) = build();
        let done = p.match_source(src, FrameRate::new(25, 1), 50);
        assert_eq!((done.retimed, done.shortened), (true, 2));
        assert_eq!((p.clips[1].out_frame, p.clips[1].crossing(2)), (49, None));

        // All of it at another rate, or a longer video: every mark has its place.
        for (fps, frames) in [(FrameRate::new(25, 1), 200), (FrameRate::new(50, 1), 500)] {
            let (mut p, src) = build();
            assert_eq!(p.match_source(src, fps, frames).shortened, 0);
            assert_eq!(p.clips[2].gate_frames.len(), 2);
            assert_eq!(p.sources[0].total_frames, frames);
        }
    }

    #[test]
    fn a_picture_shape_stays_in_the_file() {
        let mut p = Project::new();
        let a = p.add_source(source("/tmp/a.mp4", FrameRate::new(25, 1)));
        let id = clip(&mut p, a, 10);
        assert_eq!(p.version_needed(), BEFORE_COACHING);
        let own = Framing {
            at: Pt::new(0.3, 0.5),
            ..Framing::new(Shape::parse("3:4").expect("a shape"))
        };
        p.clip_mut(id).expect("clip").framing = Some(own);
        assert_eq!(p.version_needed(), BEFORE_SPEEDS);
        let text = serde_json::to_string(&p).expect("json");
        let mut back: Project = serde_json::from_str(&text).expect("project");
        assert_eq!(back.clips[0].framing, Some(own));
        // One that no picture can have is left out.
        let clip = back.clip_mut(id).expect("clip");
        clip.framing = clip.framing.map(|f| Framing {
            shape: Shape {
                width: 0.0,
                ..f.shape
            },
            ..f
        });
        assert!(clip.repair() && clip.framing.is_none());
    }

    #[test]
    fn straightening_a_video_moves_what_is_on_it() {
        use crate::model::HullKeyFrame;
        let mut p = Project::new();
        let a = p.add_source(source("/tmp/a.mp4", FrameRate::new(25, 1)));
        let b = p.add_source(source("/tmp/b.mp4", FrameRate::new(25, 1)));
        let (ca, cb) = (clip(&mut p, a, 10), clip(&mut p, b, 10));
        let spot = Pt { x: 0.1, y: 0.2 };
        p.setup.markers = vec![TriggerMarker::Point {
            id: 1,
            name: "Pole".into(),
            at: spot,
        }];
        p.clip_mut(ca).expect("a").hull_keys = vec![HullKeyFrame::manual(3, spot, spot)];
        p.clicked_banks = vec![ClickedBanks {
            a: b,
            b: a,
            frame_a: 1,
            frame_b: 2,
            points: vec![(spot, spot)],
        }];
        let before = p.clone();
        let lens = Some(Lens::new(120.0));
        assert_eq!(p.set_lenses(&[(a, lens), (b, None)]), 1);
        assert_eq!((p.sources[0].lens, p.sources[1].lens), (lens, None));
        let moved = p.clip(ca).expect("a").hull_keys[0].bow;
        assert!(moved.x < 0.1 && moved.y < 0.2, "further out: {moved:?}");
        // The spot is shared with a video that stays as it is.
        let marker = |p: &Project, id| match p.setup_for(p.clip(id).expect("clip")).markers[0] {
            TriggerMarker::Point { at, .. } => at,
            TriggerMarker::Line { .. } => unreachable!(),
        };
        assert_eq!((marker(&p, ca), marker(&p, cb)), (moved, spot));
        assert_eq!(p.clicked_banks[0].points, [(spot, moved)]);
        // An older app would show the marks beside what they mark.
        assert_eq!((before.app_needed(), p.app_needed()), ("0.3.0", "0.3.0"));
        p.clicked_banks.clear();
        assert_eq!(p.app_needed(), "0.3.0");
        let kept: Project =
            serde_json::from_str(&serde_json::to_string(&p).expect("write")).expect("read");
        assert_eq!(kept.sources[0].lens, lens);

        assert_eq!(p.set_lenses(&[(a, lens)]), 0, "only once");
        assert_eq!(p.set_lenses(&[(a, None)]), 1);
        let back = p.clip(ca).expect("a").hull_keys[0].bow;
        assert!((back.x - spot.x).abs() < 1e-5 && (back.y - spot.y).abs() < 1e-5);
        assert_eq!(p.app_needed(), "0.1.2");
    }

    #[test]
    fn a_second_video_from_the_same_spot_joins_the_first_when_straightened() {
        let mut p = Project::new();
        let lens = Some(Lens::new(123.0));
        let a = p.add_source(source("/tmp/a.mp4", FrameRate::new(25, 1)));
        p.set_lenses(&[(a, lens)]);
        let ca = clip(&mut p, a, 10);
        // The gates were set on the straight picture of the first.
        p.setup.markers = vec![TriggerMarker::Point {
            id: 1,
            name: "Pole".into(),
            at: Pt { x: 0.1, y: 0.2 },
        }];
        let b = p.add_source(source("/tmp/b.mp4", FrameRate::new(25, 1)));
        let cb = clip(&mut p, b, 10);
        let same = |p: &Project| {
            let of = |id| p.clip(id).expect("clip");
            p.same_camera(of(ca), of(cb))
        };
        assert!(!same(&p), "one is bent");
        let setup = p.setup.clone();
        p.set_lenses(&[(b, lens)]);
        assert!(p.clip(cb).expect("b").setup_override.is_none());
        assert!(p.setup == setup && same(&p));
        // Straightened by another lens, it needs marks of its own.
        p.set_lenses(&[(b, Some(Lens::new(100.0)))]);
        assert!(p.clip(cb).expect("b").setup_override.is_some());
    }

    #[test]
    fn turning_a_video_turns_what_is_on_it() {
        use crate::model::{Annotation, HullKeyFrame, TelestratorShape};
        let marker = |x, y| TriggerMarker::Point {
            id: 1,
            name: "Pole".into(),
            at: Pt { x, y },
        };
        let build = |second_video: bool| {
            let mut p = Project::new();
            let a = p.add_source(source("/tmp/a.mp4", FrameRate::new(25, 1)));
            let b = if second_video {
                p.add_source(source("/tmp/b.mp4", FrameRate::new(25, 1)))
            } else {
                a
            };
            let (ca, cb) = (clip(&mut p, a, 10), clip(&mut p, b, 10));
            p.setup.markers = vec![marker(0.25, 0.5)];
            p.setup.stabilize_roi = Some(NormRect {
                x: 0.1,
                y: 0.2,
                w: 0.3,
                h: 0.4,
            });
            let c = p.clip_mut(ca).expect("a");
            c.hull_keys = vec![HullKeyFrame::manual(
                10,
                Pt { x: 0.25, y: 0.5 },
                Pt { x: 0.0, y: 0.5 },
            )];
            let dot = |clip| Annotation {
                shape: TelestratorShape::Point {
                    at: Pt { x: 0.25, y: 0.5 },
                    color: [0; 3],
                },
                clip,
            };
            p.annotations = vec![dot(Some(ca)), dot(Some(cb))];
            (p, a, ca, cb)
        };
        let at = |a: &Annotation| match a.shape {
            TelestratorShape::Point { at, .. } => at,
            _ => unreachable!(),
        };
        // Everything is from the turned video: the shared setup turns once.
        let (mut p, a, ca, cb) = build(false);
        assert_eq!(p.turn_sources(&[(a, 90, 1080, 1920)]), 1);
        assert_eq!(
            (
                p.sources[0].width,
                p.sources[0].height,
                p.sources[0].rotation
            ),
            (1080, 1920, 90)
        );
        assert_eq!(p.setup.markers, [marker(0.5, 0.25)]);
        let roi = p.setup.stabilize_roi.expect("roi");
        assert!(
            (roi.x - 0.4).abs() < 1e-6
                && (roi.y - 0.1).abs() < 1e-6
                && (roi.w - 0.4).abs() < 1e-6
                && (roi.h - 0.3).abs() < 1e-6
        );
        assert_eq!(
            p.clip(ca).expect("a").hull_keys[0].bow,
            Pt { x: 0.5, y: 0.25 }
        );
        assert!(p.clip(cb).expect("b").setup_override.is_none());
        assert_eq!(p.turn_sources(&[(a, 90, 1080, 1920)]), 0, "only once");
        // Shared with an upright video: only the turned video's clip changes.
        let (mut p, a, ca, cb) = build(true);
        assert_eq!(p.turn_sources(&[(a, 90, 1080, 1920)]), 1);
        assert_eq!(p.setup.markers, [marker(0.25, 0.5)]);
        assert_eq!(
            p.setup_for(p.clip(ca).expect("a")).markers,
            [marker(0.5, 0.25)]
        );
        assert_eq!(
            p.setup_for(p.clip(cb).expect("b")).markers,
            [marker(0.25, 0.5)]
        );
        assert_eq!(
            (at(&p.annotations[0]), at(&p.annotations[1])),
            (Pt { x: 0.5, y: 0.25 }, Pt { x: 0.25, y: 0.5 })
        );
    }

    /// The paths are as version 0.1.0 wrote them on Windows.
    #[cfg(not(windows))]
    #[test]
    fn a_project_folder_from_windows_finds_its_videos() {
        let dir = std::env::temp_dir().join(format!("rvc-windows-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("day/runs")).expect("dir");
        let there = [
            "day/runs/run 1.mp4",
            "day/rúna 2.mp4",
            "other/run 3.mp4",
            // Here a `\` is a part of the name like any other.
            r"day/odd\name.mp4",
            // Put beside the project afterwards.
            "day/run 5.mp4",
        ];
        fs::create_dir_all(dir.join("other")).expect("dir");
        for v in there {
            fs::write(dir.join(v), "x").expect("video");
        }
        let mut p = Project::new();
        for (path, relative) in [
            (r"C:\Users\Ann\day\runs\run 1.mp4", r"runs\run 1.mp4"),
            (r"C:\Users\Ann\day\rúna 2.mp4", "rúna 2.mp4"),
            (r"C:\Users\Ann\other\run 3.mp4", r"..\other\run 3.mp4"),
            (r"/home/ann/day/odd\name.mp4", r"odd\name.mp4"),
            (r"\\server\videos\run 5.mp4", r"\\server\videos\run 5.mp4"),
        ] {
            let mut s = source(path, FrameRate::new(25, 1));
            s.relative_path = Some(relative.into());
            p.add_source(s);
        }
        assert_eq!(p.find_beside(&dir.join("day")), 5);
        assert_eq!(p.source_paths(), there.map(|v| dir.join(v)));
        assert_eq!(
            video_file_name(Path::new(r"D:\old\run 9.mp4")),
            Some("run 9.mp4".into())
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_project_folder_can_be_moved_with_its_videos() {
        let dir = std::env::temp_dir().join(format!("rvc-move-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (old, new) = (dir.join("old"), dir.join("new place"));
        fs::create_dir_all(old.join("projects")).expect("dir");
        fs::create_dir_all(old.join("videos/day 1")).expect("dir");
        let videos = [
            old.join("videos/day 1/run.mp4"),
            old.join("projects/beside.mp4"),
            old.join("videos/lost.mp4"),
        ];
        for v in &videos[..2] {
            fs::write(v, "x").expect("video");
        }
        let mut p = Project::new();
        for v in &videos {
            p.add_source(source(&v.to_string_lossy(), FrameRate::new(25, 1)));
        }
        let c = p.sources[0].id;
        clip(&mut p, c, 10);
        p.save(&old.join("projects/p.json")).expect("save");
        assert!(
            p.sources.iter().all(|s| s.relative_path.is_none()),
            "saving leaves the open project alone"
        );

        // Nothing moved: the same project comes back.
        let mut same = Project::load(&old.join("projects/p.json")).expect("load");
        assert_eq!(
            same.sources[0].relative_path.as_deref(),
            Some(Path::new("../videos/day 1/run.mp4"))
        );
        assert_eq!(same.find_beside(&old.join("projects")), 0);
        assert_eq!(same, p);

        fs::rename(&old, &new).expect("move");
        let mut moved = Project::load(&new.join("projects/p.json")).expect("load");
        assert_eq!(moved.find_beside(&new.join("projects")), 2);
        let paths: Vec<&PathBuf> = moved.sources.iter().map(|s| &s.file_path).collect();
        assert_eq!(
            paths,
            [
                &new.join("videos/day 1/run.mp4"),
                &new.join("projects/beside.mp4"),
                &videos[2]
            ]
        );
        assert_eq!(moved.clips, p.clips);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_project_is_never_saved_over_one_of_its_videos() {
        let dir = std::env::temp_dir().join(format!("rvc-over-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let (video, link) = (dir.join("run.mp4"), dir.join("link.json"));
        fs::write(&video, "the video").expect("video");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&video, &link).expect("link");
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(&video, &link).expect("link");
        let mut p = Project::new();
        p.add_source(source(&video.to_string_lossy(), FrameRate::new(25, 1)));
        for path in [&video, &link] {
            assert!(p.save(path).is_err(), "{}", path.display());
        }
        assert_eq!(fs::read_to_string(&video).expect("read"), "the video");
        assert_eq!(
            fs::read_dir(&dir).expect("dir").count(),
            2,
            "nothing left behind"
        );
        p.save(&dir.join("run.json")).expect("save");
        let _ = fs::remove_dir_all(&dir);
    }
}
