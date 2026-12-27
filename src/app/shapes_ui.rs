//! Picture shapes: the lists they are picked from, for the clip in the Clip
//! Editor, for the whole comparison and for exports.

use std::rc::Rc;

use slint::{ComponentHandle, SharedString};

use super::convert::model;
use super::{Controller, to_i32};
use crate::export::Output;
use crate::model::{Framing, Pt, Shape, Shapes};
use crate::{AppWindow, SettingsBridge, ShapeBridge};

/// Sizes of exports: pixels on the short side.
const LINES: [u32; 4] = [720, 1080, 1440, 2160];
const HOW_TO: &str = "Write it like 5:7 or 1.85, at most four times as wide as high.";

/// What a list says before its shapes.
const CLIP: &[&str] = &["As filmed"];
const COMPARE: &[&str] = &["Each clip's own", "As filmed"];
const EXPORT: &[&str] = &["Same as on screen"];

/// What a list stands on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Picked {
    /// One of those before the shapes.
    Before(usize),
    Shape(Shape),
    /// The last one, with nothing in the field that is a shape.
    Unread,
}

fn choices(before: &[&str]) -> Vec<SharedString> {
    let shapes = Shape::COMMON.iter().map(|s| {
        let name = match s.to_string().as_str() {
            "21:9" => " (cinema)",
            "16:9" => " (TV)",
            "1:1" => " (square)",
            "9:16" => " (phone)",
            _ => "",
        };
        format!("{s}{name}")
    });
    (before.iter().map(ToString::to_string))
        .chain(shapes)
        .chain(["Type your own…".to_owned()])
        .map(Into::into)
        .collect()
}

fn picked(before: &[&str], index: i32, text: &str) -> Picked {
    let i = usize::try_from(index).unwrap_or(0);
    if i < before.len() {
        return Picked::Before(i);
    }
    let shape = match Shape::COMMON.get(i - before.len()) {
        Some(shape) => Some(*shape),
        None => Shape::parse(text),
    };
    shape.map_or(Picked::Unread, Picked::Shape)
}

/// The place of the field for typing.
fn typing(before: &[&str]) -> i32 {
    to_i32(before.len() + Shape::COMMON.len())
}

/// Where a list stands for `shape`, and what is in the field.
fn place_of(before: &[&str], shape: Shape) -> (i32, String) {
    let known = Shape::COMMON.iter().position(|s| *s == shape);
    let at = known.map_or(typing(before), |i| to_i32(before.len() + i));
    (at, shape.to_string())
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let b = ui.global::<ShapeBridge>();
    b.set_clip_choices(model(choices(CLIP)));
    b.set_compare_choices(model(choices(COMPARE)));
    b.set_export_choices(model(choices(EXPORT)));
    let size = |n: &u32| {
        SharedString::from(match n {
            720 => "720 (HD)".to_owned(),
            1080 => "1080 (Full HD)".to_owned(),
            2160 => "2160 (4K)".to_owned(),
            n => n.to_string(),
        })
    };
    let first = std::iter::once("As big as the picture is".into());
    b.set_export_sizes(model(first.chain(LINES.iter().map(size)).collect()));

    on!(ctrl, b, on_clip_picked, |c| c.clip_shape_picked(false));
    on!(ctrl, b, on_clip_typed, |c| c.clip_shape_picked(true));
    on!(ctrl, b, on_boat_moved, |c| c.boat_moved());
    on!(ctrl, b, on_compare_picked, |c| {
        c.with_ui(|ui| {
            let b = ui.global::<ShapeBridge>();
            if picked(COMPARE, b.get_compare(), &b.get_compare_text()) == Picked::Unread {
                b.set_compare_text("1:1".into());
            }
        });
        c.shapes_changed();
    });
    on!(ctrl, b, on_compare_typed, |c| c.shapes_changed());
    on!(ctrl, b, on_export_picked, |c| {
        c.with_ui(|ui| {
            let b = ui.global::<ShapeBridge>();
            if picked(EXPORT, b.get_export(), &b.get_export_text()) == Picked::Unread {
                b.set_export_text("1:1".into());
            }
        });
        c.refresh_compare_frame();
    });
    on!(ctrl, b, on_export_typed, |c| c.refresh_compare_frame());
}

impl Controller {
    /// The shapes of the runs, as picked for the comparison and in Settings.
    pub(super) fn chosen_shapes(&self) -> Shapes {
        let Some(ui) = self.ui.upgrade() else {
            return Shapes::Own;
        };
        let b = ui.global::<ShapeBridge>();
        match picked(COMPARE, b.get_compare(), &b.get_compare_text()) {
            Picked::Shape(shape) => Shapes::All(shape),
            Picked::Before(1) => Shapes::Filmed,
            _ if ui.global::<SettingsBridge>().get_one_shape() == 1 => Shapes::Lowest,
            _ => Shapes::Own,
        }
    }

    /// The shape and size exports get.
    pub(super) fn chosen_output(&self) -> Output {
        let Some(ui) = self.ui.upgrade() else {
            return Output::default();
        };
        let b = ui.global::<ShapeBridge>();
        Output {
            shape: match picked(EXPORT, b.get_export(), &b.get_export_text()) {
                Picked::Shape(shape) => Some(shape),
                _ => None,
            },
            lines: usize::try_from(b.get_export_size() - 1)
                .ok()
                .and_then(|i| LINES.get(i).copied()),
        }
    }

    fn shapes_changed(&self) {
        self.end_replay();
        self.state.borrow_mut().compare.tele_points.clear();
        self.refresh_compare_frame();
    }

    /// Says how large exports get, for a comparison of `canvas` pixels in which
    /// pictures are `enlarged` so many times.
    pub(super) fn show_export_size(&self, canvas: (f64, f64), enlarged: f64) {
        let output = self.chosen_output();
        let side = |n: f64| n.round().clamp(1.0, 1e6) as u32;
        let from = (side(canvas.0), side(canvas.1));
        let (w, h) = output.size(from);
        let scale = (f64::from(w) / f64::from(from.0)).min(f64::from(h) / f64::from(from.1));
        let mut note = format!("{w} × {h} pixels.");
        if enlarged * scale > 1.05 {
            note.push_str(&format!(
                " Softer than filmed: enlarged up to {:.1} times.",
                enlarged * scale
            ));
        }
        self.with_ui(|ui| {
            let b = ui.global::<ShapeBridge>();
            let unread = picked(EXPORT, b.get_export(), &b.get_export_text()) == Picked::Unread;
            b.set_export_note(if unread { HOW_TO.into() } else { note.into() });
        });
    }

    fn clip_shape_picked(&self, typed: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        let b = ui.global::<ShapeBridge>();
        let mut to = picked(CLIP, b.get_clip(), &b.get_clip_text());
        let (own, video) = {
            let st = self.state.borrow();
            let source = st.editor.active.and_then(|id| st.project.source(id));
            let video = source.and_then(|s| Shape::of_video(s.width.into(), s.height.into()));
            (st.editor.draft.framing, video)
        };
        if video.is_none() {
            return; // no video
        }
        if typed && to == Picked::Unread {
            b.set_clip_note(HOW_TO.into());
            return;
        }
        if !typed && b.get_clip() == typing(CLIP) {
            // Something to begin with: what it is now.
            if let Some(shape) = own.map(|f| f.shape).or(video) {
                b.set_clip_text(shape.to_string().into());
                to = Picked::Shape(shape);
            }
        }
        let framing = match to {
            Picked::Shape(shape) => Some(Framing {
                shape,
                ..own.unwrap_or(Framing::new(shape))
            }),
            _ => None,
        };
        if framing.is_some() && !typed {
            ui.global::<crate::EditorBridge>().set_zoom_preview(true);
        }
        self.set_framing(framing);
    }

    fn boat_moved(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let b = ui.global::<ShapeBridge>();
        let boat = Pt::new(
            b.get_boat_x().clamp(0.0, 1.0),
            b.get_boat_y().clamp(0.0, 1.0),
        );
        let own = self.state.borrow().editor.draft.framing;
        if let Some(own) = own.filter(|f| f.boat != boat) {
            self.set_framing(Some(Framing { boat, ..own }));
        }
    }

    pub(super) fn set_framing(&self, framing: Option<Framing>) {
        if self.state.borrow().editor.draft.framing == framing {
            self.show_clip_shape();
            return;
        }
        self.edit_draft(|ed| ed.draft.framing = framing);
        self.mark_dirty();
        self.request_compare_frame();
    }

    /// Shows the shape of the clip in the Clip Editor.
    pub(super) fn show_clip_shape(&self) {
        let (framing, tracked) = {
            let ed = &self.state.borrow().editor;
            (ed.draft.framing, ed.draft.hull_keys.len() >= 2)
        };
        let note = match (framing, tracked) {
            (None, _) => "",
            (Some(_), true) => "The picture follows the boat.",
            (Some(_), false) => {
                "Drag the blue box on the video to the run. Once the boat is tracked, it follows the boat."
            }
        };
        self.with_ui(|ui| {
            let b = ui.global::<ShapeBridge>();
            b.set_clip_note(note.into());
            b.set_clip_follows(framing.is_some() && tracked);
            let Some(f) = framing else {
                b.set_clip(0);
                return;
            };
            b.set_boat_x(f.boat.x);
            b.set_boat_y(f.boat.y);
            // The field stays open for one that is typed, also if it is in the list.
            if picked(CLIP, b.get_clip(), &b.get_clip_text()) != Picked::Shape(f.shape) {
                let (at, text) = place_of(CLIP, f.shape);
                b.set_clip(at);
                b.set_clip_text(text.into());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_stands_where_its_shape_is() {
        for before in [CLIP, COMPARE, EXPORT] {
            let all = choices(before);
            assert_eq!(to_i32(all.len()) - 1, typing(before));
            for shape in Shape::COMMON {
                let (at, text) = place_of(before, shape);
                assert!(at < typing(before));
                assert!(all[at as usize].starts_with(&shape.to_string()));
                assert_eq!(picked(before, at, ""), Picked::Shape(shape));
                assert_eq!(picked(before, typing(before), &text), Picked::Shape(shape));
            }
            let own = Shape::parse("5:7").expect("a shape");
            assert_eq!(place_of(before, own), (typing(before), "5:7".to_owned()));
            assert_eq!(picked(before, typing(before), "5:"), Picked::Unread);
            assert_eq!(picked(before, 0, "5:7"), Picked::Before(0));
            assert_eq!(picked(before, -1, ""), Picked::Before(0));
        }
    }
}
