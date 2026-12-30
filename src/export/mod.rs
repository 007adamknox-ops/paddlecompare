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

use crate::model::{FrameRate, NormRect, Said, Shape};
use crate::overlay::Scene;
use crate::render::{CompositeSpec, Renderer};
use crate::video::{DecodeOptions, RgbaFrame};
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

/// The shape and size of the pictures that are written.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Output {
    /// `None` = that of the comparison. In another shape there are black bars
    /// beside it.
    pub shape: Option<Shape>,
    /// How many pixels the short side has; `None` = as many as the comparison.
    pub lines: Option<u32>,
}

impl Output {
    /// More than this no player shows.
    const LONGEST: f64 = 8192.0;

    /// The size of the picture for a comparison of `w × h` pixels.
    pub fn size(self, (w, h): (u32, u32)) -> (u32, u32) {
        if self == Self::default() || w == 0 || h == 0 {
            return (w, h);
        }
        let own = f64::from(w) / f64::from(h);
        let ratio = self.shape.map_or(own, Shape::ratio);
        let (width, height) = match self.lines.map(f64::from) {
            Some(n) if ratio >= 1.0 => (n * ratio, n),
            Some(n) => (n, n / ratio),
            None if ratio > own => (f64::from(h) * ratio, f64::from(h)),
            None => (f64::from(w), f64::from(w) / ratio),
        };
        let fit = (Self::LONGEST / width.max(height)).min(1.0);
        // Videos have an even number of pixels each way.
        let side = |n: f64| (2.0 * (n * fit / 2.0).round()).max(2.0) as u32;
        (side(width), side(height))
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
    /// In any other video: the lowest layer goes on as fast as it was filmed,
    /// and so can be heard.
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub real: bool,
}

/// How loud the videos and the voices are, 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Volumes {
    pub videos: f32,
    pub voices: f32,
}

impl Volumes {
    /// No sound at all.
    pub const MUTE: Self = Self {
        videos: 0.0,
        voices: 0.0,
    };
}

impl Default for Volumes {
    fn default() -> Self {
        Self {
            videos: 1.0,
            voices: 1.0,
        }
    }
}

pub struct ExportJob {
    pub kind: ExportKind,
    pub output: Output,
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
    pub volumes: Volumes,
    /// The sound file of a voice-over, for an MP4 of one: heard from the first
    /// frame on, with what the frames say under it.
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub voice: Option<PathBuf>,
    /// What is said in it from time to time.
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub said: Vec<Said>,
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

/// The smallest letters of a note that can be read on a phone, in a file
/// `long` pixels on its long side, for a picture that is drawn first and then
/// made `scale` times as large.
fn readable(long: f32, scale: f32) -> f32 {
    (long / 64.0).max(13.0) / scale
}

/// Composites one frame at full resolution and burns in its overlays. It gets
/// this `size`, or if there is none yet the one asked for. `least` gives the
/// size of the smallest letters of notes on a picture of that size.
fn render(
    renderer: &mut Renderer,
    frame: &ExportFrame,
    (output, size): (Output, Option<(u32, u32)>),
    least: impl Fn(u32, u32) -> f32,
) -> Result<(u32, u32, Vec<u8>)> {
    let mut out = renderer
        .composite::<Vec<u8>>(&frame.spec)
        .ok_or_else(|| anyhow!("no visible layers to export"))?;
    if let Some(err) = out.errors.first() {
        bail!("{err}");
    }
    let (w, h) = size.unwrap_or_else(|| output.size((out.width, out.height)));
    let draw = |pixels: &mut [u8], pw: u32, ph: u32| {
        raster::draw_scene(pixels, pw, ph, &frame.scene, least(w, h));
    };
    if (w, h) == (out.width, out.height) {
        draw(&mut out.pixels, w, h);
        return Ok((w, h, out.pixels));
    }
    let picture = RgbaFrame::new(out.width, out.height, out.pixels);
    Ok((w, h, fitted(picture, w, h, draw)))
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
            let least = |w: u32, h: u32| readable(w.max(h) as f32, 1.0);
            let (w, h, pixels) = render(&mut renderer, &(job.frame)(0), (job.output, None), least)?;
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
    let voice = job.voice.as_deref();
    let mut spoken = voice.map(|v| spoken::Mixer::new(v, job.volumes));
    let mut notes = (!job.said.is_empty() && job.volumes.voices > 0.0)
        .then(|| spoken::Notes::new(&job.said, job.volumes.voices));
    let audio = if spoken.is_some() || job.volumes.videos <= 0.0 {
        None
    } else {
        base_audio(job)
    };
    // How loud the video's own sound was at the end of the last picture, and
    // where it would go on.
    let mut own = OwnSound::default();
    let fps = job.fps.as_f64().max(1.0);
    // Audio is laid out at the rate the video is actually encoded at.
    let out_fps = job.fps.standardize().as_f64().max(1.0);
    let per_frame = |i: usize| {
        let at = |k: usize| (k as f64 * f64::from(audio::RATE) / out_fps).round() as i64;
        (at(i + 1) - at(i)) as usize
    };
    let (mut left, mut right) = (Vec::new(), Vec::new());
    let mut last: Option<(ExportFrame, u32, u32, Vec<u8>)> = None;
    let mut writer: Option<(mp4::Mp4Writer, u32, u32)> = None;
    for i in 0..job.count {
        if cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let frame = (job.frame)(i);
        let size = writer.as_ref().map(|(_, w, h)| (*w, *h));
        let least = |w: u32, h: u32| {
            let long = w.max(h) as f32;
            let small = max_side.map_or(1.0, |side| (side as f32 / long).min(1.0));
            readable(long * small, small)
        };
        // The coach goes on speaking when every layer is hidden or gone.
        let empty = spoken.is_some() && !frame.spec.layers.iter().any(|l| l.visible);
        let same = |(f, ..): &mut (ExportFrame, u32, u32, Vec<u8>)| {
            f.spec == frame.spec && f.scene == frame.scene
        };
        // In slow motion, and while it waits, a picture comes more than once.
        let (w, h, pixels) = if let Some((_, w, h, pixels)) = last.take_if(same) {
            (w, h, pixels)
        } else if empty {
            let (w, h) = size.unwrap_or_else(|| job.output.size(NO_PICTURE));
            let mut black = [0, 0, 0, 255].repeat(w as usize * h as usize);
            raster::draw_scene(&mut black, w, h, &frame.scene, least(w, h));
            (w, h, black)
        } else {
            // The canvas follows the base layer and the layout, which can change
            // in a voice-over; the video keeps the size of its first frame.
            render(renderer, &frame, (job.output, size), least)?
        };
        if writer.is_none() {
            let sound = audio.is_some() || spoken.is_some() || notes.is_some();
            let wr = match max_side {
                Some(side) => mp4::Mp4Writer::create_small(path, w, h, job.fps, sound, side)?,
                None => mp4::Mp4Writer::create(path, w, h, job.fps, sound)?,
            };
            writer = Some((wr, w, h));
        }
        if let Some((wr, ..)) = writer.as_mut() {
            wr.write(&pixels)?;
            if spoken.is_none() && (audio.is_some() || notes.is_some()) {
                left.clear();
                right.clear();
                let n = per_frame(i);
                let layer = frame.spec.layers.first().filter(|_| frame.real);
                match &audio {
                    Some((track, t0)) => {
                        let at = |f: u64| (f as f64 / fps - t0) * f64::from(audio::RATE);
                        let at = layer.map(|l| at(l.frame).round() as i64);
                        own.add(track, at, n, job.volumes.videos, &mut left, &mut right);
                    }
                    None => {
                        left.resize(n, 0.0);
                        right.resize(n, 0.0);
                    }
                }
                if let Some(notes) = &mut notes {
                    notes.add(&mut left, &mut right)?;
                }
                wr.write_audio(&left, &right)?;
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
        last = Some((frame, w, h, pixels));
    }
    let (wr, ..) = writer.ok_or_else(|| anyhow!("nothing to export"))?;
    wr.finish()?;
    sink(ExportEvent::Progress(1.0));
    Ok(true)
}

/// The picture as large as it fits into `w` × `h`, with black around it. `draw`
/// draws over it once it has its size, so that letters stay sharp.
fn fitted(
    mut picture: RgbaFrame,
    w: u32,
    h: u32,
    draw: impl FnOnce(&mut [u8], u32, u32),
) -> Vec<u8> {
    use crate::compositor::resample_crop;
    let whole = NormRect::WHOLE;
    let scale =
        (f64::from(w) / f64::from(picture.width)).min(f64::from(h) / f64::from(picture.height));
    let side = |n: u32, most: u32| ((f64::from(n) * scale).round() as u32).clamp(1, most);
    let (iw, ih) = (side(picture.width, w), side(picture.height, h));
    // Each pixel is mixed from its neighbours, two by two: a picture that gets
    // much smaller goes there in halves, or thin lines and letters would break.
    while picture.width >= 2 * iw && picture.height >= 2 * ih {
        picture = resample_crop(&picture, whole, picture.width / 2, picture.height / 2);
    }
    if (picture.width, picture.height) != (iw, ih) {
        picture = resample_crop(&picture, whole, iw, ih);
    }
    let mut drawn = picture.pixels().to_vec();
    draw(&mut drawn, iw, ih);
    if (iw, ih) == (w, h) {
        return drawn;
    }
    let mut out = [0, 0, 0, 255].repeat(w as usize * h as usize);
    let (x, y) = ((w - iw) as usize / 2, (h - ih) as usize / 2);
    let (row, stride) = (iw as usize * 4, w as usize * 4);
    for (k, line) in drawn.chunks_exact(row).enumerate() {
        let at = (y + k) * stride + x * 4;
        out[at..at + row].copy_from_slice(line);
    }
    out
}

/// The sound of the lowest layer in an exported video. Where it stops, in a
/// slow part or while the video waits, it fades within one picture, and so it
/// does where it begins again.
#[cfg(feature = "ffmpeg")]
#[derive(Default)]
struct OwnSound {
    /// The sample to go on with, while it is heard.
    next: Option<i64>,
    begun: bool,
}

#[cfg(feature = "ffmpeg")]
impl OwnSound {
    /// Adds the `n` samples of the next picture: those from `at` on, or none.
    fn add(
        &mut self,
        track: &audio::Track,
        at: Option<i64>,
        n: usize,
        volume: f32,
        left: &mut Vec<f32>,
        right: &mut Vec<f32>,
    ) {
        let (from, fade): (_, fn(f32) -> f32) = match (at, self.next) {
            (Some(at), None) if self.begun => (Some(at), |t| t),
            (Some(at), _) => (Some(at), |_| 1.0),
            (None, next) => (next, |t| 1.0 - t),
        };
        match from {
            Some(from) => track.slice(from, n, left, right),
            None => {
                left.resize(n, 0.0);
                right.resize(n, 0.0);
            }
        }
        for side in [left, right] {
            for (k, s) in side.iter_mut().enumerate() {
                *s *= volume * fade(k as f32 / n as f32);
            }
        }
        self.next = at.map(|at| at + n as i64);
        self.begun = true;
    }
}

/// The base layer's audio over the exported range, with its start time.
#[cfg(feature = "ffmpeg")]
fn base_audio(job: &ExportJob) -> Option<(audio::Track, f64)> {
    let fps = job.fps.as_f64().max(1.0);
    let path = (job.frame)(0).spec.layers.first()?.path.clone();
    let frames = (0..job.count).filter_map(|i| {
        let f = (job.frame)(i);
        f.spec.layers.first().filter(|_| f.real).map(|l| l.frame)
    });
    let (lo, hi) = frames.fold((u64::MAX, 0), |(lo, hi), f| (lo.min(f), hi.max(f)));
    if lo > hi {
        return None; // all of it is slow or stands still
    }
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

#[cfg(all(test, feature = "ffmpeg"))]
mod tests {
    use super::*;

    #[test]
    fn thin_lines_stay_when_a_picture_is_made_smaller() {
        // Every second column is white.
        let striped = |w: u32, h: u32| {
            let row: Vec<u8> = (0..w)
                .flat_map(|x| [[0, 0, 0, 255], [255; 4]][x as usize % 2])
                .collect();
            RgbaFrame::new(w, h, row.repeat(h as usize))
        };
        for (w, h) in [(400, 200), (600, 300), (700, 350), (1600, 800)] {
            let out = fitted(striped(w, h), 200, 120, |_, _, _| ());
            assert_eq!(out.len(), 200 * 120 * 4);
            let at = |x: usize, y: usize| out[(y * 200 + x) * 4];
            // Black above and below.
            assert_eq!((at(100, 5), at(100, 115)), (0, 0));
            // Grey in between, not some of the columns left out.
            let middle: Vec<u8> = (2..198).map(|x| at(x, 60)).collect();
            assert!(
                middle.iter().all(|v| (64..192).contains(v)),
                "{w}: {middle:?}"
            );
        }
        // The same size is the same picture.
        let same = striped(200, 100);
        assert_eq!(fitted(same.clone(), 200, 100, |_, _, _| ()), same.pixels());
    }

    #[test]
    fn a_file_has_the_shape_and_size_asked_for() {
        let size = |shape: Option<&str>, lines, canvas| {
            let shape = shape.map(|s| Shape::parse(s).expect(s));
            Output { shape, lines }.size(canvas)
        };
        let two_above = (1920, 2160);
        assert_eq!(size(None, None, (853, 480)), (853, 480));
        assert_eq!(size(Some("9:16"), None, two_above), (1920, 3414));
        assert_eq!(size(Some("9:16"), Some(1080), two_above), (1080, 1920));
        assert_eq!(size(Some("16:9"), Some(720), two_above), (1280, 720));
        assert_eq!(size(Some("1:1"), None, (3840, 1080)), (3840, 3840));
        assert_eq!(size(None, Some(1080), (7680, 2160)), (3840, 1080));
        // Not without end.
        assert_eq!(size(None, Some(2160), (15360, 1080)), (8192, 576));
    }

    #[test]
    fn letters_have_a_size_that_can_be_read_in_the_file() {
        // A phone file of three videos beside each other: 5760 pixels → 1280.
        let scale = 1280.0 / 5760.0;
        assert!((readable(1280.0, scale) * scale - 20.0).abs() < 0.01);
        // A small GIF.
        let scale = 640.0 / 3840.0;
        assert!((readable(640.0, scale) * scale - 13.0).abs() < 0.01);
    }
}
