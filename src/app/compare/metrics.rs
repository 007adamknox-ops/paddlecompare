//! PSNR / SSIM quality metrics between the first two layers.

use super::*;
use crate::app::jobs::Job;

pub(super) const NEVER_TOGETHER: &str =
    "A and B are never seen at the same moment: line their clips up first";

/// The comparison frames at which both layers run, with the frame of each. One
/// that waits for the other before its In or after its Out is not measured.
pub(super) fn pairs(
    p: &Project,
    a: &ComparisonLayer,
    b: &ComparisonLayer,
    timing: Timing,
) -> Vec<(i64, u64, u64)> {
    let (lo, hi) = p.comparison_range(timing);
    let frame = |l, m| Some(p.layer_sample(l, m, timing).filter(|s| !s.held)?.frame);
    (lo..=hi)
        .filter_map(|m| Some((m, frame(a, m)?, frame(b, m)?)))
        .collect()
}

impl Controller {
    // ── Quality metrics ───────────────────────────────────────────────────

    pub(super) fn compute_metrics(&self) {
        // It is about the user's own layers and sync.
        self.end_replay();
        let Some(ui) = self.ui.upgrade() else { return };
        let b = ui.global::<CompareBridge>();
        let (ia, ib) = (b.get_metric_a(), b.get_metric_b());
        let timing = self.compare_opts().timing;
        let job = {
            let mut st = self.state.borrow_mut();
            let p = &st.project;
            let (Some(la), Some(lb)) = (
                row(ia).and_then(|i| p.comparison.get(i)),
                row(ib).and_then(|i| p.comparison.get(i)),
            ) else {
                drop(st);
                self.set_status("Pick two different layers for A and B");
                return;
            };
            if ia == ib {
                drop(st);
                self.set_status("Pick two different layers for A and B");
                return;
            }
            let pairs = pairs(p, la, lb, timing);
            if pairs.is_empty() {
                drop(st);
                self.set_status(NEVER_TOGETHER);
                return;
            }
            let side = |l: &ComparisonLayer| {
                let c = p.clip(l.clip_id)?;
                let s = p.clip_source(c)?;
                Some(MetricsSide {
                    source: s.id,
                    path: s.file_path.clone(),
                })
            };
            let (Some(a), Some(bside)) = (side(la), side(lb)) else {
                return;
            };
            st.compare.metrics_generation += 1;
            st.compare.metrics.clear();
            MetricsJob {
                generation: st.compare.metrics_generation,
                a,
                b: bside,
                pairs,
            }
        };
        b.set_metrics_progress(0.0);
        self.job_running(Job::Quality, "Measuring PSNR and SSIM", Some(0.0));
        b.set_metrics_status(
            format!("Computing {} frames at full resolution…", job.pairs.len()).into(),
        );
        self.state.borrow_mut().compare.worst_seen = 0;
        self.metrics.submit(job);
        self.scan_encode_info();
        self.refresh_encode_strips();
        self.refresh_compare_structure();
    }

    pub(in crate::app) fn on_metrics_event(&self, event: MetricsEvent) {
        match event {
            MetricsEvent::Samples {
                generation,
                samples,
                done,
                total,
            } => {
                {
                    let mut st = self.state.borrow_mut();
                    if generation != st.compare.metrics_generation {
                        return;
                    }
                    st.compare.metrics.extend(samples);
                }
                let status = metrics_summary(
                    &self.state.borrow().compare.metrics,
                    self.state.borrow().project.master_fps(),
                );
                self.with_ui(|ui| {
                    let b = ui.global::<CompareBridge>();
                    b.set_metrics_progress(done as f32 / total.max(1) as f32);
                    b.set_metrics_status(status.into());
                });
                self.job_progress(Job::Quality, done as f32 / total.max(1) as f32);
                if done == total {
                    self.job_ended(Job::Quality);
                    self.set_status("Quality measured: see the Quality panel");
                }
                // Redraw the sparkline every ~10 % to keep the UI light.
                if done == total || done % (total / 10).max(8) < 8 {
                    self.refresh_compare_structure();
                }
            }
            MetricsEvent::Failed {
                generation,
                message,
            } => {
                if generation == self.state.borrow().compare.metrics_generation {
                    self.quality_ended(Job::Quality, Some(&format!("Metrics failed: {message}")));
                    self.set_error(format!("Quality metrics failed: {message}"));
                }
            }
        }
    }

    /// Ends every quality measurement and forgets what it showed.
    pub(in crate::app) fn stop_quality(&self) {
        self.state.borrow_mut().compare.metrics_generation += 1;
        self.metrics.cancel();
        self.vmaf.borrow_mut().take();
        self.job_ended(Job::Vmaf);
        self.quality_ended(Job::Quality, Some(""));
    }

    pub(in crate::app) fn cancel_metrics(&self) {
        self.state.borrow_mut().compare.metrics_generation += 1;
        self.metrics.cancel();
        self.quality_ended(Job::Quality, None);
        self.set_status("Measuring stopped: the frames done so far are kept");
    }
}

pub(super) fn metrics_summary(
    samples: &[crate::metrics::QualitySample],
    fps: crate::model::FrameRate,
) -> String {
    if samples.is_empty() {
        return String::new();
    }
    let measured: Vec<_> = samples.iter().filter(|s| s.psnr.is_finite()).collect();
    if measured.is_empty() {
        return String::new();
    }
    let n = measured.len() as f64;
    let avg_p = measured.iter().map(|s| s.psnr).sum::<f64>() / n;
    let avg_s = measured.iter().map(|s| s.ssim).sum::<f64>() / n;
    let worst = measured.iter().min_by(|a, b| a.psnr.total_cmp(&b.psnr));
    let mut s = format!("PSNR avg {avg_p:.2} dB · SSIM avg {avg_s:.4}");
    if let Some(w) = worst {
        let _ = write!(
            s,
            "\nWorst: {:.2} dB / {:.4} at t {}",
            w.psnr,
            w.ssim,
            format_seconds(fps.frame_to_seconds(w.master))
        );
    }
    s
}

/// Sparkline path (PSNR clamped to 20–60 dB, or SSIM to 0.5–1) plus the
/// normalised positions of quality drops (> 2σ below the mean).
pub(super) fn sparkline(
    samples: &[crate::metrics::QualitySample],
    kind: i32,
    lo: i64,
    span: f64,
) -> (String, Vec<f64>) {
    if samples.len() < 2 {
        return (String::new(), Vec::new());
    }
    let mut sorted: Vec<_> = samples
        .iter()
        .filter(|s| super::encode::metric_value(s, kind).is_some())
        .copied()
        .collect();
    if sorted.len() < 2 {
        return (String::new(), Vec::new());
    }
    sorted.sort_by_key(|s| s.master);
    let value =
        |s: &crate::metrics::QualitySample| super::encode::metric_value(s, kind).unwrap_or(0.0);
    let (vmin, vmax) = match kind {
        1 => (0.5, 1.0),
        2 => (40.0, 100.0),
        _ => (20.0, 60.0),
    };
    let pts: Vec<Pt> = sorted
        .iter()
        .map(|s| Pt {
            x: ((s.master - lo) as f64 / span) as f32,
            y: (1.0 - ((value(s) - vmin) / (vmax - vmin)).clamp(0.0, 1.0)) as f32,
        })
        .collect();
    let n = sorted.len() as f64;
    let mean = sorted.iter().map(value).sum::<f64>() / n;
    let sd = (sorted
        .iter()
        .map(|s| (value(s) - mean).powi(2))
        .sum::<f64>()
        / n)
        .sqrt();
    let drops = sorted
        .iter()
        .filter(|s| sd > 0.0 && value(s) < mean - 2.0 * sd)
        .map(|s| (s.master - lo) as f64 / span)
        .collect();
    (path_commands(&pts, false), drops)
}
