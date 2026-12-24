//! Automatic paddle-stroke detection from a motion signal: the boat's surge
//! (track speed) or a camera accelerometer. Each blade entry gives one push,
//! so strokes show as regular peaks at roughly 0.6–3 per second.

/// Shortest gap between two strokes (a very high rate is ~150 per minute).
pub const MIN_STROKE_GAP_S: f64 = 0.35;

/// Times of stroke peaks in `samples` (`(seconds, value)`, in time order,
/// roughly evenly spaced). The slow trend (over ~1.5 s) is removed, the rest
/// lightly smoothed, and peaks that stand out from the noise are kept at
/// least [`MIN_STROKE_GAP_S`] apart, stronger peaks first.
pub fn detect(samples: &[(f64, f64)]) -> Vec<f64> {
    if samples.len() < 8 {
        return Vec::new();
    }
    let span = samples[samples.len() - 1].0 - samples[0].0;
    if span <= 0.0 {
        return Vec::new();
    }
    let dt = span / (samples.len() - 1) as f64;
    let window = |seconds: f64| ((seconds / dt / 2.0).round() as usize).max(1);
    let values: Vec<f64> = samples.iter().map(|s| s.1).collect();
    let trend = box_mean(&values, window(1.5));
    let detrended: Vec<f64> = values.iter().zip(&trend).map(|(v, t)| v - t).collect();
    let smooth = box_mean(&detrended, window(0.12));
    let mean = smooth.iter().sum::<f64>() / smooth.len() as f64;
    let sd = (smooth.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / smooth.len() as f64).sqrt();
    if sd <= f64::EPSILON {
        return Vec::new();
    }
    let threshold = mean + 0.3 * sd;
    let mut peaks: Vec<usize> = (1..smooth.len() - 1)
        .filter(|&i| {
            smooth[i] > threshold && smooth[i] >= smooth[i - 1] && smooth[i] > smooth[i + 1]
        })
        .collect();
    peaks.sort_by(|a, b| smooth[*b].total_cmp(&smooth[*a]));
    let mut kept: Vec<f64> = Vec::new();
    for i in peaks {
        let t = samples[i].0;
        if kept.iter().all(|k| (k - t).abs() >= MIN_STROKE_GAP_S) {
            kept.push(t);
        }
    }
    kept.sort_by(f64::total_cmp);
    kept
}

/// Mean over ±`half` samples (shrinking at the ends).
fn box_mean(values: &[f64], half: usize) -> Vec<f64> {
    let mut prefix = Vec::with_capacity(values.len() + 1);
    prefix.push(0.0);
    for v in values {
        prefix.push(prefix[prefix.len() - 1] + v);
    }
    (0..values.len())
        .map(|i| {
            let (lo, hi) = (i.saturating_sub(half), (i + half + 1).min(values.len()));
            (prefix[hi] - prefix[lo]) / (hi - lo) as f64
        })
        .collect()
}

/// For 3-axis samples: the axis that moves most once the slow trend is
/// removed (the boat's fore-aft axis when the camera is on the boat).
pub fn busiest_axis(samples: &[(f64, [f32; 3])]) -> Vec<(f64, f64)> {
    let axis = (0..3)
        .max_by(|&a, &b| {
            let var = |k: usize| {
                let v: Vec<f64> = samples.iter().map(|s| f64::from(s.1[k])).collect();
                let trend = box_mean(&v, 50);
                v.iter()
                    .zip(trend)
                    .map(|(x, t)| (x - t).powi(2))
                    .sum::<f64>()
            };
            var(a).total_cmp(&var(b))
        })
        .unwrap_or(0);
    samples
        .iter()
        .map(|s| (s.0, f64::from(s.1[axis])))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_regular_strokes_in_a_noisy_surge() {
        // 1.4 strokes per second for 10 s at 30 samples per second, on a
        // slowly rising speed with a little noise.
        let rate = 1.4;
        let samples: Vec<(f64, f64)> = (0..300)
            .map(|i| {
                let t = f64::from(i) / 30.0;
                let noise = ((i * 7919) % 13) as f64 / 13.0 * 0.05;
                (
                    t,
                    3.0 + 0.1 * t + 0.4 * (std::f64::consts::TAU * rate * t).sin() + noise,
                )
            })
            .collect();
        let strokes = detect(&samples);
        assert!((13..=15).contains(&strokes.len()), "{strokes:?}");
        for pair in strokes.windows(2) {
            assert!((pair[1] - pair[0] - 1.0 / rate).abs() < 0.1, "{strokes:?}");
        }
    }

    #[test]
    fn flat_or_short_signals_give_nothing() {
        assert!(detect(&[(0.0, 1.0); 3]).is_empty());
        let flat: Vec<(f64, f64)> = (0..100).map(|i| (f64::from(i) / 30.0, 2.0)).collect();
        assert!(detect(&flat).is_empty());
    }

    #[test]
    fn picks_the_moving_axis() {
        let s: Vec<(f64, [f32; 3])> = (0..400)
            .map(|i| {
                let t = f64::from(i) / 200.0;
                (t, [9.8, (t * 9.0).sin() as f32, 0.01])
            })
            .collect();
        let picked = busiest_axis(&s);
        assert!((picked[50].1 - (0.25f64 * 9.0).sin()).abs() < 1e-6);
    }
}
