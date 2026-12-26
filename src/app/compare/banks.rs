//! Which clips and pictures "Match backgrounds" is about, and clicks on them.

use std::ops::RangeInclusive;

use super::*;
use crate::app::banks_ui::ClickedTile;
use crate::camera::{self, BankPair, Clicked};
use crate::model::{ClickedBanks, Lens, NormRect, SourceId};

/// Two layers' videos, the parts of them the clips are, and the frames shown.
struct Two {
    pair: BankPair,
    under: (SourceId, RangeInclusive<u64>),
    over: (SourceId, RangeInclusive<u64>),
    frames: (u64, u64),
}

fn two(
    project: &Project,
    samples: &[Option<LayerSample>],
    under: usize,
    over: usize,
) -> Option<Two> {
    let pair = bank_pair(project, under, over)?;
    let sample = |i: usize| samples.get(i).copied().flatten();
    let (a, b) = (sample(under)?, sample(over)?);
    Some(Two {
        under: (a.source, pair.under.first..=pair.under.last),
        over: (b.source, pair.over.first..=pair.over.last),
        frames: (a.frame, b.frame),
        pair,
    })
}

impl Controller {
    fn layer_of(&self, clip: ClipId) -> Option<usize> {
        let st = self.state.borrow();
        st.project.comparison.iter().position(|l| l.clip_id == clip)
    }

    /// The clip of the lowest layer shown, if there are others over it.
    pub(in crate::app) fn lowest_clip(&self) -> Option<ClipId> {
        let st = self.state.borrow();
        let shown = st.project.comparison.iter().filter(|l| l.visible).count();
        let lowest = lowest_shown(&st.project, &st.compare.samples)?;
        (shown > 1).then(|| st.project.comparison[lowest].clip_id)
    }

    /// How the picture of each layer is straightened.
    pub(in crate::app) fn lenses_compared(&self) -> Vec<Option<Lens>> {
        let st = self.state.borrow();
        let project = &st.project;
        let lens = |l: &ComparisonLayer| project.clip_source(project.clip(l.clip_id)?)?.lens;
        project.comparison.iter().map(lens).collect()
    }

    /// `points` with the videos and frames they were clicked in.
    pub(in crate::app) fn clicked_here(
        &self,
        lowest: ClipId,
        other: ClipId,
        points: Vec<(Pt, Pt)>,
    ) -> Option<ClickedBanks> {
        let (under, over) = (self.layer_of(lowest)?, self.layer_of(other)?);
        let st = self.state.borrow();
        let two = two(&st.project, &st.compare.samples, under, over)?;
        Some(ClickedBanks {
            a: two.under.0,
            b: two.over.0,
            frame_a: two.frames.0,
            frame_b: two.frames.1,
            points,
        })
    }

    /// How badly the points clicked in these two go together, in picture
    /// widths, once the cameras were measured.
    pub(in crate::app) fn marks_misfit(&self, lowest: ClipId, other: ClipId) -> Option<f64> {
        let (under, over) = (self.layer_of(lowest)?, self.layer_of(other)?);
        let st = self.state.borrow();
        let two = two(&st.project, &st.compare.samples, under, over)?;
        let banks = camera::matched(&two.pair)?.ok()?;
        let clicked = st.project.clicked_banks(two.under, two.over);
        let off = |c: &ClickedBanks| {
            let clicked = Clicked {
                under: c.frame_a,
                over: c.frame_b,
                points: &c.points,
            };
            banks.misfit(&clicked).unwrap_or(f64::MAX)
        };
        clicked.iter().map(off).reduce(f64::max)
    }

    /// Forgets what was clicked in the clips shown over the lowest one.
    pub(in crate::app) fn forget_clicked_here(&self) -> bool {
        let mut st = self.state.borrow_mut();
        let st = &mut *st;
        let Some(lowest) = lowest_shown(&st.project, &st.compare.samples) else {
            return false;
        };
        let mut any = false;
        for i in lowest + 1..st.project.comparison.len() {
            if let Some(two) = two(&st.project, &st.compare.samples, lowest, i) {
                any |= st.project.forget_clicked_banks(two.under, two.over);
            }
        }
        any
    }

    /// Whether anything was clicked in the clips shown over the lowest one.
    pub(super) fn has_clicked_here(&self) -> bool {
        let st = self.state.borrow();
        let samples = &st.compare.samples;
        let Some(lowest) = lowest_shown(&st.project, samples) else {
            return false;
        };
        (lowest + 1..st.project.comparison.len())
            .filter_map(|i| two(&st.project, samples, lowest, i))
            .any(|t| !st.project.clicked_banks(t.under, t.over).is_empty())
    }

    /// A press on the canvas while fixed things are clicked.
    pub(super) fn mark_pressed(&self, p: Pt) {
        let opts = self.compare_opts().for_marking();
        let Some(tile) = self.tile_under(p, &opts) else {
            return;
        };
        let (Some(clip), Some((x, y, w, h))) = (tile.clip, tile.rect) else {
            return;
        };
        let view = Pt::new((p.x - x) / w.max(1e-6), (p.y - y) / h.max(1e-6));
        self.mark_clicked(ClickedTile {
            clip,
            is_lowest: self.lowest_clip() == Some(clip),
            at: tile.crop.map_or(view, |c| c.view_to_frame(view)),
        });
    }

    /// Draws the clicked things into the pictures they were clicked in.
    pub(super) fn show_marks(&self, bundle: &mut FrameBundle, opts: &CompareOpts) {
        let tiles: Vec<(ClipId, NormRect, Option<NormRect>)> = {
            let st = self.state.borrow();
            let slots = tile_slots(&st.project, &bundle.samples, opts.layout);
            let count = slots.iter().flatten().count().max(1);
            (st.project.comparison.iter().zip(&slots))
                .zip(&bundle.samples)
                .filter_map(|((layer, slot), sample)| {
                    let (x, y, w, h) = opts.layout.tile_rect((*slot)?, count);
                    let crop = sample.and_then(|s| s.crop);
                    Some((layer.clip_id, NormRect { x, y, w, h }, crop))
                })
                .collect()
        };
        self.draw_marks(&mut bundle.scene, &tiles);
    }

    /// What the panel says about the matched backgrounds.
    pub(super) fn banks_note(&self, opts: &CompareOpts, unsure: &[(usize, bool)]) -> String {
        if opts.banks.is_none() {
            return String::new();
        }
        let st = self.state.borrow();
        let project = st.shown();
        if let Some(why) = banks_blocked(project, opts) {
            return why.into();
        }
        let name = |i: usize| {
            let clip = project.clip(project.comparison.get(i)?.clip_id)?;
            Some(clip.name.as_str())
        };
        match unsure.first() {
            Some(&(i, true)) => format!(
                "Not sure at this moment how {} lies over the lowest layer. Click a few fixed things in both to help",
                name(i).unwrap_or_default()
            ),
            Some(&(i, false)) => format!(
                "Nothing was found that is in both the lowest layer and {}. Click a few fixed things in both",
                name(i).unwrap_or_default()
            ),
            None => String::new(),
        }
    }
}
