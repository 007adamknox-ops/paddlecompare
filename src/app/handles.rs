//! Editing what has already been drawn: with no tool selected, pressing near a
//! point (marker, gate or waterline end, water-feature vertex, ROI corner, or
//! the bow/stern keyframe on this frame) grabs it and dragging moves it.

use slint::ComponentHandle;

use crate::model::{CameraSetup, Framing, HullKeyFrame, NormRect, Pt, TriggerMarker};
use crate::overlay::Scene;

use super::Controller;
use super::editor::view::shown_part;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Handle {
    MarkerPoint(usize),
    MarkerLine(usize, bool),
    Gate(usize, bool),
    Water(usize, usize),
    Horizon(bool),
    /// ROI corner: 0 top-left, 1 top-right, 2 bottom-right, 3 bottom-left.
    Roi(u8),
    /// The draft's bow & stern key on this frame; `true` = bow. Not by its
    /// index: the tracker may be adding others.
    Hull(u64, bool),
    /// The box around the part of the picture that is shown.
    Shape,
}

/// Grab radius as a fraction of the frame height.
const GRAB: f64 = 0.02;

fn roi_corner(r: NormRect, c: u8) -> Pt {
    match c {
        0 => Pt { x: r.x, y: r.y },
        1 => Pt {
            x: r.x + r.w,
            y: r.y,
        },
        2 => Pt {
            x: r.x + r.w,
            y: r.y + r.h,
        },
        _ => Pt {
            x: r.x,
            y: r.y + r.h,
        },
    }
}

/// Every grabbable point with its position.
pub(super) fn setup_handles(setup: &CameraSetup, hull: Option<&HullKeyFrame>) -> Vec<(Handle, Pt)> {
    let mut v = Vec::new();
    if let Some(k) = hull {
        v.push((Handle::Hull(k.frame, true), k.bow));
        v.push((Handle::Hull(k.frame, false), k.stern));
    }
    for (i, m) in setup.markers.iter().enumerate() {
        match m {
            TriggerMarker::Point { at, .. } => v.push((Handle::MarkerPoint(i), *at)),
            TriggerMarker::Line { line, .. } => {
                v.push((Handle::MarkerLine(i, true), line.a));
                v.push((Handle::MarkerLine(i, false), line.b));
            }
        }
    }
    for (i, g) in setup.gates.iter().enumerate() {
        v.push((Handle::Gate(i, true), g.line.a));
        v.push((Handle::Gate(i, false), g.line.b));
    }
    for (i, f) in setup.water_features.iter().enumerate() {
        v.extend(
            f.points
                .iter()
                .enumerate()
                .map(|(j, p)| (Handle::Water(i, j), *p)),
        );
    }
    if let Some(l) = setup.horizon {
        v.push((Handle::Horizon(true), l.a));
        v.push((Handle::Horizon(false), l.b));
    }
    if let Some(r) = setup.stabilize_roi {
        v.extend((0..4).map(|c| (Handle::Roi(c), roi_corner(r, c))));
    }
    v
}

/// Nearest handle within the grab radius (aspect-correct for a `w × h` frame).
pub(super) fn hit(handles: &[(Handle, Pt)], p: Pt, w: f64, h: f64) -> Option<Handle> {
    let d = |q: Pt| (f64::from(q.x - p.x) * w).hypot(f64::from(q.y - p.y) * h) / h;
    handles
        .iter()
        .map(|&(hd, q)| (d(q), hd))
        .filter(|(dist, _)| *dist <= GRAB)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, hd)| hd)
}

/// Moves a setup handle (hull handles are applied by the caller).
pub(super) fn move_handle(setup: &mut CameraSetup, h: Handle, p: Pt) {
    let set = |seg: &mut crate::model::LineSeg, a: bool| if a { seg.a = p } else { seg.b = p };
    match h {
        Handle::MarkerPoint(i) => {
            if let Some(TriggerMarker::Point { at, .. }) = setup.markers.get_mut(i) {
                *at = p;
            }
        }
        Handle::MarkerLine(i, a) => {
            if let Some(TriggerMarker::Line { line, .. }) = setup.markers.get_mut(i) {
                set(line, a);
            }
        }
        Handle::Gate(i, a) => {
            if let Some(g) = setup.gates.get_mut(i) {
                set(&mut g.line, a);
            }
        }
        Handle::Water(i, j) => {
            if let Some(q) = setup
                .water_features
                .get_mut(i)
                .and_then(|f| f.points.get_mut(j))
            {
                *q = p;
            }
        }
        Handle::Horizon(a) => {
            if let Some(l) = setup.horizon.as_mut() {
                set(l, a);
            }
        }
        Handle::Roi(c) => {
            if let Some(r) = setup.stabilize_roi {
                let opposite = roi_corner(r, (c + 2) % 4);
                setup.stabilize_roi = Some(NormRect::from_corners(opposite, p));
            }
        }
        Handle::Hull(..) | Handle::Shape => {}
    }
}

impl Controller {
    fn frame_dims(&self) -> (f64, f64) {
        let st = self.state.borrow();
        st.editor
            .active
            .and_then(|id| st.project.source(id))
            .map_or((16.0, 9.0), |s| {
                (f64::from(s.width.max(1)), f64::from(s.height.max(1)))
            })
    }

    /// Handles available on the current frame.
    fn current_handles(&self) -> Vec<(Handle, Pt)> {
        let st = self.state.borrow();
        let ed = &st.editor;
        let setup = ed
            .draft
            .setup_override
            .as_ref()
            .unwrap_or(&st.project.setup);
        let hull = ed.draft.hull_keys.iter().find(|k| k.frame == ed.frame);
        setup_handles(setup, hull)
    }

    /// Press with no tool: grab the nearest handle. Returns whether one was grabbed.
    pub(super) fn grab_handle(&self, p: Pt) -> bool {
        if self.state.borrow().editor.active.is_none() {
            return false;
        }
        let (w, h) = self.frame_dims();
        let point = hit(&self.current_handles(), p, w, h);
        let grabbed = point.or_else(|| self.grab_shape(p).then_some(Handle::Shape));
        self.state.borrow_mut().editor.grab = grabbed;
        grabbed.is_some()
    }

    /// Whether `p` is in the box around the part that is shown, and that box can
    /// be moved: it is on the video and does not follow the boat.
    fn grab_shape(&self, p: Pt) -> bool {
        let shown = (self.ui.upgrade())
            .is_some_and(|ui| ui.global::<crate::EditorBridge>().get_zoom_preview());
        let mut st = self.state.borrow_mut();
        let st = &mut *st;
        let ed = &mut st.editor;
        let source = ed.active.and_then(|id| st.project.source(id));
        let Some(part) = source.and_then(|s| shown_part(ed, s)) else {
            return false;
        };
        let at = part.rect.frame_to_view(p);
        if !shown || part.follows || !(0.0..=1.0).contains(&at.x) || !(0.0..=1.0).contains(&at.y) {
            return false;
        }
        let middle = part.rect.view_to_frame(Pt::new(0.5, 0.5));
        ed.grab_from = Pt::new(middle.x - p.x, middle.y - p.y);
        true
    }

    /// Moves the box around the part that is shown, as far as the picture goes.
    fn drag_shape(&self, p: Pt) {
        let (w, h) = self.frame_dims();
        let (own, from) = {
            let ed = &self.state.borrow().editor;
            (ed.draft.framing, ed.grab_from)
        };
        let Some(own) = own else { return };
        let (pw, ph) = own.shape.largest_in(w, h);
        let within = |at: f32, size: f64| {
            let half = size as f32 / 2.0;
            at.clamp(half, 1.0 - half)
        };
        let at = Pt::new(within(p.x + from.x, pw), within(p.y + from.y, ph));
        self.set_framing(Some(Framing { at, ..own }));
    }

    pub(super) fn drag_handle(&self, p: Pt) -> bool {
        let Some(h) = self.state.borrow().editor.grab else {
            return false;
        };
        if let Handle::Hull(frame, bow) = h {
            {
                let mut st = self.state.borrow_mut();
                let mut keys = st.editor.draft.hull_keys.iter_mut();
                if let Some(k) = keys.find(|k| k.frame == frame) {
                    if bow {
                        k.bow = p
                    } else {
                        k.stern = p
                    }
                    // Placed by hand from now on, and not one to check or smooth.
                    k.score = None;
                }
            }
            self.commit_draft();
            self.mark_dirty();
        } else if h == Handle::Shape {
            self.drag_shape(p);
            return true;
        } else {
            let p = Pt::new(p.x, p.y);
            self.edit_setup(|s| move_handle(s, h, p));
        }
        self.refresh_editor();
        true
    }

    pub(super) fn release_handle(&self) -> bool {
        self.state.borrow_mut().editor.grab.take().is_some()
    }

    /// Small rings on every grabbable point while no tool is active.
    pub(super) fn handle_scene(&self, w: f64, h: f64) -> Scene {
        let mut s = Scene::default();
        let grab = self.state.borrow().editor.grab;
        for (hd, p) in self.current_handles() {
            let c = if Some(hd) == grab {
                [255, 222, 58, 255]
            } else {
                [255, 255, 255, 150]
            };
            s.circle(p, 0.007 * h, c, 1.5, w, h);
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LineSeg;

    #[test]
    fn grabs_and_moves_gate_end_and_roi_corner() {
        let mut setup = CameraSetup {
            horizon: Some(LineSeg::new(Pt { x: 0.1, y: 0.5 }, Pt { x: 0.9, y: 0.5 })),
            stabilize_roi: Some(NormRect {
                x: 0.2,
                y: 0.2,
                w: 0.2,
                h: 0.2,
            }),
            ..Default::default()
        };
        let handles = setup_handles(&setup, None);
        let h = hit(&handles, Pt { x: 0.905, y: 0.5 }, 1920.0, 1080.0);
        assert_eq!(h, Some(Handle::Horizon(false)));
        assert_eq!(hit(&handles, Pt { x: 0.5, y: 0.9 }, 1920.0, 1080.0), None);
        move_handle(&mut setup, Handle::Roi(2), Pt { x: 0.5, y: 0.6 });
        let r = setup.stabilize_roi.expect("roi");
        assert!((r.x - 0.2).abs() < 1e-6 && (r.y - 0.2).abs() < 1e-6);
        assert!((r.w - 0.3).abs() < 1e-6 && (r.h - 0.4).abs() < 1e-6);
    }
}
