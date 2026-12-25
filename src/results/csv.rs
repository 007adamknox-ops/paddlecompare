//! Results lists as spreadsheets save them: text with a sign between the
//! cells.

use anyhow::{Context, Result, ensure};

use super::table::{Builder, Cell, Column, MAX_COLUMNS};
use super::{List, NO_NAMES, NO_TABLE, words};

/// Rows in which the headings of the first table are looked for.
const TOP: usize = 40;

pub(super) fn read(text: &str) -> Result<List> {
    // The headings tell which sign is between the cells.
    let mut best: Option<(usize, usize, char, Vec<Column>)> = None;
    for sign in [',', ';', '\t'] {
        let mut found: Option<(usize, usize, char, Vec<Column>)> = None;
        for (at, row) in Rows::new(text, sign).take(TOP).enumerate() {
            let columns = Column::from_headings(row.iter().map(String::as_str)).or_else(|| {
                begins_with_pos(&row)
                    .then(|| british(text, sign, at))
                    .flatten()
            });
            let Some(columns) = columns else { continue };
            let known = Column::known(&columns);
            // The first table with times in it, or else the best without.
            if found
                .as_ref()
                .is_none_or(|(most, ..)| *most <= MAX_COLUMNS && known > *most)
            {
                found = Some((known, at, sign, columns));
            }
        }
        if let Some(found) = found
            && best.as_ref().is_none_or(|(most, ..)| found.0 > *most)
        {
            best = Some(found);
        }
    }
    let (known, at, sign, mut columns) = best.context(NO_TABLE)?;
    let mut rows = Rows::new(text, sign);
    let above: Vec<Vec<String>> = rows.by_ref().take(at).collect();
    let headings = rows.next().unwrap_or_default();
    let mut rows = rows.peekable();
    if let Some(both) = rows
        .peek()
        .and_then(|below| Column::from_two_rows(&headings, below))
        && Column::known(&both) > known
    {
        columns = both;
        rows.next();
    }
    let mut builder = Builder::default();
    builder.begin(columns, &above);
    while let Some(row) = rows.next() {
        let cells: Vec<&str> = row.iter().map(String::as_str).collect();
        if let Some(columns) = Column::from_later_headings(&cells) {
            let both = rows
                .peek()
                .and_then(|below| Column::from_two_rows(&row, below))
                .filter(|both| Column::known(both) > Column::known(&columns));
            if both.is_some() {
                rows.next();
            }
            builder.headings(both.unwrap_or(columns));
        } else if !begins_with_pos(&row) {
            let cells = row.into_iter().enumerate().map(|(column, text)| Cell {
                column,
                text,
                under: true,
            });
            builder.row(cells.collect())?;
        }
    }
    let list = builder.list()?;
    ensure!(!list.entries.is_empty(), NO_NAMES);
    Ok(list)
}

/// The headings of a British slalom, of which only this one has to be there.
fn begins_with_pos(row: &[String]) -> bool {
    row.first().is_some_and(|t| words(t) == ["pos"])
}

/// The columns of a British slalom, if the numbers below row `at` are in them.
fn british(text: &str, sign: char, at: usize) -> Option<Vec<Column>> {
    let rows: Vec<_> = Rows::new(text, sign).skip(at + 1).take(200).collect();
    [true, false]
        .map(Column::british)
        .into_iter()
        .find(|columns| {
            let told = rows.iter().filter_map(|r| Column::add_up(columns, r));
            let (fit, not): (Vec<bool>, Vec<bool>) = told.partition(|fits| *fits);
            fit.len() > not.len()
        })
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
