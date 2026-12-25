//! The text of a PDF and where it stands on the page: enough of the format for
//! tables that a timing program prints. The file is from the internet, so
//! nothing in it is trusted: it may be cut off, garbled or made to use up the
//! memory, and then there is an error.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::rc::Rc;

use anyhow::{Result, bail, ensure};

/// Far more than a results list needs of everything.
const MAX_VALUES: usize = 1_000_000;
const MAX_UNPACKED: usize = 16 << 20;
const MAX_PAGES: usize = 300;
const MAX_PIECES: usize = 200_000;
const MAX_DEPTH: usize = 32;
const MAX_FONTS: usize = 1000;
const MAX_SAVED: usize = 1000;

const DAMAGED: &str = "The PDF is damaged or not complete. Download it again.";

/// Text written in one go. `y` is the line it stands on, counted from the
/// bottom of the page.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub left: f64,
    pub right: f64,
    pub y: f64,
    pub size: f64,
    pub text: String,
}

/// The text of every page.
pub fn pages(data: &[u8]) -> Result<Vec<Vec<Piece>>> {
    let file = File::read(data)?;
    let mut room = MAX_UNPACKED;
    let mut pages = Vec::new();
    let (mut count, mut hidden) = (0, false);
    for page in file.pages()? {
        let content = file.content(page.dict, &mut room)?;
        let mut text = Text::new(file.fonts(page.resources));
        text.read(&content, MAX_PIECES - count)?;
        count += text.pieces.len();
        hidden |= text.hidden;
        pages.push(text.pieces);
    }
    if count == 0 {
        if hidden {
            bail!(
                "The text of this PDF is stored in a way the app can't read. If the results are also there as a spreadsheet or CSV file, use that."
            );
        }
        bail!(
            "There is no text in this PDF: it is probably a scanned picture. The app can only read a results list that has text you can select."
        );
    }
    Ok(pages)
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

#[derive(Debug, Clone, PartialEq)]
enum Value<'a> {
    Number(f64),
    Name(&'a [u8]),
    Text(Vec<u8>),
    List(Vec<Value<'a>>),
    Dict(Dict<'a>),
    /// Stands in for the object with this number.
    Object(u32),
    /// `true`, `null`, `obj` and the like, and what draws a page.
    Word(&'a [u8]),
}

type Dict<'a> = Vec<(&'a [u8], Value<'a>)>;

fn get<'v, 'a>(dict: &'v Dict<'a>, name: &str) -> Option<&'v Value<'a>> {
    dict.iter()
        .find(|(n, _)| *n == name.as_bytes())
        .map(|(_, v)| v)
}

/// Takes a file or a page's content apart. It only ever goes forwards, so it
/// always comes to an end.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    /// How many more values it may keep.
    left: usize,
}

fn is_space(b: u8) -> bool {
    matches!(b, 0 | b'\t' | b'\n' | 0x0c | b'\r' | b' ')
}

fn is_sign(b: u8) -> bool {
    b"()<>[]{}/%".contains(&b)
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            at: 0,
            left: MAX_VALUES,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.data.get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while let Some(b) = self.peek() {
            if b == b'%' {
                while self.peek().is_some_and(|b| b != b'\n' && b != b'\r') {
                    self.at += 1;
                }
            } else if is_space(b) {
                self.at += 1;
            } else {
                break;
            }
        }
    }

    fn word(&mut self) -> &'a [u8] {
        let from = self.at;
        while self.peek().is_some_and(|b| !is_space(b) && !is_sign(b)) {
            self.at += 1;
        }
        &self.data[from..self.at]
    }

    /// The next value; `None` at the end, or where something is not finished
    /// or too much.
    fn next(&mut self, depth: usize) -> Option<Value<'a>> {
        self.skip_space();
        let first = self.peek()?;
        self.left = self.left.checked_sub(1)?;
        if depth > MAX_DEPTH {
            return None;
        }
        match first {
            b'/' => {
                self.at += 1;
                Some(Value::Name(self.word()))
            }
            b'(' => self.text(),
            b'[' => {
                self.at += 1;
                self.values(b"]", depth).map(Value::List)
            }
            b'<' if self.data.get(self.at + 1) == Some(&b'<') => {
                self.at += 2;
                let mut dict = Dict::new();
                let mut values = self.values(b">>", depth)?.into_iter();
                while let (Some(name), Some(value)) = (values.next(), values.next()) {
                    if let Value::Name(name) = name {
                        dict.push((name, value));
                    }
                }
                Some(Value::Dict(dict))
            }
            b'<' => self.hex_text(),
            _ if is_sign(first) => {
                self.at += 1;
                Some(Value::Word(&self.data[self.at - 1..self.at]))
            }
            _ => {
                let word = self.word();
                Some(number(word).map_or(Value::Word(word), Value::Number))
            }
        }
    }

    /// Everything up to `end`.
    fn values(&mut self, end: &[u8], depth: usize) -> Option<Vec<Value<'a>>> {
        let mut values = Vec::new();
        loop {
            self.skip_space();
            if self.data[self.at..].starts_with(end) {
                self.at += end.len();
                return Some(values);
            }
            match self.next(depth + 1)? {
                // "12 0 R": the object with number 12.
                Value::Word(b"R") => {
                    values.pop();
                    if let Some(Value::Number(n)) = values.pop() {
                        values.push(Value::Object(n as u32));
                    }
                }
                value => values.push(value),
            }
        }
    }

    fn text(&mut self) -> Option<Value<'a>> {
        let mut text = Vec::new();
        let mut open = 1;
        loop {
            self.at += 1;
            match self.peek()? {
                b'(' => {
                    open += 1;
                    text.push(b'(');
                }
                b')' => {
                    open -= 1;
                    if open == 0 {
                        self.at += 1;
                        return Some(Value::Text(text));
                    }
                    text.push(b')');
                }
                b'\\' => {
                    self.at += 1;
                    match self.peek()? {
                        b'n' => text.push(b'\n'),
                        b'r' => text.push(b'\r'),
                        b't' => text.push(b'\t'),
                        b'b' | b'f' | b'\n' => {}
                        b'\r' => {
                            if self.data.get(self.at + 1) == Some(&b'\n') {
                                self.at += 1;
                            }
                        }
                        b'0'..=b'7' => {
                            let digits = self.data[self.at..]
                                .iter()
                                .take(3)
                                .take_while(|b| (b'0'..=b'7').contains(b));
                            let (n, len) = digits.fold((0u32, 0), |(n, len), d| {
                                (n * 8 + u32::from(d - b'0'), len + 1)
                            });
                            text.push(n as u8);
                            self.at += len - 1;
                        }
                        other => text.push(other),
                    }
                }
                other => text.push(other),
            }
        }
    }

    fn hex_text(&mut self) -> Option<Value<'a>> {
        let mut digits = Vec::new();
        loop {
            self.at += 1;
            match self.peek()? {
                b'>' => break,
                b => digits.extend(char::from(b).to_digit(16).map(|d| d as u8)),
            }
        }
        self.at += 1;
        let bytes = digits
            .chunks(2)
            .map(|d| d[0] * 16 + d.get(1).copied().unwrap_or(0));
        Some(Value::Text(bytes.collect()))
    }

    /// The bytes that belong to an object, if it has any. The reader stands
    /// behind the object's own values.
    fn stream(&mut self) -> Option<&'a [u8]> {
        const END: &[u8] = b"endstream";
        self.skip_space();
        let rest = self.data[self.at..].strip_prefix(b"stream")?;
        let rest = rest.strip_prefix(b"\r").unwrap_or(rest);
        let rest = rest.strip_prefix(b"\n").unwrap_or(rest);
        let len = rest
            .windows(END.len())
            .position(|w| w == END)
            .unwrap_or(rest.len());
        self.at = self.data.len() - rest.len() + len;
        Some(&rest[..len])
    }
}

fn number(word: &[u8]) -> Option<f64> {
    if !word
        .iter()
        .all(|b| b.is_ascii_digit() || b"+-.".contains(b))
    {
        return None;
    }
    let n: f64 = std::str::from_utf8(word).ok()?.parse().ok()?;
    n.is_finite().then_some(n)
}

struct File<'a> {
    objects: HashMap<u32, (Value<'a>, Option<&'a [u8]>)>,
    root: Option<u32>,
}

struct PageOf<'f, 'a> {
    dict: &'f Dict<'a>,
    resources: Option<&'f Value<'a>>,
}

impl<'a> File<'a> {
    /// Finds the objects by going through the file, not by its table of
    /// contents: that is no use in a damaged one.
    fn read(data: &'a [u8]) -> Result<Self> {
        let mut file = File {
            objects: HashMap::new(),
            root: None,
        };
        let mut reader = Reader::new(data);
        // What stands before "obj": its number, and one that does not matter.
        let mut before = [None, None];
        while reader.at < data.len() {
            let value = reader.next(0);
            ensure!(reader.left > 0, "This PDF is too big to be a results list.");
            match value {
                Some(Value::Word(b"obj")) => {
                    let Some(value) = reader.next(0) else {
                        continue;
                    };
                    let stream = reader.stream();
                    if let (Some(id), Value::Dict(dict)) = (before[0], &value)
                        && get(dict, "Type") == Some(&Value::Name(b"Catalog"))
                    {
                        file.root = Some(id);
                    }
                    if let Some(id) = before[0] {
                        file.objects.insert(id, (value, stream));
                    }
                    before = [None, None];
                }
                Some(Value::Word(b"trailer")) => {
                    if let Some(Value::Dict(dict)) = reader.next(0)
                        && get(&dict, "Encrypt").is_some()
                    {
                        bail!(
                            "This PDF is locked, so the app can't read it. Ask the organisers for a list that is not, or for a CSV file."
                        );
                    }
                }
                Some(Value::Number(n)) => before = [before[1], Some(n as u32)],
                _ => before = [None, None],
            }
        }
        Ok(file)
    }

    /// What `value` stands for.
    fn at<'f>(&'f self, value: &'f Value<'a>) -> Option<&'f Value<'a>> {
        match value {
            Value::Object(id) => self.objects.get(id).map(|(v, _)| v),
            value => Some(value),
        }
    }

    fn dict<'f>(&'f self, value: &'f Value<'a>) -> Option<&'f Dict<'a>> {
        match self.at(value)? {
            Value::Dict(dict) => Some(dict),
            _ => None,
        }
    }

    fn pages(&self) -> Result<Vec<PageOf<'_, 'a>>> {
        let root = self.root.and_then(|id| self.objects.get(&id));
        let Some((Value::Dict(root), _)) = root else {
            // Newer PDFs can keep this out of sight; this is no such reader.
            bail!(
                "The app can't read this PDF: it is damaged, or made in a way the app doesn't know. If the results are also there as a spreadsheet or CSV file, use that."
            );
        };
        let mut pages = Vec::new();
        let mut seen = HashSet::new();
        let mut open: Vec<(&Value, Option<&Value>)> =
            get(root, "Pages").map(|p| (p, None)).into_iter().collect();
        while let Some((node, resources)) = open.pop() {
            if let Value::Object(id) = node {
                ensure!(seen.insert(*id), DAMAGED);
            }
            let Some(dict) = self.dict(node) else {
                bail!(DAMAGED);
            };
            let resources = get(dict, "Resources").or(resources);
            match get(dict, "Kids").and_then(|k| self.at(k)) {
                Some(Value::List(kids)) => open.extend(kids.iter().rev().map(|k| (k, resources))),
                _ => pages.push(PageOf { dict, resources }),
            }
            ensure!(
                pages.len() <= MAX_PAGES,
                "This PDF has too many pages to be a results list."
            );
        }
        ensure!(!pages.is_empty(), DAMAGED);
        Ok(pages)
    }

    /// What draws a page. `room` is how much may still be unpacked.
    fn content(&self, page: &Dict<'a>, room: &mut usize) -> Result<Vec<u8>> {
        let mut content = Vec::new();
        let Some(contents) = get(page, "Contents") else {
            return Ok(content); // an empty page
        };
        let parts = match self.at(contents) {
            Some(Value::List(parts)) => parts.as_slice(),
            _ => std::slice::from_ref(contents),
        };
        for part in parts {
            let Value::Object(id) = part else {
                bail!(DAMAGED);
            };
            let Some((Value::Dict(dict), Some(packed))) = self.objects.get(id) else {
                bail!(DAMAGED);
            };
            let filter = match get(dict, "Filter").and_then(|f| self.at(f)) {
                Some(Value::List(all)) if all.len() < 2 => all.first(),
                other => other,
            };
            let from = content.len();
            // One more than there is room for, to notice it.
            let limit = *room as u64 + 1;
            let read = match filter {
                None => packed.take(limit).read_to_end(&mut content),
                Some(Value::Name(b"FlateDecode")) => flate2::read::ZlibDecoder::new(*packed)
                    .take(limit)
                    .read_to_end(&mut content),
                Some(_) => bail!(
                    "The text of this PDF is packed in a way the app doesn't know. If the results are also there as a spreadsheet or CSV file, use that."
                ),
            };
            ensure!(read.is_ok(), DAMAGED);
            match room.checked_sub(content.len() - from) {
                Some(left) => *room = left,
                None => bail!("This PDF is too big to be a results list."),
            }
            content.push(b'\n');
        }
        Ok(content)
    }

    fn fonts(&self, resources: Option<&Value<'a>>) -> HashMap<&'a [u8], Rc<Font>> {
        let fonts = resources
            .and_then(|r| self.dict(r))
            .and_then(|r| get(r, "Font"))
            .and_then(|f| self.dict(f));
        fonts
            .into_iter()
            .flatten()
            .take(MAX_FONTS)
            .map(|(name, font)| (*name, Rc::new(self.font(font))))
            .collect()
    }

    fn font(&self, font: &Value<'a>) -> Font {
        let Some(dict) = self.dict(font) else {
            return Font::default();
        };
        let value = |name| get(dict, name).and_then(|v| self.at(v));
        let first = match value("FirstChar") {
            Some(Value::Number(n)) => *n as usize,
            _ => 0,
        };
        let widths = match value("Widths") {
            Some(Value::List(all)) => all
                .iter()
                .take(256)
                .map(|w| match self.at(w) {
                    Some(Value::Number(w)) => *w,
                    _ => 0.0,
                })
                .collect(),
            _ => Vec::new(),
        };
        Font {
            // Its codes are numbers of glyphs, not letters.
            hidden: value("Subtype") == Some(&Value::Name(b"Type0")),
            first,
            widths,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Font {
    hidden: bool,
    first: usize,
    /// In thousandths of the text size, from the character `first` on. Empty
    /// for the fonts every PDF program has.
    widths: Vec<f64>,
}

impl Font {
    pub fn width(&self, byte: u8) -> f64 {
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
        let byte = usize::from(byte);
        if self.widths.is_empty() {
            let width = byte.checked_sub(32).and_then(|i| TIMES.get(i));
            return f64::from(width.copied().unwrap_or(500));
        }
        let at = byte.checked_sub(self.first);
        at.and_then(|i| self.widths.get(i)).copied().unwrap_or(0.0)
    }
}

/// How a page's own places become places on the paper: x' = ax + cy + e,
/// y' = bx + dy + f.
#[derive(Debug, Clone, Copy)]
struct Matrix([f64; 6]);

impl Matrix {
    const SAME: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn moved(x: f64, y: f64) -> Self {
        Self([1.0, 0.0, 0.0, 1.0, x, y])
    }

    /// First this one, then `next`.
    fn then(self, next: Self) -> Self {
        let ([a, b, c, d, e, f], n) = (self.0, next.0);
        Self([
            a * n[0] + b * n[2],
            a * n[1] + b * n[3],
            c * n[0] + d * n[2],
            c * n[1] + d * n[3],
            e * n[0] + f * n[2] + n[4],
            e * n[1] + f * n[3] + n[5],
        ])
    }
}

/// Follows what draws a page and keeps the text.
struct Text<'a> {
    fonts: HashMap<&'a [u8], Rc<Font>>,
    pieces: Vec<Piece>,
    /// There was text in a font that cannot be read.
    hidden: bool,
    state: State,
    saved: Vec<State>,
    /// Where the next letter goes, and where the line began.
    pen: Matrix,
    line: Matrix,
}

/// What `q` puts aside and `Q` brings back.
#[derive(Clone)]
struct State {
    page: Matrix,
    font: Rc<Font>,
    size: f64,
    letter_space: f64,
    word_space: f64,
    stretch: f64,
    leading: f64,
}

impl<'a> Text<'a> {
    fn new(fonts: HashMap<&'a [u8], Rc<Font>>) -> Self {
        Self {
            fonts,
            pieces: Vec::new(),
            hidden: false,
            state: State {
                page: Matrix::SAME,
                font: Rc::default(),
                size: 0.0,
                letter_space: 0.0,
                word_space: 0.0,
                stretch: 1.0,
                leading: 0.0,
            },
            saved: Vec::new(),
            pen: Matrix::SAME,
            line: Matrix::SAME,
        }
    }

    fn read(&mut self, content: &[u8], room: usize) -> Result<()> {
        let mut reader = Reader::new(content);
        let mut values = Vec::new();
        while let Some(value) = reader.next(0) {
            let Value::Word(word) = value else {
                values.push(value);
                continue;
            };
            if word == b"ID" {
                // A small picture, between the words of the page.
                let rest = &content[reader.at..];
                let end = rest
                    .windows(4)
                    .position(|w| is_space(w[0]) && w[1..3] == *b"EI" && is_space(w[3]));
                reader.at += end.map_or(rest.len(), |e| e + 3);
            } else {
                self.draw(word, &values);
            }
            ensure!(
                self.pieces.len() <= room,
                "This PDF is too big to be a results list."
            );
            values.clear();
            reader.left = MAX_VALUES;
        }
        ensure!(reader.at >= content.len(), DAMAGED);
        Ok(())
    }

    /// Does what `word` says with the `values` before it.
    fn draw(&mut self, word: &[u8], values: &[Value]) {
        let n = |i: usize| match values.get(i) {
            Some(Value::Number(n)) => *n,
            _ => 0.0,
        };
        let matrix = || Matrix([n(0), n(1), n(2), n(3), n(4), n(5)]);
        match word {
            b"q" if self.saved.len() < MAX_SAVED => self.saved.push(self.state.clone()),
            b"Q" => {
                if let Some(state) = self.saved.pop() {
                    self.state = state;
                }
            }
            b"cm" => self.state.page = matrix().then(self.state.page),
            b"BT" => (self.pen, self.line) = (Matrix::SAME, Matrix::SAME),
            b"Tm" => (self.pen, self.line) = (matrix(), matrix()),
            b"Tf" => {
                if let Some(Value::Name(font)) = values.first() {
                    self.state.font = self.fonts.get(font).cloned().unwrap_or_default();
                }
                self.state.size = n(1);
            }
            b"Tc" => self.state.letter_space = n(0),
            b"Tw" => self.state.word_space = n(0),
            b"Tz" => self.state.stretch = n(0) / 100.0,
            b"TL" => self.state.leading = n(0),
            b"Td" => self.next_line(n(0), n(1)),
            b"TD" => {
                self.state.leading = -n(1);
                self.next_line(n(0), n(1));
            }
            b"T*" => self.next_line(0.0, -self.state.leading),
            b"Tj" => self.write(values),
            b"'" => {
                self.next_line(0.0, -self.state.leading);
                self.write(values);
            }
            b"\"" => {
                (self.state.word_space, self.state.letter_space) = (n(0), n(1));
                self.next_line(0.0, -self.state.leading);
                self.write(values.get(2..).unwrap_or_default());
            }
            b"TJ" => {
                if let Some(Value::List(parts)) = values.first() {
                    self.write(parts);
                }
            }
            _ => {}
        }
    }

    fn next_line(&mut self, x: f64, y: f64) {
        self.line = Matrix::moved(x, y).then(self.line);
        self.pen = self.line;
    }

    /// Texts, with numbers between them that move the pen back.
    fn write(&mut self, parts: &[Value]) {
        let font = Rc::clone(&self.state.font);
        for part in parts {
            let mut forward = 0.0;
            match part {
                Value::Number(back) => forward = -back / 1000.0 * self.state.size,
                Value::Text(bytes) if font.hidden => self.hidden |= !bytes.is_empty(),
                Value::Text(bytes) => {
                    for &b in bytes {
                        forward += font.width(b) / 1000.0 * self.state.size
                            + self.state.letter_space
                            + if b == b' ' {
                                self.state.word_space
                            } else {
                                0.0
                            };
                    }
                    let end = Matrix::moved(forward * self.state.stretch, 0.0);
                    self.keep(bytes, end.then(self.pen));
                }
                _ => {}
            }
            self.pen = Matrix::moved(forward * self.state.stretch, 0.0).then(self.pen);
        }
    }

    /// Text from the pen to `end`.
    fn keep(&mut self, bytes: &[u8], end: Matrix) {
        let (start, end) = (
            self.pen.then(self.state.page).0,
            end.then(self.state.page).0,
        );
        let text: String = bytes.iter().map(|&b| win_ansi(b)).collect();
        let size = (self.state.size * start[3]).abs();
        let level = start[1].abs() < 1e-3 * start[0].abs();
        let known = [start[4], end[4], start[5], size]
            .iter()
            .all(|n| n.is_finite());
        if level && known && size > 0.0 && !text.trim().is_empty() {
            self.pieces.push(Piece {
                left: start[4].min(end[4]),
                right: start[4].max(end[4]),
                y: start[5],
                size,
                text,
            });
        }
    }
}
