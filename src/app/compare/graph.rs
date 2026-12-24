//! The graph under the comparison: speed, time gap or stroke rate per layer.

use super::*;

/// A drawn graph: curves in the 1000 × 1000 viewbox and its labels.
pub(super) struct Graph {
    pub series: Vec<GraphSeries>,
    pub max_label: String,
    pub min_label: String,
    /// Where zero lies, from the top (0) to the bottom (1).
    pub zero: f32,
    /// Shown instead of curves when there are none.
    pub note: &'static str,
}

/// Name a run is labelled with: the paddler, else the clip.
fn who(clip: &ClipCut) -> String {
    if clip.run.paddler_name.is_empty() {
        clip.name.clone()
    } else {
        clip.run.paddler_name.clone()
    }
}

/// `mode`: 0 speed, 1 time gap, 2 stroke rate. `norm` places a master frame
/// between 0 and 1.
pub(super) fn graph(
    p: &Project,
    timing: Timing,
    mode: i32,
    kmh: bool,
    norm: &impl Fn(i64) -> f64,
) -> Graph {
    let (gap, strokes) = (mode == 1, mode == 2);
    let curves = if gap {
        time_gap_curves(p, timing, norm)
    } else if strokes {
        stroke_curves(p, timing, norm)
    } else {
        speed_curves(p, timing, kmh, norm)
    };
    let vmax = curves
        .iter()
        .flat_map(|(pts, ..)| pts.iter().map(|p| p.1.abs()))
        .fold(0.0f64, f64::max);
    let (top, bottom, max_label, min_label) = if gap {
        let m = if vmax > 0.0 {
            (vmax * 1.15 * 10.0).ceil() / 10.0
        } else {
            1.0
        };
        (
            m,
            -m,
            format!("+{m:.1} s behind"),
            format!("−{m:.1} s ahead"),
        )
    } else if strokes {
        let top = if vmax > 0.0 {
            (vmax * 1.1 / 10.0).ceil() * 10.0
        } else {
            100.0
        };
        (top, 0.0, format!("{top:.0} strokes/min"), "0".to_owned())
    } else {
        let top = if vmax > 0.0 { (vmax * 1.1).ceil() } else { 1.0 };
        (
            top,
            0.0,
            format!("{top:.0} {}", if kmh { "km/h" } else { "m/s" }),
            "0".to_owned(),
        )
    };
    let to_y = |v: f64| ((top - v) / (top - bottom)) as f32;
    let series: Vec<GraphSeries> = curves
        .into_iter()
        .map(|(pts, i, label)| {
            let pts: Vec<Pt> = pts
                .iter()
                .map(|&(x, v)| Pt {
                    x: x as f32,
                    y: to_y(v),
                })
                .collect();
            GraphSeries {
                commands: path_commands(&pts, false).into(),
                color: rgb(p.layer_rgb(i)),
                label: label.into(),
            }
        })
        .collect();
    let note = if p.comparison.is_empty() {
        "Add layers to compare"
    } else if gap {
        "Time gap needs gate crossings on layer 1 and at least one other layer"
    } else if strokes {
        "Stroke rate needs strokes marked in the Clip Editor (S at each blade entry)"
    } else {
        "Speed needs a bow & stern track and a calibration (Clip Editor → Calibrate speed…)"
    };
    Graph {
        series,
        max_label,
        min_label,
        zero: to_y(0.0),
        note,
    }
}

fn speed_curves(p: &Project, timing: Timing, kmh: bool, norm: &impl Fn(i64) -> f64) -> Vec<Curve> {
    let factor = if kmh { 3.6 } else { 1.0 };
    let mut curves = Vec::new();
    for (i, layer) in p.comparison.iter().enumerate() {
        let Some(clip) = p.clip(layer.clip_id) else {
            continue;
        };
        let (speeds, _) = crate::app::telemetry_ui::run_speeds(p, clip);
        let pts: Vec<(f64, f64)> = speeds
            .iter()
            .filter_map(|s| {
                Some((
                    norm(p.master_frame_for(layer, s.t, timing)?),
                    s.mps * factor,
                ))
            })
            .collect();
        if !pts.is_empty() {
            curves.push((pts, i, who(clip)));
        }
    }
    curves
}

fn stroke_curves(p: &Project, timing: Timing, norm: &impl Fn(i64) -> f64) -> Vec<Curve> {
    p.comparison
        .iter()
        .enumerate()
        .filter_map(|(i, layer)| {
            let clip = p.clip(layer.clip_id)?;
            let fps = p.clip_source(clip)?.fps;
            let pts: Vec<(f64, f64)> = clip
                .stroke_rates(fps)
                .into_iter()
                .filter_map(|(t, r)| Some((norm(p.master_frame_for(layer, t, timing)?), r)))
                .collect();
            (!pts.is_empty()).then_some((pts, i, who(clip)))
        })
        .collect()
}
