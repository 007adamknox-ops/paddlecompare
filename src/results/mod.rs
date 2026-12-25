//! Official results: reads the list a race's organisers publish, a PDF or a
//! spreadsheet saved as CSV, and finds the project's runs in it. What the list
//! says is taken as it is, also where it cannot be right.
//!
//! The list has the names of people who never asked to be in this app. It is
//! only held while its window is open; [`List::result`] is what stays with a
//! run.

use std::io::Read;
use std::path::Path;

use anyhow::{Result, bail, ensure};

use crate::model::{BoatClass, OfficialResult, OfficialStatus};

mod classes;
mod csv;
mod font;
mod page;
mod pair;
mod pdf;
mod table;

pub use pair::{Doubt, Kept, Mine, propose, words};

/// Endings of the files that may hold a results list.
pub const EXTENSIONS: &[&str] = &["pdf", "csv", "tsv", "txt"];

const MAX_FILE: u64 = 32 << 20;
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
    /// `None` if the list does not tell.
    pub boat: Option<BoatClass>,
    /// As it is written, and as place in the class of how many. The list can
    /// have one order for all classes.
    pub place: Option<u32>,
    pub ranked: Option<(u32, u32)>,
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
    /// Start to finish, without penalties. A finished run without a time did
    /// not count, or the app cannot read its time.
    pub seconds: Option<f64>,
    pub penalty: Option<f64>,
    /// Its time and penalties do not add up to its total.
    pub odd: bool,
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
        Some(OfficialResult {
            event: self.event.clone(),
            class: e.class.clone(),
            run: r.number,
            status: r.status,
            seconds: r.seconds,
            penalty_seconds: r.penalty,
            place: e.ranked.map(|r| r.0),
            field: e.ranked.map(|r| r.1),
            behind: e.behind.filter(|_| e.ranked.is_some()),
        })
    }

    /// Where the run is that the clip of paddler `name` got `result` from.
    pub fn find(&self, result: &OfficialResult, name: &str) -> Kept {
        pair::kept(self, result, name)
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
    let utf16 = data.starts_with(b"\xff\xfe") || data.starts_with(b"\xfe\xff");
    let list = if start.windows(5).any(|w| w == b"%PDF-") {
        page::read(pdf::pages(data)?)?
    } else if start.starts_with(b"PK\x03\x04") || start.starts_with(b"\xd0\xcf\x11\xe0") {
        bail!(
            "This is a spreadsheet file. Open it in Excel, LibreOffice or Google Sheets, save it as CSV and choose that file."
        );
    } else if start.contains(&0) && !utf16 {
        bail!("This is not a PDF or CSV file.");
    } else {
        csv::read(&text_of(data))?
    };
    ensure!(
        list.entries.iter().any(|e| !e.runs.is_empty()),
        "There are names in this list, but the app found no times with them. They need headings such as Time, Run 1 or Elapsed 1."
    );
    Ok(list)
}

/// UTF-8, the UTF-16 of Excel's "Unicode text", or else what older spreadsheet
/// programs write.
fn text_of(data: &[u8]) -> String {
    let wide = |two: fn([u8; 2]) -> u16| {
        let units = data[2..].as_chunks().0.iter().map(|b| two(*b));
        char::decode_utf16(units)
            .map(|c| c.unwrap_or('?'))
            .collect()
    };
    if data.starts_with(b"\xff\xfe") {
        return wide(u16::from_le_bytes);
    }
    if data.starts_with(b"\xfe\xff") {
        return wide(u16::from_be_bytes);
    }
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    match std::str::from_utf8(data) {
        Ok(text) => text.to_owned(),
        Err(_) => data.iter().map(|&b| font::win_ansi(b)).collect(),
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

const NO_TABLE: &str = "The app found no table with results in this file. It needs a row of headings such as Pos, Name, Club and Time.";
const NO_NAMES: &str =
    "The app found the headings of a results list in this file, but no names under them.";

#[cfg(test)]
pub mod tests;
