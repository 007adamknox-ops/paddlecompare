//! Results lists as a PDF shows them: which pieces of text are a row, and
//! under which heading they stand.

use std::ops::RangeInclusive;

use anyhow::{Result, ensure};

use super::classes::{self, Line};
use super::pdf::Piece;
use super::table::{Builder, Cell, Column, MAX_COLUMNS, Said, said};
use super::{List, NO_NAMES, NO_TABLE};

/// Lines closer than this many letter heights are one row: a cell can have two
/// lines, and the others stand between them.
const ONE_ROW: f64 = 0.9;

/// The headings of a table on a page.
struct Table {
    /// The rows they are in: "Run 1" can stand over "Time".
    rows: RangeInclusive<usize>,
    columns: Vec<Column>,
    headings: Vec<Piece>,
}

pub(super) fn read(pages: Vec<Vec<Piece>>) -> Result<List> {
    let mut builder = Builder::default();
    let mut headings: Vec<Piece> = Vec::new();
    // A table without times is better than none, to say what is wrong.
    let all: Vec<Vec<Row>> = pages.into_iter().map(|p| rows(lines(p))).collect();
    let mut tables: Vec<Vec<Table>> = all.iter().map(|rows| tables(rows)).collect();
    if tables.iter().flatten().any(Table::has_times) {
        for page in &mut tables {
            page.retain(Table::has_times);
        }
    }
    for (rows, tables) in all.iter().zip(tables) {
        let mut from = 0;
        for table in tables {
            let (first, last) = (*table.rows.start(), *table.rows.end());
            if builder.has_begun() {
                add(&mut builder, &rows[from..first], &headings)?;
                builder.headings(table.columns);
            } else {
                let above: Vec<Vec<String>> = rows[..first]
                    .iter()
                    .map(|r| r.cells(&[]).flatten().map(|c| c.text).collect())
                    .collect();
                builder.begin(table.columns, &above);
            }
            headings = table.headings;
            from = last + 1;
        }
        if builder.has_begun() {
            add(&mut builder, &rows[from..], &headings)?;
            builder.page_ends();
        }
    }
    ensure!(builder.has_begun(), NO_TABLE);
    let list = builder.list()?;
    ensure!(!list.entries.is_empty(), NO_NAMES);
    Ok(list)
}

/// Lines that belong together, from top to bottom.
struct Row(Vec<Vec<Piece>>);

impl Row {
    fn cells<'a>(&'a self, headings: &'a [Piece]) -> impl Iterator<Item = Vec<Piece>> + 'a {
        self.0.iter().map(|line| {
            // One text alone is no row of the table.
            let whole = cells(line, &[]);
            if whole.len() == 1 {
                whole
            } else {
                cells(line, headings)
            }
        })
    }

    fn last_line(&self) -> &Piece {
        &self.0[self.0.len() - 1][0]
    }
}

impl Table {
    fn has_times(&self) -> bool {
        Column::known(&self.columns) > MAX_COLUMNS
    }
}

/// The text of a page line by line, from top to bottom and left to right.
fn lines(mut pieces: Vec<Piece>) -> Vec<Vec<Piece>> {
    pieces.sort_by(|a, b| b.y.total_cmp(&a.y));
    let mut lines: Vec<Vec<Piece>> = Vec::new();
    for piece in pieces {
        match lines.last_mut() {
            Some(line) if line[0].y - piece.y < 0.4 * piece.size.min(line[0].size) => {
                line.push(piece);
            }
            _ => lines.push(vec![piece]),
        }
    }
    for line in &mut lines {
        line.sort_by(|a, b| a.left.total_cmp(&b.left));
    }
    lines
}

/// How far below `a` the line of `b` is, in letter heights.
fn gap(a: &Piece, b: &Piece) -> f64 {
    (a.y - b.y) / a.size.min(b.size)
}

fn rows(lines: Vec<Vec<Piece>>) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    for line in lines {
        match rows.last_mut() {
            Some(row) if gap(row.last_line(), &line[0]) < ONE_ROW => row.0.push(line),
            _ => rows.push(Row(vec![line])),
        }
    }
    rows
}

/// Puts words and parts of words on a line together where there is no more
/// than a space between them, but never across the start of the next column:
/// a long text can run into it.
fn cells(line: &[Piece], headings: &[Piece]) -> Vec<Piece> {
    let mut cells: Vec<Piece> = Vec::new();
    for piece in line {
        let size = piece.size;
        if let Some(cell) = cells.last_mut() {
            let gap = piece.left - cell.right;
            let next_column = |h: &Piece| {
                let before = |g: &Piece| g.left < h.left && overlap(cell, g) > 0.0;
                (piece.left - h.left).abs() < 0.05 * size && headings.iter().any(before)
            };
            if (-0.3 * size..0.4 * size).contains(&gap)
                && (piece.follows && gap.abs() < 0.12 * size || !headings.iter().any(next_column))
            {
                if gap > 0.12 * size {
                    cell.text.push(' ');
                }
                cell.text += &piece.text;
                cell.right = cell.right.max(piece.right);
                continue;
            }
        }
        cells.push(piece.clone());
    }
    cells
}

/// How much of the narrower one stands above or below the other.
fn overlap(a: &Piece, b: &Piece) -> f64 {
    let shared = a.right.min(b.right) - a.left.max(b.left);
    shared / (a.right - a.left).min(b.right - b.left).max(1e-6)
}

/// Puts what stands under each other together: "Bib" and "No.".
fn stacked(rows: &[Row]) -> Option<Vec<Piece>> {
    let mut all: Vec<Piece> = Vec::new();
    for cell in rows.iter().flat_map(|r| r.cells(&[])).flatten() {
        let over = |a: &Piece| overlap(a, &cell);
        let best = all
            .iter()
            .enumerate()
            .max_by(|a, b| over(a.1).total_cmp(&over(b.1)))
            .filter(|(_, a)| over(a) > 0.3)
            .map(|(i, _)| i);
        match best.and_then(|i| all.get_mut(i)) {
            Some(upper) => {
                upper.text = format!("{} {}", upper.text, cell.text);
                upper.left = upper.left.min(cell.left);
                upper.right = upper.right.max(cell.right);
            }
            None => all.push(cell),
        }
        if all.len() > MAX_COLUMNS {
            return None;
        }
    }
    all.sort_by(|a, b| a.left.total_cmp(&b.left));
    Some(all)
}

/// Whether a row can have headings: nothing in it is a number, a time, or the
/// name of a class.
fn can_be_headings(row: &Row) -> bool {
    row.0.iter().map(Vec::len).sum::<usize>() < 1000
        && row.cells(&[]).flatten().all(|c| {
            !matches!(said(&c.text), Said::Time(_) | Said::Ended(_))
                && classes::line(&c.text) != Some(Line::Class)
        })
}

/// All tables of a page.
fn tables(rows: &[Row]) -> Vec<Table> {
    let mut tables: Vec<Table> = Vec::new();
    for at in 0..rows.len() {
        let named = |r: &Row| {
            let cells = r.0.iter().flat_map(|l| cells(l, &[]));
            cells.into_iter().any(|c| Column::is_name_heading(&c.text))
        };
        let taken = tables.last().is_some_and(|t| t.rows.contains(&at));
        if taken || !can_be_headings(&rows[at]) || !named(&rows[at]) {
            continue;
        }
        // The rows above and below can be part of them.
        let near = |a: usize, b: usize| {
            b < rows.len()
                && gap(rows[a].last_line(), &rows[b].0[0][0]) < 1.8
                && can_be_headings(&rows[a])
                && can_be_headings(&rows[b])
        };
        let free = tables.last().is_none_or(|t| *t.rows.end() + 1 < at);
        let above = at > 0 && free && near(at - 1, at);
        let below = near(at, at + 1);
        let mut best: Option<(usize, Table)> = None;
        for (up, down) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            if up > usize::from(above) || down > usize::from(below) {
                continue;
            }
            let part = at - up..=at + down;
            let Some(headings) = stacked(&rows[part.clone()]) else {
                continue;
            };
            let Some(columns) = Column::from_headings(headings.iter().map(|h| h.text.as_str()))
            else {
                continue;
            };
            let known = Column::known(&columns);
            if best.as_ref().is_none_or(|(most, _)| known > *most) {
                let table = Table {
                    rows: part,
                    columns,
                    headings,
                };
                best = Some((known, table));
            }
        }
        tables.extend(best.map(|(_, t)| t));
    }
    tables
}

/// Left end, right end and middle.
fn places(p: &Piece) -> [f64; 3] {
    [p.left, p.right, (p.left + p.right) / 2.0]
}

/// How far a cell is from standing where others of a column do: lists have
/// them flush left, centred or flush right.
fn distance(cell: &Piece, column: &[f64; 3]) -> f64 {
    let ends = places(cell).into_iter().zip(column);
    ends.map(|(a, b)| (a - b).abs()).fold(f64::MAX, f64::min)
}

/// Finds the heading for every cell of a line. `columns` is where the cells of
/// each stand.
fn assign(line: &[Piece], headings: &[Piece], columns: &[[f64; 3]]) -> Vec<usize> {
    // Directly under a heading there is no doubt.
    let mut found: Vec<Option<usize>> = line
        .iter()
        .map(|cell| {
            let under = (0..headings.len()).filter(|h| overlap(cell, &headings[*h]) > 0.0);
            let far = |h: usize| distance(cell, &places(&headings[h]));
            let shared = |h: usize| {
                let heading = &headings[h];
                cell.right.min(heading.right) - cell.left.max(heading.left)
            };
            let under: Vec<usize> = under.collect();
            let nearest = under
                .iter()
                .copied()
                .min_by(|a, b| far(*a).total_cmp(&far(*b)))?;
            if far(nearest) < 0.15 * cell.size {
                return Some(nearest);
            }
            under
                .into_iter()
                .max_by(|a, b| shared(*a).total_cmp(&shared(*b)))
        })
        .collect();
    // The others are between those, in a column that is free.
    for i in 0..line.len() {
        if found[i].is_some() {
            continue;
        }
        let from = found[..i].iter().flatten().max().copied();
        let to = found[i..].iter().flatten().min().copied();
        let far = |h: &usize| distance(&line[i], &columns[*h]);
        let nearest =
            |all: &mut dyn Iterator<Item = usize>| all.min_by(|a, b| far(a).total_cmp(&far(b)));
        let free = from.map_or(0, |f| f + 1)..to.unwrap_or(headings.len());
        found[i] = nearest(&mut free.into_iter()).or_else(|| nearest(&mut (0..headings.len())));
    }
    found.into_iter().flatten().collect()
}

fn middle(mut all: Vec<f64>) -> Option<f64> {
    all.sort_by(f64::total_cmp);
    all.get(all.len() / 2).copied()
}

/// Hands rows of the table on, cell by cell.
fn add(builder: &mut Builder, rows: &[Row], headings: &[Piece]) -> Result<()> {
    let rows: Vec<Vec<Vec<Piece>>> = rows.iter().map(|r| r.cells(headings).collect()).collect();
    // Names can be flush left under a heading in the middle. Where the cells of
    // a column stand is seen from those that are without doubt.
    let mut columns: Vec<[f64; 3]> = headings.iter().map(places).collect();
    for _ in 0..2 {
        let mut seen = vec![[const { Vec::new() }; 3]; headings.len()];
        for line in rows.iter().flatten().filter(|l| l.len() > 1) {
            for (cell, column) in line.iter().zip(assign(line, headings, &columns)) {
                for (all, place) in seen[column].iter_mut().zip(places(cell)) {
                    all.push(place);
                }
            }
        }
        for (column, seen) in columns.iter_mut().zip(seen) {
            for (place, all) in column.iter_mut().zip(seen) {
                *place = middle(all).unwrap_or(*place);
            }
        }
    }
    for row in rows {
        let mut out = Vec::new();
        for line in row {
            let found = assign(&line, headings, &columns);
            for (cell, column) in line.into_iter().zip(found) {
                out.push(Cell {
                    column,
                    under: distance(&cell, &columns[column]) < 0.3 * cell.size,
                    text: cell.text,
                });
            }
        }
        builder.row(out)?;
    }
    Ok(())
}
