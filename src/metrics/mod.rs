//! Objective quality metrics between two layers (compression forensics):
//! per-frame PSNR and SSIM on luma, computed on a background thread.

use std::mem;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use rayon::prelude::*;

use crate::model::SourceId;
use crate::video::{DecodeOptions, DecoderKey, DecoderPool, Lane, RgbaFrame};

/// PSNR reported for bit-identical frames (MSE = 0).
pub const PSNR_IDENTICAL: f64 = 100.0;

fn luma_plane(rgba: &[u8]) -> Vec<u8> {
    rgba.par_chunks_exact(4)
        .map(|p| ((54 * u32::from(p[0]) + 183 * u32::from(p[1]) + 19 * u32::from(p[2])) >> 8) as u8)
        .collect()
}

/// `10·log10(255² / MSE)` over two equal-length luma planes.
pub fn psnr(a: &[u8], b: &[u8]) -> f64 {
    let sse: u64 = a
        .par_iter()
        .zip(b)
        .map(|(&x, &y)| u64::from(x.abs_diff(y)).pow(2))
        .sum();
    if sse == 0 || a.is_empty() {
        return PSNR_IDENTICAL;
    }
    let mse = sse as f64 / a.len() as f64;
    (10.0 * (255.0f64 * 255.0 / mse).log10()).min(PSNR_IDENTICAL)
}

/// Mean SSIM over 8×8 windows with stride 4 (box-window variant, as in the
/// libvpx "fast SSIM"); constants from Wang et al. 2004 with L = 255.
pub fn ssim(a: &[u8], b: &[u8], w: usize, h: usize) -> f64 {
    const WIN: usize = 8;
    const STRIDE: usize = 4;
    const C1: f64 = (0.01 * 255.0) * (0.01 * 255.0);
    const C2: f64 = (0.03 * 255.0) * (0.03 * 255.0);
    if w < WIN || h < WIN {
        return 1.0;
    }
    let rows: Vec<usize> = (0..=h - WIN).step_by(STRIDE).collect();
    let (sum, count) = rows
        .par_iter()
        .map(|&y| {
            let mut sum = 0.0;
            let mut count = 0usize;
            for x in (0..=w - WIN).step_by(STRIDE) {
                let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0, 0.0, 0.0, 0.0, 0.0);
                for r in 0..WIN {
                    let o = (y + r) * w + x;
                    for (&p, &q) in a[o..o + WIN].iter().zip(&b[o..o + WIN]) {
                        let (p, q) = (f64::from(p), f64::from(q));
                        sa += p;
                        sb += q;
                        saa += p * p;
                        sbb += q * q;
                        sab += p * q;
                    }
                }
                let n = (WIN * WIN) as f64;
                let (ma, mb) = (sa / n, sb / n);
                let (va, vb, cov) = (saa / n - ma * ma, sbb / n - mb * mb, sab / n - ma * mb);
                sum += ((2.0 * ma * mb + C1) * (2.0 * cov + C2))
                    / ((ma * ma + mb * mb + C1) * (va + vb + C2));
                count += 1;
            }
            (sum, count)
        })
        .reduce(|| (0.0, 0), |(s1, c1), (s2, c2)| (s1 + s2, c1 + c2));
    if count == 0 { 1.0 } else { sum / count as f64 }
}

/// For each output pixel along one axis: the first input pixel used and the
/// share each takes. Bicubic, widened when shrinking so that no input is
/// skipped (what FFmpeg's scaler does for VMAF).
fn bicubic_weights(from: usize, to: usize) -> Vec<(usize, Vec<f32>)> {
    let kernel = |x: f64| {
        const A: f64 = -0.6;
        let x = x.abs();
        if x < 1.0 {
            ((A + 2.0) * x - (A + 3.0)) * x * x + 1.0
        } else if x < 2.0 {
            ((A * x - 5.0 * A) * x + 8.0 * A) * x - 4.0 * A
        } else {
            0.0
        }
    };
    let ratio = from as f64 / to as f64;
    let spread = ratio.max(1.0);
    (0..to)
        .map(|i| {
            let centre = (i as f64 + 0.5) * ratio - 0.5;
            let lo = (centre - 2.0 * spread).ceil() as i64;
            let hi = (centre + 2.0 * spread).floor() as i64;
            // Pixels beyond the edge count as the edge pixel.
            let last = from as i64 - 1;
            let first = lo.clamp(0, last);
            let mut w = vec![0.0f64; (hi.clamp(0, last) - first + 1) as usize];
            for k in lo..=hi {
                w[(k.clamp(0, last) - first) as usize] += kernel((k as f64 - centre) / spread);
            }
            let sum: f64 = w.iter().sum();
            (
                first as usize,
                w.into_iter().map(|v| (v / sum) as f32).collect(),
            )
        })
        .collect()
}

/// Resizes a luma plane from `w × h` to `tw × th`.
fn resize_luma(src: &[u8], (w, h): (usize, usize), (tw, th): (usize, usize)) -> Vec<u8> {
    if (w, h) == (tw, th) || src.is_empty() || tw == 0 || th == 0 {
        return src.to_vec();
    }
    let (across, down) = (bicubic_weights(w, tw), bicubic_weights(h, th));
    let mut wide = vec![0.0f32; tw * h];
    wide.par_chunks_exact_mut(tw)
        .zip(src.par_chunks_exact(w))
        .for_each(|(out, row)| {
            for (o, (first, weights)) in out.iter_mut().zip(&across) {
                *o = weights
                    .iter()
                    .zip(&row[*first..])
                    .map(|(k, &v)| k * f32::from(v))
                    .sum();
            }
        });
    let mut out = vec![0u8; tw * th];
    out.par_chunks_exact_mut(tw)
        .zip(down.par_iter())
        .for_each(|(row, (first, weights))| {
            let mut sum = vec![0.0f32; tw];
            for (k, line) in weights.iter().zip(wide[first * tw..].chunks_exact(tw)) {
                for (s, v) in sum.iter_mut().zip(line) {
                    *s += k * v;
                }
            }
            for (o, s) in row.iter_mut().zip(sum) {
                *o = s.round().clamp(0.0, 255.0) as u8;
            }
        });
    out
}

/// Compares two frames; `b` is resized to `a`'s resolution if they differ.
pub fn compare(a: &RgbaFrame, b: &RgbaFrame) -> (f64, f64) {
    let size = |f: &RgbaFrame| (f.width as usize, f.height as usize);
    let (la, lb) = (
        luma_plane(a.pixels()),
        resize_luma(&luma_plane(b.pixels()), size(b), size(a)),
    );
    (
        psnr(&la, &lb),
        ssim(&la, &lb, a.width as usize, a.height as usize),
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QualitySample {
    pub master: i64,
    pub psnr: f64,
    pub ssim: f64,
    /// VMAF 0–100, when run (through the ffmpeg program).
    pub vmaf: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct MetricsSide {
    pub source: SourceId,
    pub path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct MetricsJob {
    pub generation: u64,
    pub a: MetricsSide,
    pub b: MetricsSide,
    /// `(master frame, source frame A, source frame B)` in timeline order.
    pub pairs: Vec<(i64, u64, u64)>,
}

pub enum MetricsEvent {
    Samples {
        generation: u64,
        samples: Vec<QualitySample>,
        done: usize,
        total: usize,
    },
    Failed {
        generation: u64,
        message: String,
    },
}

#[derive(Default)]
struct Pending {
    job: Option<MetricsJob>,
    cancelled: bool,
    shutdown: bool,
}

/// Background PSNR/SSIM calculator with its own full-resolution decoders, so
/// it never competes with the live view's ring buffers. Submitting a new job
/// abandons the one in progress.
pub struct MetricsEngine {
    pending: Arc<Mutex<Pending>>,
    wake: Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl MetricsEngine {
    pub fn spawn(sink: impl Fn(MetricsEvent) + Send + 'static) -> Result<Self> {
        let pending = Arc::new(Mutex::new(Pending::default()));
        let (wake, wake_rx) = bounded(1);
        let shared = Arc::clone(&pending);
        let worker = thread::Builder::new()
            .name("metrics".into())
            .spawn(move || run(&shared, &wake_rx, &sink))
            .context("spawning metrics thread")?;
        Ok(Self {
            pending,
            wake,
            worker: Some(worker),
        })
    }

    pub fn submit(&self, job: MetricsJob) {
        self.update(|p| {
            p.job = Some(job);
            p.cancelled = false;
        });
    }

    /// Abandons the job in progress.
    pub fn cancel(&self) {
        self.update(|p| {
            p.job = None;
            p.cancelled = true;
        });
    }

    fn update(&self, f: impl FnOnce(&mut Pending)) {
        f(&mut self.pending.lock().unwrap_or_else(PoisonError::into_inner));
        if let Err(TrySendError::Disconnected(())) = self.wake.try_send(()) {
            eprintln!("metrics thread has exited");
        }
    }
}

impl Drop for MetricsEngine {
    fn drop(&mut self) {
        self.update(|p| p.shutdown = true);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run(pending: &Mutex<Pending>, wake: &Receiver<()>, sink: &impl Fn(MetricsEvent)) {
    let mut pool = DecoderPool::new(DecodeOptions::export());
    let interrupted = || {
        let p = pending.lock().unwrap_or_else(PoisonError::into_inner);
        p.job.is_some() || p.cancelled || p.shutdown
    };
    while wake.recv().is_ok() {
        let taken = mem::take(&mut *pending.lock().unwrap_or_else(PoisonError::into_inner));
        if taken.shutdown {
            break;
        }
        let Some(job) = taken.job else { continue };
        let ka = DecoderKey {
            source: job.a.source,
            lane: Lane::Layer(0),
        };
        let kb = DecoderKey {
            source: job.b.source,
            lane: Lane::Layer(1),
        };
        pool.retain(|k| *k == ka || *k == kb);

        let total = job.pairs.len();
        let mut batch = Vec::new();
        for (i, &(master, fa, fb)) in job.pairs.iter().enumerate() {
            if interrupted() {
                break;
            }
            let frames = pool
                .frame(ka, &job.a.path, None, fa)
                .and_then(|a| Ok((a, pool.frame(kb, &job.b.path, None, fb)?)));
            match frames {
                Ok((a, b)) => {
                    let (psnr, ssim) = compare(&a, &b);
                    batch.push(QualitySample {
                        master,
                        psnr,
                        ssim,
                        vmaf: None,
                    });
                }
                Err(e) => {
                    sink(MetricsEvent::Failed {
                        generation: job.generation,
                        message: e.to_string(),
                    });
                    break;
                }
            }
            if batch.len() >= 8 || i + 1 == total {
                sink(MetricsEvent::Samples {
                    generation: job.generation,
                    samples: mem::take(&mut batch),
                    done: i + 1,
                    total,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_and_noisy() {
        let a: Vec<u8> = (0..64 * 64).map(|i| (i * 7 % 251) as u8).collect();
        assert_eq!(psnr(&a, &a), PSNR_IDENTICAL);
        assert!((ssim(&a, &a, 64, 64) - 1.0).abs() < 1e-9);
        let b: Vec<u8> = a.iter().map(|&v| v.saturating_add(4)).collect();
        // Uniform +4 error (with a little saturation) → PSNR ≈ 36 dB.
        let p = psnr(&a, &b);
        assert!((35.0..37.0).contains(&p), "{p}");
        assert!(ssim(&a, &b, 64, 64) < 1.0);
    }

    #[test]
    fn a_smaller_copy_scores_by_its_detail_not_its_pixel_grid() {
        // Smooth waves survive being halved, so the copy must score high.
        let (w, h) = (320usize, 180usize);
        let wave = |x: f64, y: f64| (128.0 + 60.0 * (x / 9.0).sin() + 50.0 * (y / 7.0).cos()) as u8;
        let plane = |w: usize, h: usize, s: f64| -> Vec<u8> {
            (0..h)
                .flat_map(|y| (0..w).map(move |x| wave((x as f64 + 0.5) * s, (y as f64 + 0.5) * s)))
                .collect()
        };
        let frame = |l: &[u8], w: usize, h: usize| {
            RgbaFrame::new(
                w as u32,
                h as u32,
                l.iter().flat_map(|&v| [v, v, v, 255]).collect(),
            )
        };
        let (full, half) = (plane(w, h, 1.0), plane(w / 2, h / 2, 2.0));
        let (up, up_ssim) = compare(&frame(&full, w, h), &frame(&half, w / 2, h / 2));
        assert!(
            up > 40.0 && up_ssim > 0.98,
            "enlarged: {up:.1} dB, {up_ssim:.4}"
        );
        let (down, down_ssim) = compare(&frame(&half, w / 2, h / 2), &frame(&full, w, h));
        assert!(
            down > 40.0 && down_ssim > 0.98,
            "shrunk: {down:.1} dB, {down_ssim:.4}"
        );
        // Same size: untouched. Flat pictures stay flat at any size.
        assert_eq!(resize_luma(&full, (w, h), (w, h)), full);
        assert!(
            resize_luma(&vec![77; w * h], (w, h), (101, 57))
                .iter()
                .all(|&v| v == 77)
        );
    }
}
