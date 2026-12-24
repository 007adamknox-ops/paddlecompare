//! Rasterises an overlay [`Scene`] onto an opaque RGBA frame (export only;
//! the live UI draws the same scene with Slint).

use std::sync::OnceLock;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, VariableFont, point};
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Rect, Stroke, StrokeDash, Transform,
};

use crate::overlay::{Rgba, Scene};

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
