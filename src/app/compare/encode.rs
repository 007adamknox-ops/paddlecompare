//! Compression inspection: frame-type / frame-size strips for the two
//! metric layers, a readout of the frames under the playhead, VMAF through
//! the `ffmpeg` program, and stepping through the worst frames.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use super::*;
use crate::FrameStrip;
use crate::app::jobs::Job;
use crate::app::with_controller;
use crate::video::frameinfo::{self, EncodeInfo, FrameKind};

thread_local! {
    static INFO: RefCell<HashMap<PathBuf, Option<Rc<EncodeInfo>>>> = RefCell::default();
    static SCANNING: RefCell<HashSet<PathBuf>> = RefCell::default();
}

fn info_for(path: &PathBuf) -> Option<Rc<EncodeInfo>> {
    INFO.with(|i| i.borrow().get(path).cloned().flatten())
}

/// The `ffmpeg` program measuring VMAF, and the thread that listens to it.
/// Dropping it stops both, so neither outlives the app.
pub(in crate::app) struct VmafRun {
    ffmpeg: Arc<Mutex<Ffmpeg>>,
    listener: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Ffmpeg {
    child: Option<Child>,
    stopped: bool,
}

impl VmafRun {
    pub(in crate::app) fn stop(&self) {
        let mut f = self.ffmpeg.lock().unwrap_or_else(PoisonError::into_inner);
        f.stopped = true;
        if let Some(child) = &mut f.child {
            let _ = child.kill();
        }
    }
}

impl Drop for VmafRun {
    fn drop(&mut self) {
        self.stop();
        if let Some(t) = self.listener.take() {
            let _ = t.join();
        }
    }
}

/// Runs `command` until it ends, giving `line` each line it prints. `None` if
/// it was stopped, else its result with what it said about errors.
fn run_ffmpeg(
    command: &mut std::process::Command,
    ffmpeg: &Mutex<Ffmpeg>,
    mut line: impl FnMut(&str),
) -> anyhow::Result<Option<(bool, String)>> {
    let lock = || ffmpeg.lock().unwrap_or_else(PoisonError::into_inner);
    let (stdout, stderr) = {
        let mut f = lock();
        if f.stopped {
            return Ok(None);
        }
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                anyhow::anyhow!("could not run the ffmpeg program ({e}); install ffmpeg")
            })?;
        let pipes = (child.stdout.take(), child.stderr.take());
        f.child = Some(child);
        pipes
    };
    // Read alongside, or a flood of errors would block ffmpeg.
    let errors =
        stderr.map(|e| thread::spawn(move || std::io::read_to_string(e).unwrap_or_default()));
    for l in stdout
        .into_iter()
        .flat_map(|o| BufReader::new(o).lines())
        .map_while(Result::ok)
    {
        line(&l);
    }
    let child = lock().child.take();
    let ok = child
        .map(|mut c| c.wait())
        .transpose()?
        .is_some_and(|s| s.success());
    let errors = errors.and_then(|t| t.join().ok()).unwrap_or_default();
    Ok(if lock().stopped {
        None
    } else {
        Some((ok, errors))
    })
}

/// Most bars drawn per strip (frames are max-pooled beyond this).
const MAX_BARS: usize = 900;

impl Controller {
    /// The metric A and B layers, as layer indices.
    fn metric_layers(&self) -> Vec<usize> {
        let Some(ui) = self.ui.upgrade() else {
            return Vec::new();
        };
        let b = ui.global::<CompareBridge>();
        let n = self.state.borrow().shown().comparison.len();
        let mut v: Vec<usize> = [b.get_metric_a(), b.get_metric_b()]
            .into_iter()
            .filter_map(row)
            .filter(|&i| i < n)
            .collect();
        v.dedup();
        v
    }

    /// Scans the A/B files in the background if not done yet.
    pub(super) fn scan_encode_info(&self) {
        let paths: Vec<PathBuf> = {
            let st = self.state.borrow();
            let p = st.shown();
            self.metric_layers()
                .into_iter()
                .filter_map(|i| {
                    Some(
                        p.clip_source(p.clip(p.comparison.get(i)?.clip_id)?)?
                            .file_path
                            .clone(),
                    )
                })
                .filter(|path| {
                    !INFO.with(|i| i.borrow().contains_key(path))
                        && !SCANNING.with(|s| s.borrow().contains(path))
                })
                .collect()
        };
        for path in paths {
            SCANNING.with(|s| s.borrow_mut().insert(path.clone()));
            let _ = thread::Builder::new()
                .name("frame-types".into())
                .spawn(move || {
                    crate::sys::run_in_background();
                    let found = frameinfo::scan(&path).ok().filter(|i| !i.frames.is_empty());
                    let _ = slint::invoke_from_event_loop(move || {
                        SCANNING.with(|s| s.borrow_mut().remove(&path));
                        INFO.with(|i| i.borrow_mut().insert(path, found.map(Rc::new)));
                        with_controller(|c| {
                            c.refresh_encode_strips();
                            c.refresh_frame_here();
                        });
                    });
                });
        }
    }

    /// Bars for each A/B layer over the comparison range: height = frame
    /// size, one path per frame type.
    pub(super) fn refresh_encode_strips(&self) {
        let timing = self.compare_opts().timing;
        let strips: Vec<FrameStrip> = {
            let st = self.state.borrow();
            let p = st.shown();
            let (lo, hi) = p.comparison_range(timing);
            let span = (hi - lo).max(1) as usize + 1;
            let fps = p.master_fps().as_f64();
            self.metric_layers()
                .into_iter()
                .filter_map(|i| {
                    let layer = p.comparison.get(i)?;
                    let clip = p.clip(layer.clip_id)?;
                    let src = p.clip_source(clip)?;
                    let info = info_for(&src.file_path)?;
                    let per_bar = span.div_ceil(MAX_BARS).max(1);
                    let mut bars: Vec<(f64, FrameKind, u32)> = Vec::new();
                    let mut m = lo;
                    while m <= hi {
                        // Biggest frame in this bar's slice; its type wins.
                        let best = (m..(m + per_bar as i64).min(hi + 1))
                            .filter_map(|mm| {
                                // Frames held before / after the run are not encoded frames of it.
                                let sample =
                                    p.layer_sample(layer, mm, timing).filter(|s| !s.held)?;
                                info.frames.get(sample.frame as usize).copied()
                            })
                            .max_by_key(|f| (f.kind == FrameKind::I, f.bytes));
                        if let Some(f) = best {
                            bars.push(((m - lo) as f64 / span as f64, f.kind, f.bytes));
                        }
                        m += per_bar as i64;
                    }
                    let top = bars.iter().map(|b| b.2).max().unwrap_or(1).max(1) as f64;
                    let path = |kind: FrameKind| {
                        let mut s = String::new();
                        for (x, k, bytes) in &bars {
                            if *k == kind {
                                let x = x * 1000.0;
                                let y = 1000.0 - (f64::from(*bytes) / top).sqrt() * 1000.0;
                                let _ = write!(s, "M{x:.1} 1000 L{x:.1} {y:.1} ");
                            }
                        }
                        s
                    };
                    let name = if clip.run.paddler_name.is_empty() {
                        &clip.name
                    } else {
                        &clip.run.paddler_name
                    };
                    let gop = info
                        .gop()
                        .map_or(String::new(), |g| format!(", I frame every {g:.0}"));
                    let label = format!(
                        "{} {name}: {} {:.1} Mbit/s{gop}",
                        if i == row(self
                            .ui
                            .upgrade()
                            .map_or(0, |u| u.global::<CompareBridge>().get_metric_a()))
                        .unwrap_or(0)
                        {
                            "A"
                        } else {
                            "B"
                        },
                        info.codec,
                        info.bitrate(fps) / 1e6
                    );
                    Some(FrameStrip {
                        i: path(FrameKind::I).into(),
                        p: path(FrameKind::P).into(),
                        b: path(FrameKind::B).into(),
                        label: label.into(),
                    })
                })
                .collect()
        };
        self.with_ui(|ui| ui.global::<CompareBridge>().set_frame_strips(model(strips)));
    }

    /// "A: P 23.1 kB · B: B 7.9 kB" for the frames under the playhead.
    pub(super) fn refresh_frame_here(&self) {
        let text = {
            let st = self.state.borrow();
            let p = st.shown();
            let master = st.compare.master;
            let timing = self.compare_opts().timing;
            self.metric_layers()
                .into_iter()
                .zip(["A", "B"])
                .filter_map(|(i, tag)| {
                    let layer = p.comparison.get(i)?;
                    let src = p.clip_source(p.clip(layer.clip_id)?)?;
                    let frame = p
                        .layer_sample(layer, master, timing)
                        .filter(|s| !s.held)?
                        .frame;
                    let f = info_for(&src.file_path)?
                        .frames
                        .get(frame as usize)
                        .copied()?;
                    Some(format!(
                        "{tag}: {} frame, {:.1} kB",
                        f.kind.letter(),
                        f64::from(f.bytes) / 1000.0
                    ))
                })
                .collect::<Vec<_>>()
                .join(" · ")
        };
        self.with_ui(|ui| ui.global::<CompareBridge>().set_frame_here(text.into()));
    }

    /// Jumps to the next of the worst frames (lowest value of the metric the
    /// sparkline shows; neighbours within half a second count as one).
    pub(super) fn next_worst_frame(&self) {
        let kind = self
            .ui
            .upgrade()
            .map_or(0, |ui| ui.global::<CompareBridge>().get_metric_kind());
        let (target, label) = {
            let mut st = self.state.borrow_mut();
            let gap = (st.project.master_fps().as_f64() / 2.0).round() as i64;
            let mut samples: Vec<(i64, f64)> = st
                .compare
                .metrics
                .iter()
                .filter_map(|s| Some((s.master, metric_value(s, kind)?)))
                .collect();
            samples.sort_by(|a, b| a.1.total_cmp(&b.1));
            let mut worst: Vec<(i64, f64)> = Vec::new();
            for s in samples {
                if worst.iter().all(|w| (w.0 - s.0).abs() > gap) {
                    worst.push(s);
                    if worst.len() == 10 {
                        break;
                    }
                }
            }
            if worst.is_empty() {
                drop(st);
                self.set_status("Compute the metrics first");
                return;
            }
            let k = st.compare.worst_seen % worst.len();
            st.compare.worst_seen = k + 1;
            let unit = match kind {
                1 => format!("SSIM {:.4}", worst[k].1),
                2 => format!("VMAF {:.1}", worst[k].1),
                _ => format!("PSNR {:.2} dB", worst[k].1),
            };
            (
                worst[k].0,
                format!("Worst frame {} of {}: {unit}", k + 1, worst.len()),
            )
        };
        self.seek_master(target);
        self.set_status(label);
    }

    /// Runs VMAF (A = reference, B = the encode being judged) over the
    /// comparison range with the `ffmpeg` program and its libvmaf filter.
    pub(super) fn run_vmaf(&self) {
        // It is about the user's own layers and sync.
        self.end_replay();
        let job = {
            let st = self.state.borrow();
            let p = &st.project;
            let timing = self.compare_opts().timing;
            let layers = self.metric_layers();
            let (Some(&ia), Some(&ib)) = (layers.first(), layers.get(1)) else {
                drop(st);
                self.set_status("Pick two different layers for A and B");
                return;
            };
            let (la, lb) = (&p.comparison[ia], &p.comparison[ib]);
            let side =
                |l: &ComparisonLayer| -> Option<(PathBuf, crate::model::FrameRate, u32, u32)> {
                    let s = p.clip_source(p.clip(l.clip_id)?)?;
                    Some((s.file_path.clone(), s.fps, s.width, s.height))
                };
            let (Some(a), Some(b)) = (side(la), side(lb)) else {
                return;
            };
            let pairs = in_step(&pairs(p, la, lb, timing), a.1, b.1).to_vec();
            (a, b, pairs, st.compare.metrics_generation)
        };
        let ((pa, fpa, w, h), (pb, fpb, _, _), pairs, generation) = job;
        let (Some(&(_, fa, fb)), Some(&(_, last, _))) = (pairs.first(), pairs.last()) else {
            self.set_status(NEVER_TOGETHER);
            return;
        };
        let frames = last - fa + 1;
        if self.vmaf.borrow().is_some() {
            self.set_status("VMAF is already running");
            return;
        }
        self.job_running(
            Job::Vmaf,
            format!("Measuring VMAF on {frames} frames"),
            Some(0.0),
        );
        self.with_ui(|ui| {
            let b = ui.global::<CompareBridge>();
            b.set_metrics_progress(0.0);
            b.set_metrics_status(format!("Running VMAF on {frames} frames (this is slow)…").into());
        });
        let log_name = format!("rvc-vmaf-{}.json", std::process::id());
        let log = std::env::temp_dir().join(&log_name);
        let project_no = self.project_no.get();
        let ffmpeg = Arc::<Mutex<Ffmpeg>>::default();
        let shared = Arc::clone(&ffmpeg);
        let listener = thread::Builder::new().name("vmaf".into()).spawn(move || {
            let result = (|| -> anyhow::Result<Option<Vec<f64>>> {
                let ss = |f: u64, fps: crate::model::FrameRate| format!("{:.6}", fps.frame_to_seconds(f as i64));
                let threads = thread::available_parallelism().map_or(4, |n| n.get());
                let graph = format!(
                    "[1:v]scale={w}:{h}:flags=bicubic,setpts=PTS-STARTPTS[d];[0:v]setpts=PTS-STARTPTS[r];[d][r]libvmaf=log_fmt=json:log_path={log_name}:n_threads={threads}"
                );
                let mut command = crate::sys::program("ffmpeg");
                command
                    // The filter takes a bare name only: the ":" of a Windows
                    // path would end the option.
                    .current_dir(std::env::temp_dir())
                    .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-progress", "pipe:1", "-ss", &ss(fa, fpa), "-i"])
                    .arg(std::path::absolute(&pa)?)
                    .args(["-ss", &ss(fb, fpb), "-i"])
                    .arg(std::path::absolute(&pb)?)
                    .args(["-frames:v", &frames.to_string(), "-lavfi", &graph, "-f", "null", "-"]);
                // A line "frame=N" about twice a second.
                let ended = run_ffmpeg(&mut command, &shared, |line| {
                    if let Some(n) = line.strip_prefix("frame=").and_then(|n| n.trim().parse::<f32>().ok()) {
                        let done = (n / frames as f32).clamp(0.0, 1.0);
                        let _ = slint::invoke_from_event_loop(move || with_controller(|c| c.vmaf_progress(done)));
                    }
                });
                let Some((ok, errors)) = ended? else {
                    let _ = std::fs::remove_file(&log);
                    return Ok(None);
                };
                if !ok {
                    anyhow::bail!("{}", errors.lines().last().unwrap_or("ffmpeg failed"));
                }
                let text = std::fs::read_to_string(&log)?;
                let _ = std::fs::remove_file(&log);
                let v: serde_json::Value = serde_json::from_str(&text)?;
                let scores = v["frames"].as_array().map(|a| a.iter().filter_map(|f| f["metrics"]["vmaf"].as_f64()).collect());
                Ok(Some(scores.unwrap_or_default()))
            })();
            let _ = slint::invoke_from_event_loop(move || with_controller(|c| c.on_vmaf_done(project_no, generation, &pairs, result)));
        });
        *self.vmaf.borrow_mut() = Some(VmafRun {
            ffmpeg,
            listener: listener.ok(),
        });
    }

    fn vmaf_progress(&self, done: f32) {
        self.job_progress(Job::Vmaf, done);
        self.with_ui(|ui| ui.global::<CompareBridge>().set_metrics_progress(done));
    }

    pub(in crate::app) fn cancel_vmaf(&self) {
        if let Some(run) = self.vmaf.borrow().as_ref() {
            run.stop();
        }
    }

    /// `result` is `None` if the measurement was stopped.
    fn on_vmaf_done(
        &self,
        project_no: u64,
        generation: u64,
        pairs: &[(i64, u64, u64)],
        result: anyhow::Result<Option<Vec<f64>>>,
    ) {
        if self.project_no.get() != project_no {
            return; // about a project that is no longer open
        }
        self.vmaf.borrow_mut().take();
        self.quality_ended(Job::Vmaf, None);
        let status = match result {
            Ok(Some(scores)) if !scores.is_empty() => {
                let mut st = self.state.borrow_mut();
                if st.compare.metrics_generation != generation {
                    return;
                }
                let first = pairs.first().map_or(0, |p| p.1);
                let mut at: HashMap<i64, f64> = pairs
                    .iter()
                    .filter_map(|&(m, a, _)| {
                        Some((m, *scores.get(usize::try_from(a - first).ok()?)?))
                    })
                    .collect();
                for s in &mut st.compare.metrics {
                    if let Some(score) = at.remove(&s.master) {
                        s.vmaf = Some(score);
                    }
                }
                let alone = at
                    .into_iter()
                    .map(|(master, score)| crate::metrics::QualitySample {
                        master,
                        psnr: f64::NAN,
                        ssim: f64::NAN,
                        vmaf: Some(score),
                    });
                st.compare.metrics.extend(alone);
                let avg = scores.iter().sum::<f64>() / scores.len() as f64;
                let low = scores.iter().copied().fold(f64::INFINITY, f64::min);
                format!(
                    "VMAF avg {avg:.1} · lowest {low:.1} (0–100, above ~93 looks like the original)"
                )
            }
            Ok(None) => {
                self.set_status("VMAF cancelled");
                "VMAF cancelled".to_owned()
            }
            Ok(Some(_)) => "VMAF gave no scores".to_owned(),
            Err(e) => {
                self.set_error(format!("VMAF failed: {e:#}"));
                format!("VMAF failed: {e:#}")
            }
        };
        self.with_ui(|ui| {
            let b = ui.global::<CompareBridge>();
            let before = b.get_metrics_status().to_string();
            let kept: Vec<&str> = before
                .lines()
                .filter(|l| !l.starts_with("VMAF") && !l.starts_with("Running VMAF"))
                .collect();
            let mut text = kept.join("\n");
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&status);
            b.set_metrics_status(text.into());
        });
        self.refresh_compare_structure();
    }
}

/// The longest stretch in which both layers go on side by side, as two files
/// do that are played from there: a pause of one, or gate-lock, ends it.
fn in_step(
    pairs: &[(i64, u64, u64)],
    fps_a: crate::model::FrameRate,
    fps_b: crate::model::FrameRate,
) -> &[(i64, u64, u64)] {
    // Between two frame rates the nearest frame is up to one off.
    let slack = 1.01 / fps_a.as_f64().min(fps_b.as_f64()).max(1.0);
    let apart = |&(_, a, b): &(i64, u64, u64)| {
        fps_b.frame_to_seconds(b as i64) - fps_a.frame_to_seconds(a as i64)
    };
    let (mut best, mut from) = (0..0, 0);
    for i in 0..pairs.len() {
        let on = i > from
            && pairs[i].0 == pairs[i - 1].0 + 1
            && (apart(&pairs[i]) - apart(&pairs[from])).abs() <= slack;
        if !on {
            from = i;
        }
        if i + 1 - from > best.len() {
            best = from..i + 1;
        }
    }
    &pairs[best]
}

/// The value the sparkline shows: 0 PSNR, 1 SSIM, 2 VMAF.
pub(super) fn metric_value(s: &crate::metrics::QualitySample, kind: i32) -> Option<f64> {
    let v = match kind {
        1 => s.ssim,
        2 => s.vmaf?,
        _ => s.psnr,
    };
    v.is_finite().then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{FrameRate, SourceId, SourceVideo};

    #[test]
    fn only_frames_that_belong_together_are_measured() {
        let mut p = Project::new();
        let source = p.add_source(SourceVideo {
            id: SourceId(0),
            file_path: "/v/a.mp4".into(),
            display_name: "a".into(),
            total_frames: 1000,
            fps: FrameRate::new(25, 1),
            width: 64,
            height: 36,
            rotation: 0,
            lens: None,
            relative_path: None,
        });
        // B begins 5 frames after A, and ends 10 before it.
        for (first, last) in [(100, 200), (105, 190)] {
            let mut c = ClipCut::new(p.new_clip_id(), source);
            (c.in_frame, c.out_frame, c.sync_frame) = (first, last, 150);
            p.comparison.push(ComparisonLayer::new(c.id, 1.0));
            p.upsert_clip(c);
        }
        let of = |p: &Project, pauses| {
            let timing = Timing {
                pauses,
                ..Timing::default()
            };
            pairs(p, &p.comparison[0], &p.comparison[1], timing)
        };
        let fps = FrameRate::new(25, 1);
        let all = of(&p, false);
        assert_eq!((all.len(), all[0]), (86, (-45, 105, 105)));
        assert_eq!(in_step(&all, fps, fps), all);
        // A waits two seconds at frame 170: from then on it is behind.
        p.clips[0].toggle_pause(170);
        let all = of(&p, true);
        let same = in_step(&all, fps, fps);
        assert_eq!((same[0].1, same.last().map(|p| p.2)), (105, Some(171)));
        // Between frame rates, one of them may be a frame off now and then.
        let mixed: Vec<_> = (0..300u64).map(|m| (m as i64, m, m * 2 + m % 2)).collect();
        assert_eq!(in_step(&mixed, fps, FrameRate::new(50, 1)).len(), 300);
        assert!(in_step(&[], fps, fps).is_empty());
    }
}
