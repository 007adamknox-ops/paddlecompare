//! The table of a results list: what its headings mean, and what the rows
//! below them say.

use std::collections::HashMap;

use anyhow::{Result, bail, ensure};

use super::classes::{self, Line};
use super::{Entry, List, Run, clean, words};
use crate::model::OfficialStatus;

const MAX_ENTRIES: usize = 20_000;
const MAX_ROWS: usize = 200_000;
/// Runs a list can have times for.
const MAX_RUNS: usize = 9;
const MAX_CREW: usize = 12;
pub(super) const MAX_COLUMNS: usize = 100;

const TOO_LONG: &str = "This list is too long to be the results of a race.";
const NOT_SAFE: &str = "The app could not read this list safely: its times and penalties do not add up to its totals. If the results are also there as a spreadsheet or CSV file, use that.";

/// What a column of the list holds; the number is the run, from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Column {
    Place,
    Name,
    /// First and last names in columns of their own.
    First,
    Last,
    Club,
    Nation,
    Class,
    /// What can be a class, an age group or the paddler's own division:
    /// "Category", "Cat", "Division", "Cls" or "Event".
    Group,
    Age,
    /// The time of day it began and ended: only looked at for "DNS".
    Start(usize),
    Finish(usize),
    Time(usize),
    Penalty(usize),
    /// The time with its penalties.
    Total(usize),
    /// Taken off the total.
    Handicap,
    Behind,
    Status,
    Other,
}

use Column::{
    Age, Behind, Class, Club, Finish, First, Group, Handicap, Last, Name, Nation, Other, Penalty,
    Place, Start, Status, Time, Total,
};

/// Words of headings and what they mean. The first line that fits counts:
/// "Best time" and "Split time" are not the time of a run.
const HEADINGS: &[(&[&str], Column)] = &[
    (
        &[
            "best",
            "fastest",
            "combined",
            "overall",
            "average",
            "avg",
            "split",
            "splits",
            "intermediate",
            "inter",
            "corrected",
            "adjusted",
            "back",
            "lead",
            "speed",
            "points",
            "pts",
            "bib",
            "no",
            "nr",
            "number",
            "order",
            "id",
            "gate",
            "gates",
            "note",
            "wertung",
            "mejor",
        ],
        Other,
    ),
    (
        &[
            "behind",
            "diff",
            "difference",
            "gap",
            "margin",
            "ruckstand",
            "abstand",
            "dif",
            "ecart",
        ],
        Behind,
    ),
    (&["handicap", "hcap"], Handicap),
    (&["age"], Age),
    (
        &[
            "pos", "posn", "position", "place", "rank", "rk", "platz", "rang", "rg", "clt",
        ],
        Place,
    ),
    (&["class", "klasse", "rennen", "categoria"], Class),
    (
        &[
            "category", "cat", "division", "div", "cls", "event", "boat", "craft",
        ],
        Group,
    ),
    (&["club", "sponsor", "team", "verein"], Club),
    (
        &[
            "nation", "nat", "country", "ctry", "noc", "land", "kurzel", "abk", "pais",
        ],
        Nation,
    ),
    (
        &[
            "pen",
            "pens",
            "penalty",
            "penalties",
            "straf",
            "strafsekunden",
            "str",
            "pena",
            "penal",
        ],
        Penalty(0),
    ),
    (
        &[
            "total",
            "tot",
            "result",
            "final",
            "gesamt",
            "gesamtzeit",
            "ges",
        ],
        Total(0),
    ),
    (&["start"], Start(0)),
    (&["finish"], Finish(0)),
    (
        &[
            "time", "elapsed", "raw", "run", "zeit", "fahrzeit", "tiempo", "chrono",
        ],
        Time(0),
    ),
    (&["status"], Status),
];

/// The heading over the names has no other words: a club can be called
/// "Upper Weir Paddlers".
const NAMES: &[&str] = &[
    "name",
    "names",
    "paddler",
    "paddlers",
    "athlete",
    "athletes",
    "competitor",
    "competitors",
    "crew",
    "nombre",
];
const FIRST: &[&str] = &["first", "forename", "firstname", "given"];
const LAST: &[&str] = &["last", "surname", "lastname", "family"];

struct Heading {
    column: Column,
    /// It says which run it is for.
    numbered: bool,
    /// The place within the class.
    in_class: bool,
}

impl Heading {
    fn read(text: &str) -> Self {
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
        let any = |of: &[&str]| parts.iter().any(|p| of.contains(&&**p));
        let mut letters = parts.iter().filter(|p| p.parse::<usize>().is_err());
        let is_name = letters
            .all(|p| [NAMES, FIRST, LAST].iter().any(|l| l.contains(&&**p)) || p == "and")
            && any(&[NAMES, FIRST, LAST].concat());
        // "2 run total" is that of both, and a "Run" alone tells nothing.
        let both = parts
            .windows(2)
            .any(|w| w[0].parse::<usize>().is_ok() && w[1].starts_with("run"));
        let column = if parts == ["run"] || both && any(&["total"]) {
            Other
        } else if is_name {
            match (any(FIRST), any(LAST)) {
                (true, false) if parts != ["first"] => First,
                (false, true) if parts != ["last"] => Last,
                (false, false) | (true, true) => Name,
                _ => Other,
            }
        } else {
            HEADINGS
                .iter()
                .find(|(of, _)| any(of))
                .map_or(Other, |(_, column)| *column)
        };
        Self {
            column: column.for_run(run.map_or(0, |n| n - 1)),
            numbered: run.is_some(),
            in_class: column == Place && any(&["class", "cat", "category"]),
        }
    }
}

impl Column {
    fn for_run(self, n: usize) -> Self {
        match self {
            Start(_) => Start(n),
            Finish(_) => Finish(n),
            Time(_) => Time(n),
            Penalty(_) => Penalty(n),
            Total(_) => Total(n),
            other => other,
        }
    }

    /// The run it is about, if it tells how that one ended.
    fn run(self) -> Option<usize> {
        match self {
            Time(n) | Total(n) | Finish(n) => Some(n),
            _ => None,
        }
    }

    fn is_name(self) -> bool {
        matches!(self, Name | First | Last)
    }

    /// Reads a row of headings. `None` if it is another kind of row.
    pub(super) fn from_headings<'t>(cells: impl IntoIterator<Item = &'t str>) -> Option<Vec<Self>> {
        let mut columns: Vec<Self> = Vec::new();
        let mut numbered = Vec::new();
        for cell in cells {
            if columns.len() == MAX_COLUMNS {
                return None;
            }
            let heading = Heading::read(cell);
            let mut column = heading.column;
            let repeated = |c: Self| c != Other && columns.contains(&c);
            if heading.in_class {
                for c in columns.iter_mut().filter(|c| **c == Place) {
                    *c = Other;
                }
            } else if repeated(column) && !heading.numbered && !matches!(column, Name | Group) {
                // "Time, Penalty, Time, Penalty": the second is the next run.
                // Of others the first one counts.
                column = (1..MAX_RUNS)
                    .map(|n| column.for_run(n))
                    .find(|c| !repeated(*c))
                    .unwrap_or(Other);
            }
            columns.push(column);
            numbered.push(heading.numbered);
        }
        let at = |columns: &[Self], c: Self| columns.iter().position(|x| *x == c);
        // One total behind two runs is that of the better one, or of both.
        if let (Some(second), None, Some(total)) = (
            at(&columns, Time(1)),
            at(&columns, Total(1)),
            at(&columns, Total(0)),
        ) && second < total
        {
            columns[total] = Other;
        }
        // "Time, Pen, Total, Time, Pen, Total, Time": the last is the best
        // total once more.
        for n in 1..MAX_RUNS {
            if let (Some(time), Some(total)) = (at(&columns, Time(n)), at(&columns, Total(n - 1)))
                && total < time
                && !numbered[time]
                && at(&columns, Total(n)).is_none()
                && at(&columns, Penalty(n)).is_none()
            {
                columns[time] = Other;
            }
        }
        // "Finish time" is all there is of a run without a start.
        if !columns
            .iter()
            .any(|c| matches!(c, Time(_) | Total(_) | Start(_)))
        {
            for column in &mut columns {
                if let Finish(n) = *column {
                    *column = Time(n);
                }
            }
        }
        let known = columns.iter().filter(|c| **c != Other).count();
        (columns.iter().any(|c| c.is_name()) && known >= 2).then_some(columns)
    }

    /// How much a row of headings tells: more than `MAX_COLUMNS` with times in
    /// it.
    pub(super) fn known(columns: &[Self]) -> usize {
        let known = columns.iter().filter(|c| **c != Other).count();
        if columns.iter().any(|c| matches!(c, Time(_) | Total(_))) {
            MAX_COLUMNS + known
        } else {
            known
        }
    }

    /// Whether `cells` begin another table further down in a list. Unlike
    /// [`from_headings`](Self::from_headings) this has to be sure.
    pub(super) fn from_later_headings(cells: &[&str]) -> Option<Vec<Self>> {
        if !cells.iter().any(|c| Heading::read(c).column.is_name())
            || cells.iter().any(|c| is_result(c))
        {
            return None;
        }
        Self::from_headings(cells.iter().copied()).filter(|c| Self::known(c) > MAX_COLUMNS)
    }

    /// Reads two rows of headings, with "Run 1" over "Time, Pen, Total".
    pub(super) fn from_two_rows(upper: &[String], lower: &[String]) -> Option<Vec<Self>> {
        let times = lower
            .iter()
            .filter(|t| matches!(Heading::read(t).column, Time(_) | Penalty(_) | Total(_)));
        if times.count() < 2 || lower.iter().any(|t| is_result(t)) {
            return None;
        }
        let mut over = "";
        let both: Vec<String> = (0..upper.len().max(lower.len()))
            .map(|i| {
                let text = |row: &'_ [String]| row.get(i).map_or("", |t| t.trim()).to_owned();
                let (above, below) = (text(upper), text(lower));
                if !above.is_empty() {
                    over = upper[i].trim();
                }
                if below.is_empty() {
                    above
                } else {
                    format!("{over} {below}")
                }
            })
            .collect();
        Self::from_headings(both.iter().map(String::as_str))
    }

    /// The columns of the lists that British slaloms hand in: only "Pos" has
    /// to stand over them, and the order is always the same.
    pub(super) fn british(own_division: bool) -> Vec<Self> {
        let mut columns = vec![Place, Other, Name, Group, Club];
        if own_division {
            columns.push(Group);
        }
        for n in 0..2 {
            columns.extend([Time(n), Penalty(n), Total(n)]);
        }
        columns.extend([Other, Other]);
        columns
    }

    /// Whether the numbers of a row can be under these headings: `None` if
    /// there are too few of them to tell.
    pub(super) fn add_up(columns: &[Self], row: &[String]) -> Option<bool> {
        let get = |column| {
            let i = columns.iter().position(|c| *c == column)?;
            time(row.get(i)?)
        };
        let (time, penalty, total) = (get(Time(0))?, get(Penalty(0))?, get(Total(0))?);
        Some((time + penalty - total).abs() < 0.051)
    }

    /// Whether a cell can be the heading over the names.
    pub(super) fn is_name_heading(text: &str) -> bool {
        Heading::read(text).column.is_name()
    }
}

/// What a cell for a time says.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Said {
    Nothing,
    Time(f64),
    Ended(OfficialStatus),
    /// The run did not count, or it cannot be read.
    NoTime,
}

pub(super) fn said(text: &str) -> Said {
    if !text.contains(char::is_alphanumeric) {
        return Said::Nothing;
    }
    if let Some(status) = status(text) {
        return Said::Ended(status);
    }
    match time(text) {
        Some(t) if !is_filler(text, t) => Said::Time(t),
        _ => Said::NoTime,
    }
}

/// "0.00", "999.99" and "99:99:99" stand where there is no time.
fn is_filler(text: &str, seconds: f64) -> bool {
    let nines = |s: &str| s.chars().filter(char::is_ascii_digit).all(|c| c == '9');
    seconds == 0.0
        || if text.contains(':') {
            nines(text)
        } else {
            seconds >= 999.0 && nines(&format!("{:.0}", seconds.trunc()))
        }
}

/// Something that stands in a row and never in a heading.
fn is_result(text: &str) -> bool {
    match said(text) {
        Said::Ended(_) => true,
        Said::Time(_) => text.contains(['.', ',', ':']),
        Said::Nothing | Said::NoTime => false,
    }
}

fn status(text: &str) -> Option<OfficialStatus> {
    let letters: String = text
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_uppercase)
        .take(20)
        .collect();
    match letters.as_str() {
        "DNS" | "DIDNOTSTART" | "NAS" => Some(OfficialStatus::DidNotStart),
        "DNF" | "DIDNOTFINISH" | "NIZ" | "RET" | "RTD" | "RETIRED" | "CAP" | "CAPSIZE"
        | "CAPSIZED" => Some(OfficialStatus::DidNotFinish),
        "DSQ" | "DQ" | "DISQ" | "DSQR" | "DQB" | "DISQUALIFIED" => {
            Some(OfficialStatus::Disqualified)
        }
        _ => None,
    }
}

/// Seconds of "59.22", "00:59.22", "1:02:03.4", "1'02.35" or "59,22 s".
pub(super) fn time(text: &str) -> Option<f64> {
    let text = text.trim().trim_end_matches(['s', 'S']).trim_end();
    let text = text.replace(['\'', '’'], ":");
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
    Some(rounded(seconds))
}

/// 60 + 11.21 is a little more than 71.21.
fn rounded(seconds: f64) -> f64 {
    (seconds * 1000.0).round() / 1000.0
}

/// "3", "3." and "=3" are all third.
pub(super) fn place_of(text: &str) -> Option<u32> {
    text.trim_matches(|c: char| !c.is_ascii_digit())
        .parse()
        .ok()
        .filter(|n| *n > 0)
}

/// What stands in a row, and under which heading.
pub(super) struct Cell {
    pub column: usize,
    pub text: String,
    /// It stands where the others of its column do: the rest of a long name
    /// or club, and not a line of its own across the table.
    pub under: bool,
}

/// The numbers of a run as they are written.
#[derive(Clone, Copy)]
struct Written {
    time: Option<f64>,
    penalty: Option<f64>,
    total: Option<f64>,
    handicap: f64,
    /// It is a time that the race counted.
    counts: bool,
    /// There is something about penalties that the app cannot read.
    unclear: bool,
}

/// How the three numbers of a run belong together.
#[derive(Clone, Copy, PartialEq)]
enum Reading {
    /// The time and its penalties are the total.
    Plain,
    /// The other way round: penalties are in the "time", not in the "total".
    Swapped,
    /// They are in both.
    InBoth,
}

impl Written {
    fn fits(&self, reading: Reading) -> bool {
        let (Some(time), Some(total)) = (self.time, self.total) else {
            return true;
        };
        let penalty = self.penalties().unwrap_or(0.0);
        let near = |a: f64, b: f64| (a - b).abs() < 0.051;
        match reading {
            Reading::Plain => {
                let sum = time + penalty;
                near(sum, total) || near(sum - self.handicap, total)
            }
            Reading::Swapped => near(total + penalty, time),
            Reading::InBoth => near(time, total),
        }
    }

    /// The time without penalties.
    fn seconds(&self, reading: Reading) -> Option<f64> {
        let penalty = self.penalty.unwrap_or(0.0);
        let without = |t: f64| (t - penalty).max(0.0);
        let seconds = match reading {
            Reading::Plain => self.time.or(self.total.map(|t| without(t + self.handicap))),
            Reading::Swapped => self.total.or(self.time.map(without)),
            Reading::InBoth => self.time.or(self.total).map(without),
        };
        let seconds = seconds.filter(|_| self.counts).map(rounded);
        seconds.filter(|s| *s > 0.0)
    }

    /// The penalties, also where only the total tells of them.
    fn penalties(&self) -> Option<f64> {
        self.penalty.or_else(|| {
            let more = rounded(self.total? - self.time?);
            (more >= 0.0 && more.fract() == 0.0 && self.counts).then_some(more)
        })
    }
}

/// Puts a list together, row by row.
#[derive(Default)]
pub(super) struct Builder {
    /// The headings of all tables, each only once, and which of them is the
    /// one now.
    tables: Vec<Vec<Column>>,
    table: usize,
    list: List,
    /// For every boat its table, and the numbers of its runs.
    written: Vec<(usize, Vec<Written>)>,
    rows: usize,
    /// The class of the heading last passed, without and with "Final".
    group: String,
    class: String,
    /// A line was passed that can be the heading of a class the app does not
    /// know. The next boats may be in another class then.
    unknown: bool,
    /// The last line passed that says something of a class.
    fresh: bool,
    /// What stands over the first table, which others can have again.
    titles: Vec<String>,
    /// How many people the last boat can have.
    seats: usize,
}

impl Builder {
    pub(super) fn has_begun(&self) -> bool {
        !self.tables.is_empty()
    }

    /// Begins the first table. `above` is what stands over it, cell by cell:
    /// the title, and maybe the first class.
    pub(super) fn begin(&mut self, columns: Vec<Column>, above: &[Vec<String>]) {
        let joined = |row: &Vec<String>| clean(&row.join(" "));
        for text in above.iter().flatten() {
            self.heading(text);
        }
        let mut other: Vec<String> = above
            .iter()
            .filter(|row| !row.iter().any(|t| classes::line(t) == Some(Line::Class)))
            .map(joined)
            .filter(|t| !t.is_empty())
            .collect();
        // "Results" is a worse name than "Weir Cup".
        let best = other.iter().min_by_key(|t| match classes::line(t) {
            None => 0,
            Some(Line::Plain) => 2,
            Some(_) => 1,
        });
        self.list.event = best.cloned().unwrap_or_default();
        other.truncate(40);
        self.titles = other;
        self.headings(columns);
    }

    /// The table goes on with these headings.
    pub(super) fn headings(&mut self, columns: Vec<Column>) {
        if self.fresh {
            self.unknown = false;
        }
        self.table = match self.tables.iter().position(|t| *t == columns) {
            Some(i) => i,
            None => {
                self.tables.push(columns);
                self.tables.len() - 1
            }
        };
    }

    /// What stands at the end of a page is no heading.
    pub(super) fn page_ends(&mut self) {
        (self.unknown, self.fresh) = (false, false);
    }

    /// A line that stands alone; `false` if it is not about a class.
    fn heading(&mut self, text: &str) -> bool {
        let text = clean(text);
        match classes::line(&text) {
            Some(Line::Class) => {
                self.group.clone_from(&text);
                self.class = text;
                (self.unknown, self.fresh) = (false, true);
            }
            Some(Line::Part) if !self.group.is_empty() => {
                self.class = format!("{} {text}", self.group);
            }
            Some(_) => {}
            None => return false,
        }
        true
    }

    /// Something else than a boat's row, which may be the heading of a class.
    fn between(&mut self, cells: &[(Column, String, bool)]) {
        let heading = cells.iter().find(|(c, t, _)| {
            !matches!(c, Class | Group | Age | Club | Nation)
                && classes::line(t) == Some(Line::Class)
        });
        if let Some((_, class, _)) = heading {
            self.heading(class);
            for (_, text, _) in cells {
                if classes::line(text) == Some(Line::Part) {
                    self.heading(text);
                }
            }
        } else if let [(_, text, _)] = cells
            && self.heading(text)
        {
            // "Final".
        } else if cells.iter().any(|(_, _, under)| !under)
            && cells
                .iter()
                .any(|(_, t, _)| t.contains(char::is_alphabetic))
            && !cells.iter().any(|(_, t, _)| is_result(t))
        {
            self.unknown = true;
        }
    }

    /// The class of a boat, and what tells how many are in it and what boat it
    /// is: the line above the table counts more than a column of its own.
    fn class_of(&self, cells: &[(Column, String, bool)]) -> (String, String) {
        let in_columns = |column: Column| {
            let cells = cells.iter().filter(move |(c, ..)| *c == column);
            cells.map(|(_, t, _)| t.as_str())
        };
        let boat = |t: &&str| classes::boat(t).is_some();
        let line = self.class.as_str();
        let own = in_columns(Class).find(boat);
        let group = in_columns(Group).find(boat);
        let (class, kind) = match (own, group) {
            (Some(own), _) => (own, own),
            _ if boat(&line) => (line, line),
            // "OFFICIALS" with "1K1M-27" beside the name.
            (_, Some(group)) if line.is_empty() => (group, group),
            (_, Some(group)) => (line, group),
            _ if !line.is_empty() => (line, line),
            _ => {
                let mut any = in_columns(Class).chain(in_columns(Group));
                let any = any.find(|t| !classes::is_age(t)).unwrap_or_default();
                (any, any)
            }
        };
        (class.to_owned(), kind.to_owned())
    }

    /// A row of the table.
    pub(super) fn row(&mut self, cells: Vec<Cell>) -> Result<()> {
        self.rows += 1;
        ensure!(self.rows <= MAX_ROWS, TOO_LONG);
        let columns = &self.tables[self.table];
        let own_class = columns.iter().any(|c| matches!(c, Class | Group));
        let cells: Vec<(Column, String, bool)> = cells
            .into_iter()
            .filter_map(|c| {
                let column = *columns.get(c.column)?;
                // The first column holds places or numbers: words there begin
                // something new.
                let under = c.under && (c.column > 0 || column.is_name());
                Some((column, clean(&c.text), under))
            })
            .filter(|(_, text, _)| !text.is_empty())
            .collect();
        if cells.is_empty() {
            return Ok(());
        }
        let whole = || cells.iter().map(|(_, t, _)| t.as_str());
        if !self.titles.is_empty() && self.titles.contains(&whole().collect::<Vec<_>>().join(" ")) {
            return Ok(());
        }
        let is_class = |t: &str| classes::line(t).is_some_and(|l| l != Line::Plain);
        let alone = cells.len() == 1;
        if !cells.iter().any(|(c, t, _)| c.is_name() && !is_class(t))
            || alone && self.heading(&cells[0].1)
        {
            self.between(&cells);
            return Ok(());
        }
        let (class, kind) = self.class_of(&cells);
        let get = |column| {
            let mut cells = cells.iter().filter(|(c, ..)| *c == column);
            cells.next().map(|(_, t, _)| t)
        };
        let seats = classes::seats(&kind);
        let mut names: Vec<String> = cells
            .iter()
            .filter(|(c, ..)| *c == Name)
            .map(|(_, t, _)| t.clone())
            .collect();
        if seats == 1 {
            // One name on two lines.
            names = vec![names.join(" ")];
        }
        let between = |t: &String| -> Vec<String> {
            let t = if seats > 1 {
                t.replace(" and ", "/")
            } else {
                t.clone()
            };
            t.split(['/', '&', '+'])
                .map(|n| n.trim().to_owned())
                .collect()
        };
        names = names.iter().flat_map(between).collect();
        names.retain(|n| !n.is_empty());
        names.truncate(MAX_CREW);
        let rest = [get(First), names.first().or(get(Last))];
        if names.len() < 2 && rest[0].is_some() || names.is_empty() {
            let rest: Vec<&str> = rest.into_iter().flatten().map(|t| &**t).collect();
            names = vec![rest.join(" ")];
        }
        if names[0].is_empty() {
            return Ok(());
        }
        let mut clubs: Vec<String> = cells
            .iter()
            .filter(|(c, ..)| *c == Club)
            .map(|(_, t, _)| t.clone())
            .collect();
        if clubs.is_empty() {
            clubs.extend(get(Nation).cloned());
        }
        // The others of a crew have rows of their own, with nothing but name
        // and club.
        let only_name = cells
            .iter()
            .all(|(c, ..)| c.is_name() || matches!(c, Club | Nation));
        if only_name
            && let Some(boat) = self.list.entries.last_mut()
            && !self.unknown
            && (boat.class == class || own_class)
            && boat.names.len() + names.len() <= self.seats
        {
            boat.names.append(&mut names);
            boat.clubs.append(&mut clubs);
            return Ok(());
        }
        if self.unknown {
            // It is safer to know no class than a wrong one.
            self.unknown = false;
            self.group.clear();
            self.class.clear();
        }
        let (class, kind) = self.class_of(&cells);
        self.fresh = false;
        ensure!(self.list.entries.len() < MAX_ENTRIES, TOO_LONG);
        self.seats = classes::seats(&kind);
        let (runs, written) = self.runs(&cells);
        let age = get(Age).or(get(Group).filter(|g| classes::is_age(g)));
        self.list.entries.push(Entry {
            boat: classes::boat(&kind),
            place: get(Place).and_then(|p| place_of(p)),
            ranked: None,
            names,
            clubs,
            age: age.cloned().unwrap_or_default(),
            behind: get(Behind).and_then(|b| time(b.trim_start_matches('+'))),
            class,
            runs,
        });
        self.written.push((self.table, written));
        // A name alone can also be the heading of a class.
        self.unknown = alone && !self.class.is_empty();
        Ok(())
    }

    /// The runs a row has a time or a word such as "DNF" for.
    fn runs(&self, cells: &[(Column, String, bool)]) -> (Vec<Run>, Vec<Written>) {
        let get = |column| {
            let mut cells = cells.iter().filter(|(c, ..)| *c == column);
            cells.next().map(|(_, t, _)| t.as_str())
        };
        let number = |s| match s {
            Said::Time(t) => Some(t),
            _ => None,
        };
        let handicap = get(Handicap).and_then(time).unwrap_or(0.0);
        let mut runs: Vec<(Run, Written)> = (0..MAX_RUNS)
            .filter_map(|n| {
                // Two texts in the place of one number: it is not known which.
                let twice = |column| cells.iter().filter(|(c, ..)| *c == column).count() > 1;
                let said = |column| match get(column).map_or(Said::Nothing, said) {
                    Said::Time(_) if twice(column) => Said::NoTime,
                    said => said,
                };
                let (time, total) = (said(Time(n)), said(Total(n)));
                let penalty = get(Penalty(n))
                    .filter(|_| !twice(Penalty(n)))
                    .and_then(self::time);
                let unclear = penalty.is_none()
                    && get(Penalty(n))
                        .is_some_and(|t| matches!(self::said(t), Said::Time(_) | Said::NoTime));
                let ended = [Start(n), Finish(n), Time(n), Total(n), Penalty(n)]
                    .into_iter()
                    .find_map(|c| match said(c) {
                        Said::Ended(status) => Some(status),
                        _ => None,
                    });
                let there = [time, total].iter().any(|s| *s != Said::Nothing) || ended.is_some();
                there.then(|| {
                    let run = Run {
                        number: n as u32 + 1,
                        status: ended.unwrap_or_default(),
                        ..Run::default()
                    };
                    let counts =
                        ![time, total].contains(&Said::NoTime) && penalty.is_none_or(|p| p < 900.0);
                    let written = Written {
                        time: number(time),
                        total: number(total),
                        penalty: penalty.filter(|p| *p < 900.0),
                        handicap,
                        counts,
                        unclear,
                    };
                    (run, written)
                })
            })
            .collect();
        // "DNF" where the place would be is for a list with one run, or for
        // all of them.
        let whole = cells
            .iter()
            .filter(|(c, ..)| matches!(c, Place | Status | Behind))
            .find_map(|(_, t, _)| status(t));
        if let Some(status) = whole {
            let columns = self.tables[self.table].iter();
            let last = columns.filter_map(|c| c.run()).max().unwrap_or(0);
            if runs.is_empty() {
                runs.extend((0..=last).map(|n| {
                    let run = Run {
                        number: n as u32 + 1,
                        status,
                        ..Run::default()
                    };
                    let written = Written {
                        time: None,
                        penalty: None,
                        total: None,
                        handicap,
                        counts: false,
                        unclear: false,
                    };
                    (run, written)
                }));
            } else if last == 0 {
                runs[0].0.status = status;
            }
        }
        runs.into_iter().unzip()
    }

    /// The whole list, once all rows are read.
    pub(super) fn list(mut self) -> Result<List> {
        for table in 0..self.tables.len() {
            let reading = self.reading(table)?;
            let extra = self.is_best(table);
            let boats = self.list.entries.iter_mut().zip(&self.written);
            for (boat, (_, written)) in boats.filter(|(_, (t, _))| *t == table) {
                for (run, written) in boat.runs.iter_mut().zip(written) {
                    run.seconds = written.seconds(reading);
                    run.penalty = written.penalties();
                    run.odd = written.unclear || !written.fits(reading);
                }
                boat.runs.retain(|r| Some(r.number) != extra);
            }
        }
        self.rank();
        Ok(self.list)
    }

    fn numbers(&self, table: usize) -> impl Iterator<Item = &Written> {
        let rows = self.written.iter().filter(move |(t, _)| *t == table);
        rows.flat_map(|(_, runs)| runs).filter(|w| w.counts)
    }

    /// How time, penalties and total of a table belong together.
    fn reading(&self, table: usize) -> Result<Reading> {
        // Only runs with penalties tell.
        let telling = || {
            self.numbers(table).filter(|w| {
                w.time.is_some() && w.total.is_some() && w.penalty.is_some_and(|p| p > 0.0)
            })
        };
        let all = telling().count();
        for reading in [Reading::Plain, Reading::Swapped, Reading::InBoth] {
            if telling().filter(|w| w.fits(reading)).count() * 2 > all || all == 0 {
                return Ok(reading);
            }
        }
        bail!(NOT_SAFE)
    }

    /// The last "run" of a table with three or more, if it is only the better
    /// one of the others again, or both added up.
    fn is_best(&self, table: usize) -> Option<u32> {
        let last = self.tables[table].iter().filter_map(|c| c.run()).max()?;
        if last < 2 {
            return None;
        }
        let boats = self.list.entries.iter().zip(&self.written);
        let mut sure = false;
        for (boat, (_, written)) in boats.filter(|(_, (t, _))| *t == table) {
            let (mut others, mut best) = (Vec::new(), None);
            for (run, w) in boat.runs.iter().zip(written) {
                let time = w.total.or(w.time).filter(|_| w.counts);
                if run.number as usize == last + 1 {
                    best = time;
                } else {
                    others.extend(time.filter(|_| run.status == OfficialStatus::Finished));
                }
            }
            let (Some(best), Some(least)) = (best, others.iter().copied().reduce(f64::min)) else {
                continue;
            };
            if (best - least).abs() > 0.011 && (best - others.iter().sum::<f64>()).abs() > 0.051 {
                return None;
            }
            sure = true;
        }
        sure.then_some(last as u32 + 1)
    }

    /// Works out who has a place in the class: a list can have one order for
    /// all classes together, and then the numbers are no places in a class.
    fn rank(&mut self) {
        let mut classes: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, boat) in self.list.entries.iter().enumerate() {
            classes.entry(&boat.class).or_default().push(i);
        }
        let mut ranked = Vec::new();
        for boats in classes.into_values() {
            let all: Vec<(usize, u32)> = boats
                .iter()
                .filter_map(|i| Some((*i, self.list.entries[*i].place?)))
                .collect();
            // Some programs give any place to those without a time.
            let has_time = |i: usize| {
                let runs = &self.list.entries[i].runs;
                runs.iter().any(|r| r.seconds.is_some())
            };
            let timed = all.iter().copied().filter(|(i, _)| has_time(*i)).collect();
            let in_order = |places: &Vec<(usize, u32)>| {
                let mut places: Vec<u32> = places.iter().map(|(_, p)| *p).collect();
                places.sort_unstable();
                places
                    .iter()
                    .enumerate()
                    .all(|(i, p)| *p as usize == i + 1 || i > 0 && *p == places[i - 1])
            };
            let started = boats.iter().filter(|i| self.list.entries[**i].started());
            let of = started.count() as u32;
            if let Some(places) = [all, timed].into_iter().find(in_order) {
                ranked.extend(places.into_iter().map(|(i, place)| (i, (place, of))));
            }
        }
        for (i, place) in ranked {
            // Somebody who did not start can have one too.
            self.list.entries[i].ranked = (place.0 <= place.1).then_some(place);
        }
    }
}
