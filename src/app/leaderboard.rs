//! Run leaderboard: per-clip metadata, split times and speeds, sortable on
//! any column (numeric columns sort numerically, blanks last).

use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

use slint::{ComponentHandle, ModelRc, StandardListViewItem, VecModel};

use rfd::AsyncFileDialog;

use super::convert::{counted, path_commands, rgb};
use super::results_ui::{official_seconds, official_text};
use super::{Controller, row};
use crate::model::kinematics::{SplitTime, summarize_with};
use crate::model::perfect::{PerfectRun, perfect_run};
use crate::model::{BoatClass, ClipId, Discipline, GateKind, OfficialResult, Project, Pt};
use crate::overlay::layer_color;
use crate::{AppWindow, GraphSeries, LeaderboardBridge, ResultsBridge};

/// Column titles, in the order of `ui/leaderboard.slint`.
const TITLES: [&str; COLUMNS] = [
    "Paddler",
    "Clip",
    "Discipline",
    "Class",
    "Penalty",
    "Splits (s)",
    "Run (s)",
    "Total (s)",
    "Δ fastest",
    "Peak km/h",
    "Avg km/h",
    "Strokes/min",
    "Official (s)",
];

const COLUMNS: usize = 13;
const PENALTY: usize = 4;
const RUN: usize = 6;
/// Only shown when a run has an official time, and then beside the measured
/// one.
const OFFICIAL: usize = 12;

/// The columns to show, in order.
fn shown_columns(official: bool) -> Vec<usize> {
    let mut columns: Vec<usize> = (0..OFFICIAL).collect();
    if official {
        columns.insert(RUN + 1, OFFICIAL);
    }
    columns
}

fn any_official(p: &Project) -> bool {
    p.clips.iter().any(|c| c.run.official.is_some())
}

#[derive(Clone, Debug)]
enum Cell {
    Text(String),
    Num(Option<f64>, String),
}

impl Cell {
    fn display(&self) -> &str {
        match self {
            Cell::Text(s) | Cell::Num(_, s) => s,
        }
    }

    /// Which of two comes first. Blanks come last, either way round.
    fn cmp(&self, other: &Self, ascending: bool) -> Ordering {
        let turned = |o: Ordering| if ascending { o } else { o.reverse() };
        match (self, other) {
            (Cell::Num(a, _), Cell::Num(b, _)) => match (a, b) {
                (Some(a), Some(b)) => turned(a.total_cmp(b)),
                (a, b) => b.is_some().cmp(&a.is_some()),
            },
            _ => {
                let (a, b) = (
                    self.display().to_lowercase(),
                    other.display().to_lowercase(),
                );
                a.is_empty()
                    .cmp(&b.is_empty())
                    .then_with(|| turned(a.cmp(&b)))
            }
        }
    }
}

fn num(v: Option<f64>, fmt: impl Fn(f64) -> String) -> Cell {
    Cell::Num(v, v.map_or_else(|| "—".to_owned(), fmt))
}

fn official_cell(official: Option<&OfficialResult>, measured: Option<f64>) -> Cell {
    match official {
        Some(r) => Cell::Num(official_seconds(r), official_text(r, measured)),
        None => num(None, |_| String::new()),
    }
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let b = ui.global::<LeaderboardBridge>();
    on!(ctrl, b, on_sort_by, |c, col, ascending| {
        let columns = shown_columns(any_official(&c.state.borrow().project));
        let column = row(col).and_then(|i| columns.get(i).copied());
        c.state.borrow_mut().leaderboard_sort = (column.unwrap_or(0), ascending);
        c.refresh_leaderboard();
    });
    on!(ctrl, b, on_filters_changed, |c| c.refresh_leaderboard());
    on!(ctrl, b, on_export_csv, |c| c
        .spawn(|c| c.export_leaderboard_csv()));
    on!(ctrl, b, on_open_row, |c, r| {
        let id = row(r).and_then(|i| c.state.borrow().leaderboard_order.get(i).copied());
        if let Some(id) = id {
            c.select_clip_by_id(id);
            c.with_ui(|ui| ui.set_current_tab(0));
        }
    });
}

/// One leaderboard row: clip, table cells, split times by gate.
type Row = (ClipId, Vec<Cell>, Vec<SplitTime>);

/// Fills the "Δ fastest" column: seconds behind the fastest total among the
/// listed runs of the same discipline and class.
fn fill_gaps(rows: &mut [Row]) {
    let event = |r: &[Cell]| (r[2].display().to_owned(), r[3].display().to_owned());
    let total = |r: &[Cell]| {
        if let Cell::Num(v, _) = &r[7] {
            *v
        } else {
            None
        }
    };
    let mut fastest: HashMap<(String, String), f64> = HashMap::new();
    for (_, r, _) in rows.iter() {
        if let Some(t) = total(r) {
            fastest
                .entry(event(r))
                .and_modify(|f| *f = f.min(t))
                .or_insert(t);
        }
    }
    for (_, r, _) in rows {
        let delta = total(r).zip(fastest.get(&event(r))).map(|(t, f)| t - f);
        r[8] = num(delta, |d| {
            if d == 0.0 {
                "fastest".to_owned()
            } else {
                format!("+{d:.2}")
            }
        });
    }
}

/// Quotes a CSV field when needed.
fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

/// A name someone typed, for a CSV field. A spreadsheet takes a field that
/// starts with one of these signs for a formula and would run it; behind an
/// apostrophe it stays text.
fn csv_name(s: &str) -> String {
    if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{s}")
    } else {
        s.to_owned()
    }
}

/// The table as CSV: the fixed columns (with the combined splits column
/// replaced by one numeric column per gate, in course order).
fn leaderboard_csv(rows: &[Row], official: bool) -> String {
    let mut columns = shown_columns(official);
    columns.retain(|i| *i != 5);
    let mut gates: Vec<String> = Vec::new();
    for (_, _, splits) in rows {
        for sp in splits {
            if !gates.contains(&sp.gate) {
                gates.push(sp.gate.clone());
            }
        }
    }
    let mut header: Vec<String> = Vec::new();
    for &i in &columns {
        header.push(TITLES[i].to_owned());
        if i == OFFICIAL {
            header.push("Official - run (s)".to_owned());
        }
    }
    header.extend(gates.iter().map(|g| format!("{} (s)", csv_name(g))));
    let mut out = header
        .iter()
        .map(|h| csv_field(h))
        .collect::<Vec<_>>()
        .join(",")
        + "\r\n";
    for (_, cells, splits) in rows {
        let mut fields: Vec<String> = Vec::new();
        for &i in &columns {
            fields.push(match &cells[i] {
                // Paddler and clip.
                Cell::Text(name) if i < 2 => csv_name(name),
                // Which gates, and not just how much.
                c if i == PENALTY => c.display().to_owned(),
                Cell::Num(Some(v), _) => format!("{v:.3}"),
                Cell::Num(None, s) if s == "—" => String::new(),
                c => c.display().to_owned(),
            });
            if i == OFFICIAL {
                fields.push(match (&cells[OFFICIAL], &cells[RUN]) {
                    (Cell::Num(Some(o), _), Cell::Num(Some(run), _)) => format!("{:.3}", o - run),
                    _ => String::new(),
                });
            }
        }
        for g in &gates {
            fields.push(
                splits
                    .iter()
                    .find(|s| &s.gate == g)
                    .map_or_else(String::new, |s| format!("{:.3}", s.seconds)),
            );
        }
        out += &(fields
            .iter()
            .map(|f| csv_field(f))
            .collect::<Vec<_>>()
            .join(",")
            + "\r\n");
    }
    out
}

/// Curves `(points, colour index, label)`, gate labels, largest gap.
type GateGaps = (Vec<(Vec<(f64, f64)>, usize, String)>, Vec<String>, f64);

/// The gates of the run with a time at the most of them, the first such. A run
/// that lacks one must not hide it for all the others.
pub(super) fn gates_timed<'a>(runs: impl Iterator<Item = &'a Vec<SplitTime>>) -> Vec<&'a str> {
    let most = runs.reduce(|a, b| if b.len() > a.len() { b } else { a });
    let splits = most.into_iter().flatten();
    splits.map(|s| s.gate.as_str()).collect()
}

/// Seconds behind the best split at each gate, one curve per run in table
/// order. Gates are those of the first row with the most splits; runs on another
/// course are left out. Returns curves `(points, colour, label)` with x in
/// 0..1, and the gate labels (start first).
pub(super) fn gate_gap_curves(rows: &[(String, Vec<SplitTime>)]) -> GateGaps {
    let gates = gates_timed(rows.iter().map(|(_, s)| s));
    if gates.is_empty() {
        return (Vec::new(), Vec::new(), 0.0);
    }
    let best: Vec<Option<f64>> = gates
        .iter()
        .map(|g| {
            rows.iter()
                .filter_map(|(_, s)| s.iter().find(|x| x.gate == *g))
                .map(|x| x.seconds)
                .reduce(f64::min)
        })
        .collect();
    let n = gates.len() as f64;
    let mut max_gap = 0.0f64;
    let mut curves = Vec::new();
    for (i, (label, splits)) in rows.iter().enumerate() {
        // Same course: every split this run has is one of the chart's gates.
        if splits.is_empty() || !splits.iter().all(|s| gates.contains(&s.gate.as_str())) {
            continue;
        }
        let mut pts = vec![(0.0, 0.0)];
        for (k, g) in gates.iter().enumerate() {
            if let (Some(s), Some(b)) = (splits.iter().find(|x| x.gate == *g), best[k]) {
                let gap = s.seconds - b;
                max_gap = max_gap.max(gap);
                pts.push(((k + 1) as f64 / n, gap));
            }
        }
        if pts.len() > 1 {
            curves.push((pts, i, label.clone()));
        }
    }
    let mut labels = vec!["Start".to_owned()];
    labels.extend(gates.iter().map(|g| (*g).to_owned()));
    (curves, labels, max_gap)
}

/// The perfect run of one paddler on one course.
struct Perfect {
    paddler: String,
    discipline: Discipline,
    class: BoatClass,
    /// The clips it is from.
    clips: Vec<String>,
    /// Names of the gates after the start.
    gates: Vec<String>,
    run: PerfectRun,
}

impl Perfect {
    /// Where the time is to be gained, the most first.
    fn gains(&self) -> String {
        let mut legs: Vec<_> = self
            .run
            .legs
            .iter()
            .filter(|l| l.run != self.run.best.0)
            .collect();
        legs.sort_by(|a, b| b.gain.unwrap_or(0.0).total_cmp(&a.gain.unwrap_or(0.0)));
        let text: Vec<String> = legs
            .iter()
            .map(|l| {
                let from = l.from.map_or("Start", |g| self.gates[g].as_str());
                let gain = l.gain.map_or_else(String::new, |g| format!(" {g:.2} s"));
                format!(
                    "{from} → {}:{gain} (as in {})",
                    self.gates[l.to], self.clips[l.run]
                )
            })
            .collect();
        if text.is_empty() {
            "The best run was the fastest everywhere".to_owned()
        } else {
            text.join(" · ")
        }
    }

    fn cells(&self) -> [String; 8] {
        [
            self.paddler.clone(),
            self.discipline.label().to_owned(),
            self.class.label().to_owned(),
            self.clips.len().to_string(),
            format!("{:.2}", self.run.best.1),
            format!("{:.2}", self.run.seconds),
            format!("{:.2}", self.run.to_gain()),
            self.gains(),
        ]
    }
}

/// The perfect run of everyone with two or more finished runs of the same
/// discipline and class on the same course, among the clips `shown`.
fn perfect_runs(p: &Project, shown: &[ClipId]) -> Vec<Perfect> {
    type Same = (String, Discipline, BoatClass, Vec<String>);
    /// The clip's name and its time at every gate.
    type Run = (String, Vec<Option<f64>>);
    let mut groups: Vec<(Same, Vec<Run>)> = Vec::new();
    // In the project's order, whatever the table is sorted on.
    for clip in p.clips.iter().filter(|c| shown.contains(&c.id)) {
        let name = clip.run.paddler_name.trim();
        let (Some(src), setup) = (p.clip_source(clip), p.setup_for(clip)) else {
            continue;
        };
        let Some(start) = setup.start_gate().and_then(|g| clip.crossing(g.id)) else {
            continue;
        };
        let gates: Vec<_> = setup
            .gates
            .iter()
            .filter(|g| g.kind != GateKind::Start)
            .collect();
        let times: Vec<Option<f64>> = gates
            .iter()
            .map(|g| Some(src.fps.exact_seconds(clip.crossing(g.id)? - start)))
            .collect();
        let finished = gates.last().is_some_and(|g| g.kind == GateKind::Finish)
            && times.last().is_some_and(|t| t.is_some_and(|t| t > 0.0));
        if name.is_empty() || !finished {
            continue;
        }
        let same = (
            name.to_lowercase(),
            clip.run.discipline,
            clip.run.boat_class,
            gates.iter().map(|g| g.name.clone()).collect(),
        );
        let run = (clip.name.clone(), times);
        match groups.iter_mut().find(|(s, _)| *s == same) {
            Some((_, runs)) => runs.push(run),
            None => groups.push((same, vec![run])),
        }
    }
    let mut found: Vec<Perfect> = groups
        .into_iter()
        .filter(|(_, runs)| runs.len() > 1)
        .filter_map(|((name, discipline, class, gates), runs)| {
            let (clips, times): (Vec<_>, Vec<_>) = runs.into_iter().unzip();
            // As it was typed first.
            let paddler = p
                .clips
                .iter()
                .map(|c| c.run.paddler_name.trim())
                .find(|n| n.to_lowercase() == name)?
                .to_owned();
            Some(Perfect {
                paddler,
                discipline,
                class,
                clips,
                gates,
                run: perfect_run(&times)?,
            })
        })
        .collect();
    found.sort_by(|a, b| {
        let event = |p: &Perfect| (p.discipline.label(), p.class.label());
        event(a)
            .cmp(&event(b))
            .then(a.run.seconds.total_cmp(&b.run.seconds))
    });
    found
}

fn list_row(cells: impl IntoIterator<Item = String>) -> ModelRc<StandardListViewItem> {
    let items: Vec<StandardListViewItem> = cells
        .into_iter()
        .map(|c| StandardListViewItem::from(c.as_str()))
        .collect();
    ModelRc::new(VecModel::from(items))
}

impl Controller {
    async fn export_leaderboard_csv(self: Rc<Self>) {
        let rows = self.leaderboard_rows();
        if rows.is_empty() {
            self.set_status("No runs to export");
            return;
        }
        let Some(file) = AsyncFileDialog::new()
            .set_title("Export leaderboard")
            .add_filter("CSV (Excel, LibreOffice, Sheets)", &["csv"])
            .set_file_name("leaderboard.csv")
            .save_file()
            .await
        else {
            return;
        };
        let (path, unasked) = super::export_ui::with_ending(file.path(), "csv");
        if unasked && !self.may_replace(std::iter::once(path.as_path())).await {
            return;
        }
        // A byte-order mark lets Excel read names with accents as UTF-8.
        let (sources, official) = {
            let p = &self.state.borrow().project;
            (p.source_paths(), any_official(p))
        };
        let text = format!("\u{feff}{}", leaderboard_csv(&rows, official));
        match crate::export::target::write_file(&path, &sources, text) {
            Ok(written) => self.written("Leaderboard saved to", &written),
            Err(e) => self.set_error(format!("Could not save the leaderboard: {e:#}")),
        }
    }

    /// The leaderboard filters: group id, discipline, class, lower-case text.
    fn leaderboard_filter(&self) -> (Option<u64>, Option<Discipline>, Option<BoatClass>, String) {
        let Some(ui) = self.ui.upgrade() else {
            return (None, None, None, String::new());
        };
        let b = ui.global::<LeaderboardBridge>();
        let pick = |i: i32| usize::try_from(i - 1).ok();
        let group = pick(b.get_filter_group())
            .and_then(|i| self.state.borrow().project.groups.get(i).map(|g| g.id));
        let discipline =
            pick(b.get_filter_discipline()).and_then(|i| Discipline::ALL.get(i).copied());
        let class = pick(b.get_filter_class()).and_then(|i| BoatClass::ALL.get(i).copied());
        (
            group,
            discipline,
            class,
            b.get_filter_text().trim().to_lowercase(),
        )
    }

    /// Every run that passes the filters as table cells and splits, in the
    /// current sort order.
    fn leaderboard_rows(&self) -> Vec<Row> {
        let (group, discipline, class, text) = self.leaderboard_filter();
        let st = self.state.borrow();
        let p = &st.project;
        let mut rows: Vec<Row> = Vec::new();
        let in_group = |id: ClipId| {
            group.is_none_or(|g| {
                p.groups
                    .iter()
                    .any(|gr| gr.id == g && gr.clips.contains(&id))
            })
        };
        let shown = |clip: &&crate::model::ClipCut| {
            in_group(clip.id)
                && discipline.is_none_or(|d| clip.run.discipline == d)
                && class.is_none_or(|c| clip.run.boat_class == c)
                && (text.is_empty()
                    || clip.run.paddler_name.to_lowercase().contains(&text)
                    || clip.name.to_lowercase().contains(&text))
        };
        for clip in p.clips.iter().filter(shown) {
            let Some(src) = p.clip_source(clip) else {
                continue;
            };
            let setup = p.setup_for(clip);
            let (speeds, _) = super::telemetry_ui::run_speeds(p, clip);
            let s = summarize_with(clip, setup, src.fps, &speeds);
            let splits = s
                .splits
                .iter()
                .map(|sp| match sp.segment_mps {
                    Some(v) => format!("{} {:.2} ({:.1} km/h)", sp.gate, sp.seconds, v * 3.6),
                    None => format!("{} {:.2}", sp.gate, sp.seconds),
                })
                .collect::<Vec<_>>()
                .join(" · ");
            let penalty = clip.run.penalty_seconds();
            let split_list = s.splits.clone();
            rows.push((
                clip.id,
                vec![
                    Cell::Text(clip.run.paddler_name.clone()),
                    Cell::Text(clip.name.clone()),
                    Cell::Text(clip.run.discipline.label().to_owned()),
                    Cell::Text(clip.run.boat_class.label().to_owned()),
                    Cell::Num(Some(penalty), clip.run.penalty_label()),
                    Cell::Text(splits),
                    num(s.run_time, |t| format!("{t:.2}")),
                    num(s.total_time, |t| format!("{t:.2}")),
                    Cell::Num(None, String::new()), // Δ fastest: filled below
                    num(s.peak_mps.map(|v| v * 3.6), |v| format!("{v:.1}")),
                    num(s.avg_mps.map(|v| v * 3.6), |v| format!("{v:.1}")),
                    num(clip.mean_stroke_rate(src.fps), |v| format!("{v:.0}")),
                    official_cell(clip.run.official.as_ref(), s.run_time),
                ],
                split_list,
            ));
        }
        fill_gaps(&mut rows);

        let (col, asc) = st.leaderboard_sort;
        rows.sort_by(|a, b| a.1[col].cmp(&b.1[col], asc));
        rows
    }

    /// Works the table out again if it is on screen (opening its tab does too).
    pub(in crate::app) fn refresh_leaderboard(&self) {
        if self.current_tab() != super::compare::LEADERBOARD_TAB {
            return;
        }
        self.refresh_leaderboard_choices();
        let rows = self.leaderboard_rows();
        let official = any_official(&self.state.borrow().project);
        let columns = shown_columns(official);
        let (rows, order, summary, gaps) = {
            let timed = rows
                .iter()
                .filter(|(_, r, _)| matches!(r[7], Cell::Num(Some(_), _)))
                .count();
            let summary = format!(
                "{}, {timed} timed. Times need Start and Finish gate crossings; speeds need hull keyframes and a calibration, or distances between split gates. {} a row to open it in the Clip Editor.",
                counted(rows.len(), "run"),
                crate::sys::ctrl!("click")
            );
            let order: Vec<ClipId> = rows.iter().map(|(id, _, _)| *id).collect();
            let named: Vec<(String, Vec<SplitTime>)> = rows
                .iter()
                .map(|(_, cells, splits)| {
                    let name = if cells[0].display().is_empty() {
                        cells[1].display()
                    } else {
                        cells[0].display()
                    };
                    (name.to_owned(), splits.clone())
                })
                .collect();
            let gaps = gate_gap_curves(&named);
            let rows: Vec<ModelRc<StandardListViewItem>> = rows
                .into_iter()
                .map(|(_, cells, _)| {
                    list_row(columns.iter().map(|i| cells[*i].display().to_owned()))
                })
                .collect();
            (rows, order, summary, gaps)
        };
        let perfect: Vec<_> = perfect_runs(&self.state.borrow().project, &order)
            .iter()
            .map(|p| list_row(p.cells()))
            .collect();
        self.state.borrow_mut().leaderboard_order = order;
        let (curves, gates, max_gap) = gaps;
        let top = if max_gap > 0.0 { max_gap * 1.1 } else { 1.0 };
        let series: Vec<GraphSeries> = curves
            .iter()
            .map(|(pts, i, label)| {
                let pts: Vec<Pt> = pts
                    .iter()
                    .map(|&(x, y)| Pt::new(x as f32, (1.0 - y / top) as f32))
                    .collect();
                GraphSeries {
                    commands: path_commands(&pts, false).into(),
                    color: rgb(layer_color(*i)),
                    label: label.as_str().into(),
                }
            })
            .collect();
        let note = if gates.len() < 2 {
            "Needs split gates with crossings on at least one run"
        } else {
            ""
        };
        self.with_ui(|ui| {
            ui.global::<ResultsBridge>().set_any_official(official);
            let b = ui.global::<LeaderboardBridge>();
            b.set_rows(ModelRc::new(VecModel::from(rows)));
            b.set_summary(summary.into());
            b.set_gap_series(ModelRc::new(VecModel::from(series)));
            b.set_gap_gates(ModelRc::new(VecModel::from(
                gates
                    .into_iter()
                    .map(Into::into)
                    .collect::<Vec<slint::SharedString>>(),
            )));
            b.set_gap_max_label(format!("+{top:.2} s").into());
            b.set_gap_note(note.into());
            b.set_perfect_rows(ModelRc::new(VecModel::from(perfect)));
        });
    }
}

impl Controller {
    /// Filter drop-down lists; a group filter that no longer exists resets.
    fn refresh_leaderboard_choices(&self) {
        let groups: Vec<String> = self
            .state
            .borrow()
            .project
            .groups
            .iter()
            .map(|g| g.name.clone())
            .collect();
        self.with_ui(|ui| {
            let b = ui.global::<LeaderboardBridge>();
            let list = |first: &str, rest: Vec<String>| {
                let mut v: Vec<slint::SharedString> = vec![first.into()];
                v.extend(rest.into_iter().map(Into::into));
                ModelRc::new(VecModel::from(v))
            };
            if b.get_filter_group() > groups.len() as i32 {
                b.set_filter_group(0);
            }
            b.set_group_choices(list("All groups", groups));
            b.set_discipline_choices(list(
                "All disciplines",
                Discipline::labels()
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            ));
            b.set_class_choices(list(
                "All classes",
                BoatClass::labels().into_iter().map(str::to_owned).collect(),
            ));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(gate: &str, seconds: f64) -> SplitTime {
        SplitTime {
            gate: gate.to_owned(),
            seconds,
            segment_mps: None,
        }
    }

    #[test]
    fn csv_has_a_column_per_gate_and_quotes_commas() {
        let rows: Vec<Row> = vec![(
            ClipId(1),
            vec![
                Cell::Text("Smith, Jo".into()),
                Cell::Text("run 1".into()),
                Cell::Text("Slalom".into()),
                Cell::Text("K1".into()),
                Cell::Text("Clean".into()),
                Cell::Text("S1 4.20".into()),
                num(Some(9.5), |t| format!("{t:.2}")),
                num(Some(9.5), |t| format!("{t:.2}")),
                num(Some(0.0), |_| "fastest".into()),
                num(None, |v| format!("{v:.1}")),
                num(None, |v| format!("{v:.1}")),
                num(Some(88.0), |v| format!("{v:.0}")),
                num(None, |v| format!("{v:.2}")),
            ],
            vec![split("S1", 4.2), split("Finish", 9.5)],
        )];
        let csv = leaderboard_csv(&rows, false);
        let mut lines = csv.lines();
        assert_eq!(
            lines.next(),
            Some(
                "Paddler,Clip,Discipline,Class,Penalty,Run (s),Total (s),Δ fastest,Peak km/h,Avg km/h,Strokes/min,S1 (s),Finish (s)"
            )
        );
        assert_eq!(
            lines.next(),
            Some("\"Smith, Jo\",run 1,Slalom,K1,Clean,9.500,9.500,0.000,,,88.000,4.200,9.500")
        );
    }

    #[test]
    fn official_times_stand_beside_the_measured_ones() {
        use crate::model::{OfficialResult, OfficialStatus};
        assert_eq!(shown_columns(false).len(), COLUMNS - 1);
        assert_eq!(shown_columns(true)[RUN..RUN + 3], [RUN, OFFICIAL, 7]);
        let row = |official: Option<OfficialResult>| -> Row {
            let mut cells = vec![Cell::Text("x".into()); COLUMNS];
            cells[RUN] = num(Some(59.5), |t| format!("{t:.2}"));
            cells[OFFICIAL] = official_cell(official.as_ref(), Some(59.5));
            (ClipId(1), cells, Vec::new())
        };
        let result = |status, seconds| {
            Some(OfficialResult {
                status,
                seconds,
                ..OfficialResult::default()
            })
        };
        let rows = [
            row(result(OfficialStatus::Finished, Some(59.22))),
            row(result(OfficialStatus::DidNotFinish, None)),
            row(None),
        ];
        let shown: Vec<&str> = rows.iter().map(|r| r.1[OFFICIAL].display()).collect();
        assert_eq!(shown, ["59.22 (-0.28)", "DNF", "—"]);
        let csv = leaderboard_csv(&rows, true);
        let lines: Vec<&str> = csv.lines().collect();
        assert!(lines[0].contains(",Run (s),Official (s),Official - run (s),Total (s),"));
        for (line, cells) in [
            (lines[1], ",59.500,59.220,-0.280,x,"),
            (lines[2], ",59.500,DNF,,x,"),
            (lines[3], ",59.500,,,x,"),
        ] {
            assert!(line.contains(cells), "{line}");
        }
    }

    #[test]
    fn a_name_in_the_csv_is_never_a_formula() {
        let mut cells = vec![Cell::Text(String::new()); COLUMNS];
        cells[0] = Cell::Text("=HYPERLINK(\"http://x\", 1)".into());
        cells[1] = Cell::Text("@run - 1".into());
        cells[8] = num(Some(-0.5), |v| format!("{v:.2}"));
        let rows: Vec<Row> = vec![
            (ClipId(1), cells, vec![split("+1", 4.2), split("S-2", 9.5)]),
            (
                ClipId(2),
                vec![Cell::Text("Jo = 1".into()); COLUMNS],
                Vec::new(),
            ),
        ];
        let csv = leaderboard_csv(&rows, false);
        let lines: Vec<&str> = csv.lines().collect();
        assert!(lines[0].ends_with(",'+1 (s),S-2 (s)"), "{}", lines[0]);
        assert!(
            lines[1].starts_with("\"'=HYPERLINK(\"\"http://x\"\", 1)\",'@run - 1,"),
            "{}",
            lines[1]
        );
        assert!(lines[1].contains(",-0.500,"), "numbers stay numbers");
        assert!(lines[2].starts_with("Jo = 1,Jo = 1,"));
    }

    #[test]
    fn a_perfect_run_is_for_one_paddler_on_one_course() {
        use crate::model::{ClipCut, FrameRate, LineSeg, SourceId, SourceVideo, TriggerGate};
        let mut p = Project::new();
        let source = p.add_source(SourceVideo {
            id: SourceId(0),
            file_path: "/nowhere/a.mp4".into(),
            display_name: "a.mp4".into(),
            total_frames: 5000,
            fps: FrameRate::new(100, 1),
            width: 320,
            height: 180,
            rotation: 0,
            lens: None,
            relative_path: None,
        });
        let kinds = [GateKind::Start, GateKind::Split, GateKind::Finish];
        for (i, (name, kind)) in ["Start", "Bridge", "Finish"]
            .into_iter()
            .zip(kinds)
            .enumerate()
        {
            p.setup.gates.push(TriggerGate {
                id: i as u64 + 1,
                name: name.into(),
                kind,
                line: LineSeg::default(),
                distance_m: None,
            });
        }
        let mut add = |name: &str, clip: &str, class, marks: [u64; 3]| {
            let mut c = ClipCut::new(p.new_clip_id(), source);
            (c.name, c.out_frame) = (clip.into(), 4999);
            (c.run.paddler_name, c.run.boat_class) = (name.into(), class);
            for (gate, frame) in marks.into_iter().enumerate().filter(|(_, f)| *f > 0) {
                c.gate_frames.insert(gate as u64 + 1, frame);
            }
            p.clips.push(c);
        };
        let (k1, c1) = (BoatClass::K1, BoatClass::C1);
        add("Ann", "Run 1", k1, [100, 1100, 3100]);
        add(" ann ", "Run 2", k1, [200, 1300, 3150]);
        add("Ann", "In the C1", c1, [100, 900, 2000]);
        add("Ann", "No finish", k1, [100, 200, 0]);
        add("Bea", "Only one", k1, [100, 1000, 2900]);
        add("", "Nobody 1", k1, [100, 1000, 2900]);
        add("", "Nobody 2", k1, [100, 1000, 2900]);
        let all: Vec<ClipId> = p.clips.iter().map(|c| c.id).collect();
        let found = perfect_runs(&p, &all);
        assert_eq!(found.len(), 1);
        // 10.00 + 18.50 against 30.00 and 29.50.
        assert_eq!(
            found[0].cells(),
            [
                "Ann",
                "Slalom",
                "K1",
                "2",
                "29.50",
                "28.50",
                "1.00",
                "Start → Bridge: 1.00 s (as in Run 1)"
            ]
        );
        // The filters count.
        assert!(perfect_runs(&p, &all[1..]).is_empty());
    }

    #[test]
    fn gate_gaps_measure_from_the_best_split() {
        let rows = vec![
            (
                "A".to_owned(),
                vec![split("S1", 4.0), split("Finish", 10.0)],
            ),
            ("B".to_owned(), vec![split("S1", 4.5), split("Finish", 9.0)]),
            ("Other course".to_owned(), vec![split("X", 1.0)]),
        ];
        let (curves, labels, max) = gate_gap_curves(&rows);
        assert_eq!(labels, ["Start", "S1", "Finish"]);
        assert_eq!(curves.len(), 2);
        assert_eq!(curves[0].0, vec![(0.0, 0.0), (0.5, 0.0), (1.0, 1.0)]);
        assert_eq!(curves[1].0, vec![(0.0, 0.0), (0.5, 0.5), (1.0, 0.0)]);
        assert!((max - 1.0).abs() < 1e-9);
    }

    #[test]
    fn gaps_compare_like_with_like() {
        let run = |discipline: &str, class: &str, total: Option<f64>| -> Row {
            let mut cells = vec![Cell::Text(String::new()); COLUMNS];
            cells[2] = Cell::Text(discipline.into());
            cells[3] = Cell::Text(class.into());
            cells[7] = num(total, |t| format!("{t:.2}"));
            (ClipId(1), cells, Vec::new())
        };
        let mut rows = vec![
            run("Slalom", "K1", Some(92.0)),
            run("Slalom", "K1", Some(90.5)),
            run("Slalom", "C1", Some(99.0)),
            run("Wildwater Sprint", "K1", Some(60.0)),
            run("Slalom", "K1", None),
        ];
        fill_gaps(&mut rows);
        let shown: Vec<&str> = rows.iter().map(|r| r.1[8].display()).collect();
        assert_eq!(shown, ["+1.50", "fastest", "fastest", "fastest", "—"]);
    }

    #[test]
    fn blanks_come_last_and_penalties_by_their_seconds() {
        let sorted = |cells: &[Cell], ascending| {
            let mut cells = cells.to_vec();
            cells.sort_by(|a, b| a.cmp(b, ascending));
            let shown = cells.iter().map(|c| c.display().to_owned());
            shown.collect::<Vec<_>>().join(" ")
        };
        let speed = |v| num(v, |v| v.to_string());
        let speeds = [None, Some(9.5), Some(12.0)].map(speed);
        assert_eq!(sorted(&speeds, true), "9.5 12 —");
        assert_eq!(sorted(&speeds, false), "12 9.5 —");
        let names = ["", "ben", "Ana"].map(|n| Cell::Text(n.into()));
        assert_eq!(sorted(&names, true), "Ana ben ");
        assert_eq!(sorted(&names, false), "ben Ana ");
        let penalties = [(50.0, "G9+50"), (4.0, "G1+4"), (0.0, "Clean")];
        let penalties = penalties.map(|(s, t)| Cell::Num(Some(s), t.into()));
        assert_eq!(sorted(&penalties, false), "G9+50 G1+4 Clean");
    }

    #[test]
    fn a_run_without_a_time_at_a_gate_does_not_hide_the_others() {
        let run = |times: &[(&str, f64)]| {
            let splits = times.iter().map(|&(gate, seconds)| SplitTime {
                gate: gate.into(),
                seconds,
                segment_mps: None,
            });
            (String::new(), splits.collect::<Vec<_>>())
        };
        let rows = [
            run(&[("Finish", 60.0)]),
            run(&[("Gate 2", 30.0), ("Finish", 61.0)]),
            run(&[("Gate 2", 31.0), ("Finish", 62.0)]),
        ];
        let (curves, gates, most) = gate_gap_curves(&rows);
        assert_eq!(gates, ["Start", "Gate 2", "Finish"]);
        assert_eq!((curves.len(), most), (3, 2.0));
    }
}
