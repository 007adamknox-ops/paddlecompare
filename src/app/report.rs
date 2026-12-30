//! PDF coaching report. Page 1: the current comparison frame, a results
//! table, gate-by-gate splits against the fastest run, a time bar chart and
//! the coach's notes. Page 2 (when there is data for it): boat speed over
//! the run, time lost at each gate, and stroke rates. Then the notes written
//! at moments of the runs.

use std::rc::Rc;

use rfd::AsyncFileDialog;
use slint::ComponentHandle;

use super::convert::project_name;
use super::jobs::Job;
use super::{Controller, format_seconds};
use crate::export::pdf::{A4, Image, Page, save_document, text_width};
use crate::model::kinematics::{RunSummary, summarize_with};
use crate::model::{ClipCut, Project};
use crate::overlay::layer_color;
use crate::{AppWindow, CompareBridge};

const INK: [u8; 3] = [20, 22, 28];
const MUTED: [u8; 3] = [110, 116, 128];
const RULE: [u8; 3] = [210, 214, 220];
const ACCENT: [u8; 3] = [40, 110, 220];
const MARGIN: f32 = 40.0;

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    on!(ctrl, ui.global::<CompareBridge>(), on_export_report, |c| c
        .spawn(Controller::export_report));
}

struct Run<'a> {
    clip: &'a ClipCut,
    summary: RunSummary,
    color: [u8; 3],
}

/// Runs to report, fastest first: the comparison layers (in layer colours),
/// or every clip, in the colours the leaderboard gives them.
fn runs(p: &Project) -> Vec<Run<'_>> {
    let clips: Vec<(&ClipCut, [u8; 3])> = if p.comparison.is_empty() {
        // Coloured once they are in order.
        p.clips.iter().map(|c| (c, ACCENT)).collect()
    } else {
        p.comparison
            .iter()
            .enumerate()
            .filter_map(|(i, l)| Some((p.clip(l.clip_id)?, p.layer_rgb(i))))
            .collect()
    };
    let mut runs: Vec<Run> = clips
        .into_iter()
        .filter_map(|(clip, color)| {
            let src = p.clip_source(clip)?;
            let setup = p.setup_for(clip);
            let (speeds, _) = super::telemetry_ui::run_speeds(p, clip);
            Some(Run {
                clip,
                summary: summarize_with(clip, setup, src.fps, &speeds),
                color,
            })
        })
        .collect();
    runs.sort_by(|a, b| {
        let key = |r: &Run| r.summary.total_time.unwrap_or(f64::INFINITY);
        key(a).total_cmp(&key(b))
    });
    if p.comparison.is_empty() {
        for (i, r) in runs.iter_mut().enumerate() {
            r.color = layer_color(i);
        }
    }
    runs
}

fn who(c: &ClipCut) -> &str {
    if c.run.paddler_name.is_empty() {
        &c.name
    } else {
        &c.run.paddler_name
    }
}

fn secs(v: Option<f64>) -> String {
    v.map_or_else(|| "—".to_owned(), |t| format!("{t:.2}"))
}

/// Civil date (UTC) for a Unix timestamp.
fn date(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    // Howard Hinnant's days-to-civil algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// One line per run on a chart: points, colour, label.
type ChartLine = (Vec<(f64, f64)>, [u8; 3], String);

/// Line chart in a box at `(x, y)` (bottom-left) of `w × h` points. Points
/// are in data units; `x_range` / `y_range` map them to the box.
fn chart(
    page: &mut Page,
    rect: (f32, f32, f32, f32),
    lines: &[ChartLine],
    x_range: (f64, f64),
    y_range: (f64, f64),
    labels: (&str, &str),
) {
    let (x, y, w, h) = rect;
    page.line((x, y), (x + w, y), 0.6, MUTED);
    page.line((x, y), (x, y + h), 0.6, MUTED);
    for k in 1..=4 {
        let gy = y + h * k as f32 / 4.0;
        page.line((x, gy), (x + w, gy), 0.3, RULE);
        let v = y_range.0 + (y_range.1 - y_range.0) * f64::from(k) / 4.0;
        let text = format!("{v:.1}");
        page.text(
            x - 4.0 - text_width(&text, 7.0),
            gy - 2.5,
            7.0,
            false,
            MUTED,
            &text,
        );
    }
    page.text(x, y + h + 6.0, 7.5, true, MUTED, labels.1);
    let xl = labels.0;
    page.text(x + w - text_width(xl, 7.5), y - 11.0, 7.5, false, MUTED, xl);
    let sx = |v: f64| x + ((v - x_range.0) / (x_range.1 - x_range.0).max(1e-9)) as f32 * w;
    let sy = |v: f64| {
        y + (((v - y_range.0) / (y_range.1 - y_range.0).max(1e-9)) as f32).clamp(0.0, 1.0) * h
    };
    for (pts, color, _) in lines {
        let path: Vec<(f32, f32)> = pts.iter().map(|&(a, b)| (sx(a), sy(b))).collect();
        page.polyline(&path, 1.4, *color);
    }
    // Legend along the top right.
    let mut lx = x + w;
    for (_, color, label) in lines.iter().rev().take(8) {
        let tw = text_width(label, 7.0).min(80.0);
        lx -= tw + 16.0;
        page.rect(lx, y + h + 6.0, 8.0, 3.0, *color);
        page.text_fit(lx + 11.0, y + h + 4.5, (7.0, false, INK), label, 80.0);
    }
}

/// Page 2: speed curves, time lost per gate and stroke rates. `None` when
/// no run has any of them.
fn analysis_page(p: &Project, runs: &[Run]) -> Option<Page> {
    let mut page = Page::default();
    let (pw, ph) = A4;
    let width = pw - 2.0 * MARGIN;
    let mut y = ph - MARGIN - 18.0;
    page.text(
        MARGIN,
        y,
        14.0,
        true,
        INK,
        "Speed, time lost and stroke rate",
    );
    y -= 10.0;
    page.line((MARGIN, y), (pw - MARGIN, y), 1.0, ACCENT);
    y -= 30.0;
    let mut any = false;

    // Boat speed against time from the start gate (or sync).
    let speed_lines: Vec<ChartLine> = runs
        .iter()
        .filter_map(|r| {
            let (speeds, gps) = super::telemetry_ui::run_speeds(p, r.clip);
            let src = p.clip_source(r.clip)?;
            let setup = p.setup_for(r.clip);
            // Shift so 0 is the start-gate crossing when there is one.
            let start = setup
                .start_gate()
                .and_then(|g| r.clip.gate_frames.get(&g.id))
                .map_or(0.0, |&f| {
                    src.fps
                        .frame_to_seconds(f as i64 - r.clip.sync_frame as i64)
                });
            let pts: Vec<(f64, f64)> = speeds.iter().map(|s| (s.t - start, s.mps * 3.6)).collect();
            let label = if gps {
                format!("{} (GPS)", who(r.clip))
            } else {
                who(r.clip).to_owned()
            };
            (pts.len() > 1).then_some((pts, r.color, label))
        })
        .collect();
    if !speed_lines.is_empty() {
        any = true;
        page.text(MARGIN, y, 11.0, true, INK, "Boat speed");
        y -= 14.0 + 170.0;
        let pts = speed_lines.iter().flat_map(|l| l.0.iter());
        let (x0, x1) = pts
            .clone()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
                (a.min(p.0), b.max(p.0))
            });
        let top = pts.map(|p| p.1).fold(0.0, f64::max).max(1.0) * 1.1;
        chart(
            &mut page,
            (MARGIN + 30.0, y, width - 30.0, 160.0),
            &speed_lines,
            (x0, x1),
            (0.0, top),
            ("seconds from start", "km/h"),
        );
        y -= 34.0;
    }

    // Time lost to the fastest split at each gate.
    let rows: Vec<(String, Vec<crate::model::kinematics::SplitTime>)> = runs
        .iter()
        .map(|r| (who(r.clip).to_owned(), r.summary.splits.clone()))
        .collect();
    let (curves, gate_labels, max_gap) = super::leaderboard::gate_gap_curves(&rows);
    if !curves.is_empty() && gate_labels.len() > 1 {
        any = true;
        page.text(
            MARGIN,
            y,
            11.0,
            true,
            INK,
            "Time lost at each gate (s behind the fastest split)",
        );
        y -= 14.0 + 150.0;
        let lines: Vec<ChartLine> = curves
            .into_iter()
            .map(|(pts, i, label)| (pts, runs[i].color, label))
            .collect();
        let rect = (MARGIN + 30.0, y, width - 30.0, 140.0);
        chart(
            &mut page,
            rect,
            &lines,
            (0.0, 1.0),
            (0.0, (max_gap * 1.15).max(0.5)),
            ("", "s lost"),
        );
        let n = gate_labels.len().saturating_sub(1).max(1) as f32;
        for (k, g) in gate_labels.iter().enumerate() {
            let gx = rect.0 + rect.2 * k as f32 / n;
            let max_w = (rect.2 / n - 4.0).max(20.0);
            page.text_fit(gx - 4.0, y - 11.0, (7.0, false, MUTED), g, max_w);
        }
        y -= 34.0;
    }

    // Stroke rate and speed summary.
    let stroked: Vec<&Run> = runs
        .iter()
        .filter(|r| !r.clip.strokes.is_empty() || r.summary.peak_mps.is_some())
        .collect();
    if !stroked.is_empty() && y > 120.0 {
        any = true;
        page.text(MARGIN, y, 11.0, true, INK, "Strokes and speed");
        y -= 14.0;
        let cols = [
            ("Paddler", 0.0),
            ("Strokes", 140.0),
            ("Strokes/min", 200.0),
            ("Peak km/h", 290.0),
            ("Avg km/h", 370.0),
        ];
        for (name, x) in cols {
            page.text(MARGIN + x, y, 8.0, true, MUTED, name);
        }
        y -= 4.0;
        page.line((MARGIN, y), (pw - MARGIN, y), 0.5, RULE);
        for r in stroked.iter().take(14) {
            y -= 12.0;
            let fps = p.clip_source(r.clip).map(|s| s.fps);
            let rate = fps.and_then(|f| r.clip.mean_stroke_rate(f));
            let kmh =
                |v: Option<f64>| v.map_or_else(|| "—".to_owned(), |v| format!("{:.1}", v * 3.6));
            page.rect(MARGIN, y, 5.0, 7.0, r.color);
            page.text_fit(MARGIN + 10.0, y, (8.5, true, INK), who(r.clip), 126.0);
            page.text(
                MARGIN + 140.0,
                y,
                8.5,
                false,
                INK,
                &r.clip.strokes.len().to_string(),
            );
            page.text(
                MARGIN + 200.0,
                y,
                8.5,
                false,
                INK,
                &rate.map_or_else(|| "—".to_owned(), |v| format!("{v:.0}")),
            );
            page.text(MARGIN + 290.0, y, 8.5, false, INK, &kmh(r.summary.peak_mps));
            page.text(MARGIN + 370.0, y, 8.5, false, INK, &kmh(r.summary.avg_mps));
        }
    }
    page.text(
        MARGIN,
        MARGIN - 14.0,
        7.5,
        false,
        MUTED,
        "PaddleCompare · speeds from the calibrated track (or GoPro GPS), smoothed over ½ s",
    );
    any.then_some(page)
}

/// Lays out the report. `frame` is the comparison view as RGBA.
pub fn build(
    p: &Project,
    title: &str,
    frame: Option<(u32, u32, Vec<u8>)>,
    today: &str,
) -> Vec<Page> {
    let mut page = Page::default();
    let (pw, ph) = A4;
    let width = pw - 2.0 * MARGIN;
    let mut y = ph - MARGIN - 18.0;

    page.text(
        MARGIN,
        y,
        18.0,
        true,
        INK,
        &format!("Coaching report — {title}"),
    );
    let meta = format!("{today} · {} runs", p.clips.len());
    page.text(
        pw - MARGIN - text_width(&meta, 9.0),
        y + 4.0,
        9.0,
        false,
        MUTED,
        &meta,
    );
    y -= 10.0;
    page.line((MARGIN, y), (pw - MARGIN, y), 1.0, ACCENT);
    y -= 12.0;

    // Key frame.
    if let Some((w, h, rgba)) = frame.filter(|(w, h, _)| *w > 0 && *h > 0) {
        let box_h = 220.0f32;
        let scale = (width / w as f32).min(box_h / h as f32);
        let (iw, ih) = (w as f32 * scale, h as f32 * scale);
        // Downsample to ~2 px per point so the file stays small.
        let step = ((w as f32 / (iw * 2.0)).floor() as usize).max(1);
        let (ow, oh) = ((w as usize).div_ceil(step), (h as usize).div_ceil(step));
        let mut rgb = Vec::with_capacity(ow * oh * 3);
        for yy in (0..h as usize).step_by(step) {
            for xx in (0..w as usize).step_by(step) {
                let o = (yy * w as usize + xx) * 4;
                rgb.extend_from_slice(&rgba[o..o + 3]);
            }
        }
        page.image(
            Image {
                width: ow as u32,
                height: oh as u32,
                rgb,
            },
            MARGIN + (width - iw) / 2.0,
            y - ih,
            iw,
            ih,
        );
        y -= ih + 16.0;
    }

    let runs = runs(p);

    // Results table.
    page.text(MARGIN, y, 11.0, true, INK, "Results");
    y -= 14.0;
    // The others move together where there are official times to show.
    let official = runs.iter().any(|r| r.clip.run.official.is_some());
    let [clip_x, class_x, penalty_x, run_x, total_x] = if official {
        [108.0, 182.0, 222.0, 300.0, 412.0]
    } else {
        [120.0, 215.0, 255.0, 352.0, 395.0]
    };
    let official_x = run_x + 38.0;
    let mut cols = vec![
        ("#", 0.0),
        ("Paddler", 16.0),
        ("Clip", clip_x),
        ("Class", class_x),
        ("Penalties", penalty_x),
        ("Run s", run_x),
        ("Total s", total_x),
        ("Avg km/h", 478.0),
    ];
    if official {
        cols.push(("Official s", official_x));
    }
    for (name, x) in cols {
        page.text(MARGIN + x, y, 8.0, true, MUTED, name);
    }
    y -= 4.0;
    page.line((MARGIN, y), (pw - MARGIN, y), 0.5, RULE);
    let best = runs.first().and_then(|r| r.summary.total_time);
    for (i, r) in runs.iter().enumerate().take(12) {
        y -= 12.0;
        let s = &r.summary;
        page.rect(MARGIN + 8.0, y, 5.0, 7.0, r.color);
        page.text(MARGIN, y, 8.5, false, INK, &format!("{}", i + 1));
        page.text_fit(
            MARGIN + 16.0,
            y,
            (8.5, true, INK),
            who(r.clip),
            clip_x - 20.0,
        );
        page.text_fit(
            MARGIN + clip_x,
            y,
            (8.5, false, INK),
            &r.clip.name,
            class_x - clip_x - 3.0,
        );
        page.text(
            MARGIN + class_x,
            y,
            8.5,
            false,
            INK,
            r.clip.run.boat_class.label(),
        );
        page.text_fit(
            MARGIN + penalty_x,
            y,
            (8.5, false, INK),
            &r.clip.run.penalty_label(),
            run_x - penalty_x - 3.0,
        );
        page.text(MARGIN + run_x, y, 8.5, false, INK, &secs(s.run_time));
        if let Some(result) = &r.clip.run.official {
            let text = super::results_ui::official_text(result, s.run_time);
            let room = total_x - official_x - 3.0;
            // A little smaller rather than without its end: "102.30 +50 s (+0.12)".
            let size = (8.5 * room / text_width(&text, 8.5)).clamp(6.5, 8.5);
            page.text_fit(MARGIN + official_x, y, (size, false, INK), &text, room);
        }
        let total = match (s.total_time, best) {
            (Some(t), Some(b)) if t > b => format!("{t:.2} (+{:.2})", t - b),
            (t, _) => secs(t),
        };
        page.text_fit(
            MARGIN + total_x,
            y,
            (8.5, true, INK),
            &total,
            475.0 - total_x,
        );
        page.text(
            MARGIN + 478.0,
            y,
            8.5,
            false,
            INK,
            &s.avg_mps
                .map_or_else(|| "—".to_owned(), |v| format!("{:.1}", v * 3.6)),
        );
    }
    more(&mut page, &mut y, runs.len(), 12);
    y -= 18.0;

    // Gate-by-gate splits against the fastest time at each gate.
    let gates = super::leaderboard::gates_timed(runs.iter().map(|r| &r.summary.splits));
    if !gates.is_empty() {
        page.text(
            MARGIN,
            y,
            11.0,
            true,
            INK,
            "Splits (s, gap to fastest at each gate)",
        );
        y -= 14.0;
        let shown = gates.len().min(7);
        let col_w = (width - 110.0) / shown as f32;
        for (k, g) in gates.iter().take(shown).enumerate() {
            page.text_fit(
                MARGIN + 110.0 + k as f32 * col_w,
                y,
                (8.0, true, MUTED),
                g,
                col_w - 4.0,
            );
        }
        y -= 4.0;
        page.line((MARGIN, y), (pw - MARGIN, y), 0.5, RULE);
        let at = |r: &Run, g: &str| {
            r.summary
                .splits
                .iter()
                .find(|s| s.gate == g)
                .map(|s| s.seconds)
        };
        let fastest: Vec<Option<f64>> = gates
            .iter()
            .map(|g| runs.iter().filter_map(|r| at(r, g)).reduce(f64::min))
            .collect();
        for r in runs.iter().take(10) {
            y -= 12.0;
            page.rect(MARGIN, y, 5.0, 7.0, r.color);
            page.text_fit(MARGIN + 10.0, y, (8.5, false, INK), who(r.clip), 96.0);
            for (k, g) in gates.iter().take(shown).enumerate() {
                let cell = match (at(r, g), fastest[k]) {
                    (Some(t), Some(f)) if t - f > 0.005 => format!("{t:.2} +{:.2}", t - f),
                    (Some(t), _) => format!("{t:.2}"),
                    (None, _) => "—".to_owned(),
                };
                let color = if at(r, g)
                    .zip(fastest[k])
                    .is_some_and(|(t, f)| t - f <= 0.005)
                {
                    [20, 140, 60]
                } else {
                    INK
                };
                page.text_fit(
                    MARGIN + 110.0 + k as f32 * col_w,
                    y,
                    (8.5, false, color),
                    &cell,
                    col_w - 4.0,
                );
            }
        }
        more(&mut page, &mut y, runs.len(), 10);
        y -= 18.0;
    }

    // Total-time bars.
    let timed: Vec<(&Run, f64)> = runs
        .iter()
        .filter_map(|r| r.summary.total_time.map(|t| (r, t)))
        .take(8)
        .collect();
    if timed.len() > 1 && y > 150.0 {
        page.text(MARGIN, y, 11.0, true, INK, "Total time");
        y -= 6.0;
        let lo = timed.iter().map(|(_, t)| *t).fold(f64::INFINITY, f64::min);
        let hi = timed.iter().map(|(_, t)| *t).fold(0.0, f64::max);
        // Bars start a little below the fastest time so differences are visible.
        let base = (lo - (hi - lo).max(1.0) * 0.5).max(0.0);
        for (r, t) in &timed {
            y -= 13.0;
            page.text_fit(MARGIN, y + 1.5, (8.0, false, INK), who(r.clip), 96.0);
            let bar = ((t - base) / (hi - base).max(1e-6)) as f32 * (width - 170.0);
            page.rect(MARGIN + 100.0, y, bar.max(2.0), 9.0, r.color);
            page.text(
                MARGIN + 104.0 + bar,
                y + 1.5,
                8.0,
                true,
                INK,
                &format!("{t:.2} s"),
            );
        }
        y -= 16.0;
    }

    // Notes on whole runs, here if there is room for all of them.
    let notes: Vec<String> = runs
        .iter()
        .filter(|r| !r.clip.run.notes.trim().is_empty())
        .flat_map(|r| {
            note_lines(
                &format!("{}: {}", who(r.clip), r.clip.run.notes),
                width,
                8.5,
            )
        })
        .collect();
    let fit = y - 11.0 * notes.len() as f32 >= MARGIN + 12.0;
    if fit && !notes.is_empty() {
        page.text(MARGIN, y, 11.0, true, INK, "Notes");
        for line in &notes {
            y -= 11.0;
            page.text(MARGIN, y, 8.5, false, INK, line);
        }
    }

    page.text(
        MARGIN,
        MARGIN - 14.0,
        7.5,
        false,
        MUTED,
        "PaddleCompare · split times from bow crossings; penalties as judged per gate",
    );
    let mut pages = vec![page];
    pages.extend(analysis_page(p, &runs));
    pages.extend(notes_pages(p, &runs, !fit));
    pages
}

/// Says how many runs a table leaves out that shows `most` of `all`.
fn more(page: &mut Page, y: &mut f32, all: usize, most: usize) {
    if all > most {
        *y -= 12.0;
        let text = format!("and {} more, not shown", all - most);
        page.text(MARGIN + 16.0, *y, 8.0, false, MUTED, &text);
    }
}

/// A note as lines at most `width` long, in letters of `size`.
fn note_lines(text: &str, width: f32, size: f32) -> Vec<String> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .flat_map(|l| crate::export::raster::wrap(l, width, |s| text_width(s, size)))
        .collect()
}

/// The notes written at moments of the runs, and with `whole` those on whole
/// runs before them, as many pages as they need.
fn notes_pages(p: &Project, runs: &[Run], whole: bool) -> Vec<Page> {
    let (pw, ph) = A4;
    let bottom = MARGIN + 6.0;
    let mut pages: Vec<Page> = Vec::new();
    let mut y = 0.0;
    // Goes `by` down for the next line, over to a new page when full.
    let mut down = |pages: &mut Vec<Page>, by: f32, keep: f32| {
        y -= by;
        if pages.is_empty() || y - keep < bottom {
            let mut page = Page::default();
            y = ph - MARGIN - 18.0;
            let title = if whole {
                "Notes on the runs"
            } else {
                "Notes at moments of the runs"
            };
            page.text(MARGIN, y, 14.0, true, INK, title);
            y -= 10.0;
            page.line((MARGIN, y), (pw - MARGIN, y), 1.0, ACCENT);
            page.text(
                MARGIN,
                MARGIN - 14.0,
                7.5,
                false,
                MUTED,
                "PaddleCompare · times from the sync point of each run",
            );
            y -= 24.0;
            pages.push(page);
        }
        y
    };
    for r in runs {
        let Some(fps) = p.clip_source(r.clip).map(|s| s.fps) else {
            continue;
        };
        let mut named = false;
        // Never a name alone at the end of a page.
        let mut name_it = |down: &mut dyn FnMut(&mut Vec<Page>, f32, f32) -> f32,
                           pages: &mut Vec<Page>,
                           rest: f32| {
            if std::mem::replace(&mut named, true) {
                return;
            }
            let y = down(pages, 24.0, 28.0 + rest);
            let page = pages.last_mut().expect("page");
            page.rect(MARGIN, y, 6.0, 8.0, r.color);
            let name = if who(r.clip) == r.clip.name {
                r.clip.name.clone()
            } else {
                format!("{} · {}", who(r.clip), r.clip.name)
            };
            let room = pw - 2.0 * MARGIN - 12.0;
            page.text_fit(MARGIN + 12.0, y, (11.0, true, INK), &name, room);
            down(pages, 4.0, 0.0);
        };
        if whole {
            for line in note_lines(&r.clip.run.notes, pw - 2.0 * MARGIN - 12.0, 9.5) {
                name_it(&mut down, &mut pages, 0.0);
                let y = down(&mut pages, 13.0, 0.0);
                let page = pages.last_mut().expect("page");
                page.text(MARGIN + 12.0, y, 9.5, false, INK, &line);
            }
        }
        for note in r.clip.kept_notes() {
            let text = |s: &str| text_width(s, 9.5);
            let voice = note.voice.as_ref();
            let voice = voice.map(|v| super::voice_ui::length(v.seconds));
            let written = note.all_text();
            let words = match (written.as_str(), voice) {
                (text, None) => text.to_owned(),
                ("", Some(long)) => format!("Voice note, {long}"),
                (text, Some(long)) => format!("{text} (with a voice note, {long})"),
            };
            let lines = crate::export::raster::wrap(&words, pw - 2.0 * MARGIN - 80.0, text);
            // A note stays on one page, unless it is very long.
            let rest = |n: usize| (12.0 * (lines.len() - 1 - n) as f32).min(120.0);
            name_it(&mut down, &mut pages, rest(0));
            for (n, line) in lines.iter().enumerate() {
                let y = down(&mut pages, if n == 0 { 15.0 } else { 12.0 }, rest(n));
                let page = pages.last_mut().expect("page");
                if n == 0 {
                    let at = format_seconds(r.clip.note_seconds(note, fps));
                    page.text(MARGIN + 12.0, y, 9.0, false, MUTED, &at);
                }
                page.text(MARGIN + 80.0, y, 9.5, false, INK, line);
            }
        }
    }
    pages
}

impl Controller {
    async fn export_report(self: Rc<Self>) {
        let Some(file) = AsyncFileDialog::new()
            .set_title("Export coaching report")
            .add_filter("PDF", &["pdf"])
            .set_file_name("coaching-report.pdf")
            .save_file()
            .await
        else {
            return;
        };
        let (path, unasked) = super::export_ui::with_ending(file.path(), "pdf");
        if unasked && !self.may_replace(std::iter::once(path.as_path())).await {
            return;
        }
        let frame = self.ui.upgrade().and_then(|ui| {
            let img = ui.global::<CompareBridge>().get_frame();
            img.to_rgba8()
                .map(|b| (b.width(), b.height(), b.as_bytes().to_vec()))
        });
        let today = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or_else(|_| String::new(), |d| date(d.as_secs()));
        let (project, title) = {
            let st = self.state.borrow();
            let title = project_name(st.path.as_deref()).unwrap_or_else(|| "Untitled".to_owned());
            (st.project.clone(), title)
        };
        self.job_running(Job::Report, "Writing the report", None);
        let (tx, rx) = futures_channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = tx.send(save_document(
                &build(&project, &title, frame, &today),
                &path,
                &project.source_paths(),
            ));
        });
        let saved = rx.await;
        self.job_ended(Job::Report);
        match saved {
            Ok(Ok(written)) => self.written("Report saved to", &written),
            Ok(Err(e)) => self.set_error(format!("Could not save the report: {e:#}")),
            Err(_) => self.set_error("Could not save the report"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_date() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_796_688_000), "2026-12-08");
    }

    #[test]
    fn builds_report_with_runs_and_splits() {
        use crate::model::{
            ComparisonLayer, FrameRate, GateKind, LineSeg, Pt, SourceId, SourceVideo, TriggerGate,
        };
        let mut p = Project::new();
        let sid = p.add_source(SourceVideo {
            id: SourceId(0),
            file_path: "/nonexistent.mp4".into(),
            display_name: "cam.mp4".into(),
            total_frames: 5000,
            fps: FrameRate::new(25, 1),
            width: 1920,
            height: 1080,
            rotation: 0,
            lens: None,
            relative_path: None,
        });
        let line = LineSeg::new(Pt::new(0.1, 0.1), Pt::new(0.1, 0.9));
        for (id, name, kind) in [
            (1, "Start", GateKind::Start),
            (2, "Gate 2 · Split", GateKind::Split),
            (3, "Finish", GateKind::Finish),
        ] {
            p.setup.gates.push(TriggerGate {
                id,
                name: name.into(),
                kind,
                line,
                distance_m: Some(80.0),
            });
        }
        let mut ids = Vec::new();
        for (k, (who, split, fin, pen)) in [
            ("Ana", 900u64, 2100u64, 0u32),
            ("Ben", 940, 2050, 2),
            ("Cy (K1)", 880, 2200, 50),
        ]
        .into_iter()
        .enumerate()
        {
            let id = p.new_clip_id();
            let mut c = ClipCut::new(id, sid);
            c.name = format!("Run {}", k + 1);
            c.out_frame = 4999;
            c.run.paddler_name = who.into();
            c.run.notes = format!("Late on gate 2 — work on the ±15° lean\nSecond line for {who}");
            if pen > 0 {
                c.run.set_gate_penalty(4, pen);
            }
            c.gate_frames.insert(1, 100);
            c.gate_frames.insert(2, split);
            c.gate_frames.insert(3, fin);
            p.upsert_clip(c);
            ids.push(id);
        }
        p.comparison = ids
            .iter()
            .map(|&id| ComparisonLayer::new(id, 1.0))
            .collect();
        let frame = (64, 36, vec![90u8; 64 * 36 * 4]);
        let pages = build(&p, "Demo", Some(frame), "2026-12-08");
        // Splits and strokes give the analysis page.
        assert_eq!(pages.len(), 2);
        // Layers keep their colours, whatever the order of the times.
        for r in runs(&p) {
            let layer = p.comparison.iter().position(|l| l.clip_id == r.clip.id);
            assert_eq!(r.color, layer_color(layer.expect("layer")));
        }
        // Without a comparison every run still has a colour of its own.
        p.comparison.clear();
        let colors: Vec<_> = runs(&p).iter().map(|r| r.color).collect();
        assert_eq!(colors, [layer_color(0), layer_color(1), layer_color(2)]);

        // Official times get a column of their own once there are some.
        let has = |pages: &[Page], text: &str| {
            let bytes = crate::export::pdf::document_bytes(pages);
            String::from_utf8_lossy(&bytes).contains(text)
        };
        assert!(!has(&pages, "(Official s)"));
        p.clips[0].run.official = Some(crate::model::OfficialResult {
            seconds: Some(80.25),
            ..Default::default()
        });
        let pages = build(&p, "Demo", None, "2026-12-08");
        assert!(has(&pages, "(Official s)") && has(&pages, "(80.25 \\(+0.25\\))"));
        // A long one is written smaller, and not cut off.
        if let Some(official) = &mut p.clips[0].run.official {
            (official.seconds, official.penalty_seconds) = (Some(102.3), Some(50.0));
        }
        let pages = build(&p, "Demo", None, "2026-12-08");
        assert!(has(&pages, "(102.30 +50 s \\(+22.30\\))"));
        // Notes at moments go on pages of their own, as many as they need.
        for (i, clip) in p.clips.iter_mut().enumerate() {
            clip.sync_frame = 100;
            for k in 0..20 {
                let text = format!("Remark {k}: {}", "a longer one (with a bracket) ".repeat(9));
                clip.set_note(100 + 25 * k, &text);
            }
            clip.set_note(60 + i as u64, "Early");
        }
        let pages = build(&p, "Demo", None, "2026-12-08");
        let bytes = crate::export::pdf::document_bytes(&pages);
        let text = String::from_utf8_lossy(&bytes).into_owned();
        assert!(pages.len() > 4, "{} pages", pages.len());
        for (what, times) in [("Remark 7:", 3), ("(Early)", 3), ("(+00:02.000)", 3)] {
            assert_eq!(text.matches(what).count(), times, "{what}");
        }
        assert!(text.contains("(-00:01.600)"), "before the sync point");
        if let Ok(out) = std::env::var("RVC_REPORT_OUT") {
            std::fs::write(format!("{out}.notes.pdf"), &bytes).expect("write report");
        }
        // Notes on whole runs too long for the first page are not cut off.
        let mut long = p.clone();
        long.clips[1].run.notes = "One of many remarks. ".repeat(400) + "The end.";
        let bytes = crate::export::pdf::document_bytes(&build(&long, "Demo", None, ""));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("The end.") && text.contains("Second line for Ana"));
        // Those outside In to Out are not part of the run.
        for clip in &mut p.clips {
            clip.in_frame = 4000;
        }
        let pages = build(&p, "Demo", None, "2026-12-08");
        assert_eq!(pages.len(), 2);

        let bytes = crate::export::pdf::document_bytes(&pages);
        assert!(bytes.starts_with(b"%PDF-1.4"));
        assert!(String::from_utf8_lossy(&bytes).contains("/Count 2"));
        if let Ok(out) = std::env::var("RVC_REPORT_OUT") {
            std::fs::write(out, &bytes).expect("write report");
        }
    }
}
