//! Coaching telestrator: lines, arrows, angles and notes on the comparison,
//! pinned to the clip (and tile) they were drawn on.

use super::*;

pub(super) const TELE_COLORS: [[u8; 3]; 4] = [
    [255, 222, 58],
    [255, 77, 77],
    [77, 210, 255],
    [255, 255, 255],
];

/// Where the drawing in progress is being made: the clip whose tile it
/// started in (`None` over the stacked overlay), that tile's canvas rectangle,
/// and the zoom crop the clip was shown through.
#[derive(Debug, Clone, Copy, Default)]
pub struct TeleTarget {
    pub clip: Option<ClipId>,
    pub rect: Option<(f32, f32, f32, f32)>,
    pub crop: Option<crate::model::NormRect>,
}

impl Controller {
    // ── Telestrator ────────────────────────────────────────────────────────

    /// Telestrator toolbar: selecting the active shape again puts the pen down.
    pub(in crate::app) fn select_tele_tool(&self, requested: TeleTool) {
        let Some(ui) = self.ui.upgrade() else { return };
        let b = ui.global::<CompareBridge>();
        let tool = if b.get_active_tele_tool() == requested {
            TeleTool::None
        } else {
            requested
        };
        b.set_active_tele_tool(tool);
        {
            let mut st = self.state.borrow_mut();
            st.compare.tele_points.clear();
            st.compare.tele_draft = None;
        }
        self.update_tele_hint();
        self.refresh_compare_frame();
    }

    pub(super) fn tele_style(&self) -> (TeleTool, [u8; 3]) {
        let Some(ui) = self.ui.upgrade() else {
            return (TeleTool::None, TELE_COLORS[0]);
        };
        let b = ui.global::<CompareBridge>();
        let color = row(b.get_tele_color())
            .and_then(|i| TELE_COLORS.get(i))
            .copied()
            .unwrap_or(TELE_COLORS[0]);
        (b.get_active_tele_tool(), color)
    }

    /// Pointer routing for the telestrator group: each shape decides whether a
    /// press starts a drag (line, arrow, pen, circle), places immediately
    /// (point) or collects clicks (protractor).
    pub(super) fn tele_pressed(&self, p: Pt) {
        let (tool, color) = self.tele_style();
        if tool == TeleTool::None || self.end_replay() {
            return;
        }
        // A new shape starts in whichever tile was clicked and stays in it.
        let starting = {
            let st = self.state.borrow();
            st.compare.tele_draft.is_none() && st.compare.tele_points.is_empty()
        };
        if starting {
            self.voice_pen_down();
            let opts = self.compare_opts();
            let target = if opts.layout.is_tiled() {
                let Some(tile) = self.tile_under(p, &opts) else {
                    return;
                };
                tile
            } else {
                self.overlay_target()
            };
            self.state.borrow_mut().compare.tele_target = target;
        }
        let p = self.tele_local(p);
        let mut commit = None;
        {
            let mut st = self.state.borrow_mut();
            let cmp = &mut st.compare;
            match tool {
                TeleTool::None => return,
                TeleTool::Line => {
                    cmp.tele_draft = Some(TelestratorShape::Line {
                        from: p,
                        to: p,
                        color,
                    })
                }
                TeleTool::Point => commit = Some(TelestratorShape::Point { at: p, color }),
                TeleTool::Arrow => {
                    cmp.tele_draft = Some(TelestratorShape::Arrow {
                        from: p,
                        to: p,
                        color,
                    })
                }
                TeleTool::Measure => {
                    cmp.tele_draft = Some(TelestratorShape::Measure {
                        from: p,
                        to: p,
                        meters: None,
                        color,
                    })
                }
                TeleTool::Freehand => {
                    cmp.tele_draft = Some(TelestratorShape::Freehand {
                        points: vec![p],
                        color,
                    })
                }
                TeleTool::Circle => {
                    cmp.tele_draft = Some(TelestratorShape::Circle {
                        center: p,
                        edge: p,
                        color,
                    })
                }
                TeleTool::Text => {
                    let text = self
                        .ui
                        .upgrade()
                        .map(|ui| {
                            ui.global::<CompareBridge>()
                                .get_tele_text()
                                .trim()
                                .to_owned()
                        })
                        .unwrap_or_default();
                    if !text.is_empty() {
                        commit = Some(TelestratorShape::Text { at: p, text, color });
                    }
                }
                TeleTool::Protractor => {
                    cmp.tele_points.push(p);
                    match cmp.tele_points.as_slice() {
                        [a, v, b] => {
                            commit = Some(TelestratorShape::AngleProtractor {
                                a: *a,
                                vertex: *v,
                                b: *b,
                                color,
                            });
                            cmp.tele_points.clear();
                            cmp.tele_draft = None;
                        }
                        pts => {
                            cmp.tele_draft = Some(TelestratorShape::Freehand {
                                points: pts.to_vec(),
                                color,
                            })
                        }
                    }
                }
            }
        }
        if let Some(shape) = commit {
            self.commit_drawing(shape);
        }
        self.update_tele_hint();
        self.refresh_compare_frame();
    }

    /// The clip and normalised canvas rectangle of the tile under `p`.
    pub(super) fn tile_under(&self, p: Pt, opts: &CompareOpts) -> Option<TeleTarget> {
        let st = self.state.borrow();
        let project = &st.project;
        let samples = &st.compare.samples;
        let slots = tile_slots(project, samples, opts.layout);
        let tiles = slots.iter().flatten().count().max(1);
        slots
            .iter()
            .zip(&project.comparison)
            .zip(samples)
            .find_map(|((slot, layer), sample)| {
                let (x, y, w, h) = opts.layout.tile_rect((*slot)?, tiles);
                let inside = (x..=x + w).contains(&p.x) && (y..=y + h).contains(&p.y);
                let crop = sample.and_then(|s| s.crop);
                inside.then_some(TeleTarget {
                    clip: Some(layer.clip_id),
                    rect: Some((x, y, w, h)),
                    crop,
                })
            })
    }

    /// Where a drawing over the stacked overlay lands: the base layer's view.
    pub(super) fn overlay_target(&self) -> TeleTarget {
        let st = self.state.borrow();
        let crop = st
            .compare
            .samples
            .first()
            .copied()
            .flatten()
            .and_then(|s| s.crop);
        TeleTarget {
            clip: None,
            rect: None,
            crop,
        }
    }

    /// Canvas point → coordinates within the (whole, unzoomed) clip frame
    /// being drawn on, so drawings stay pinned to the river when zoomed.
    pub(super) fn tele_local(&self, p: Pt) -> Pt {
        let target = self.state.borrow().compare.tele_target;
        let view = match target.rect {
            Some((x, y, w, h)) => Pt::new(
                ((p.x - x) / w.max(1e-6)).clamp(0.0, 1.0),
                ((p.y - y) / h.max(1e-6)).clamp(0.0, 1.0),
            ),
            None => p,
        };
        target.crop.map_or(view, |c| c.view_to_frame(view))
    }

    pub(super) fn commit_drawing(&self, shape: TelestratorShape) {
        let clip = self.state.borrow().compare.tele_target.clip;
        let Some(drawing) = self.voice_drew(Annotation { shape, clip }) else {
            return;
        };
        self.state.borrow_mut().project.annotations.push(drawing);
        self.mark_dirty();
    }

    pub(super) fn tele_dragged(&self, p: Pt) {
        let p = self.tele_local(p);
        {
            let mut st = self.state.borrow_mut();
            let collecting = !st.compare.tele_points.is_empty();
            match st.compare.tele_draft.as_mut() {
                Some(TelestratorShape::Freehand { points, .. }) if !collecting => {
                    // Decimate: skip points closer than ~0.3 % of the frame.
                    if points
                        .last()
                        .is_none_or(|l| (l.x - p.x).abs() + (l.y - p.y).abs() > 0.003)
                    {
                        points.push(p);
                    }
                }
                Some(
                    TelestratorShape::Line { to, .. }
                    | TelestratorShape::Arrow { to, .. }
                    | TelestratorShape::Measure { to, .. },
                ) => *to = p,
                Some(TelestratorShape::Circle { edge, .. }) => *edge = p,
                _ => return,
            }
        }
        self.refresh_compare_frame();
    }

    /// Metres between two clip-frame points, using the calibration of the
    /// clip drawn on (or layer 1 over the stacked overlay).
    fn measure_meters(&self, a: Pt, b: Pt) -> Option<f64> {
        let st = self.state.borrow();
        let p = &st.project;
        let id = st
            .compare
            .tele_target
            .clip
            .or_else(|| p.comparison.first().map(|l| l.clip_id))?;
        let clip = p.clip(id)?;
        let src = p.clip_source(clip)?;
        let mapper = p
            .setup_for(clip)
            .calibration?
            .mapper(f64::from(src.width), f64::from(src.height))?;
        let (wa, wb) = (mapper.to_world(a), mapper.to_world(b));
        Some((wb[0] - wa[0]).hypot(wb[1] - wa[1]))
    }

    pub(super) fn tele_released(&self, _p: Pt) {
        let done = {
            let mut st = self.state.borrow_mut();
            if !st.compare.tele_points.is_empty() {
                return; // protractor still collecting clicks
            }
            st.compare.tele_draft.take()
        };
        if let Some(mut shape) = done {
            if let TelestratorShape::Measure {
                from, to, meters, ..
            } = &mut shape
            {
                *meters = self.measure_meters(*from, *to);
            }
            let trivial = match &shape {
                TelestratorShape::Freehand { points, .. } => points.len() < 2,
                TelestratorShape::Line { from, to, .. }
                | TelestratorShape::Arrow { from, to, .. }
                | TelestratorShape::Measure { from, to, .. } => from == to,
                TelestratorShape::Circle { center, edge, .. } => center == edge,
                TelestratorShape::Text { text, .. } => text.is_empty(),
                TelestratorShape::Point { .. } | TelestratorShape::AngleProtractor { .. } => false,
            };
            if !trivial {
                self.commit_drawing(shape);
            }
        }
        self.refresh_compare_frame();
    }

    pub(in crate::app) fn update_tele_hint(&self) {
        let (tool, _) = self.tele_style();
        let n = self.state.borrow().compare.tele_points.len();
        let hint = match (tool, n) {
            (TeleTool::None, _) => "",
            (TeleTool::Line, _) => "Line: drag",
            (TeleTool::Point, _) => "Point: click to drop a dot",
            (TeleTool::Arrow, _) => "Arrow: drag from tail to head",
            (TeleTool::Freehand, _) => "Pen: drag to draw",
            (TeleTool::Circle, _) => "Circle: drag from centre to edge",
            (TeleTool::Protractor, 0) => "Angle: click the first arm",
            (TeleTool::Protractor, 1) => "Angle: click the vertex",
            (TeleTool::Protractor, _) => "Angle: click the second arm",
            (TeleTool::Measure, _) => "Distance: drag between two points",
            (TeleTool::Text, _) => "Text: type the note in the box, then click where it goes",
        };
        self.with_ui(|ui| ui.global::<CompareBridge>().set_tele_hint(hint.into()));
    }
}
