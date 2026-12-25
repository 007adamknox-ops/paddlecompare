//! Conversions from model/overlay types to Slint bridge structs.

use std::fmt::Write;
use std::path::Path;

use slint::{Color, ComponentHandle, ModelRc, SharedString, VecModel};

use crate::model::{BoatClass, Discipline, PenaltyStatus, Pt, WaterFeatureKind};
use crate::overlay::{Rgba, Scene};
use crate::{AppWindow, EditorBridge, OverlayLabel, OverlayPath, TimelineTick};

/// What the project saved at `path` is called: the file's name without its
/// ending. `None` for one that is not saved yet.
pub fn project_name(path: Option<&Path>) -> Option<String> {
    let name = path?.file_stem()?.to_string_lossy();
    Some(name.trim_end_matches(".vcproj").to_owned())
}

/// "1 clip", "3 clips".
pub fn counted(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// A file size as people write it: "850 MB", "8.3 GB".
pub fn size_text(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else {
        format!("{:.0} MB", (b / 1e6).max(1.0))
    }
}

pub fn color(c: Rgba) -> Color {
    Color::from_argb_u8(c[3], c[0], c[1], c[2])
}

pub fn rgb(c: [u8; 3]) -> Color {
    Color::from_rgb_u8(c[0], c[1], c[2])
}

/// True when `current` already holds exactly `items` (so the view can keep its
/// repeater rows, and any text field mid-edit keeps focus).
pub fn same_rows<T: Clone + PartialEq + 'static>(current: &ModelRc<T>, items: &[T]) -> bool {
    use slint::Model;
    current.row_count() == items.len()
        && items
            .iter()
            .enumerate()
            .all(|(i, item)| current.row_data(i).as_ref() == Some(item))
}

pub fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

pub fn strings(items: impl IntoIterator<Item = impl Into<SharedString>>) -> ModelRc<SharedString> {
    model(items.into_iter().map(Into::into).collect())
}

/// Makes `model` hold `items`, touching only rows that differ, so the view
/// keeps its elements (and any slider mid-drag) from one refresh to the next.
pub fn sync_model<T: Clone + PartialEq + 'static>(model: &VecModel<T>, items: Vec<T>) {
    use slint::Model;
    while model.row_count() > items.len() {
        model.remove(model.row_count() - 1);
    }
    for (i, item) in items.into_iter().enumerate() {
        match model.row_data(i) {
            Some(old) if old == item => {}
            Some(_) => model.set_row_data(i, item),
            None => model.push(item),
        }
    }
}

/// SVG-style commands in the 1000 × 1000 overlay viewbox.
pub fn path_commands(points: &[Pt], closed: bool) -> String {
    let mut s = String::with_capacity(points.len() * 16);
    for (i, p) in points.iter().enumerate() {
        let _ = write!(
            s,
            "{}{:.1} {:.1} ",
            if i == 0 { "M" } else { "L" },
            p.x * 1000.0,
            p.y * 1000.0
        );
    }
    if closed {
        s.push('Z');
    }
    s
}

/// The rows that draw `scene`.
pub fn scene_rows(scene: &Scene) -> (Vec<OverlayPath>, Vec<OverlayLabel>) {
    let paths = scene
        .paths
        .iter()
        .filter(|p| p.points.len() >= 2)
        .map(|p| OverlayPath {
            commands: path_commands(&p.points, p.closed).into(),
            stroke: p.stroke.map_or(Color::from_argb_u8(0, 0, 0, 0), color),
            fill: p.fill.map_or(Color::from_argb_u8(0, 0, 0, 0), color),
            width: p.width,
            dashed: p.dashed,
        })
        .collect();
    let labels = scene
        .labels
        .iter()
        .map(|l| OverlayLabel {
            x: l.at.x,
            y: l.at.y,
            text: l.text.clone().into(),
            color: color(l.color),
        })
        .collect();
    (paths, labels)
}

pub fn tick(pos: f64, kind: i32) -> Option<TimelineTick> {
    (0.0..=1.0).contains(&pos).then_some(TimelineTick {
        pos: pos as f32,
        kind,
    })
}

/// Combo-box contents that never change.
pub fn init_static_models(ui: &AppWindow) {
    let ed = ui.global::<EditorBridge>();
    ed.set_disciplines(strings(Discipline::labels()));
    ed.set_boat_classes(strings(BoatClass::labels()));
    ed.set_penalties(strings(PenaltyStatus::labels()));
    ed.set_water_kinds(strings(WaterFeatureKind::ALL.iter().map(|k| k.label())));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_told_in_words_people_know() {
        assert_eq!(size_text(300), "1 MB");
        assert_eq!(size_text(850_400_000), "850 MB");
        assert_eq!(size_text(8_260_000_000), "8.3 GB");
    }
}
