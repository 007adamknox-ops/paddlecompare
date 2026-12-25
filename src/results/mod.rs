//! Official results: reads the list a race's organisers publish, a PDF or a
//! spreadsheet saved as CSV, and finds the project's runs in it. What the list
//! says is taken as it is, also where it cannot be right.
//!
//! The list has the names of people who never asked to be in this app. It is
//! only held while its window is open; [`List::result`] is what stays with a
//! run.

use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use crate::model::{OfficialResult, OfficialStatus};

mod pair;
mod pdf;

pub use pair::{Mine, propose, words};

/// Endings of the files that may hold a results list.
pub const EXTENSIONS: &[&str] = &["pdf", "csv", "tsv", "txt"];

const MAX_FILE: u64 = 32 << 20;
const MAX_ENTRIES: usize = 20_000;
/// Runs a list can have times for.
const MAX_RUNS: usize = 9;
const MAX_CREW: usize = 8;
const MAX_COLUMNS: usize = 100;
/// Bytes of a cell that are kept.
const MAX_CELL: usize = 200;

/// A results list as it was read.
#[derive(Clone, Default, PartialEq)]
pub struct List {
    /// The race, as the list calls it.
    pub event: String,
    pub entries: Vec<Entry>,
}

/// One boat of a class.
#[derive(Clone, Default, PartialEq)]
pub struct Entry {
    pub class: String,
    pub place: Option<u32>,
    /// Everyone in the boat.
    pub names: Vec<String>,
    pub clubs: Vec<String>,
    /// The age group, where the list has a column for it.
    pub age: String,
    /// Seconds behind the winner of the class.
    pub behind: Option<f64>,
    pub runs: Vec<Run>,
}

#[derive(Clone, Default, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct Run {
    /// First or second run.
    pub number: u32,
    pub status: OfficialStatus,
    /// Start to finish, without penalties.
    pub seconds: Option<f64>,
    pub penalty: Option<f64>,
}

impl Entry {
    /// "Ann Example / Bea Sample".
    pub fn crew(&self) -> String {
        self.names.join(" / ")
    }

    fn started(&self) -> bool {
        self.runs
            .iter()
            .any(|r| r.status != OfficialStatus::DidNotStart)
    }
}

impl List {
    /// What a clip keeps of run `run` of boat `entry` (both by their place in
    /// the lists).
    pub fn result(&self, entry: usize, run: usize) -> Option<OfficialResult> {
        let e = self.entries.get(entry)?;
        let r = e.runs.get(run)?;
        let field = self
            .entries
            .iter()
            .filter(|o| o.class == e.class && o.started())
            .count();
        Some(OfficialResult {
            event: self.event.clone(),
            class: e.class.clone(),
            run: r.number,
            status: r.status,
            seconds: r.seconds,
            penalty_seconds: r.penalty,
            place: e.place,
            field: e.place.and(u32::try_from(field).ok()),
            behind: e.behind,
        })
    }
}

impl List {
    /// Where the run is that a clip got `result` from, if it is in this list.
    pub fn find(&self, result: &OfficialResult) -> Option<(usize, usize)> {
        if result.event != self.event {
            return None;
        }
        let same = |e: &Entry, r: &Run| {
            (&e.class, e.place, r.number) == (&result.class, result.place, result.run)
                && (r.status, r.seconds) == (result.status, result.seconds)
        };
        let boats = self.entries.iter().enumerate();
        boats
            .flat_map(|(i, e)| e.runs.iter().enumerate().map(move |(n, r)| (i, e, n, r)))
            .find(|(_, e, _, r)| same(e, r))
            .map(|(i, _, n, _)| (i, n))
    }
}

/// Reads the results list in the file at `path`.
pub fn read(path: &Path) -> Result<List> {
    let file = std::fs::File::open(path)?;
    let mut data = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= MAX_FILE,
        "This file is too big to be a results list."
    );
    let mut list = read_bytes(&data)?;
    if list.event.is_empty() {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        list.event = clean(&name);
    }
    Ok(list)
}

fn read_bytes(data: &[u8]) -> Result<List> {
    // Some programs put a few bytes before it.
    let start = &data[..data.len().min(1024)];
    let list = if start.windows(5).any(|w| w == b"%PDF-") {
        from_pdf(data)?
    } else if start.starts_with(b"PK\x03\x04") || start.starts_with(b"\xd0\xcf\x11\xe0") {
        bail!(
            "This is a spreadsheet file. Open it in Excel, LibreOffice or Google Sheets, save it as CSV and choose that file."
        );
    } else if start.contains(&0) {
        bail!("This is not a PDF or CSV file.");
    } else {
        from_csv(&text_of(data))?
    };
    ensure!(
        list.entries.iter().any(|e| !e.runs.is_empty()),
        "There are names in this list, but the app found no times with them. They need headings such as Time, Run 1 or Elapsed 1."
    );
    Ok(list)
}

/// UTF-8, or else what older spreadsheet programs write.
fn text_of(data: &[u8]) -> String {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    match std::str::from_utf8(data) {
        Ok(text) => text.to_owned(),
        Err(_) => data.iter().map(|&b| pdf::win_ansi(b)).collect(),
    }
}

/// `text` on one line and not endlessly long.
fn clean(text: &str) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        if out.len() + word.len() >= MAX_CELL {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out += word;
    }
    out
}

/// What a column of the list holds; the number is the run, from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Place,
    Name,
    /// First and last names in columns of their own.
    First,
    Last,
    Club,
    Class,
    Age,
    /// The time of day it began and ended: only looked at for "DNS".
    Start(usize),
    Finish(usize),
    Time(usize),
    Penalty(usize),
    /// The time with its penalties.
    Total(usize),
    Behind,
    Status,
    Other,
}

impl Column {
    /// Reads a heading; `true` if it says which run it is for.
    fn from_heading(text: &str) -> (Self, bool) {
        // "Elapsed 1", "Run2 Pen." and "1st run" in lower case, taken apart.
        let mut parts: Vec<String> = Vec::new();
        for word in words(text) {
            let mut last = None;
            for c in word.chars() {
                if last != Some(c.is_ascii_digit()) {
                    parts.push(String::new());
                }
                last = Some(c.is_ascii_digit());
                if let Some(part) = parts.last_mut() {
                    part.push(c);
                }
            }
        }
        let run = parts
            .iter()
            .find_map(|p| p.parse::<usize>().ok())
            .filter(|n| (1..=MAX_RUNS).contains(n));
        let has = |any: &[&str]| parts.iter().any(|p| any.contains(&p.as_str()));
        let n = run.map_or(0, |n| n - 1);
        // The first that fits: "Best run" and "Run penalty" are no run times.
        let column = if parts == ["run"]
            || has(&[
                "best", "points", "pts", "bib", "no", "nr", "number", "order", "id",
            ]) {
            Self::Other
        } else if has(&["behind", "diff", "difference", "gap"]) {
            Self::Behind
        } else if has(&["forename", "firstname", "given"]) || has(&["first"]) && has(&["name"]) {
            Self::First
        } else if has(&["surname", "lastname", "family"]) || has(&["last"]) && has(&["name"]) {
            Self::Last
        } else if has(&["age"]) {
            Self::Age
        } else if has(&["pos", "position", "place", "rank", "rk", "platz", "rang"]) {
            Self::Place
        } else if has(&["class", "category", "cat", "klasse", "division"]) {
            Self::Class
        } else if has(&["club", "team", "nation", "nat", "country", "verein"]) {
            Self::Club
        } else if has(&[
            "name",
            "names",
            "paddler",
            "paddlers",
            "athlete",
            "athletes",
            "competitor",
            "competitors",
            "crew",
        ]) {
            Self::Name
        } else if has(&["pen", "pens", "penalty", "penalties"]) {
            Self::Penalty(n)
        } else if has(&["total", "result", "final"]) {
            Self::Total(n)
        } else if has(&["start"]) {
            Self::Start(n)
        } else if has(&["finish"]) {
            Self::Finish(n)
        } else if has(&["time", "elapsed", "run", "zeit"]) {
            Self::Time(n)
        } else if has(&["status"]) {
            Self::Status
        } else {
            Self::Other
        };
        (column, run.is_some())
    }

    fn for_run(self, n: usize) -> Self {
        match self {
            Self::Start(_) => Self::Start(n),
            Self::Finish(_) => Self::Finish(n),
            Self::Time(_) => Self::Time(n),
            Self::Penalty(_) => Self::Penalty(n),
            Self::Total(_) => Self::Total(n),
            other => other,
        }
    }

    /// Reads a row of headings. `None` if it is another kind of row.
    fn from_headings<'t>(cells: impl IntoIterator<Item = &'t str>) -> Option<Vec<Self>> {
        let mut columns: Vec<Self> = Vec::new();
        for cell in cells {
            if columns.len() == MAX_COLUMNS {
                return None;
            }
            let (mut column, numbered) = Self::from_heading(cell);
            let repeated = |c: Self| c != Self::Other && columns.contains(&c);
            if repeated(column) && !numbered {
                // "Time, Penalty, Time, Penalty": the second is the next run.
                // Of others the first one counts, except for a crew's names.
                column = (1..MAX_RUNS)
                    .map(|n| column.for_run(n))
                    .find(|c| !repeated(*c))
                    .unwrap_or(match column {
                        Self::Name => Self::Name,
                        _ => Self::Other,
                    });
            }
            columns.push(column);
        }
        // One total for two runs is that of the better one, or of both.
        if columns.contains(&Self::Time(1)) && !columns.contains(&Self::Total(1)) {
            for column in &mut columns {
                if *column == Self::Total(0) {
                    *column = Self::Other;
                }
            }
        }
        let known = columns.iter().filter(|c| **c != Self::Other).count();
        let named = columns
            .iter()
            .any(|c| matches!(c, Self::Name | Self::First | Self::Last));
        (named && known >= 2).then_some(columns)
    }
}

/// Puts a list together, row by row.
#[derive(Default)]
struct Builder {
    columns: Vec<Column>,
    /// The headings as they are written: some lists have them again and again.
    headings: Vec<String>,
    list: List,
    /// The class of the heading last passed.
    class: String,
}

impl Builder {
    /// Begins the table. `above` is what stands over the headings: the title,
    /// and maybe the first class.
    fn begin(&mut self, columns: Vec<Column>, headings: Vec<String>, above: Vec<String>) {
        (self.columns, self.headings) = (columns, headings);
        let mut above: Vec<String> = above
            .iter()
            .map(|t| clean(t))
            .filter(|t| !t.is_empty())
            .collect();
        if let Some(class) = above.pop_if(|t| pair::is_class(t)) {
            self.class = class;
        }
        self.list.event = above.into_iter().next().unwrap_or_default();
    }

    /// A row of the table: columns by number, and what stands there.
    fn row(&mut self, cells: &[(usize, String)]) -> Result<()> {
        if cells.iter().map(|(_, text)| text).eq(&self.headings) {
            return Ok(());
        }
        let mut filled = cells
            .iter()
            .filter(|(_, text)| !text.trim().is_empty())
            .peekable();
        let at_the_left = filled.peek().is_some_and(|(i, _)| *i == 0);
        let cells: Vec<(Column, String)> = filled
            .filter_map(|(i, text)| Some((*self.columns.get(*i)?, clean(text))))
            .collect();
        let named = |c: Column| matches!(c, Column::Name | Column::First | Column::Last);
        // The heading of a class stands alone.
        if let [(column, text)] = cells.as_slice()
            && (at_the_left || !named(*column))
        {
            let page =
                ["page", "seite"].contains(&&*words(text).first().cloned().unwrap_or_default());
            if text.contains(char::is_alphabetic) && status(text).is_none() && !page {
                self.class.clone_from(text);
            }
            return Ok(());
        }
        let get = |column| cells.iter().find(|(c, _)| *c == column).map(|(_, t)| t);
        let mut names: Vec<String> = cells
            .iter()
            .filter(|(c, _)| *c == Column::Name)
            .flat_map(|(_, t)| t.split(['/', '&', '+']))
            .map(|n| n.trim().to_owned())
            .filter(|n| !n.is_empty())
            .take(MAX_CREW)
            .collect();
        let (first, last) = (get(Column::First), get(Column::Last));
        if names.is_empty() && (first.is_some() || last.is_some()) {
            let both: Vec<&str> = [first, last].into_iter().flatten().map(|s| &**s).collect();
            names.push(both.join(" "));
        }
        if names.is_empty() {
            return Ok(());
        }
        let clubs = || cells.iter().filter(|(c, _)| *c == Column::Club);
        // The others of a crew have rows of their own, with nothing but name
        // and club.
        let own_classes = self.columns.contains(&Column::Class);
        if cells.iter().all(|(c, _)| named(*c) || *c == Column::Club)
            && let Some(boat) = self.list.entries.last_mut()
            && (boat.class == self.class || own_classes)
            && !pair::is_single(&boat.class)
            && boat.names.len() < MAX_CREW
        {
            boat.names.append(&mut names);
            boat.clubs.extend(clubs().map(|(_, t)| t.clone()));
            return Ok(());
        }
        ensure!(
            self.list.entries.len() < MAX_ENTRIES,
            "This list is too long to be the results of a race."
        );
        let place = get(Column::Place);
        self.list.entries.push(Entry {
            class: get(Column::Class).unwrap_or(&self.class).clone(),
            place: place.and_then(|p| place_of(p)),
            names,
            clubs: clubs().map(|(_, t)| t.clone()).collect(),
            age: get(Column::Age).cloned().unwrap_or_default(),
            behind: get(Column::Behind).and_then(|b| time(b.trim_start_matches('+'))),
            runs: runs(&cells),
        });
        Ok(())
    }
}

/// The runs a row has a time or a word such as "DNF" for.
fn runs(cells: &[(Column, String)]) -> Vec<Run> {
    let mut runs: Vec<Run> = (0..MAX_RUNS)
        .filter_map(|n| {
            let get = |column| cells.iter().find(|(c, _)| *c == column).map(|(_, t)| &**t);
            let penalty = get(Column::Penalty(n)).and_then(time);
            let total = get(Column::Total(n)).and_then(time);
            let seconds = get(Column::Time(n))
                .and_then(time)
                // Not below zero, whatever stands there.
                .or(total.map(|t| (t - penalty.unwrap_or(0.0)).max(0.0)));
            let said = |column| get(column).and_then(status);
            let status = said(Column::Start(n))
                .or(said(Column::Finish(n)))
                .or(said(Column::Time(n)))
                // A total can be that of all runs.
                .or(said(Column::Total(n)).filter(|_| seconds.is_none()));
            (seconds.is_some() || status.is_some()).then(|| Run {
                number: n as u32 + 1,
                status: status.unwrap_or_default(),
                seconds,
                penalty,
            })
        })
        .collect();
    // "DNF" where the place would be is for a list with one run.
    let whole = cells
        .iter()
        .filter(|(c, _)| matches!(c, Column::Place | Column::Status | Column::Behind))
        .find_map(|(_, t)| status(t));
    if let Some(status) = whole {
        match runs.as_mut_slice() {
            [] => runs.push(Run {
                number: 1,
                status,
                ..Run::default()
            }),
            [only] => only.status = status,
            _ => {}
        }
    }
    runs
}

/// "3", "3." and "=3" are all third.
fn place_of(text: &str) -> Option<u32> {
    text.trim_matches(|c: char| !c.is_ascii_digit())
        .parse()
        .ok()
        .filter(|n| *n > 0)
}

fn status(text: &str) -> Option<OfficialStatus> {
    let letters: String = text
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_uppercase)
        .collect();
    match letters.as_str() {
        "DNS" | "DIDNOTSTART" => Some(OfficialStatus::DidNotStart),
        "DNF" | "DIDNOTFINISH" => Some(OfficialStatus::DidNotFinish),
        "DSQ" | "DQ" | "DISQ" | "DSQR" | "DISQUALIFIED" => Some(OfficialStatus::Disqualified),
        _ => None,
    }
}

/// Seconds of "59.22", "00:59.22", "1:02:03.4" or "59,22 s".
fn time(text: &str) -> Option<f64> {
    let text = text.trim().trim_end_matches(['s', 'S']).trim_end();
    let mut seconds = 0.0;
    let parts: Vec<&str> = text.split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    for (i, part) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        let digits = part.chars().filter(char::is_ascii_digit).count();
        let points = part.chars().filter(|c| matches!(c, '.' | ',')).count();
        if digits == 0
            || digits > 9
            || digits + points != part.chars().count()
            || points > usize::from(last)
        {
            return None;
        }
        seconds = seconds * 60.0 + part.replace(',', ".").parse::<f64>().ok()?;
    }
    // 60 + 11.21 is a little more than 71.21.
    Some((seconds * 1000.0).round() / 1000.0)
}

/// A heading on the page, from its left to its right end.
struct Heading {
    left: f64,
    right: f64,
}

impl Heading {
    /// How far text there is from standing under this heading: lists have it
    /// flush left, centred or flush right, and it can be wider.
    fn distance(&self, left: f64, right: f64) -> f64 {
        let (l, r) = (left - self.left, right - self.right);
        l.abs().min(r.abs()).min(((l + r) / 2.0).abs())
    }
}

fn from_pdf(data: &[u8]) -> Result<List> {
    let mut builder = Builder::default();
    let mut headings: Vec<Heading> = Vec::new();
    for pieces in pdf::pages(data)? {
        let lines = lines(pieces);
        // The headings stand on every page again; above them is the title.
        let found = lines.iter().enumerate().find_map(|(i, line)| {
            let cells = cells(line, &[]);
            let columns = Column::from_headings(cells.iter().map(|c| c.text.as_str()))?;
            Some((i, cells, columns))
        });
        let from = match found {
            Some((at, cells, columns)) => {
                let texts = cells.iter().map(|c| c.text.clone()).collect();
                if headings.is_empty() {
                    let above = lines[..at].iter().map(|line| {
                        let cells = self::cells(line, &[]).into_iter();
                        cells.map(|c| c.text).collect::<Vec<_>>().join(" ")
                    });
                    builder.begin(columns, texts, above.collect());
                } else {
                    (builder.columns, builder.headings) = (columns, texts);
                }
                headings = cells
                    .iter()
                    .map(|c| Heading {
                        left: c.left,
                        right: c.right,
                    })
                    .collect();
                at + 1
            }
            None => 0,
        };
        if headings.is_empty() {
            continue; // a page before the results
        }
        for line in &lines[from..] {
            let row: Vec<(usize, String)> = cells(line, &headings)
                .into_iter()
                .filter_map(|cell| {
                    let near = |h: &Heading| h.distance(cell.left, cell.right);
                    let column = (0..headings.len())
                        .min_by(|a, b| near(&headings[*a]).total_cmp(&near(&headings[*b])))?;
                    Some((column, cell.text))
                })
                .collect();
            builder.row(&row)?;
        }
    }
    ensure!(!headings.is_empty(), NO_TABLE);
    ensure!(!builder.list.entries.is_empty(), NO_NAMES);
    Ok(builder.list)
}

const NO_TABLE: &str = "The app found no table with results in this file. It needs a row of headings such as Pos, Name, Club and Time.";
const NO_NAMES: &str =
    "The app found the headings of a results list in this file, but no names under them.";

/// The text of a page line by line, from top to bottom and left to right.
fn lines(mut pieces: Vec<pdf::Piece>) -> Vec<Vec<pdf::Piece>> {
    pieces.sort_by(|a, b| b.y.total_cmp(&a.y));
    let mut lines: Vec<Vec<pdf::Piece>> = Vec::new();
    for piece in pieces {
        match lines.last_mut() {
            Some(line) if line[0].y - piece.y < 0.4 * piece.size.min(line[0].size) => {
                line.push(piece)
            }
            _ => lines.push(vec![piece]),
        }
    }
    for line in &mut lines {
        line.sort_by(|a, b| a.left.total_cmp(&b.left));
    }
    lines
}

/// Puts words and parts of words on a line together where there is no more
/// than a space between them, but never across the start of a column.
fn cells(line: &[pdf::Piece], headings: &[Heading]) -> Vec<pdf::Piece> {
    let mut cells: Vec<pdf::Piece> = Vec::new();
    for piece in line {
        let size = piece.size;
        let starts = |h: &Heading| (piece.left - h.left).abs() < 0.05 * size;
        let gap = cells.last().map(|c| piece.left - c.right);
        match (cells.last_mut(), gap) {
            (Some(cell), Some(gap))
                if (-0.3 * size..0.4 * size).contains(&gap) && !headings.iter().any(starts) =>
            {
                if gap > 0.12 * size {
                    cell.text.push(' ');
                }
                cell.text += &piece.text;
                cell.right = cell.right.max(piece.right);
            }
            _ => cells.push(piece.clone()),
        }
    }
    cells
}

fn from_csv(text: &str) -> Result<List> {
    // The headings tell which sign is between the cells.
    type Found = (usize, usize, Vec<Column>, Vec<String>, char);
    let mut best: Option<Found> = None;
    for sign in [',', ';', '\t'] {
        for (i, row) in Rows::new(text, sign).take(40).enumerate() {
            if let Some(columns) = Column::from_headings(row.iter().map(String::as_str)) {
                let known = columns.iter().filter(|c| **c != Column::Other).count();
                if best.as_ref().is_none_or(|(most, ..)| known > *most) {
                    best = Some((known, i, columns, row, sign));
                }
            }
        }
    }
    let (_, at, columns, headings, sign) = best.context(NO_TABLE)?;
    let mut rows = Rows::new(text, sign);
    let above = rows.by_ref().take(at).map(|row| row.join(" "));
    let mut builder = Builder::default();
    builder.begin(columns, headings, above.collect());
    for row in rows.skip(1) {
        let cells: Vec<(usize, String)> = row.into_iter().enumerate().collect();
        builder.row(&cells)?;
    }
    ensure!(!builder.list.entries.is_empty(), NO_NAMES);
    Ok(builder.list)
}

/// The rows of a CSV text. A cell in quotes can have the sign between cells
/// and line breaks in it, and quotes written twice.
struct Rows<'t> {
    rest: std::iter::Peekable<std::str::Chars<'t>>,
    sign: char,
}

impl<'t> Rows<'t> {
    fn new(text: &'t str, sign: char) -> Self {
        Self {
            rest: text.chars().peekable(),
            sign,
        }
    }
}

impl Iterator for Rows<'_> {
    type Item = Vec<String>;

    fn next(&mut self) -> Option<Vec<String>> {
        self.rest.peek()?;
        let mut row = vec![String::new()];
        let mut quoted = false;
        while let Some(c) = self.rest.next() {
            let cell = row.last_mut()?;
            match c {
                '"' if quoted && self.rest.peek() == Some(&'"') => {
                    self.rest.next();
                    cell.push('"');
                }
                '"' if quoted => quoted = false,
                '"' if cell.trim().is_empty() => {
                    cell.clear();
                    quoted = true;
                }
                c if quoted => cell.push(c),
                '\r' | '\n' => {
                    if c == '\r' && self.rest.peek() == Some(&'\n') {
                        self.rest.next();
                    }
                    break;
                }
                c if c == self.sign => {
                    if row.len() < MAX_COLUMNS {
                        row.push(String::new());
                    }
                }
                c => cell.push(c),
            }
        }
        Some(row)
    }
}

#[cfg(test)]
pub mod tests;
