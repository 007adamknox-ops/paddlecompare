//! Minimal PDF writer (no dependencies): A4 pages of Helvetica text in
//! WinAnsi encoding, lines, polylines, filled rectangles and one optional
//! RGB image per page.
//! Coordinates are PDF points from the bottom-left of an A4 page.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::target::Written;

pub const A4: (f32, f32) = (595.0, 842.0);

pub struct Image {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGB.
    pub rgb: Vec<u8>,
}

#[derive(Default)]
pub struct Page {
    ops: String,
    image: Option<Image>,
}

/// The letters from U+0100 to U+017F without their accents.
const PLAIN: &[u8; 128] = b"\
AaAaAaCcCcCcCcDdDdEeEeEeEeEeGgGg\
GgGgHhHhIiIiIiIiIiIiJjKkkLlLlLlL\
lLlNnNnNnnNnOoOoOoOoRrRrRrSsSsSs\
SsTtTtTtUuUuUuUuUuUuWwYyYZzZzZzs";

/// Maps text to WinAnsi bytes: Latin-1 and the extras PDF's standard fonts
/// carry. Other letters lose their accents, so a name stays readable; emojis
/// are left out, and anything else becomes '?'. Signs the app never shows
/// itself stand here by number, as in `results::pdf::win_ansi`, which goes the
/// other way.
pub fn win_ansi(s: &str) -> Vec<u8> {
    s.chars()
        .filter_map(|c| {
            Some(match c {
                '\u{20}'..='\u{7e}' => c as u8,
                '\u{a0}'..='\u{ff}' => c as u32 as u8,
                '€' => 0x80,
                '\u{201a}' => 0x82,
                'ƒ' => 0x83,
                '\u{201e}' => 0x84,
                '…' => 0x85,
                '\u{2020}' => 0x86,
                '\u{2021}' => 0x87,
                'ˆ' => 0x88,
                '\u{2030}' => 0x89,
                'Š' => 0x8a,
                '‹' => 0x8b,
                'Œ' => 0x8c,
                'Ž' => 0x8e,
                '‘' => 0x91,
                '’' => 0x92,
                '“' => 0x93,
                '”' => 0x94,
                '•' | '●' => 0x95,
                '–' => 0x96,
                '—' => 0x97,
                '˜' => 0x98,
                '\u{2122}' => 0x99,
                'š' => 0x9a,
                '›' => 0x9b,
                'œ' => 0x9c,
                'ž' => 0x9e,
                'Ÿ' => 0x9f,
                '−' | '\u{2010}' | '\u{2011}' => b'-',
                '\u{100}'..='\u{17f}' => PLAIN[c as usize - 0x100],
                'Ș' => b'S',
                'ș' => b's',
                'Ț' => b'T',
                'ț' => b't',
                // An accent after its letter (file names from a Mac).
                '\u{300}'..='\u{36f}' => return None,
                // Emojis, and what joins them.
                '\u{1f000}'..='\u{1faff}' | '\u{2600}'..='\u{27bf}' | '\u{200d}' | '\u{fe0f}' => {
                    return None;
                }
                _ => b'?',
            })
        })
        .collect()
}

fn pdf_string(s: &str) -> String {
    let mut out = String::from("(");
    for b in win_ansi(s) {
        match b {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(b as char);
            }
            0x20..=0x7e => out.push(b as char),
            _ => {
                let _ = write!(out, "\\{b:03o}");
            }
        }
    }
    out.push(')');
    out
}

/// Approximate Helvetica advance width (for right-aligning and eliding).
pub fn text_width(s: &str, size: f32) -> f32 {
    win_ansi(s)
        .into_iter()
        .map(|b| match char::from(b) {
            'i' | 'j' | 'l' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => 0.25,
            'f' | 't' | 'r' | ' ' | '(' | ')' | '-' | '/' => 0.33,
            'm' | 'w' | 'M' | 'W' => 0.85,
            'A'..='Z' => 0.67,
            _ => 0.55,
        })
        .sum::<f32>()
        * size
}

fn rgb(c: [u8; 3]) -> String {
    format!(
        "{:.3} {:.3} {:.3}",
        f32::from(c[0]) / 255.0,
        f32::from(c[1]) / 255.0,
        f32::from(c[2]) / 255.0
    )
}

impl Page {
    pub fn text(&mut self, x: f32, y: f32, size: f32, bold: bool, color: [u8; 3], s: &str) {
        let font = if bold { "F2" } else { "F1" };
        let _ = writeln!(
            self.ops,
            "BT /{font} {size} Tf {} rg {x:.2} {y:.2} Td {} Tj ET",
            rgb(color),
            pdf_string(s)
        );
    }

    /// Text clipped to `max_w` with an ellipsis.
    /// `style` is `(size, bold, color)`.
    pub fn text_fit(&mut self, x: f32, y: f32, style: (f32, bool, [u8; 3]), s: &str, max_w: f32) {
        let (size, bold, color) = style;
        if text_width(s, size) <= max_w {
            return self.text(x, y, size, bold, color, s);
        }
        let mut t: String = s.to_owned();
        while !t.is_empty() && text_width(&t, size) + text_width("…", size) > max_w {
            t.pop();
        }
        t.push('…');
        self.text(x, y, size, bold, color, &t);
    }

    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, color: [u8; 3]) {
        let _ = writeln!(
            self.ops,
            "{} RG {width} w {:.2} {:.2} m {:.2} {:.2} l S",
            rgb(color),
            a.0,
            a.1,
            b.0,
            b.1
        );
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: [u8; 3]) {
        let _ = writeln!(
            self.ops,
            "{} rg {x:.2} {y:.2} {w:.2} {h:.2} re f",
            rgb(color)
        );
    }

    /// Places the page's single image in the given box.
    pub fn image(&mut self, image: Image, x: f32, y: f32, w: f32, h: f32) {
        let _ = writeln!(self.ops, "q {w:.2} 0 0 {h:.2} {x:.2} {y:.2} cm /Im1 Do Q");
        self.image = Some(image);
    }

    /// Open polyline through `points`.
    pub fn polyline(&mut self, points: &[(f32, f32)], width: f32, color: [u8; 3]) {
        let Some((first, rest)) = points.split_first() else {
            return;
        };
        let mut path = format!("{:.2} {:.2} m", first.0, first.1);
        for (x, y) in rest {
            let _ = write!(path, " {x:.2} {y:.2} l");
        }
        let _ = writeln!(self.ops, "{width} w {} RG 1 J 1 j {path} S", rgb(color));
    }

    #[cfg(test)]
    pub fn to_bytes(&self) -> Vec<u8> {
        document_bytes(std::slice::from_ref(self))
    }
}

/// Saves several pages as one PDF.
/// `sources` are the project's videos, which are never written over.
pub fn save_document(pages: &[Page], path: &Path, sources: &[PathBuf]) -> Result<Written> {
    super::target::write_file(path, sources, document_bytes(pages))
}

/// Object layout: 1 catalog, 2 pages, 3–4 fonts, then per page its page
/// object, content stream and (if any) image.
pub fn document_bytes(pages: &[Page]) -> Vec<u8> {
    {
        let mut out: Vec<u8> = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut offsets = Vec::new();
        let mut obj = |out: &mut Vec<u8>, body: &[u8]| {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", offsets.len()).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        };
        // Object numbers of each page's objects.
        let mut next = 5;
        let numbers: Vec<(usize, usize, Option<usize>)> = pages
            .iter()
            .map(|p| {
                let (page, content) = (next, next + 1);
                next += 2;
                let image = p.image.as_ref().map(|_| {
                    next += 1;
                    next - 1
                });
                (page, content, image)
            })
            .collect();
        let kids: Vec<String> = numbers.iter().map(|(p, ..)| format!("{p} 0 R")).collect();
        obj(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>");
        obj(
            &mut out,
            format!(
                "<< /Type /Pages /Kids [{}] /Count {} >>",
                kids.join(" "),
                pages.len()
            )
            .as_bytes(),
        );
        obj(
            &mut out,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        );
        obj(&mut out, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>");
        for (page, (_, content_no, image_no)) in pages.iter().zip(&numbers) {
            let xobject =
                image_no.map_or_else(String::new, |n| format!("/XObject << /Im1 {n} 0 R >>"));
            obj(
                &mut out,
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Contents {content_no} 0 R \
                     /Resources << /Font << /F1 3 0 R /F2 4 0 R >> {xobject} >> >>",
                    A4.0, A4.1
                )
                .as_bytes(),
            );
            let mut content = format!("<< /Length {} >>\nstream\n", page.ops.len()).into_bytes();
            content.extend_from_slice(page.ops.as_bytes());
            content.extend_from_slice(b"\nendstream");
            obj(&mut out, &content);
            if let Some(img) = &page.image {
                let mut body = format!(
                    "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB \
                     /BitsPerComponent 8 /Length {} >>\nstream\n",
                    img.width,
                    img.height,
                    img.rgb.len()
                )
                .into_bytes();
                body.extend_from_slice(&img.rgb);
                body.extend_from_slice(b"\nendstream");
                obj(&mut out, &body);
            }
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes(),
        );
        for o in &offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                offsets.len() + 1
            )
            .as_bytes(),
        );
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_everywhere_stay_readable() {
        assert_eq!(
            win_ansi("ŠŒŽšœžŸ‹›ˆ˜ƒ\u{201e}\u{2122}"),
            [
                0x8a, 0x8c, 0x8e, 0x9a, 0x9c, 0x9e, 0x9f, 0x8b, 0x9b, 0x88, 0x98, 0x83, 0x84, 0x99
            ]
        );
        for (text, plain) in [
            ("Jiří Dvořák, Ústí", "Jirí Dvorák, Ústí"),
            ("Łukasz Żółć, Gdańsk", "Lukasz Zólc, Gdansk"),
            ("Őrs Kovács-Szűcs", "Ors Kovács-Szucs"),
            ("Ștefan Țîrlea, Constanţa", "Stefan Tîrlea, Constanta"),
            ("Işıl Doğan, İzmir", "Isil Dogan, Izmir"),
            ("Đorđe Ćirić, Māris Ķēniņš", "Dorde Ciric, Maris Keninš"),
            // Written with the accents apart, as in file names from a Mac.
            ("Zoe\u{308} R\u{30c}iha", "Zoe Riha"),
            ("漢 ok \u{1f44d}\u{1f3fd}", "? ok "),
        ] {
            assert_eq!(win_ansi(text), win_ansi(plain), "{text}");
        }
        assert_eq!(text_width("Jiří", 9.0), text_width("Jirí", 9.0));
    }

    #[test]
    fn writes_valid_xref_and_escapes_text() {
        let mut p = Page::default();
        p.text(
            40.0,
            800.0,
            12.0,
            true,
            [0, 0, 0],
            "Run (1) — 52 · ±0 \\ 漢",
        );
        p.image(
            Image {
                width: 2,
                height: 1,
                rgb: vec![255, 0, 0, 0, 0, 255],
            },
            40.0,
            400.0,
            100.0,
            50.0,
        );
        let bytes = p.to_bytes();
        let find = |needle: &[u8]| bytes.windows(needle.len()).rposition(|w| w == needle);
        assert!(find(br"(Run \(1\) \227 52 \267 \2610 \\ ?) Tj").is_some());
        let sx = find(b"startxref\n").expect("startxref") + 10;
        let xref_at: usize = std::str::from_utf8(&bytes[sx..])
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let table = std::str::from_utf8(&bytes[xref_at..]).expect("ascii xref");
        let entries: Vec<&str> = table.lines().skip(3).take(7).collect();
        assert_eq!(entries.len(), 7);
        for (n, line) in entries.iter().enumerate() {
            let off: usize = line[..10].parse().expect("offset");
            assert!(
                bytes[off..].starts_with(format!("{} 0 obj", n + 1).as_bytes()),
                "object {}",
                n + 1
            );
        }
    }
}
