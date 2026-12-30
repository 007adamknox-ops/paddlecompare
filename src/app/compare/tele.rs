//! Coaching telestrator: lines, arrows, angles and notes on the comparison,
//! pinned to the clip (and tile) they were drawn on.

use super::*;
use crate::model::NormRect;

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
    pub rect: Option<NormRect>,
    pub crop: Option<NormRect>,
    /// From the view the clip is brought to, to its own picture.
    pub warp: Option<Warp>,
}

fn arc(from: Pt, to: Pt, via: Pt, color: [u8; 3]) -> TelestratorShape {
    TelestratorShape::Arc {
        from,
        to,
        via,
        color,
        done: 1.0,
    }
}

/// Whether a second click is meant to be somewhere else than the first.
fn is_apart(a: Pt, b: Pt) -> bool {
    (a.x - b.x).abs() + (a.y - b.y).abs() > 0.01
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
        self.pen_changed();
        self.refresh_compare_frame();
    }

    /// Another pen was taken up, or none: what was begun with the last one is
    /// gone.
    pub(in crate::app) fn pen_changed(&self) {
        {
            let mut st = self.state.borrow_mut();
            st.compare.tele_points.clear();
            st.compare.tele_draft = None;
        }
        self.update_tele_hint();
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
        // In the Clip Editor there is only the pen of the note being written.
        let pen = if self.current_tab() == 0 {
            ui.global::<crate::NotesBridge>().get_pen()
        } else {
            b.get_active_tele_tool()
        };
        (pen, color)
    }

    /// Pointer routing for the telestrator group: each shape decides whether a
    /// press starts a drag (line, arrow, pen, circle), places immediately
    /// (point) or collects clicks (protractor).
    pub(in crate::app) fn tele_pressed(&self, p: Pt) {
        let (tool, color) = self.tele_style();
        if tool == TeleTool::None || self.end_replay() {
            return;
        }
        // A new shape starts in whichever tile was clicked and stays in it.
        let starting = {
            let st = self.state.borrow();
            st.compare.tele_draft.is_none() && st.compare.tele_points.is_empty()
        };
        if starting && self.draws_in_note() {
            let Some(target) = self.note_target(p) else {
                self.focus_note();
                return;
            };
            self.state.borrow_mut().compare.tele_target = target;
        } else if starting {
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
                // From where to where, and how far it is bent.
                TeleTool::Arc => match cmp.tele_points[..] {
                    [from, to] => {
                        commit = Some(arc(from, to, p, color));
                        cmp.tele_points.clear();
                        cmp.tele_draft = None;
                    }
                    [from] if is_apart(from, p) => {
                        cmp.tele_points.push(p);
                        cmp.tele_draft = Some(arc(from, p, p, color));
                    }
                    [_, ..] => {}
                    [] => {
                        cmp.tele_points.push(p);
                        cmp.tele_draft = Some(arc(p, p, p, color));
                    }
                },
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
        self.refresh_note_view();
    }

    /// The clip and normalised canvas rectangle of the tile under `p`.
    pub(super) fn tile_under(&self, p: Pt, opts: &CompareOpts) -> Option<TeleTarget> {
        let st = self.state.borrow();
        let project = &st.project;
        let samples = &st.compare.samples;
        let places = Places::new(project, samples, opts.layout);
        (project.comparison.iter().zip(samples).enumerate()).find_map(|(i, (layer, sample))| {
            // The bars beside a picture belong to it.
            let NormRect { x, y, w, h } = places.tile_of(i)?;
            let inside = (x..=x + w).contains(&p.x) && (y..=y + h).contains(&p.y);
            inside.then_some(TeleTarget {
                clip: Some(layer.clip_id),
                rect: places.picture_of(i),
                crop: sample.and_then(|s| s.crop),
                warp: None,
            })
        })
    }

    /// Where a drawing for the note being written lands: on the clip it is
    /// about. `None` if that is not what is shown at `p`, which is told.
    fn note_target(&self, p: Pt) -> Option<TeleTarget> {
        const BACK: &str = "Back at the frame of the note: draw now";
        let (clip, at) = self.written_at()?;
        if self.current_tab() == 0 {
            let (frame, playing) = {
                let ed = &self.state.borrow().editor;
                (ed.frame as i64, ed.shuttle != 0)
            };
            if frame != at || playing {
                self.stop_editor_playback();
                self.seek_editor(at);
                self.set_status(BACK);
                return None;
            }
            return Some(TeleTarget::default());
        }
        let away = {
            let c = &self.state.borrow().compare;
            c.master != at || c.shuttle != 0
        };
        if away {
            self.pause_compare();
            self.seek_master(at);
            self.set_status(BACK);
            return None;
        }
        let layout = self.compare_opts().layout;
        let found = {
            let st = self.state.borrow();
            let (project, samples) = (&st.project, &st.compare.samples);
            let layers = project.comparison.iter();
            let shown = |i: &usize| {
                project.comparison[*i].visible && samples.get(*i).is_some_and(Option::is_some)
            };
            let mine = (layers.enumerate())
                .filter(|(_, l)| Some(l.clip_id) == clip)
                .map(|(i, _)| i)
                .find(shown);
            mine.and_then(|i| {
                let places = Places::new(project, samples, layout);
                let inside = |r: NormRect| {
                    (r.x..=r.x + r.w).contains(&p.x) && (r.y..=r.y + r.h).contains(&p.y)
                };
                let rect = if layout.is_tiled() {
                    // The run under every pair is in all of them.
                    let everywhere = places.tile_of(i).is_none();
                    let mut tiles = (0..samples.len()).filter(|k| everywhere || *k == i);
                    let tile = tiles.find(|k| places.tile_of(*k).is_some_and(inside))?;
                    places.picture_of(tile)
                } else {
                    None
                };
                Some(TeleTarget {
                    clip,
                    rect,
                    crop: samples[i].and_then(|s| s.crop),
                    warp: st.compare.warps.get(i).copied().flatten(),
                })
            })
        };
        if found.is_none() {
            self.set_status("Draw on the picture of the run this note is about");
        }
        found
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
            warp: None,
        }
    }

    /// Canvas point → coordinates within the (whole, unzoomed) clip frame
    /// being drawn on, so drawings stay pinned to the river when zoomed.
    pub(super) fn tele_local(&self, p: Pt) -> Pt {
        let target = self.state.borrow().compare.tele_target;
        let view = match target.rect {
            Some(NormRect { x, y, w, h }) => Pt::new(
                ((p.x - x) / w.max(1e-6)).clamp(0.0, 1.0),
                ((p.y - y) / h.max(1e-6)).clamp(0.0, 1.0),
            ),
            None => p,
        };
        let shown = target.crop.map_or(view, |c| c.view_to_frame(view));
        target.warp.and_then(|w| w.pt(shown)).unwrap_or(shown)
    }

    pub(super) fn commit_drawing(&self, shape: TelestratorShape) {
        if self.draws_in_note() {
            self.draw_in_note(shape);
            return;
        }
        let clip = self.state.borrow().compare.tele_target.clip;
        let Some(drawing) = self.voice_drew(Annotation { shape, clip }) else {
            return;
        };
        self.state.borrow_mut().project.annotations.push(drawing);
        self.mark_dirty();
    }

    /// The pointer is at `p`, with no button held: an arc that is begun goes
    /// with it.
    pub(in crate::app) fn tele_hovered(&self, p: Pt) {
        if !matches!(
            self.state.borrow().compare.tele_draft,
            Some(TelestratorShape::Arc { .. })
        ) {
            return;
        }
        let p = self.tele_local(p);
        {
            let mut st = self.state.borrow_mut();
            let cmp = &mut st.compare;
            let color = cmp
                .tele_draft
                .as_ref()
                .map_or(TELE_COLORS[0], |d| d.color());
            cmp.tele_draft = match cmp.tele_points[..] {
                [from] => Some(arc(from, p, p, color)),
                [from, to] => Some(arc(from, to, p, color)),
                _ => return,
            };
        }
        self.refresh_note_view();
    }

    pub(in crate::app) fn tele_dragged(&self, p: Pt) {
        self.tele_hovered(p);
        let p = self.tele_local(p);
        {
            let mut st = self.state.borrow_mut();
            let collecting = !st.compare.tele_points.is_empty();
            let draft = st.compare.tele_draft.as_mut().filter(|_| !collecting);
            if !draft.is_some_and(|d| d.drag_to(p)) {
                return;
            }
        }
        self.refresh_note_view();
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

    pub(in crate::app) fn tele_released(&self, p: Pt) {
        let p = self.tele_local(p);
        let done = {
            let mut st = self.state.borrow_mut();
            let cmp = &mut st.compare;
            if !cmp.tele_points.is_empty() {
                // Still collecting clicks. An arc can be dragged to its end too.
                if let (Some(TelestratorShape::Arc { .. }), [from]) =
                    (&cmp.tele_draft, &cmp.tele_points[..])
                    && is_apart(*from, p)
                {
                    cmp.tele_points.push(p);
                    drop(st);
                    self.update_tele_hint();
                }
                return;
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
            if !shape.is_trivial() {
                self.commit_drawing(shape);
            }
        }
        self.refresh_note_view();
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
            (TeleTool::Arc, 0) => "Arc: click where it starts",
            (TeleTool::Arc, 1) => "Arc: click where it ends, with the arrow",
            (TeleTool::Arc, _) => "Arc: move to bend it, then click",
            (TeleTool::Protractor, 0) => "Angle: click the first arm",
            (TeleTool::Protractor, 1) => "Angle: click the vertex",
            (TeleTool::Protractor, _) => "Angle: click the second arm",
            (TeleTool::Measure, _) => "Distance: drag between two points",
            (TeleTool::Text, _) => "Text: type the note in the box, then click where it goes",
        };
        self.with_ui(|ui| ui.global::<CompareBridge>().set_tele_hint(hint.into()));
    }
}
