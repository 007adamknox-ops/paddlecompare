//! Auto-split: finds the runs in a long recording by motion activity. Low-res
//! frames are sampled a few times a second; the mean absolute luma change
//! between samples is high while a boat passes through the frame and low on
//! empty water. Active stretches become suggested clips.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use crate::tracking::Gray;
use crate::video::{DecodeOptions, open_decoder};

/// Shortest run kept, and the longest quiet gap merged into a run, in seconds.
const MIN_RUN_S: f64 = 4.0;
const MERGE_GAP_S: f64 = 3.0;
/// Margin added before and after each detected run, in seconds.
const PAD_S: f64 = 1.0;

pub enum SplitEvent {
    Progress(f32),
    Done(Result<Vec<(u64, u64)>, String>),
}

pub struct SplitHandle {
    cancel: Arc<AtomicBool>,
}

impl Drop for SplitHandle {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Mean absolute difference between two equal-size luma planes.
fn activity(a: &Gray, b: &Gray) -> f64 {
    if a.px.len() != b.px.len() || a.px.is_empty() {
        return 0.0;
    }
    a.px.iter()
        .zip(&b.px)
        .map(|(&p, &q)| u64::from(p.abs_diff(q)))
        .sum::<u64>() as f64
        / a.px.len() as f64
}

/// Turns per-sample activity into `(first, last)` sample-index runs.
/// `samples_per_s` converts the second-based limits into samples.
pub fn find_runs(activity: &[f64], samples_per_s: f64) -> Vec<(usize, usize)> {
    if activity.len() < 3 {
        return Vec::new();
    }
    // Robust threshold: median + 4 × MAD, with a floor for perfectly still water.
    let mut sorted = activity.to_vec();
    sorted.sort_by(f64::total_cmp);
    let median = sorted[sorted.len() / 2];
    let mut dev: Vec<f64> = activity.iter().map(|a| (a - median).abs()).collect();
    dev.sort_by(f64::total_cmp);
    let mad = dev[dev.len() / 2];
    let threshold = median + (4.0 * mad).max(1.5);

    // Smooth with a 3-sample moving maximum so one quiet sample doesn't split a run.
    let active: Vec<bool> = (0..activity.len())
        .map(|i| {
            activity[i.saturating_sub(1)..=(i + 1).min(activity.len() - 1)]
                .iter()
                .any(|&a| a > threshold)
        })
        .collect();

    let merge = (MERGE_GAP_S * samples_per_s).round() as usize;
    let min_len = (MIN_RUN_S * samples_per_s).round() as usize;
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < active.len() {
        if !active[i] {
            i += 1;
            continue;
        }
        let start = i;
        while i < active.len() && active[i] {
            i += 1;
        }
        let end = i - 1;
        match runs.last_mut() {
            Some(last) if start - last.1 <= merge => last.1 = end,
            _ => runs.push((start, end)),
        }
    }
    runs.retain(|(a, b)| b - a + 1 >= min_len);
    runs
}

/// Scans `path` (`total` frames at `fps`) on a background thread.
pub fn spawn(
    path: PathBuf,
    total: u64,
    fps: f64,
    sink: impl Fn(SplitEvent) + Send + 'static,
) -> SplitHandle {
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let _ = thread::Builder::new()
        .name("autosplit".into())
        .spawn(move || {
            let result = scan(&path, total, fps, &flag, &sink);
            if !flag.load(Ordering::Relaxed) {
                sink(SplitEvent::Done(result));
            }
        });
    SplitHandle { cancel }
}

fn scan(
    path: &std::path::Path,
    total: u64,
    fps: f64,
    cancel: &AtomicBool,
    sink: &impl Fn(SplitEvent),
) -> Result<Vec<(u64, u64)>, String> {
    let options = DecodeOptions {
        max_width: Some(160),
        cache_radius: 1,
        cache_budget_bytes: 16 << 20,
        hardware: false,
        proxy_epoch: 0,
    };
    let mut decoder = open_decoder(path, options).map_err(|e| e.to_string())?;
    // About four samples a second.
    let step = ((fps / 4.0).round() as u64).max(1);
    let samples_per_s = fps / step as f64;
    let mut values = Vec::new();
    let mut prev: Option<Gray> = None;
    let mut f = 0;
    while f < total {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let frame = decoder.frame(f).map_err(|e| e.to_string())?;
        let g = Gray::from_frame(&frame);
        values.push(prev.as_ref().map_or(0.0, |p| activity(p, &g)));
        prev = Some(g);
        if values.len() % 40 == 0 {
            sink(SplitEvent::Progress(f as f32 / total as f32));
        }
        f += step;
    }
    let pad = (PAD_S * fps).round() as u64;
    Ok(find_runs(&values, samples_per_s)
        .into_iter()
        .map(|(a, b)| {
            (
                (a as u64 * step).saturating_sub(pad),
                (b as u64 * step + pad).min(total.saturating_sub(1)),
            )
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_two_runs_and_merges_short_gaps() {
        // 4 samples/s: quiet 10 s, run 8 s with a 1 s dip, quiet 10 s, run 6 s, quiet 2 s, blip 1 s.
        let mut a = vec![0.8; 40];
        a.extend(vec![12.0; 14]);
        a.extend(vec![0.9; 4]);
        a.extend(vec![11.0; 14]);
        a.extend(vec![0.7; 40]);
        a.extend(vec![15.0; 24]);
        a.extend(vec![0.8; 8]);
        a.extend(vec![14.0; 4]);
        a.extend(vec![0.8; 20]);
        let runs = find_runs(&a, 4.0);
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert!(runs[0].0 <= 40 && runs[0].1 >= 71);
        assert!(runs[1].0 <= 112 && runs[1].1 >= 135 && runs[1].1 < 150);
    }
}
