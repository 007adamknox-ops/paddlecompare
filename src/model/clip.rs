use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{
    CameraSetup, FrameRate, Framing, MomentNote, Pt, RunMetadata, SourceId, SpeedPart, ZoomPath,
};

pub(super) fn no_extra_syncs(syncs: &[Option<u64>; 2]) -> bool {
    syncs.iter().all(Option::is_none)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ClipId(pub u64);

/// Bow/stern positions clicked on one frame; the hull track interpolates between them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HullKeyFrame {
    pub frame: u64,
    pub bow: Pt,
    pub stern: Pt,
    /// How well the auto-tracker matched the boat here (0 poor … 1 sure);
    /// `None` for keys placed by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f32>,
}

impl HullKeyFrame {
    /// A key placed by hand.
    pub fn manual(frame: u64, bow: Pt, stern: Pt) -> Self {
        Self {
            frame,
            bow,
            stern,
            score: None,
        }
    }

    /// Placed by the tracker, which was not sure of it.
    pub fn is_doubtful(&self) -> bool {
        self.score.is_some_and(|s| s < Self::DOUBTFUL)
    }

    /// Placed by the tracker, and probably wrong.
    pub fn is_poor(&self) -> bool {
        self.score.is_some_and(|s| s < Self::POOR)
    }

    /// Below this score an auto-tracked key is worth checking.
    pub const DOUBTFUL: f32 = 0.45;
    /// Below this score an auto-tracked key is probably wrong.
    pub const POOR: f32 = 0.25;
}

/// A named, non-destructive cut of a source video plus everything measured on it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipCut {
    pub id: ClipId,
    pub name: String,
    pub source_video_id: SourceId,
    pub in_frame: u64,
    pub out_frame: u64,
    /// The `t = 0.0s` anchor used to lock clips together in the comparison view.
    pub sync_frame: u64,
    /// Optional second and third sync points (e.g. a mid-course gate and the
    /// finish), used when the comparison aligns on sync 2 or 3.
    #[serde(default, skip_serializing_if = "no_extra_syncs")]
    pub extra_syncs: [Option<u64>; 2],
    #[serde(default)]
    pub run: RunMetadata,
    /// Source frames where a simulated 2 s slalom pause occurs (sorted, unique).
    #[serde(default)]
    pub pause_frames: Vec<u64>,
    /// Frame at which the bow crosses each gate, keyed by gate id.
    #[serde(default)]
    pub gate_frames: BTreeMap<u64, u64>,
    /// The moment between two frames at which the tracked bow crossed each
    /// gate. Only used while it agrees with `gate_frames`, so moving a
    /// crossing by hand overrules it (see [`ClipCut::crossing`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub gate_exact: BTreeMap<u64, f64>,
    /// Sorted by frame.
    #[serde(default)]
    pub hull_keys: Vec<HullKeyFrame>,
    /// `None` inherits the project's tripod setup; `Some` if the camera moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_override: Option<CameraSetup>,
    /// Zoom-follow settings (needs a bow & stern track); `None` = no zoom path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom: Option<ZoomPath>,
    /// The shape of the picture; `None` = as it was filmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub framing: Option<Framing>,
    /// Source frames where a paddle blade enters the water (each side
    /// counts), marked by hand; gives the stroke rate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strokes: Vec<u64>,
    /// Remarks at moments of the run, sorted by frame, one per frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moment_notes: Vec<MomentNote>,
    /// Parts shown slower or faster: in order, not over each other.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speed_parts: Vec<SpeedPart>,
}

/// What to copy from one clip to others.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CopyParts {
    pub paddler: bool,
    pub event: bool,
    pub notes: bool,
    /// Sync 2 and 3, gate crossings, pauses and strokes, at the same time
    /// from the main sync point.
    pub marks: bool,
    /// Bow and stern points, and the zoom path that follows them.
    pub track: bool,
    /// The clip's own camera setup (or going back to the shared one).
    pub setup: bool,
}

impl CopyParts {
    pub fn any(self) -> bool {
        self != Self::default()
    }
}

impl ClipCut {
    /// Takes over the chosen `parts` of `from`. The clips line up at their
    /// main sync points; `fps` are the frame rates of `from` and of this
    /// clip. Marks that would fall outside this clip are left out.
    pub fn take_over(&mut self, from: &ClipCut, parts: CopyParts, fps: (FrameRate, FrameRate)) {
        if parts.paddler {
            self.run.paddler_name.clone_from(&from.run.paddler_name);
        }
        if parts.event {
            self.run.discipline = from.run.discipline;
            self.run.boat_class = from.run.boat_class;
        }
        if parts.notes {
            self.run.notes.clone_from(&from.run.notes);
        }
        let ratio = fps.1.as_f64() / fps.0.as_f64();
        let (base, start) = (from.sync_frame as f64, self.sync_frame as f64);
        let range = self.in_frame as f64..=self.out_frame as f64;
        let at = |f: f64| Some(start + (f - base) * ratio).filter(|t| range.contains(&t.round()));
        let frame = |f: u64| at(f as f64).map(|t| t.round() as u64);
        if parts.marks {
            self.extra_syncs = from.extra_syncs.map(|s| s.and_then(frame));
            self.pause_frames = from
                .pause_frames
                .iter()
                .copied()
                .filter_map(frame)
                .collect();
            self.pause_frames.dedup();
            self.strokes = from.strokes.iter().copied().filter_map(frame).collect();
            self.strokes.dedup();
            self.gate_exact = from
                .gate_frames
                .keys()
                .filter_map(|&id| Some((id, at(from.crossing(id)?)?)))
                .collect();
            self.gate_frames = self
                .gate_exact
                .iter()
                .map(|(&id, t)| (id, t.round() as u64))
                .collect();
        }
        if parts.track {
            self.hull_keys = from
                .hull_keys
                .iter()
                .filter_map(|k| {
                    Some(HullKeyFrame {
                        frame: frame(k.frame)?,
                        ..*k
                    })
                })
                .collect();
            self.hull_keys.dedup_by_key(|k| k.frame);
            self.zoom = from.zoom;
        }
        if parts.setup {
            self.setup_override.clone_from(&from.setup_override);
        }
    }

    pub fn new(id: ClipId, source: SourceId) -> Self {
        Self {
            id,
            name: String::new(),
            source_video_id: source,
            in_frame: 0,
            out_frame: 0,
            sync_frame: 0,
            extra_syncs: [None; 2],
            run: RunMetadata::default(),
            pause_frames: Vec::new(),
            gate_frames: BTreeMap::new(),
            gate_exact: BTreeMap::new(),
            hull_keys: Vec::new(),
            setup_override: None,
            zoom: None,
            framing: None,
            strokes: Vec::new(),
            moment_notes: Vec::new(),
            speed_parts: Vec::new(),
        }
    }

    /// Number of sync points a clip can carry.
    pub const SYNC_SLOTS: usize = 3;

    /// Source frame of sync point `slot` (0 = the main sync), if set.
    pub fn sync_at(&self, slot: usize) -> Option<u64> {
        match slot {
            0 => Some(self.sync_frame),
            n => self.extra_syncs.get(n - 1).copied().flatten(),
        }
    }

    /// When the bow crossed gate `id`, in source frames: between two frames
    /// when the boat track says so, else the marked frame.
    pub fn crossing(&self, id: u64) -> Option<f64> {
        let frame = *self.gate_frames.get(&id)? as f64;
        let exact = self
            .gate_exact
            .get(&id)
            .copied()
            .filter(|e| (e - frame).abs() <= 0.5 + 1e-6);
        Some(exact.unwrap_or(frame))
    }

    /// Drops extra sync points that fall outside `in..=out`.
    pub fn clamp_extra_syncs(&mut self) {
        let range = self.in_frame..=self.out_frame;
        for s in &mut self.extra_syncs {
            if s.is_some_and(|f| !range.contains(&f)) {
                *s = None;
            }
        }
    }

    pub fn len_frames(&self) -> u64 {
        self.out_frame.saturating_sub(self.in_frame) + 1
    }

    pub fn is_valid(&self) -> bool {
        self.in_frame <= self.out_frame
            && (self.in_frame..=self.out_frame).contains(&self.sync_frame)
    }

    /// Puts right marks that contradict each other, as a damaged or
    /// hand-edited project file can hold; `true` if anything changed.
    pub fn repair(&mut self) -> bool {
        let before = self.clone();
        self.framing = self.framing.filter(Framing::is_sound);
        if self.in_frame > self.out_frame {
            std::mem::swap(&mut self.in_frame, &mut self.out_frame);
        }
        self.sync_frame = self.sync_frame.clamp(self.in_frame, self.out_frame);
        // Searched as sorted lists without repeats.
        self.hull_keys.sort_by_key(|k| k.frame);
        self.hull_keys.dedup_by_key(|k| k.frame);
        for frames in [&mut self.pause_frames, &mut self.strokes] {
            frames.sort_unstable();
            frames.dedup();
        }
        self.moment_notes.sort_by_key(|n| n.frame);
        self.moment_notes.dedup_by_key(|n| n.frame);
        for v in self
            .moment_notes
            .iter_mut()
            .filter_map(|n| n.voice.as_mut())
        {
            // The video may wait this long.
            v.seconds = v.seconds.clamp(0.0, super::NoteVoice::LONGEST);
        }
        for n in &mut self.moment_notes {
            let sound = |p: &super::Pt| p.x.is_finite() && p.y.is_finite();
            n.place = n.place.filter(sound);
            for t in &mut n.more {
                t.place = t.place.filter(sound);
            }
        }
        super::speed::repair(&mut self.speed_parts);
        *self != before
    }

    /// Keeps the clip inside a video whose last frame is `last`: In, Out and
    /// the sync point move there, any other mark after it goes. `true` if
    /// anything changed.
    pub fn fit(&mut self, last: u64) -> bool {
        let before = self.clone();
        for f in [
            &mut self.in_frame,
            &mut self.out_frame,
            &mut self.sync_frame,
        ] {
            *f = (*f).min(last);
        }
        self.clamp_extra_syncs();
        self.pause_frames.retain(|f| *f <= last);
        self.strokes.retain(|f| *f <= last);
        self.moment_notes.retain(|n| n.frame <= last);
        self.speed_parts.retain(|p| p.from <= last);
        self.hull_keys.retain(|k| k.frame <= last);
        self.gate_frames.retain(|_, f| *f <= last);
        self.gate_exact
            .retain(|id, _| self.gate_frames.contains_key(id));
        *self != before
    }

    /// Source frame for a sync-relative frame, held at the clip edges.
    pub fn source_frame_at(&self, relative: i64) -> (u64, bool) {
        let target = (self.sync_frame as i64).saturating_add(relative);
        let clamped = target.min(self.out_frame as i64).max(self.in_frame as i64);
        (clamped as u64, clamped != target)
    }

    /// Adds a pause marker at `frame`, or removes it if one is already there.
    /// Returns `true` if a marker now exists at `frame`.
    pub fn toggle_pause(&mut self, frame: u64) -> bool {
        match self.pause_frames.binary_search(&frame) {
            Ok(i) => {
                self.pause_frames.remove(i);
                false
            }
            Err(i) => {
                self.pause_frames.insert(i, frame);
                true
            }
        }
    }

    /// Adds a stroke mark at `frame`, or removes the one there. Returns
    /// whether one was added.
    pub fn toggle_stroke(&mut self, frame: u64) -> bool {
        match self.strokes.binary_search(&frame) {
            Ok(i) => {
                self.strokes.remove(i);
                false
            }
            Err(i) => {
                self.strokes.insert(i, frame);
                true
            }
        }
    }

    /// Puts a remark in place of the one at its frame; an empty one takes it
    /// away.
    pub fn put_note(&mut self, note: MomentNote) {
        let note = note.tidied();
        let at = self
            .moment_notes
            .binary_search_by_key(&note.frame, |n| n.frame);
        match (at, note.is_empty()) {
            (Ok(i), true) => {
                self.moment_notes.remove(i);
            }
            (Ok(i), false) => self.moment_notes[i] = note,
            (Err(_), true) => {}
            (Err(i), false) => self.moment_notes.insert(i, note),
        }
    }

    /// Where a note that is moved from frame `from` to `to` goes: inside the
    /// clip, and not on another note. `None` if there is no room.
    pub fn free_note_frame(&self, from: u64, to: u64) -> Option<u64> {
        let (lo, hi) = (self.in_frame, self.out_frame.max(self.in_frame));
        let to = to.clamp(lo, hi);
        let free = |f: &u64| {
            let there = self.moment_notes.iter().any(|n| n.frame == *f);
            *f == from || !there
        };
        (to..=hi).find(free).or_else(|| (lo..to).rev().find(free))
    }

    /// Leaves only what is written of its notes.
    pub fn silence_notes(&mut self) {
        for n in &mut self.moment_notes {
            n.voice = None;
        }
        self.moment_notes.retain(|n| !n.is_empty());
    }

    #[cfg(test)]
    pub fn set_note(&mut self, frame: u64, text: &str) {
        self.put_note(MomentNote::written(frame, text));
    }

    /// Stroke rate at each stroke after the first: `(clip seconds relative
    /// to sync, strokes per minute)` from the gap to the previous stroke.
    /// Gaps over 3 s (a pause, not a stroke cycle) are skipped.
    pub fn stroke_rates(&self, fps: FrameRate) -> Vec<(f64, f64)> {
        let t = |f: u64| fps.frame_to_seconds(f as i64 - self.sync_frame as i64);
        self.strokes
            .windows(2)
            .filter_map(|w| {
                let dt = t(w[1]) - t(w[0]);
                (dt > 0.0 && dt <= 3.0).then(|| (t(w[1]), 60.0 / dt))
            })
            .collect()
    }

    /// Stroke rate at clip time `t` (seconds from sync): the rate of the last
    /// stroke cycle that ended at or before `t`, while the next stroke is
    /// still due (within 3 s).
    pub fn stroke_rate_at(&self, fps: FrameRate, t: f64) -> Option<f64> {
        let rates = self.stroke_rates(fps);
        let i = rates.iter().rposition(|(at, _)| *at <= t)?;
        let (at, rate) = rates[i];
        (t - at <= 3.0).then_some(rate)
    }

    /// Average strokes per minute over the marked strokes (needs three or more).
    pub fn mean_stroke_rate(&self, fps: FrameRate) -> Option<f64> {
        let rates = self.stroke_rates(fps);
        if rates.len() < 2 {
            return None;
        }
        // Mean of the cycle times, so a long gap counts for what it is.
        let mean_cycle = rates.iter().map(|(_, r)| 60.0 / r).sum::<f64>() / rates.len() as f64;
        Some(60.0 / mean_cycle)
    }

    /// Pause positions as seconds relative to sync.
    pub fn pause_times(&self, fps: FrameRate) -> Vec<f64> {
        self.pause_frames
            .iter()
            .map(|&f| fps.frame_to_seconds(f as i64 - self.sync_frame as i64))
            .collect()
    }

    pub fn upsert_hull_key(&mut self, key: HullKeyFrame) {
        match self.hull_keys.binary_search_by_key(&key.frame, |k| k.frame) {
            Ok(i) => self.hull_keys[i] = key,
            Err(i) => self.hull_keys.insert(i, key),
        }
    }

    /// Marks the auto-tracked keys after frame `after`, up to and including
    /// `last` (in either direction), as probably wrong. Hand-placed keys stay.
    pub fn doubt_hull(&mut self, after: u64, last: u64) {
        let (lo, hi) = (after.min(last), after.max(last));
        for k in &mut self.hull_keys {
            if k.frame != after && (lo..=hi).contains(&k.frame) && k.score.is_some() {
                k.score = Some(0.0);
            }
        }
    }

    /// Smooths the auto-tracked keys (hand-placed keys stay where they are,
    /// but steer their neighbours): each auto key moves to a weighted average
    /// of the keys up to `radius` either side. Returns how many keys moved.
    pub fn smooth_hull(&mut self, radius: usize) -> usize {
        let keys = self.hull_keys.clone();
        let mut moved = 0;
        for (i, key) in self.hull_keys.iter_mut().enumerate() {
            if key.score.is_none() {
                continue;
            }
            let lo = i.saturating_sub(radius);
            let hi = (i + radius).min(keys.len() - 1);
            let (mut bow, mut stern, mut total) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32), 0.0f32);
            for (j, k) in keys.iter().enumerate().take(hi + 1).skip(lo) {
                let w = (radius + 1 - i.abs_diff(j)) as f32;
                bow = (bow.0 + w * k.bow.x, bow.1 + w * k.bow.y);
                stern = (stern.0 + w * k.stern.x, stern.1 + w * k.stern.y);
                total += w;
            }
            let new_bow = Pt {
                x: bow.0 / total,
                y: bow.1 / total,
            };
            let new_stern = Pt {
                x: stern.0 / total,
                y: stern.1 / total,
            };
            if new_bow != key.bow || new_stern != key.stern {
                key.bow = new_bow;
                key.stern = new_stern;
                moved += 1;
            }
        }
        moved
    }

    pub fn remove_hull_key(&mut self, frame: u64) -> bool {
        let before = self.hull_keys.len();
        self.hull_keys.retain(|k| k.frame != frame);
        before != self.hull_keys.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stroke_rate_from_marks() {
        let mut c = ClipCut::new(ClipId(1), SourceId(1));
        let fps = FrameRate::new(30, 1);
        // A stroke every 20 frames (0.667 s) = 90 strokes per minute, then a
        // 5 s break that is not a stroke cycle.
        for f in [0, 20, 40, 60, 210] {
            assert!(c.toggle_stroke(f));
        }
        assert!(!c.toggle_stroke(210));
        assert!(c.toggle_stroke(210));
        let rates = c.stroke_rates(fps);
        assert_eq!(rates.len(), 3);
        assert!(rates.iter().all(|(_, r)| (r - 90.0).abs() < 1e-9));
        assert!((c.mean_stroke_rate(fps).expect("rate") - 90.0).abs() < 1e-9);
        let first_rate_at = fps.frame_to_seconds(c.strokes[1] as i64 - c.sync_frame as i64);
        assert!(c.stroke_rate_at(fps, first_rate_at - 0.01).is_none());
        assert!((c.stroke_rate_at(fps, first_rate_at + 0.1).expect("rate") - 90.0).abs() < 1e-9);
        assert!(c.stroke_rate_at(fps, first_rate_at + 60.0).is_none());
    }

    #[test]
    fn smoothing_moves_only_auto_keys() {
        let mut c = ClipCut::new(ClipId(1), crate::model::SourceId(1));
        let pt = |x: f32| Pt { x, y: 0.5 };
        let auto = |frame, x| HullKeyFrame {
            frame,
            bow: pt(x + 0.1),
            stern: pt(x),
            score: Some(0.9),
        };
        c.hull_keys = vec![
            HullKeyFrame::manual(0, pt(0.1), pt(0.0)),
            auto(5, 0.1),
            auto(10, 0.5),
            auto(15, 0.3),
            HullKeyFrame::manual(20, pt(0.5), pt(0.4)),
        ];
        let moved = c.smooth_hull(1);
        assert_eq!(moved, 3);
        // The jump at frame 10 is pulled towards its neighbours…
        assert!(c.hull_keys[2].stern.x < 0.5 && c.hull_keys[2].stern.x > 0.3);
        // …and the hand-placed ends stay exactly where they were.
        assert_eq!(c.hull_keys[0].stern, pt(0.0));
        assert_eq!(c.hull_keys[4].stern, pt(0.4));
        // Old project files without scores still load as hand-placed keys.
        let k: HullKeyFrame = serde_json::from_str(
            r#"{"frame":3,"bow":{"x":0.2,"y":0.5},"stern":{"x":0.1,"y":0.5}}"#,
        )
        .expect("parse");
        assert_eq!(k.score, None);
    }

    #[test]
    fn a_doubted_stretch_leaves_hand_placed_keys_alone() {
        let at = Pt { x: 0.5, y: 0.5 };
        let mut c = ClipCut::new(ClipId(1), SourceId(1));
        let scores = |c: &ClipCut| -> Vec<_> { c.hull_keys.iter().map(|k| k.score).collect() };
        for frame in [0, 5, 10, 15, 20, 25] {
            let score = (frame % 15 != 0).then_some(1.0);
            c.hull_keys.push(HullKeyFrame {
                score,
                ..HullKeyFrame::manual(frame, at, at)
            });
        }
        let mut back = c.clone();
        c.doubt_hull(5, 20);
        let (sure, wrong) = (Some(1.0), Some(0.0));
        assert_eq!(scores(&c), [None, sure, wrong, None, wrong, sure]);
        back.doubt_hull(20, 5);
        assert_eq!(scores(&back), [None, wrong, wrong, None, sure, sure]);
    }

    #[test]
    fn copied_marks_keep_their_time_from_the_sync_point() {
        let pt = |x: f32| Pt { x, y: 0.5 };
        let mut a = ClipCut::new(ClipId(1), SourceId(1));
        (a.in_frame, a.out_frame, a.sync_frame) = (100, 400, 150);
        a.extra_syncs = [Some(200), None];
        a.pause_frames = vec![175, 399];
        a.strokes = vec![120, 160, 161];
        a.gate_frames = BTreeMap::from([(7, 180), (8, 390)]);
        a.gate_exact = BTreeMap::from([(7, 180.2)]);
        a.hull_keys = vec![
            HullKeyFrame::manual(150, pt(0.2), pt(0.1)),
            HullKeyFrame::manual(160, pt(0.3), pt(0.2)),
        ];
        a.set_note(170, "about this run only");
        a.run.paddler_name = "Ann".into();
        a.run.notes = "windy".into();
        a.run.official = Some(crate::model::OfficialResult::default());
        // The same run from a camera with twice the frame rate, cut shorter.
        let mut b = ClipCut::new(ClipId(2), SourceId(2));
        (b.in_frame, b.out_frame, b.sync_frame) = (1000, 1300, 1020);
        b.run.notes = "keep".into();
        let before = b.clone();
        b.take_over(
            &a,
            CopyParts::default(),
            (FrameRate::new(25, 1), FrameRate::new(50, 1)),
        );
        assert_eq!(b, before);
        let parts = CopyParts {
            paddler: true,
            marks: true,
            track: true,
            ..CopyParts::default()
        };
        b.take_over(&a, parts, (FrameRate::new(25, 1), FrameRate::new(50, 1)));
        assert_eq!(b.extra_syncs, [Some(1120), None]);
        assert_eq!(b.pause_frames, [1070]);
        assert_eq!(b.strokes, [1040, 1042]);
        assert_eq!(b.gate_frames, BTreeMap::from([(7, 1080)]));
        assert!((b.crossing(7).expect("gate") - 1080.4).abs() < 1e-9);
        assert_eq!(
            b.hull_keys.iter().map(|k| k.frame).collect::<Vec<_>>(),
            [1020, 1040]
        );
        assert_eq!(
            (b.run.paddler_name.as_str(), b.run.notes.as_str()),
            ("Ann", "keep")
        );
        assert!(b.moment_notes.is_empty());
        // Its own cut stays.
        assert_eq!((b.in_frame, b.out_frame, b.sync_frame), (1000, 1300, 1020));
        // The race gave its time to one run.
        let all = CopyParts {
            paddler: true,
            event: true,
            notes: true,
            marks: true,
            track: true,
            setup: true,
        };
        b.take_over(&a, all, (FrameRate::new(25, 1), FrameRate::new(50, 1)));
        assert_eq!(b.run.official, None);
    }
}
