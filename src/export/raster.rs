//! Rasterises an overlay [`Scene`] onto an opaque RGBA frame (export only;
//! the live UI draws the same scene with Slint).

use std::sync::OnceLock;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, VariableFont, point};
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Rect, Stroke, StrokeDash, Transform,
};

use crate::overlay::{Rgba, Scene, VNotes};

fn font() -> Option<&'static FontVec> {
    static FONT: OnceLock<Option<FontVec>> = OnceLock::new();
    FONT.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        // fontdb maps the generic sans-serif family to "Arial", which most Linux
        // systems lack, so name common distro defaults first (Fedora: Noto Sans).
        let query = fontdb::Query {
            families: &[
                fontdb::Family::Name("Noto Sans"),
                fontdb::Family::Name("DejaVu Sans"),
                fontdb::Family::Name("Liberation Sans"),
                fontdb::Family::Name("Cantarell"),
                fontdb::Family::Name("Ubuntu"),
                fontdb::Family::SansSerif,
            ],
            weight: fontdb::Weight::BOLD,
            ..fontdb::Query::default()
        };
        let id = db
            .query(&query)
            .or_else(|| db.faces().next().map(|f| f.id))?;
        let mut font = db.with_face_data(id, |data, index| {
            FontVec::try_from_vec_and_index(data.to_vec(), index).ok()
        })??;
        // Variable fonts (e.g. NotoSans[wght]) default to Regular.
        font.set_variation(b"wght", 700.0);
        Some(font)
    })
    .as_ref()
}

fn paint(c: Rgba) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c[0], c[1], c[2], c[3]);
    p.anti_alias = true;
    p
}

/// Draws `scene` over `pixels` (`w × h` RGBA8, opaque). Stroke widths and text
/// are specified at 720p and scaled with frame height.
pub fn draw_scene(pixels: &mut [u8], w: u32, h: u32, scene: &Scene) {
    // Floor keeps HUD text and hairlines legible on small exports.
    let scale = (h as f32 / 720.0).max(0.6);
    let Some(mut pixmap) = PixmapMut::from_bytes(pixels, w, h) else {
        return;
    };
    let (fw, fh) = (w as f32, h as f32);

    for path in &scene.paths {
        let mut pb = PathBuilder::new();
        for (i, p) in path.points.iter().enumerate() {
            let (x, y) = (p.x * fw, p.y * fh);
            if i == 0 {
                pb.move_to(x, y)
            } else {
                pb.line_to(x, y)
            }
        }
        if path.closed {
            pb.close();
        }
        let Some(geom) = pb.finish() else { continue };
        if let Some(fill) = path.fill {
            pixmap.fill_path(
                &geom,
                &paint(fill),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        if let Some(stroke) = path.stroke {
            let width = path.width * scale;
            let dash = path
                .dashed
                .then(|| StrokeDash::new(vec![width * 4.0, width * 3.0], 0.0))
                .flatten();
            let st = Stroke {
                width,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                dash,
                ..Stroke::default()
            };
            pixmap.stroke_path(&geom, &paint(stroke), &st, Transform::identity(), None);
        }
    }

    let Some(font) = font() else { return };
    let px = 20.0 * scale;
    let scaled = font.as_scaled(PxScale::from(px));
    for label in &scene.labels {
        let x0 = label.at.x * fw + 6.0 * scale;
        let baseline = label.at.y * fh - 6.0 * scale;
        let width: f32 = label
            .text
            .chars()
            .map(|c| scaled.h_advance(font.glyph_id(c)))
            .sum();
        if label.boxed
            && let Some(rect) = Rect::from_xywh(
                x0 - 4.0 * scale,
                baseline - scaled.ascent() - 2.0 * scale,
                width + 8.0 * scale,
                px + 6.0 * scale,
            )
        {
            pixmap.fill_rect(rect, &paint([0, 0, 0, 160]), Transform::identity(), None);
        }
        draw_text(
            pixmap.data_mut(),
            w,
            h,
            font,
            px,
            x0,
            baseline,
            &label.text,
            label.color,
        );
    }
    for notes in &scene.notes {
        draw_notes(&mut pixmap, (w, h), font, 12.0 * scale, notes);
    }
}

/// Notes in boxes at the bottom of their part of the picture. The window draws
/// them with the same measures: ui/widgets/note_captions.slint.
fn draw_notes(
    pixmap: &mut PixmapMut,
    (w, h): (u32, u32),
    font: &FontVec,
    least: f32,
    notes: &VNotes,
) {
    let area = notes.area;
    let (left, width) = (area.x * w as f32, area.w * w as f32);
    let (bottom, height) = ((area.y + area.h) * h as f32, area.h * h as f32);
    let px = (height.min(0.75 * width) * 0.034).max(least);
    let scaled = font.as_scaled(PxScale::from(px));
    let measure = |s: &str| -> f32 { s.chars().map(|c| scaled.h_advance(font.glyph_id(c))).sum() };
    let (pad, bar, line) = (0.45 * px, 0.25 * px, 1.3 * px);

    let mut bottom = bottom - 0.6 * px;
    for note in notes.notes.iter().rev() {
        let who = measure(&note.who);
        let before = bar + pad + if who > 0.0 { who + 0.6 * px } else { 0.0 };
        let room = 0.94 * width - before - pad;
        let lines = wrap(&note.text, room, measure);
        let text = lines.iter().map(|l| measure(l)).fold(0.0, f32::max);
        // In whole pixels: sharp, and tiny-skia does not like thin boxes that
        // lie between two.
        let bw = (before + text + pad).round();
        let bh = (line * lines.len() as f32 + pad).round();
        let (x, y) = ((left + (width - bw) / 2.0).round(), (bottom - bh).round());
        for (part, color) in [(bw, [0, 0, 0, 205]), (bar.round().max(1.0), note.color)] {
            if let Some(rect) = Rect::from_xywh(x, y, part, bh) {
                pixmap.fill_rect(rect, &paint(color), Transform::identity(), None);
            }
        }
        let first = y + pad / 2.0 + (line + scaled.ascent() + scaled.descent()) / 2.0;
        let mut write = |x: f32, y: f32, text: &str, color: Rgba| {
            draw_text(pixmap.data_mut(), w, h, font, px, x, y, text, color);
        };
        write(x + bar + pad, first, &note.who, note.color);
        for (i, text) in lines.iter().enumerate() {
            write(x + before, first + line * i as f32, text, [255; 4]);
        }
        bottom = y - 0.3 * px;
    }
}

/// `text` in lines no wider than `room`, broken between words, or inside one
/// that is too long by itself.
pub fn wrap(text: &str, room: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("line");
        let longer = if line.is_empty() {
            word.to_owned()
        } else {
            format!("{line} {word}")
        };
        if measure(&longer) <= room {
            *line = longer;
            continue;
        }
        if !line.is_empty() {
            lines.push(String::new());
        }
        for c in word.chars() {
            let line = lines.last_mut().expect("line");
            line.push(c);
            if measure(line) > room && line.chars().count() > 1 {
                line.pop();
                lines.push(c.to_string());
            }
        }
    }
    lines
}

#[allow(clippy::too_many_arguments)]
fn draw_text(
    data: &mut [u8],
    w: u32,
    h: u32,
    font: &FontVec,
    px: f32,
    x: f32,
    baseline: f32,
    text: &str,
    color: Rgba,
) {
    let scaled = font.as_scaled(PxScale::from(px));
    let mut caret = x;
    for c in text.chars() {
        let id = font.glyph_id(c);
        let glyph = id.with_scale_and_position(PxScale::from(px), point(caret, baseline));
        caret += scaled.h_advance(id);
        let Some(outline) = font.outline_glyph(glyph) else {
            continue;
        };
        let bounds = outline.px_bounds();
        outline.draw(|gx, gy, coverage| {
            let x = bounds.min.x as i32 + gx as i32;
            let y = bounds.min.y as i32 + gy as i32;
            if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                return;
            }
            let i = (y as usize * w as usize + x as usize) * 4;
            let a = coverage * f32::from(color[3]) / 255.0;
            for ch in 0..3 {
                let d = f32::from(data[i + ch]);
                data[i + ch] = (d + (f32::from(color[ch]) - d) * a).round() as u8;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::NormRect;
    use crate::overlay::VNote;

    #[test]
    fn long_notes_go_on_in_the_next_line() {
        let by_letter = |s: &str| s.chars().count() as f32;
        assert_eq!(
            wrap("late on the left stroke", 10.0, by_letter),
            ["late on", "the left", "stroke"]
        );
        assert_eq!(
            wrap("a Wildwasserrennen ends", 8.0, by_letter),
            ["a", "Wildwass", "errennen", "ends"]
        );
        assert_eq!(wrap("x", 0.0, by_letter), ["x"], "no room is no hang");
        assert_eq!(wrap("", 9.0, by_letter), [""]);
    }

    #[test]
    fn notes_stay_in_their_part_of_the_picture() {
        if font().is_none() {
            return; // no fonts here
        }
        let (w, h) = (1280u32, 360u32);
        let before = vec![90u8; (w * h * 4) as usize];
        let note = |text: &str| VNote {
            who: "Ann".into(),
            text: text.into(),
            color: [255, 90, 90, 255],
        };
        let changed = |notes: Vec<VNote>| {
            let mut pixels = before.clone();
            let mut scene = Scene::default();
            let right = NormRect {
                x: 0.5,
                y: 0.0,
                w: 0.5,
                h: 1.0,
            };
            scene.add_notes(right, notes);
            draw_scene(&mut pixels, w, h, &scene);
            let at: Vec<(u32, u32)> = (0..w * h)
                .filter(|i| pixels[*i as usize * 4] != 90)
                .map(|i| (i % w, i / w))
                .collect();
            let x = at.iter().map(|p| p.0);
            let left = (x.clone().min(), x.max());
            (left, at.iter().map(|p| p.1).min(), at.len())
        };
        assert_eq!(changed(Vec::new()).2, 0);
        let short = changed(vec![note("Late")]);
        let long = changed(vec![note(&"Late on the left stroke. ".repeat(9))]);
        for ((left, right), top, _) in [short, long] {
            assert!(left > Some(640) && right < Some(1279), "{left:?} {right:?}");
            assert!(top > Some(180));
        }
        assert!(long.1 < short.1, "more lines are higher");
        let two = changed(vec![note("Late"), note("Early")]);
        assert!(two.1 < short.1, "one above the other");
    }

    /// The bar beside a note is thinner than two pixels on a small picture.
    #[test]
    fn notes_fit_pictures_of_every_size() {
        for h in (40..700u32).step_by(7) {
            let w = h * 16 / 9;
            let mut pixels = vec![90u8; (w * h * 4) as usize];
            let mut scene = Scene::default();
            let whole = NormRect {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            };
            let note = VNote {
                who: "Ann".into(),
                text: "Late".into(),
                color: [255, 90, 90, 255],
            };
            scene.add_notes(whole, vec![note]);
            draw_scene(&mut pixels, w, h, &scene);
        }
    }
}
