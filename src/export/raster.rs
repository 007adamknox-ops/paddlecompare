//! Rasterises an overlay [`Scene`] onto an opaque RGBA frame (export only;
//! the live UI draws the same scene with Slint).

use std::sync::OnceLock;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, VariableFont, point};
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Rect, Stroke, StrokeDash, Transform,
};

use crate::overlay::{Rgba, Scene, VNote, VNotes};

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
/// are specified at 720p and scaled with the short side of the frame. `readable` is the size
/// of the smallest letters that can still be read, in pixels: notes are not
/// written smaller where there is room.
pub fn draw_scene(pixels: &mut [u8], w: u32, h: u32, scene: &Scene, readable: f32) {
    // Floor keeps HUD text and hairlines legible on small exports.
    // An upright picture is narrow for its height.
    let scale = (w.min(h) as f32 / 720.0).max(0.6);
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
        let text = writable(font, &label.text);
        let width: f32 = text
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
            &text,
            label.color,
        );
    }
    for notes in &scene.notes {
        draw_notes(&mut pixmap, (w, h), font, (12.0 * scale, readable), notes);
    }
}

/// `text` without the signs the font does not have (it would draw a box for
/// each), such as emojis.
fn writable(font: &FontVec, text: &str) -> String {
    text.chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| font.glyph_id(*c).0 != 0)
        .collect()
}

/// The same with the lines it was written in.
fn writable_lines(font: &FontVec, text: &str) -> String {
    let lines: Vec<_> = text.lines().map(|l| writable(font, l)).collect();
    lines.join("\n").trim().to_owned()
}

/// A note broken into lines.
struct Laid {
    /// How far from the left each begins, which line it stands on, what it
    /// says and in which colour.
    lines: Vec<(f32, usize, String, Rgba)>,
    width: f32,
    height: f32,
}

/// Lays out a note in letters of `px` for a part of the picture `width` wide.
fn lay_out(note: &VNote, width: f32, px: f32, measure: impl Fn(&str) -> f32) -> Laid {
    let (pad, bar, line) = (0.45 * px, 0.25 * px, 1.3 * px);
    let room = 0.94 * width - bar - 2.0 * pad;
    let (mut x, mut row, mut lines) = (bar + pad, 0, Vec::new());
    if !note.who.is_empty() {
        let beside = measure(&note.who) + 0.6 * px;
        if room - beside >= 0.4 * width {
            lines.push((x, row, note.who.clone(), note.color));
            x += beside;
        } else {
            // Beside a long name there would be room for a few letters only:
            // the words go below it.
            for name in wrap(&note.who, room, &measure) {
                lines.push((x, row, name, note.color));
                row += 1;
            }
        }
    }
    if !note.text.is_empty() {
        for words in wrap(&note.text, 0.94 * width - x - pad, &measure) {
            lines.push((x, row, words, [255; 4]));
            row += 1;
        }
    }
    let widest = lines.iter().map(|(x, _, text, _)| x + measure(text));
    Laid {
        width: widest.fold(0.0, f32::max) + pad,
        height: line * row.max(1) as f32 + pad,
        lines,
    }
}

/// How much of the width of its part of the picture a note takes at most: at
/// the bottom, and where it was dragged to.
const WIDEST: (f32, f32) = (0.94, 0.6);

/// Notes in boxes in their part of the picture: at the bottom, or where they
/// were dragged to. The window draws them with the same measures:
/// ui/widgets/note_captions.slint. `least` is the smallest size on any picture,
/// and the smallest that can be read once the picture is made smaller.
fn draw_notes(
    pixmap: &mut PixmapMut,
    (w, h): (u32, u32),
    font: &FontVec,
    (least, readable): (f32, f32),
    notes: &VNotes,
) {
    let area = notes.area;
    let (left, width) = (area.x * w as f32, area.w * w as f32);
    let (top, height) = (area.y * h as f32, area.h * h as f32);
    let notes = notes.notes.iter().map(|note| VNote {
        who: writable(font, &note.who).trim().to_owned(),
        text: writable_lines(font, &note.text),
        ..note.clone()
    });
    let notes = notes.filter(|note| !(note.who.is_empty() && note.text.is_empty()));
    let (placed, below): (Vec<_>, Vec<_>) = notes.partition(|note| note.place.is_some());
    // Some 25 letters fit on a line, however narrow the part is.
    let most = 0.07 * width;
    let usual = (height.min(0.75 * width) * 0.034).max(least.min(most));
    let large = usual.max(readable.min(most)).max(1.0);
    // The window means the size of the letters, and this font library the
    // height of a line of them, which is about a third more.
    let line_height = font.height_unscaled() / font.units_per_em().unwrap_or(1000.0);
    let lay = |note: &VNote, px: f32, share: f32| {
        let px = px * note.size.factor();
        let scaled = font.as_scaled(PxScale::from(px * line_height));
        let measure =
            |s: &str| -> f32 { s.chars().map(|c| scaled.h_advance(font.glyph_id(c))).sum() };
        lay_out(note, width * share / WIDEST.0, px, measure)
    };
    // Long notes would cover the part above: smaller then, but not smaller
    // than usual.
    let fitting = |notes: &[&VNote], share: f32| {
        let mut px = large;
        loop {
            let laid: Vec<Laid> = notes.iter().map(|note| lay(note, px, share)).collect();
            let tall: f32 = laid.iter().map(|note| note.height + 0.3 * px).sum();
            if px <= usual || tall + 0.6 * px <= height {
                return (px, laid);
            }
            px = (0.9 * px).max(usual);
        }
    };
    let mut draw = |note: &VNote, laid: &Laid, px: f32, x: f32, y: f32| {
        let px = px * note.size.factor();
        let scaled = font.as_scaled(PxScale::from(px * line_height));
        let (pad, bar, line) = (0.45 * px, 0.25 * px, 1.3 * px);
        // In whole pixels: sharp, and tiny-skia does not like thin boxes that
        // lie between two.
        let (bw, bh) = (laid.width.round(), laid.height.round());
        let (x, y) = (x.round(), y.round());
        for (part, color) in [(bw, [0, 0, 0, 205]), (bar.round().max(1.0), note.color)] {
            if let Some(rect) = Rect::from_xywh(x, y, part, bh) {
                pixmap.fill_rect(rect, &paint(color), Transform::identity(), None);
            }
        }
        let first = y + pad / 2.0 + (line + scaled.ascent() + scaled.descent()) / 2.0;
        for (from, row, text, color) in &laid.lines {
            let at = first + line * *row as f32;
            draw_text(
                pixmap.data_mut(),
                w,
                h,
                font,
                px * line_height,
                x + from,
                at,
                text,
                *color,
            );
        }
    };

    let below: Vec<&VNote> = below.iter().collect();
    let (px, laid) = fitting(&below, WIDEST.0);
    let mut bottom = top + height - 0.6 * px;
    for (note, laid) in below.iter().zip(&laid).rev() {
        let y = (bottom - laid.height.round()).round();
        draw(note, laid, px, left + (width - laid.width.round()) / 2.0, y);
        bottom = y - 0.3 * px;
    }
    for note in &placed {
        let (px, laid) = fitting(&[note], WIDEST.1);
        let at = note.place.unwrap_or_default();
        // All of it stays in the picture.
        let inside = |middle: f32, size: f32, room: f32| {
            (middle * room - size / 2.0).min(room - size).max(0.0)
        };
        let x = left + inside(at.x, laid[0].width, width);
        let y = top + inside(at.y, laid[0].height, height);
        draw(note, &laid[0], px, x, y);
    }
}

/// `text` in lines no wider than `room`, broken where it was written so,
/// between words, or inside one that is too long by itself.
pub fn wrap(text: &str, room: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        lines.extend(wrap_line(line, room, &measure));
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn wrap_line(text: &str, room: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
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
        assert_eq!(
            wrap("late here\n\nlean more", 9.0, by_letter),
            ["late here", "", "lean more"],
            "lines stay as they were written"
        );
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
            ..VNote::default()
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
            draw_scene(&mut pixels, w, h, &scene, 13.0);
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

    /// The box around what a note changed of a `w × h` picture.
    fn touched(w: u32, h: u32, note: VNote) -> [u32; 4] {
        let mut pixels = vec![90u8; (w * h * 4) as usize];
        let mut scene = Scene::default();
        let area = NormRect {
            x: 0.5,
            y: 0.0,
            w: 0.5,
            h: 1.0,
        };
        scene.add_notes(area, vec![note]);
        draw_scene(&mut pixels, w, h, &scene, 13.0);
        let at = (0..w * h).filter(|i| pixels[*i as usize * 4] != 90);
        at.fold([w, h, 0, 0], |b, i| {
            let (x, y) = (i % w, i / w);
            [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)]
        })
    }

    #[test]
    fn a_note_is_where_it_was_dragged_and_as_large_as_chosen() {
        if font().is_none() {
            return; // no fonts here
        }
        let (w, h) = (1280u32, 720u32);
        let at = |x: f32, y: f32, size| {
            let note = VNote {
                text: "Late".into(),
                place: Some(crate::model::Pt::new(x, y)),
                size,
                ..VNote::default()
            };
            touched(w, h, note)
        };
        use crate::model::NoteSize::{Medium, VeryLarge};
        // Its middle is there: a quarter down the right half.
        let [l, t, r, b] = at(0.5, 0.25, Medium);
        assert!((l + r).abs_diff(2 * 960) <= 3, "{l} to {r}");
        assert!((t + b).abs_diff(2 * 180) <= 3, "{t} to {b}");
        // In a corner all of it stays in its part.
        let [l, _, r, b] = at(1.0, 1.0, Medium);
        assert!(l > 900 && (1278..=1280).contains(&r) && (718..=720).contains(&b));
        let [l, t, ..] = at(0.0, 0.0, VeryLarge);
        assert!((640..=641).contains(&l) && t <= 1);
        let high = |[_, t, _, b]: [u32; 4]| f64::from(b - t);
        let larger = high(at(0.5, 0.5, VeryLarge)) / high(at(0.5, 0.5, Medium));
        assert!((1.9..2.3).contains(&larger), "{larger} times as high");
    }

    #[test]
    fn beside_a_long_name_the_words_are_not_broken_up() {
        let by_letter = |s: &str| s.chars().count() as f32 * 10.0;
        let note = |who: &str| VNote {
            who: who.into(),
            text: "Late on the left stroke at the third gate".into(),
            color: [255, 90, 90, 255],
            ..VNote::default()
        };
        let lines = |who: &str, width: f32| -> Vec<(usize, String)> {
            let laid = lay_out(&note(who), width, 16.0, by_letter);
            assert!(laid.width <= width, "{who}: {} of {width}", laid.width);
            laid.lines.into_iter().map(|l| (l.1, l.2)).collect()
        };
        // Room enough: they begin on the same line.
        let short = lines("Ann", 240.0);
        assert_eq!((short[0].0, short[1].0), (0, 0), "{short:?}");
        assert_eq!(short[0].1, "Ann");
        // Too little: below the name, in whole words.
        for (who, names) in [("GX010234 run 2", 1), ("GX010234 second run of Ann", 2)] {
            let long = lines(who, 213.0);
            let (name, text) = long.split_at(names);
            let joined = |lines: &[(usize, String)]| {
                let words: Vec<_> = lines.iter().map(|l| l.1.as_str()).collect();
                words.join(" ")
            };
            assert_eq!(joined(name), who);
            assert_eq!(joined(text), note("").text);
            assert!(long.iter().enumerate().all(|(i, l)| l.0 == i), "{long:?}");
        }
    }

    /// The rows of a `w × h` picture that a note changed.
    fn covered(w: u32, h: u32, area: NormRect, note: &VNote, readable: f32) -> Vec<u32> {
        let mut pixels = vec![90u8; (w * h * 4) as usize];
        let mut scene = Scene::default();
        scene.add_notes(area, vec![note.clone()]);
        draw_scene(&mut pixels, w, h, &scene, readable);
        (0..h)
            .filter(|y| {
                let row = &pixels[(y * w * 4) as usize..((y + 1) * w * 4) as usize];
                row.iter().step_by(4).any(|v| *v != 90)
            })
            .collect()
    }

    #[test]
    fn notes_can_be_read_where_there_is_room() {
        if font().is_none() {
            return; // no fonts here
        }
        // The middle one of three beside each other, and one of a grid.
        let middle = NormRect {
            x: 1.0 / 3.0,
            y: 0.0,
            w: 1.0 / 3.0,
            h: 1.0,
        };
        let below = NormRect {
            x: 0.0,
            y: 0.5,
            w: 0.5,
            h: 0.5,
        };
        let note = |text: &str| VNote {
            who: "Ann".into(),
            text: text.into(),
            color: [255, 90, 90, 255],
            ..VNote::default()
        };
        let short = note("Late");
        let usual = covered(1920, 360, middle, &short, 0.0).len();
        let large = covered(1920, 360, middle, &short, 30.0).len();
        assert!(usual < 25 && large > 45, "{usual} and {large} high");
        // A long one gets smaller again rather than cover the part above.
        let long = note(&"Late on the left stroke. ".repeat(12));
        let rows = covered(960, 720, below, &long, 30.0);
        assert!(rows[0] >= 360 && rows.len() > 180, "{rows:?}");
    }

    #[test]
    fn signs_the_font_lacks_leave_no_boxes() {
        let Some(font) = font() else {
            return; // no fonts here
        };
        let thumb = "\u{1f44d}\u{1f3fd}";
        if thumb.chars().any(|c| font.glyph_id(c).0 != 0) {
            return; // this one has them
        }
        let picture = |text: &str, label: &str| {
            let mut pixels = vec![90u8; 640 * 360 * 4];
            let mut scene = Scene::default();
            let whole = NormRect {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            };
            let note = VNote {
                who: String::new(),
                text: text.into(),
                color: [255, 90, 90, 255],
                ..VNote::default()
            };
            scene.add_notes(whole, vec![note]);
            scene.labels.push(crate::overlay::VLabel {
                at: crate::model::Pt::new(0.1, 0.2),
                text: label.into(),
                color: [255; 4],
                boxed: true,
            });
            draw_scene(&mut pixels, 640, 360, &scene, 13.0);
            pixels
        };
        let plain = picture("Good line", "Gate 3");
        assert!(picture(&format!("Good {thumb} line"), &format!("Gate{thumb} 3")) == plain);
        // Nothing left to say: no box at all.
        assert!(picture(thumb, "Gate 3") == picture("", "Gate 3"));
        assert!(picture("", "Gate 3") != plain);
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
                ..VNote::default()
            };
            scene.add_notes(whole, vec![note]);
            draw_scene(&mut pixels, w, h, &scene, 13.0);
        }
    }
}
