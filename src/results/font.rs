//! The fonts of a PDF, as far as its text needs them: which sign every code
//! stands for, and how wide it is.

use super::pdf::{Reader, Value};

/// The sign for a code that stands for nothing known. No time or name is read
/// with it.
pub const UNKNOWN: char = '\u{fffd}';

/// Codes `first..=last`, and what they have.
#[derive(Debug, Clone)]
struct Range<T> {
    first: u32,
    last: u32,
    has: T,
}

fn in_order<T>(mut all: Vec<Range<T>>) -> Vec<Range<T>> {
    all.sort_by_key(|r| r.first);
    all
}

fn find<T>(all: &[Range<T>], code: u32) -> Option<&Range<T>> {
    let after = all.partition_point(|r| r.first <= code);
    all[..after].last().filter(|r| r.last >= code)
}

/// What the codes without a word about them in the file stand for.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Encoding {
    #[default]
    Windows,
    Mac,
    /// The font has its own.
    Own,
}

#[derive(Debug, Clone, Default)]
pub struct Font {
    pub encoding: Encoding,
    /// Two bytes a letter: the codes are numbers of glyphs.
    pub wide: bool,
    signs: Vec<Range<Vec<u16>>>,
    /// In thousandths of the text size. Empty for the fonts every PDF program
    /// has.
    widths: Vec<Range<f64>>,
    other_width: f64,
}

impl Font {
    pub fn new(wide: bool) -> Self {
        Self {
            wide,
            ..Self::default()
        }
    }

    /// Reads what the file says the codes stand for, no more than `room` parts.
    pub fn read_signs(&mut self, map: &[u8], room: &mut usize) {
        let mut reader = Reader::new(map);
        let mut values: Vec<Value> = Vec::new();
        let code = |b: &[u8]| {
            let all = b.iter().take(4);
            all.fold(0u32, |n, b| n << 8 | u32::from(*b))
        };
        let sign = |b: &[u8]| -> Vec<u16> {
            let units = b.as_chunks::<2>().0.iter().take(8);
            units.map(|u| u16::from_be_bytes(*u)).collect()
        };
        while let Some(value) = reader.next(0) {
            let Value::Word(word) = value else {
                values.push(value);
                continue;
            };
            let each = match word {
                b"endbfchar" => 2,
                b"endbfrange" => 3,
                _ => 0,
            };
            for part in values.chunks_exact(each.max(1)).filter(|_| each > 0) {
                let (Some(Value::Text(first)), Some(Value::Text(last))) =
                    (part.first(), part.get(each - 2))
                else {
                    continue;
                };
                let (first, last) = (code(first), code(last));
                let mut add = |first, last, sign| {
                    if *room > 0 {
                        *room -= 1;
                        self.signs.push(Range {
                            first,
                            last,
                            has: sign,
                        });
                    }
                };
                match part.last() {
                    Some(Value::Text(to)) => add(first, last, sign(to)),
                    Some(Value::List(all)) => {
                        for (code, to) in (first..=last).zip(all) {
                            if let Value::Text(to) = to {
                                add(code, code, sign(to));
                            }
                        }
                    }
                    _ => {}
                }
            }
            values.clear();
        }
        self.signs = in_order(std::mem::take(&mut self.signs));
    }

    /// "Differences": a code, and the names of the signs from there on.
    pub fn read_names(&mut self, names: &[Value]) {
        let mut code = 0;
        for value in names.iter().take(1000) {
            match value {
                Value::Number(n) => code = *n as u32,
                Value::Name(name) => {
                    let sign = named(name).unwrap_or(UNKNOWN);
                    let has = sign.encode_utf16(&mut [0; 2]).to_vec();
                    self.signs.push(Range {
                        first: code,
                        last: code,
                        has,
                    });
                    code = code.saturating_add(1);
                }
                _ => {}
            }
        }
        self.signs = in_order(std::mem::take(&mut self.signs));
    }

    pub fn has_signs(&self) -> bool {
        !self.signs.is_empty()
    }

    /// The widths of all codes: first code, last code and width.
    pub fn set_widths(&mut self, widths: Vec<(u32, u32, f64)>, other: f64) {
        let widths = widths
            .into_iter()
            .map(|(first, last, has)| Range { first, last, has });
        self.widths = in_order(widths.collect());
        self.other_width = other;
    }

    /// The codes of a text.
    pub fn codes(&self, text: &[u8]) -> impl Iterator<Item = u32> {
        let each = if self.wide { 2 } else { 1 };
        let codes = text.chunks_exact(each);
        codes.map(|c| c.iter().fold(0, |n, b| n << 8 | u32::from(*b)))
    }

    /// Adds what a code stands for to `text`.
    pub fn write(&self, code: u32, text: &mut String) {
        if let Some(range) = find(&self.signs, code) {
            let mut units = range.has.clone();
            if let Some(last) = units.last_mut() {
                *last = last.wrapping_add((code - range.first) as u16);
            }
            let signs = char::decode_utf16(units);
            text.extend(signs.map(|c| c.unwrap_or(UNKNOWN)));
            return;
        }
        text.push(match (self.encoding, u8::try_from(code)) {
            (Encoding::Windows, Ok(b)) if b >= b' ' => win_ansi(b),
            (Encoding::Mac, Ok(b)) if b >= b' ' => mac_roman(b),
            _ => UNKNOWN,
        });
    }

    pub fn width(&self, code: u32) -> f64 {
        /// Times, from the space to the tilde. Helvetica is a little wider,
        /// which does not matter for finding the column.
        const TIMES: [u16; 95] = [
            250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, 500,
            500, 500, 500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444, 921, 722,
            667, 667, 722, 611, 556, 722, 722, 333, 389, 722, 611, 889, 722, 722, 556, 722, 667,
            556, 611, 722, 722, 944, 722, 722, 611, 333, 278, 333, 469, 500, 333, 444, 500, 444,
            500, 444, 333, 500, 500, 278, 278, 500, 278, 778, 500, 500, 500, 500, 333, 389, 278,
            500, 500, 722, 500, 500, 444, 480, 200, 480, 541,
        ];
        if self.widths.is_empty() && !self.wide {
            let width = code.checked_sub(32).and_then(|i| TIMES.get(i as usize));
            return f64::from(width.copied().unwrap_or(500));
        }
        find(&self.widths, code).map_or(self.other_width, |r| r.has)
    }
}

/// Windows-1252, the "WinAnsi" of PDFs. Signs that the app never shows itself
/// stand here by number: its symbol font need not have them.
pub fn win_ansi(byte: u8) -> char {
    const FROM_80: [char; 32] = [
        '€', '\u{81}', '\u{201a}', 'ƒ', '\u{201e}', '…', '\u{2020}', '\u{2021}', 'ˆ', '\u{2030}',
        'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜',
        '\u{2122}', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9f => FROM_80[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

/// What Macs had before Unicode. "?" is a sign that is in no name.
fn mac_roman(byte: u8) -> char {
    const FROM_80: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü?????•?ß??????ÆØ???????????ªº?æø???????«»… ÀÃÕŒœ–—“”‘’??ÿŸ???????????ÂÊÁËÈÍÎÏÌÓÔ?ÒÚÛÙıˆ????????ˇ";
    let Some(at) = byte.checked_sub(0x80) else {
        return char::from(byte);
    };
    let sign = FROM_80.chars().nth(usize::from(at));
    sign.filter(|c| *c != '?').unwrap_or(UNKNOWN)
}

/// The sign with this name: "A", "eacute" or "uni00E9".
fn named(name: &[u8]) -> Option<char> {
    /// Letters, each followed by the one with the accent.
    const ACCENTS: [(&str, &str); 11] = [
        ("acute", "AÁCĆEÉIÍLĹNŃOÓRŔSŚUÚYÝZŹaácćeéiílĺnńoórŕsśuúyýzź"),
        ("grave", "AÀEÈIÌOÒUÙaàeèiìoòuù"),
        ("circumflex", "AÂEÊIÎOÔUÛWŴYŶaâeêiîoôuûwŵyŷ"),
        ("dieresis", "AÄEËIÏOÖUÜYŸaäeëiïoöuüyÿ"),
        ("tilde", "AÃNÑOÕaãnñoõ"),
        ("caron", "CČDĎEĚNŇRŘSŠTŤZŽcčdďeěnňrřsštťzž"),
        ("cedilla", "CÇSŞTŢcçsştţ"),
        ("ring", "AÅUŮaåuů"),
        ("ogonek", "AĄEĘaąeę"),
        ("dotaccent", "ZŻzż"),
        ("hungarumlaut", "OŐUŰoőuű"),
    ];
    const NAMES: [(&str, char); 39] = [
        ("space", ' '),
        ("zero", '0'),
        ("one", '1'),
        ("two", '2'),
        ("three", '3'),
        ("four", '4'),
        ("five", '5'),
        ("six", '6'),
        ("seven", '7'),
        ("eight", '8'),
        ("nine", '9'),
        ("period", '.'),
        ("comma", ','),
        ("colon", ':'),
        ("semicolon", ';'),
        ("hyphen", '-'),
        ("minus", '-'),
        ("endash", '–'),
        ("emdash", '—'),
        ("slash", '/'),
        ("parenleft", '('),
        ("parenright", ')'),
        ("ampersand", '&'),
        ("plus", '+'),
        ("equal", '='),
        ("quotesingle", '\''),
        ("quoteright", '’'),
        ("quoteleft", '‘'),
        ("quotedbl", '"'),
        ("numbersign", '#'),
        ("percent", '%'),
        ("germandbls", 'ß'),
        ("ae", 'æ'),
        ("AE", 'Æ'),
        ("oslash", 'ø'),
        ("Oslash", 'Ø'),
        ("lslash", 'ł'),
        ("Lslash", 'Ł'),
        ("dotlessi", 'ı'),
    ];
    let name = std::str::from_utf8(name).ok()?;
    let mut signs = name.chars();
    let first = signs.next()?;
    let rest = signs.as_str();
    if rest.is_empty() {
        return Some(first);
    }
    if let Some((_, sign)) = NAMES.iter().find(|(n, _)| *n == name) {
        return Some(*sign);
    }
    if let Some((_, letters)) = ACCENTS.iter().find(|(n, _)| *n == rest) {
        let mut letters = letters.chars();
        while let (Some(plain), Some(with)) = (letters.next(), letters.next()) {
            if plain == first {
                return Some(with);
            }
        }
    }
    let number = name.strip_prefix("uni").filter(|n| n.len() == 4)?;
    char::from_u32(u32::from_str_radix(number, 16).ok()?)
}
