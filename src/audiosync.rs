//! Sync by sound: finds how far apart two cameras' soundtracks are, so runs
//! filmed from different spots line up on a shared sound (a start beep, a
//! clap, a whistle).
//!
//! Each track becomes an onset curve (how sharply loudness rises, every
//! 10 ms); the lag where the two curves match best is the offset. Sharp
//! shared sounds dominate the match, steady river noise does not.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

/// Onset curve resolution: one value per 10 ms.
pub const HOP_S: f64 = 0.01;

/// Onset strength every `HOP_S` from mono samples at `rate` Hz: the rise in
/// log loudness from one hop to the next (falls count as zero), normalised
/// to zero mean and unit spread.
pub fn onset_curve(samples: &[f32], rate: u32) -> Vec<f32> {
    let hop = ((f64::from(rate) * HOP_S).round() as usize).max(1);
    let loud: Vec<f32> = samples
        .chunks(hop)
        .map(|c| (c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32 + 1e-9).ln())
        .collect();
    let mut onset: Vec<f32> = std::iter::once(0.0)
        .chain(loud.windows(2).map(|w| (w[1] - w[0]).max(0.0)))
        .collect();
    let n = onset.len().max(1) as f32;
    let mean = onset.iter().sum::<f32>() / n;
    let spread = (onset.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / n)
        .sqrt()
        .max(1e-6);
    for v in &mut onset {
        *v = (*v - mean) / spread;
    }
    onset
}

/// The lag (in hops, may be fractional) that best matches `a` inside `b`:
/// `a[k]` lines up with `b[k + lag]`. Every lag where the two overlap is
/// tried; below zero, `b` starts later than `a`. Returns the lag and a
/// confidence: how much the best match stands out from the next best one
/// away from it (above ~1.3 is a clear match).
pub fn best_lag(a: &[f32], b: &[f32]) -> Option<(f64, f32)> {
    if a.is_empty() || b.is_empty() {
        return None;
    }
    // `a` begins `before` hops ahead of `b` at the first lag.
    let before = a.len() - 1;
    let score: Vec<f32> = (0..before + b.len())
        .map(|i| {
            let (a, b) = (
                &a[before.saturating_sub(i)..],
                &b[i.saturating_sub(before)..],
            );
            a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>() / (before + 1) as f32
        })
        .collect();
    let (best, &peak) = score.iter().enumerate().max_by(|x, y| x.1.total_cmp(y.1))?;
    if peak <= 0.0 {
        return None;
    }
    // Next best peak at least 0.3 s away.
    let away = 30usize;
    let second = score
        .iter()
        .enumerate()
        .filter(|(i, _)| i.abs_diff(best) > away)
        .map(|(_, v)| *v)
        .fold(0.0f32, f32::max);
    // Parabolic refinement between neighbouring lags.
    let frac = if best > 0 && best + 1 < score.len() {
        let (l, c, r) = (score[best - 1], score[best], score[best + 1]);
        let d = l - 2.0 * c + r;
        if d.abs() > 1e-9 {
            (0.5 * (l - r) / d).clamp(-0.5, 0.5)
        } else {
            0.0
        }
    } else {
        0.0
    };
    Some((
        best as f64 - before as f64 + f64::from(frac),
        peak / second.max(1e-6),
    ))
}

/// One layer to line up with the reference: decode windows in seconds of
/// each source file.
pub struct SoundJob {
    pub reference: PathBuf,
    /// Seconds of the reference file to listen to.
    pub reference_window: (f64, f64),
    pub other: PathBuf,
    /// Seconds of the other file to search in (wider than the reference window).
    pub other_window: (f64, f64),
}

/// Result of one job: `other_time = reference_time + offset_s`, and the
/// match confidence.
pub type SoundResult = Result<(f64, f32), String>;

/// Runs the jobs on a background thread and calls `done` with one result per
/// job, unless `cancel` is set first.
pub fn spawn(
    jobs: Vec<SoundJob>,
    cancel: Arc<AtomicBool>,
    done: impl FnOnce(Vec<SoundResult>) + Send + 'static,
) {
    thread::spawn(move || {
        let results: Vec<_> = jobs
            .iter()
            .take_while(|_| !cancel.load(Ordering::Relaxed))
            .map(run)
            .collect();
        if !cancel.load(Ordering::Relaxed) {
            done(results);
        }
    });
}

#[cfg(feature = "ffmpeg")]
fn run(job: &SoundJob) -> SoundResult {
    use crate::export::audio::{RATE, decode_range};
    let mono = |path: &PathBuf, (t0, t1): (f64, f64)| -> Result<Vec<f32>, String> {
        let track = decode_range(path, t0, t1)
            .map_err(|e| format!("{e:#}"))?
            .ok_or_else(|| {
                format!(
                    "{} has no sound",
                    path.file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                )
            })?;
        Ok(track
            .left
            .iter()
            .zip(&track.right)
            .map(|(l, r)| 0.5 * (l + r))
            .collect())
    };
    let a = onset_curve(&mono(&job.reference, job.reference_window)?, RATE);
    let b = onset_curve(&mono(&job.other, job.other_window)?, RATE);
    let (lag, confidence) = best_lag(&a, &b).ok_or("no shared sound found")?;
    let offset = job.other_window.0 + lag * HOP_S - job.reference_window.0;
    Ok((offset, confidence))
}

#[cfg(not(feature = "ffmpeg"))]
fn run(_job: &SoundJob) -> SoundResult {
    Err("sync by sound needs the ffmpeg feature".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// River-like noise with sharp claps at the given seconds.
    fn track(len_s: f64, claps: &[f64], seed: u32) -> Vec<f32> {
        let rate = 8000.0;
        let mut x = seed;
        (0..(len_s * rate) as usize)
            .map(|i| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = ((x >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.05;
                let t = i as f64 / rate;
                let clap = claps.iter().any(|c| (t - c) >= 0.0 && (t - c) < 0.03);
                noise
                    + if clap {
                        if i % 2 == 0 { 0.9 } else { -0.9 }
                    } else {
                        0.0
                    }
            })
            .collect()
    }

    #[test]
    fn finds_the_offset_between_two_recordings() {
        // The same claps 2.37 s later on the second camera, with different noise.
        let a = onset_curve(&track(6.0, &[1.0, 2.2, 4.1], 1), 8000);
        let b = onset_curve(&track(12.0, &[3.37, 4.57, 6.47], 2), 8000);
        let (lag, confidence) = best_lag(&a, &b).expect("match");
        assert!((lag * HOP_S - 2.37).abs() < 0.015, "lag {lag}");
        assert!(confidence > 1.3, "confidence {confidence}");
        // The other way round: the second camera started later.
        let (lag, confidence) = best_lag(&b, &a).expect("match");
        assert!((lag * HOP_S + 2.37).abs() < 0.015, "lag {lag}");
        assert!(confidence > 1.3, "confidence {confidence}");
    }

    /// The same moment filmed by cameras whose files start at another time.
    #[cfg(feature = "ffmpeg")]
    #[test]
    fn files_with_other_clocks_line_up() {
        crate::video::init_backend().expect("init");
        let dir = std::env::temp_dir().join(format!("rvc-sync-clock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let files = crate::export::audio::tests::flashes(&dir);
        for other in &files {
            let job = SoundJob {
                reference: files[0].clone(),
                reference_window: (1.0, 3.5),
                other: other.clone(),
                other_window: (0.5, 4.0),
            };
            let (offset, _) = run(&job).expect("a match");
            assert!(offset.abs() < 0.03, "{}: {offset} s", other.display());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
