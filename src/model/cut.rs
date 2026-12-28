//! A copy of a project with only what somebody else needs: some of its clips,
//! and of the videos only the parts those clips show.

use std::path::PathBuf;

use super::{ClickedBanks, ClipCut, ClipId, Project, SourceId};

#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
/// Part of a video that a cut project uses in place of the whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoPart {
    /// The video in the cut project that holds just this part.
    pub source: SourceId,
    /// The video it is cut from.
    pub from: PathBuf,
    /// First and last frame there.
    pub first: u64,
    pub last: u64,
}

impl Project {
    /// Leaves only these clips, and the videos they are from.
    pub fn keep_clips(&mut self, keep: &[ClipId]) {
        let all = self.clips.len();
        self.clips.retain(|c| keep.contains(&c.id));
        let fewer = self.clips.len() < all;
        self.comparison.retain(|l| keep.contains(&l.clip_id));
        self.annotations
            .retain(|a| a.clip.is_none_or(|c| keep.contains(&c)));
        for g in &mut self.groups {
            g.clips.retain(|c| keep.contains(c));
        }
        self.groups.retain(|g| !g.clips.is_empty());
        // A voice talks about all it shows, and all it did show.
        self.voice_overs
            .retain(|v| v.shows_only(|c| keep.contains(&c)) && !(fewer && v.clip_gone));
        for v in &mut self.voice_overs {
            v.drawings
                .retain(|d| d.drawing.clip.is_none_or(|c| keep.contains(&c)));
        }
        let clips = &self.clips;
        self.sources
            .retain(|s| clips.iter().any(|c| c.source_video_id == s.id));
        let there = |id: SourceId| self.sources.iter().any(|s| s.id == id);
        self.clicked_banks.retain(|c| there(c.a) && there(c.b));
    }

    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    /// Puts in place of every video one for each part of it that clips show,
    /// with `spare_s` seconds around them, and moves the clips' marks along.
    /// The new videos still have to be made and their paths and sizes set.
    pub fn cut_videos(&mut self, spare_s: f64) -> Vec<VideoPart> {
        let mut parts = Vec::new();
        // The parts of each old video.
        let mut now = Vec::new();
        let used: Vec<(ClipId, SourceId, (u64, u64))> = self
            .clips
            .iter()
            .map(|c| (c.id, c.source_video_id, self.frames_seen(c)))
            .collect();
        for old in std::mem::take(&mut self.sources) {
            let spare = (spare_s * old.fps.as_f64()).round() as u64;
            let of_this = || used.iter().filter(|u| u.1 == old.id);
            let mut ranges: Vec<(u64, u64)> = of_this()
                .map(|&(_, _, (a, b))| {
                    let last = old.last_frame();
                    (
                        a.saturating_sub(spare).min(last),
                        b.saturating_add(spare).min(last),
                    )
                })
                .collect();
            ranges.sort_unstable();
            let mut merged: Vec<(u64, u64)> = Vec::new();
            for (a, b) in ranges {
                match merged.last_mut() {
                    Some((_, end)) if a <= *end + 1 => *end = b.max(*end),
                    _ => merged.push((a, b)),
                }
            }
            let several = merged.len() > 1;
            for (n, (first, last)) in merged.into_iter().enumerate() {
                let id = SourceId(self.alloc_id());
                let mut new = old.clone();
                (new.id, new.total_frames, new.rotation) = (id, last - first + 1, 0);
                if several {
                    new.display_name = format!("{} (part {})", old.display_name, n + 1);
                }
                let inside: Vec<ClipId> = of_this()
                    .filter(|(_, _, (from, _))| (first..=last).contains(from))
                    .map(|u| u.0)
                    .collect();
                let move_along = |c: &mut ClipCut| {
                    c.move_back(first);
                    c.fit(last - first);
                };
                for c in self.clips.iter_mut().filter(|c| inside.contains(&c.id)) {
                    c.source_video_id = id;
                    move_along(c);
                }
                self.change_spoken(&inside, move_along);
                self.sources.push(new);
                now.push((old.id, id, first..=last));
                parts.push(VideoPart {
                    source: id,
                    from: old.file_path.clone(),
                    first,
                    last,
                });
            }
        }
        let place = |video: SourceId, frame: u64| {
            let part = |n: &&(SourceId, SourceId, std::ops::RangeInclusive<u64>)| {
                n.0 == video && n.2.contains(&frame)
            };
            let (_, id, frames) = now.iter().find(part)?;
            Some((*id, frame - frames.start()))
        };
        self.clicked_banks = (self.clicked_banks.drain(..))
            .filter_map(|c| {
                let ((a, frame_a), (b, frame_b)) = (place(c.a, c.frame_a)?, place(c.b, c.frame_b)?);
                Some(ClickedBanks {
                    a,
                    b,
                    frame_a,
                    frame_b,
                    ..c
                })
            })
            .collect();
        parts
    }

    /// The frames of `clip` that are shown, also by voice-overs from before its
    /// marks were moved.
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    fn frames_seen(&self, clip: &ClipCut) -> (u64, u64) {
        let spoken = self.voice_overs.iter().flat_map(|v| &v.clips);
        spoken
            .filter(|s| s.clip == clip.id)
            .map(|s| s.as_clip().frames_used())
            .fold(clip.frames_used(), |(a, b), (from, to)| {
                (a.min(from), b.max(to))
            })
    }
}

impl ClipCut {
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    /// The frames from In to Out, and further where a gate is crossed.
    fn frames_used(&self) -> (u64, u64) {
        let gates = || self.gate_frames.values().copied();
        (
            gates().fold(self.in_frame, u64::min),
            gates().fold(self.out_frame, u64::max),
        )
    }

    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    /// Moves every mark `by` frames towards the start. Marks before that go.
    fn move_back(&mut self, by: u64) {
        for f in [
            &mut self.in_frame,
            &mut self.out_frame,
            &mut self.sync_frame,
        ] {
            *f = f.saturating_sub(by);
        }
        for f in &mut self.extra_syncs {
            *f = f.and_then(|f| f.checked_sub(by));
        }
        for list in [&mut self.pause_frames, &mut self.strokes] {
            list.retain(|f| *f >= by);
            list.iter_mut().for_each(|f| *f -= by);
        }
        self.moment_notes.retain(|n| n.frame >= by);
        self.moment_notes.iter_mut().for_each(|n| n.frame -= by);
        self.speed_parts.retain(|p| p.to > by);
        for p in &mut self.speed_parts {
            (p.from, p.to) = (p.from.saturating_sub(by), p.to - by);
        }
        self.hull_keys.retain(|k| k.frame >= by);
        self.hull_keys.iter_mut().for_each(|k| k.frame -= by);
        self.gate_frames.retain(|_, f| *f >= by);
        self.gate_frames.values_mut().for_each(|f| *f -= by);
        self.gate_exact.values_mut().for_each(|f| *f -= by as f64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        Annotation, ClipGroup, ComparisonLayer, FrameRate, HullKeyFrame, Pt, SourceVideo,
        TelestratorShape, Timing, VoiceOver,
    };

    fn project(clips: &[(u64, u64)]) -> Project {
        let mut p = Project::new();
        let source = p.add_source(SourceVideo {
            id: SourceId(0),
            file_path: "/v/long.mp4".into(),
            display_name: "long.mp4".into(),
            total_frames: 10_000,
            fps: FrameRate::new(50, 1),
            width: 1920,
            height: 1080,
            rotation: 90,
            lens: None,
            relative_path: None,
        });
        for &(a, b) in clips {
            let mut c = ClipCut::new(p.new_clip_id(), source);
            (c.in_frame, c.out_frame, c.sync_frame) = (a, b, a + 10);
            c.extra_syncs = [Some(a + 20), None];
            c.pause_frames = vec![a + 30];
            c.strokes = vec![a + 5, a + 40];
            c.gate_frames.insert(7, a + 12);
            c.gate_exact.insert(7, a as f64 + 11.75);
            for f in [a, b] {
                let at = Pt::new(0.5, 0.5);
                c.upsert_hull_key(HullKeyFrame {
                    frame: f,
                    bow: at,
                    stern: at,
                    score: None,
                });
            }
            p.comparison.push(ComparisonLayer::new(c.id, 1.0));
            p.clips.push(c);
        }
        p
    }

    #[test]
    fn the_marks_stay_on_their_pictures() {
        let before = project(&[(1000, 1500), (1400, 2000), (5000, 5500), (0, 100)]);
        let mut p = before.clone();
        let parts = p.cut_videos(1.0);
        let ranges: Vec<_> = parts.iter().map(|p| (p.first, p.last)).collect();
        assert_eq!(ranges, [(0, 150), (950, 2050), (4950, 5550)]);
        assert_eq!(p.sources.len(), 3);
        assert_eq!(p.sources[1].total_frames, 1101);
        assert_eq!(p.sources[1].display_name, "long.mp4 (part 2)");
        for (old, new) in before.clips.iter().zip(&p.clips) {
            let part = parts
                .iter()
                .find(|p| p.source == new.source_video_id)
                .expect("its video");
            let there = |f: u64| f + part.first;
            assert_eq!(there(new.in_frame), old.in_frame);
            assert_eq!(there(new.out_frame), old.out_frame);
            assert_eq!(there(new.sync_frame), old.sync_frame);
            assert_eq!(new.extra_syncs[0].map(there), old.extra_syncs[0]);
            assert_eq!(there(new.pause_frames[0]), old.pause_frames[0]);
            assert_eq!(there(new.strokes[1]), old.strokes[1]);
            assert_eq!(there(new.gate_frames[&7]), old.gate_frames[&7]);
            assert_eq!(
                new.crossing(7).expect("crossing") + part.first as f64,
                old.crossing(7).expect("crossing")
            );
            assert_eq!(there(new.hull_keys[1].frame), old.hull_keys[1].frame);
        }
        // The comparison runs exactly as it did.
        let timing = Timing::pauses(true);
        assert_eq!(p.comparison_range(timing), before.comparison_range(timing));
        // Nobody else's number is used again.
        assert!(p.sources.iter().all(|s| p.clip(ClipId(s.id.0)).is_none()));
    }

    #[test]
    fn a_gate_outside_the_clip_is_kept_with_its_picture() {
        let mut p = project(&[(1000, 1500)]);
        p.clips[0].gate_frames.insert(8, 900);
        let parts = p.cut_videos(0.0);
        assert_eq!((parts[0].first, parts[0].last), (900, 1500));
        assert_eq!(p.clips[0].gate_frames[&8], 0);
        assert_eq!(p.sources[0].display_name, "long.mp4");
    }

    /// A run is made shorter after somebody talked about it.
    #[test]
    fn a_voice_over_keeps_its_pictures() {
        let mut p = project(&[(1000, 1500), (5000, 5500)]);
        let mut talk = crate::model::coaching::tests::empty();
        talk.layers = p.comparison.clone();
        talk.view.pauses = true;
        talk.keep_marks(&p);
        p.voice_overs = vec![talk];
        let c = &mut p.clips[0];
        (c.in_frame, c.out_frame, c.sync_frame) = (1200, 1300, 1250);
        let seen = |p: &Project, first: [u64; 2]| -> Vec<[u64; 2]> {
            let mut shown = p.clone();
            shown.mark_as_spoken(&p.voice_overs[0]);
            let timing = p.voice_overs[0].view.timing();
            let frame = |i: usize, m| {
                let sample = shown.layer_sample(&shown.comparison[i], m, timing);
                sample.expect("shown").frame + first[i]
            };
            (-20..700).map(|m| [frame(0, m), frame(1, m)]).collect()
        };
        let before = seen(&p, [0, 0]);
        let parts = p.cut_videos(1.0);
        let ranges: Vec<_> = parts.iter().map(|p| (p.first, p.last)).collect();
        assert_eq!(ranges, [(950, 1550), (4950, 5550)]);
        assert_eq!(seen(&p, [950, 4950]), before);
        assert_eq!(p.clips[0].in_frame + 950, 1200);
    }

    #[test]
    fn only_what_belongs_to_the_clips_is_kept() {
        let mut p = project(&[(0, 100), (200, 300)]);
        let unused = p.sources[0].clone();
        p.add_source(unused);
        let (a, b) = (p.clips[0].id, p.clips[1].id);
        for clip in [None, Some(a), Some(b)] {
            p.annotations.push(Annotation {
                shape: TelestratorShape::Line {
                    from: Pt::new(0.0, 0.0),
                    to: Pt::new(1.0, 1.0),
                    color: [255, 0, 0],
                },
                clip,
            });
        }
        for (id, clips) in [(90, vec![a, b]), (91, vec![b])] {
            p.groups.push(ClipGroup {
                id,
                name: "g".into(),
                clips,
            });
        }
        // Recordings of the first run: with the drawings of both, and one that
        // a deleted run was in.
        let mut talk = crate::model::coaching::tests::empty();
        talk.layers = vec![ComparisonLayer::new(a, 1.0)];
        for drawing in p.annotations.clone() {
            talk.drew(0.0, 0.0, drawing);
        }
        let gone = VoiceOver {
            clip_gone: true,
            ..talk.clone()
        };
        p.voice_overs = vec![talk, gone];
        let mut whole = p.clone();
        whole.keep_clips(&[a, b]);
        assert_eq!(whole.voice_overs, p.voice_overs);
        p.keep_clips(&[a]);
        assert_eq!(p.voice_overs.len(), 1);
        let about = |d: &crate::model::coaching::SpokenDrawing| d.drawing.clip;
        let drawn: Vec<_> = p.voice_overs[0].drawings.iter().map(about).collect();
        assert_eq!(drawn, [None, Some(a)]);
        assert_eq!((p.clips.len(), p.comparison.len()), (1, 1));
        assert_eq!(p.sources.len(), 1);
        assert_eq!(p.annotations.len(), 2);
        assert_eq!(p.groups.len(), 1);
        assert_eq!(p.groups[0].clips, [a]);
    }
}
