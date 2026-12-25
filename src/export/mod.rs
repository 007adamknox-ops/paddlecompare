//! Offscreen export of the comparison: annotated PNG stills and H.264 MP4s,
//! rendered at full source resolution on a background thread.

#[cfg(feature = "ffmpeg")]
pub mod audio;
#[cfg(feature = "ffmpeg")]
mod mp4;
#[cfg(feature = "ffmpeg")]
mod spoken;
#[cfg(feature = "ffmpeg")]
pub use mp4::{Mp4Writer, VoiceWriter};
pub mod pdf;
pub mod raster;
pub mod target;

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use anyhow::{Context, Result, anyhow, bail};

use crate::model::FrameRate;
use crate::overlay::Scene;
use crate::render::{CompositeSpec, Renderer};
use crate::video::DecodeOptions;
use target::{PartFile, Written};

#[derive(Debug, Clone)]
pub enum ExportKind {
    Png(PathBuf),
    Mp4(PathBuf),
    /// Small 720p MP4 for phones and messaging apps.
    PhoneMp4(PathBuf),
    /// Short animated GIF (made from a small MP4 by the ffmpeg program).
    Gif(PathBuf),
}

impl ExportKind {
    pub fn path(&self) -> &Path {
        let (Self::Png(p) | Self::Mp4(p) | Self::PhoneMp4(p) | Self::Gif(p)) = self;
        p
    }
}

#[derive(Debug, Clone)]
pub struct ExportFrame {
    pub spec: CompositeSpec,
    /// Overlays and HUD for this frame, in normalised coordinates.
    pub scene: Scene,
    /// What of a video is heard under a voice-over: the file, and how many
    /// seconds into it. `None` while the picture is held or runs at another
    /// speed than its own.
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub heard: Option<(PathBuf, f64)>,
}

pub struct ExportJob {
    pub kind: ExportKind,
    /// The project's videos, which are never written over.
    pub sources: Vec<PathBuf>,
    /// How many frames to write, and what each one shows. Asked for on the
    /// export thread, one at a time, so long videos start at once and need no
    /// memory for frames still to come.
    pub count: usize,
    pub frame: Box<dyn Fn(usize) -> ExportFrame + Send>,
    /// How many frames back strobe ghosts reach (0 = none).
    pub ghost_reach: u64,
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub fps: FrameRate,
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    /// Slow-motion factor for MP4: each frame is written this many times
    /// (1 = real time, 2 = half speed, 4 = quarter speed).
    pub slow: u32,
    /// The sound file of a voice-over, for an MP4 of one: heard from the first
    /// frame on, with what the frames say under it.
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub voice: Option<PathBuf>,
}

pub enum ExportEvent {
    Progress(f32),
    Done(Written),
    Failed(String),
    Cancelled,
}

pub struct ExportHandle {
    cancel: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl ExportHandle {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_finished(&self) -> bool {
        self.worker.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for ExportHandle {
    fn drop(&mut self) {
        self.cancel();
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

pub fn spawn(job: ExportJob, sink: impl Fn(ExportEvent) + Send + 'static) -> Result<ExportHandle> {
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let worker = thread::Builder::new()
        .name("export".into())
        .spawn(move || {
            let event = match run(&job, &flag, &sink) {
                Ok(Some(written)) => ExportEvent::Done(written),
                Ok(None) => ExportEvent::Cancelled,
                Err(e) => ExportEvent::Failed(format!("{e:#}")),
            };
            sink(event);
        })
        .context("spawning export thread")?;
    Ok(ExportHandle {
        cancel,
        worker: Some(worker),
    })
}

/// Composites one frame at full resolution and burns in its overlays.
fn render(renderer: &mut Renderer, frame: &ExportFrame) -> Result<(u32, u32, Vec<u8>)> {
    let mut out = renderer
        .composite::<Vec<u8>>(&frame.spec)
        .ok_or_else(|| anyhow!("no visible layers to export"))?;
    if let Some(err) = out.errors.first() {
        bail!("{err}");
    }
    raster::draw_scene(&mut out.pixels, out.width, out.height, &frame.scene);
    Ok((out.width, out.height, out.pixels))
}

/// Writes the job's file; `None` if cancelled. Only a complete file takes the
/// name asked for, so cancelling or failing leaves what was there before.
fn run(
    job: &ExportJob,
    cancel: &AtomicBool,
    sink: &impl Fn(ExportEvent),
) -> Result<Option<Written>> {
    let part = |extension| PartFile::new(job.kind.path(), extension, &job.sources);
    let mut renderer = Renderer::new(DecodeOptions::export_with_history(job.ghost_reach));
    let (out, done) = match &job.kind {
        ExportKind::Png(_) => {
            let out = part("png")?;
            let (w, h, pixels) = render(&mut renderer, &(job.frame)(0))?;
            write_png(out.path(), w, h, &pixels)?;
            sink(ExportEvent::Progress(1.0));
            (out, true)
        }
        ExportKind::Mp4(_) | ExportKind::PhoneMp4(_) => {
            let out = part("mp4")?;
            let side = matches!(job.kind, ExportKind::PhoneMp4(_)).then_some(PHONE_SIDE);
            let done = write_mp4(out.path(), job, &mut renderer, cancel, sink, side)?;
            (out, done)
        }
        ExportKind::Gif(_) => {
            let (video, out) = (part("mp4")?, part("gif")?);
            let done = write_mp4(
                video.path(),
                job,
                &mut renderer,
                cancel,
                sink,
                Some(GIF_SIDE),
            )? && !cancel.load(Ordering::Relaxed);
            if done {
                mp4_to_gif(video.path(), out.path())?;
            }
            (out, done)
        }
    };
    done.then(|| out.commit()).transpose()
}

/// The size of a voice-over that begins with no picture at all.
#[cfg(feature = "ffmpeg")]
const NO_PICTURE: (u32, u32) = (1280, 720);

/// Long side of phone exports (720p) and GIFs.
const PHONE_SIDE: u32 = 1280;
const GIF_SIDE: u32 = 640;

/// Converts an MP4 to a GIF at 15 fps with its own colour palette, using the
/// ffmpeg program.
fn mp4_to_gif(mp4: &Path, gif: &Path) -> Result<()> {
    let out = crate::sys::program("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y", "-i"])
        .arg(mp4)
        .args(["-vf", "fps=15,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=3", "-loop", "0"])
        .arg(gif)
        .output()
        .map_err(|e| anyhow!("GIF export needs the ffmpeg program ({e})"))?;
    if !out.status.success() {
        bail!(
            "ffmpeg: {}",
            String::from_utf8_lossy(&out.stderr)
                .lines()
                .last()
                .unwrap_or("failed")
        );
    }
    Ok(())
}

/// Writes the frames as an MP4; `false` if cancelled part-way.
#[cfg(feature = "ffmpeg")]
fn write_mp4(
    path: &Path,
    job: &ExportJob,
    renderer: &mut Renderer,
    cancel: &AtomicBool,
    sink: &impl Fn(ExportEvent),
    max_side: Option<u32>,
) -> Result<bool> {
    let total = job.count.max(1);
    let slow = job.slow.max(1);
    let mut spoken = job.voice.as_deref().map(spoken::Mixer::new);
    // Slow motion keeps the sound, stretched to match at the same pitch.
    let own = if spoken.is_some() {
        None
    } else {
        base_audio(job)
    };
    let audio = own.map(|(t, t0)| (if slow > 1 { t.stretched(slow) } else { t }, t0));
    let fps = job.fps.as_f64().max(1.0);
    // Audio is laid out at the rate the video is actually encoded at.
    let out_fps = job.fps.standardize().as_f64().max(1.0);
    let per_frame = |i: usize| {
        let at = |k: usize| (k as f64 * f64::from(audio::RATE) / out_fps).round() as i64;
        (at(i + 1) - at(i)) as usize
    };
    let (mut left, mut right) = (Vec::new(), Vec::new());
    let mut prev_source: Option<u64> = None;
    let mut writer: Option<(mp4::Mp4Writer, u32, u32)> = None;
    for i in 0..job.count {
        if cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let frame = (job.frame)(i);
        // The coach goes on speaking when every layer is hidden or gone.
        let empty = spoken.is_some() && !frame.spec.layers.iter().any(|l| l.visible);
        let (w, h, pixels) = if empty {
            let (w, h) = writer.as_ref().map_or(NO_PICTURE, |(_, w, h)| (*w, *h));
            let mut black = [0, 0, 0, 255].repeat(w as usize * h as usize);
            raster::draw_scene(&mut black, w, h, &frame.scene);
            (w, h, black)
        } else {
            render(renderer, &frame)?
        };
        if writer.is_none() {
            let sound = audio.is_some() || spoken.is_some();
            let wr = match max_side {
                Some(side) => mp4::Mp4Writer::create_small(path, w, h, job.fps, sound, side)?,
                None => mp4::Mp4Writer::create(path, w, h, job.fps, sound)?,
            };
            writer = Some((wr, w, h));
        }
        if let Some((wr, ww, wh)) = writer.as_mut() {
            // The canvas follows the base layer and the layout, which can change
            // in a voice-over; the video keeps the size of its first frame.
            let pixels = if (w, h) == (*ww, *wh) {
                pixels
            } else {
                fitted(crate::video::RgbaFrame::new(w, h, pixels), *ww, *wh)
            };
            for _ in 0..job.slow.max(1) {
                wr.write(&pixels)?;
            }
            // Sound plays only while the base run advances in real time;
            // simulated pauses and held frames are silent.
            if let Some((track, t0)) = &audio {
                // Audio for every copy of this frame written.
                let first_out = i * slow as usize;
                let n: usize = (first_out..first_out + slow as usize).map(per_frame).sum();
                left.clear();
                right.clear();
                let source = frame.spec.layers.first().map(|l| l.frame);
                let advancing = matches!((prev_source, source), (None, Some(_)))
                    || matches!((prev_source, source), (Some(p), Some(s)) if s == p + 1);
                match source.filter(|_| advancing) {
                    Some(f) => {
                        let at = ((f as f64 / fps - t0) * f64::from(audio::RATE) * f64::from(slow))
                            .round() as i64;
                        track.slice(at, n, &mut left, &mut right);
                    }
                    None => {
                        left.resize(n, 0.0);
                        right.resize(n, 0.0);
                    }
                }
                wr.write_audio(&left, &right)?;
                prev_source = source;
            }
            if let Some(mixer) = &mut spoken {
                left.clear();
                right.clear();
                let heard = frame.heard.as_ref().map(|(p, t)| (p.as_path(), *t));
                mixer.add(per_frame(i), heard, &mut left, &mut right)?;
                wr.write_audio(&left, &right)?;
            }
        }
        if i % 5 == 0 {
            sink(ExportEvent::Progress(i as f32 / total as f32));
        }
    }
    let (wr, ..) = writer.ok_or_else(|| anyhow!("nothing to export"))?;
    wr.finish()?;
    sink(ExportEvent::Progress(1.0));
    Ok(true)
}

/// The picture as large as it fits into `w` × `h`, with black around it.
#[cfg(feature = "ffmpeg")]
fn fitted(picture: crate::video::RgbaFrame, w: u32, h: u32) -> Vec<u8> {
    let scale =
        (f64::from(w) / f64::from(picture.width)).min(f64::from(h) / f64::from(picture.height));
    let side = |n: u32, most: u32| ((f64::from(n) * scale).round() as u32).clamp(1, most);
    let (iw, ih) = (side(picture.width, w), side(picture.height, h));
    let inner = crate::compositor::resample_nearest(&picture, iw, ih);
    let mut out = [0, 0, 0, 255].repeat(w as usize * h as usize);
    let (x, y) = ((w - iw) as usize / 2, (h - ih) as usize / 2);
    let (row, stride) = (iw as usize * 4, w as usize * 4);
    for (k, line) in inner.chunks_exact(row).enumerate() {
        let at = (y + k) * stride + x * 4;
        out[at..at + row].copy_from_slice(line);
    }
    out
}

/// The base layer's audio over the exported range, with its start time.
#[cfg(feature = "ffmpeg")]
fn base_audio(job: &ExportJob) -> Option<(audio::Track, f64)> {
    let fps = job.fps.as_f64().max(1.0);
    let path = (job.frame)(0).spec.layers.first()?.path.clone();
    let frames = (0..job.count).filter_map(|i| (job.frame)(i).spec.layers.first().map(|l| l.frame));
    let (lo, hi) = frames.fold((u64::MAX, 0), |(lo, hi), f| (lo.min(f), hi.max(f)));
    let (t0, t1) = (lo as f64 / fps, (hi + 2) as f64 / fps);
    audio::decode_range(&path, t0, t1)
        .ok()
        .flatten()
        .map(|t| (t, t0))
}

#[cfg(not(feature = "ffmpeg"))]
fn write_mp4(
    _: &Path,
    _: &ExportJob,
    _: &mut Renderer,
    _: &AtomicBool,
    _: &impl Fn(ExportEvent),
    _: Option<u32>,
) -> Result<bool> {
    bail!("MP4 export needs the `ffmpeg` feature")
}

pub fn write_png(path: &Path, w: u32, h: u32, pixels: &[u8]) -> Result<()> {
    let file = File::create(path).with_context(|| format!("creating {}", path.display()))?;
    let mut enc = png::Encoder::new(BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    writer.write_image_data(pixels)?;
    writer.finish()?;
    Ok(())
}
