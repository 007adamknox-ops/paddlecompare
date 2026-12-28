//! The sound of an exported voice-over: the voice, and quietly under it what
//! the video sounds like where it is shown at its own speed. And voice notes
//! in the sound of any other video.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::Volumes;
use super::audio::{RATE, Track, decode_range};
use crate::model::Said;
use crate::voice::AS_RECORDED;

/// How loud the videos are under the voice.
const UNDER: f32 = 0.25;
/// Sound is read this many samples at a time: 10 seconds.
const WINDOW: i64 = 10 * RATE as i64;
/// The picture moves in frames; this far off, in seconds, is still in time.
const OFF: f64 = 0.08;

/// The sound of one file, read piece by piece going forwards.
struct Reader {
    path: PathBuf,
    /// The first sample in `track`.
    from: i64,
    track: Track,
}

impl Reader {
    fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            from: i64::MIN,
            track: Track::default(),
        }
    }

    /// Adds `n` samples from sample `at` on. After the end it is silent;
    /// `false` if the file has no sound at all.
    fn read(
        &mut self,
        mut at: i64,
        mut n: usize,
        left: &mut Vec<f32>,
        right: &mut Vec<f32>,
    ) -> Result<bool> {
        let mut any = true;
        while n > 0 {
            if self.from == i64::MIN || !(self.from..self.from + WINDOW).contains(&at) {
                let t = |sample: i64| sample as f64 / f64::from(RATE);
                let track = decode_range(&self.path, t(at), t(at + WINDOW))?;
                any = track.is_some();
                (self.from, self.track) = (at, track.unwrap_or_default());
            }
            let k = n.min((self.from + WINDOW - at) as usize);
            self.track.slice(at - self.from, k, left, right);
            (at, n) = (at + k as i64, n - k);
        }
        Ok(any)
    }
}

/// A stretch of video sound that is being heard.
struct Stretch {
    sound: Reader,
    /// The sample to go on with.
    next: i64,
}

pub struct Mixer {
    voice: Reader,
    at: i64,
    under: Option<Stretch>,
    volumes: Volumes,
}

impl Mixer {
    pub fn new(voice: &Path, volumes: Volumes) -> Self {
        Self {
            voice: Reader::new(voice),
            at: 0,
            under: None,
            volumes,
        }
    }

    /// Adds the next `n` samples: those of one frame, during which `heard`
    /// (a file, and seconds into it) is what the video sounds like.
    pub fn add(
        &mut self,
        n: usize,
        heard: Option<(&Path, f64)>,
        left: &mut Vec<f32>,
        right: &mut Vec<f32>,
    ) -> Result<()> {
        let first = left.len();
        let any = self
            .voice
            .read(self.at, n, left, right)
            .context("reading the voice")?;
        anyhow::ensure!(any, "the recording has no sound in it");
        for s in left[first..].iter_mut().chain(&mut right[first..]) {
            *s = (*s * AS_RECORDED).clamp(-1.0, 1.0) * self.volumes.voices;
        }
        self.at += n as i64;

        let sample = |t: f64| (t * f64::from(RATE)).round() as i64;
        let goes_on = |s: &Stretch| {
            heard.is_some_and(|(path, t)| {
                s.sound.path == path && (sample(t) - s.next).abs() < sample(OFF)
            })
        };
        let under = UNDER * self.volumes.videos;
        let mut mix = |s: &mut Stretch, loud: fn(f32) -> f32| {
            let (mut l, mut r) = (Vec::new(), Vec::new());
            // A video without sound, or one that cannot be read, is silent.
            let _ = s.sound.read(s.next, n, &mut l, &mut r);
            s.next += n as i64;
            for (out, add) in [(&mut *left, l), (&mut *right, r)] {
                for (k, (o, a)) in out[first..].iter_mut().zip(add).enumerate() {
                    *o = (*o + a * under * loud(k as f32 / n as f32)).clamp(-1.0, 1.0);
                }
            }
        };
        // Within one frame it gets quiet, and loud again.
        match self.under.as_mut() {
            Some(s) if goes_on(s) => {
                mix(s, |_| 1.0);
                return Ok(());
            }
            Some(s) => mix(s, |t| 1.0 - t),
            None => {}
        }
        self.under = heard.map(|(path, t)| Stretch {
            sound: Reader::new(path),
            next: sample(t),
        });
        if let Some(s) = &mut self.under {
            mix(s, |t| t);
        }
        Ok(())
    }
}

/// What is said in a video from time to time, with its own sound quietly
/// under it.
pub struct Notes {
    /// The first sample, the one after the last, and the sound.
    said: Vec<(i64, i64, Reader)>,
    at: i64,
    /// How loud it is, 0 to 1.
    volume: f32,
}

impl Notes {
    pub fn new(said: &[Said], volume: f32) -> Self {
        let sample = |t: f64| (t * f64::from(RATE)).round() as i64;
        let said = said.iter().map(|s| {
            let end = s.from + s.voice.seconds;
            (sample(s.from), sample(end), Reader::new(&s.voice.sound))
        });
        Self {
            said: said.collect(),
            at: 0,
            volume,
        }
    }

    /// Adds what is said to the next samples of the video's own sound.
    pub fn add(&mut self, left: &mut [f32], right: &mut [f32]) -> Result<()> {
        /// It gets quiet, and loud again, within this many samples.
        const FADE: f32 = 0.15 * RATE as f32;
        let (from, to) = (self.at, self.at + left.len() as i64);
        self.at = to;
        let near = |s: &(i64, i64, Reader)| s.0 - (FADE as i64) < to && s.1 + FADE as i64 > from;
        for s in self.said.iter_mut().filter(|s| near(s)) {
            let (start, end, sound) = (s.0, s.1, &mut s.2);
            let (a, b) = (start.max(from), end.min(to));
            let (mut l, mut r) = (Vec::new(), Vec::new());
            if a < b {
                let any = sound
                    .read(a - start, (b - a) as usize, &mut l, &mut r)
                    .context("reading a voice note")?;
                anyhow::ensure!(any, "a voice note has no sound in it");
            }
            for (out, voice) in [(&mut *left, l), (&mut *right, r)] {
                for (k, o) in out.iter_mut().enumerate() {
                    let k = from + k as i64;
                    let away = (start - k).max(k - end).max(0) as f32;
                    *o *= UNDER + (1.0 - UNDER) * (away / FADE).min(1.0);
                    let said = usize::try_from(k - a).ok().and_then(|i| voice.get(i));
                    let said = (said.unwrap_or(&0.0) * AS_RECORDED).clamp(-1.0, 1.0);
                    *o = (*o + said * self.volume).clamp(-1.0, 1.0);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    use crate::export::{ExportFrame, ExportJob, ExportKind, Mp4Writer, VoiceWriter};
    use crate::model::FrameRate;

    const FRAME: usize = RATE as usize / 25;

    fn loudest(sound: &[f32]) -> f32 {
        sound.iter().fold(0.0, |a, s| a.max(s.abs()))
    }

    fn tone(from: usize, n: usize, hz: f32, loud: f32) -> Vec<f32> {
        (from..from + n)
            .map(|k| loud * (k as f32 * std::f32::consts::TAU * hz / RATE as f32).sin())
            .collect()
    }

    /// Every layer hidden, or taken out while the coach speaks.
    #[test]
    fn a_moment_without_a_picture_is_black() {
        crate::video::init_backend().expect("video");
        let dir = std::env::temp_dir().join(format!("rvc-black-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let (voice, out) = (dir.join("voice.m4a"), dir.join("talk.mp4"));
        let mut w = VoiceWriter::create(&voice).expect("voice");
        w.write(&tone(0, RATE as usize, 300.0, 0.5)).expect("voice");
        w.finish().expect("voice");
        let job = ExportJob {
            kind: ExportKind::Mp4(out.clone()),
            output: Default::default(),
            sources: vec![voice.clone()],
            count: 25,
            fps: FrameRate::new(25, 1),
            ghost_reach: 0,
            volumes: Volumes::default(),
            voice: Some(voice),
            said: Vec::new(),
            frame: Box::new(|_| ExportFrame {
                spec: Default::default(),
                scene: Default::default(),
                heard: None,
                real: false,
            }),
        };
        let done = crate::export::run(&job, &AtomicBool::new(false), &|_| {});
        assert!(done.expect("a video").is_some());
        let sound = decode_range(&out, 0.0, 1.0).expect("read").expect("sound");
        assert!(loudest(&sound.left) > 0.4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_voice_note_is_heard_over_the_video() {
        crate::video::init_backend().expect("video");
        let dir = std::env::temp_dir().join(format!("rvc-said-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let sound = dir.join("voice.m4a");
        let mut w = VoiceWriter::create(&sound).expect("voice");
        w.write(&tone(0, RATE as usize, 300.0, 0.5)).expect("voice");
        w.finish().expect("voice");
        let said = |from| Said {
            from,
            voice: crate::model::NoteVoice {
                sound: sound.clone(),
                relative_path: None,
                seconds: 1.0,
            },
        };
        // The video hums from the start to 3.0 seconds, and is silent then.
        let mut notes = Notes::new(&[said(1.0), said(3.5)], 1.0);
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for f in 0..125 {
            let loud = if f < 75 { 0.2 } else { 0.0 };
            let mut l = tone(f * FRAME, FRAME, 1000.0, loud);
            let mut r = l.clone();
            notes.add(&mut l, &mut r).expect("mix");
            left.extend(l);
            right.extend(r);
        }
        let part = |from: f64, to: f64| {
            let at = |t: f64| (t * f64::from(RATE)) as usize;
            assert_eq!(left[at(from)..at(to)], right[at(from)..at(to)]);
            loudest(&left[at(from)..at(to)])
        };
        for (from, to, loud) in [
            (0.0, 0.8, 0.2),
            (1.1, 1.9, 0.55),
            (2.2, 2.9, 0.2),
            (3.1, 3.4, 0.0),
            (3.6, 4.4, 0.5),
            (4.6, 5.0, 0.0),
        ] {
            let got = part(from, to);
            assert!((got - loud).abs() < 0.05, "{from}: {got}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_video_is_heard_quietly_where_it_runs_at_its_own_speed() {
        crate::video::init_backend().expect("video");
        let dir = std::env::temp_dir().join(format!("rvc-mixer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let (voice, video) = (dir.join("voice.m4a"), dir.join("run.mp4"));
        // Speaks only in its second second.
        let mut w = VoiceWriter::create(&voice).expect("voice");
        for (k, loud) in [0.0, 0.5, 0.0, 0.0, 0.0].into_iter().enumerate() {
            let one = RATE as usize;
            w.write(&tone(k * one, one, 300.0, loud)).expect("voice");
        }
        w.finish().expect("voice");
        // Silent, then a sound from 1.0 to 3.0 seconds.
        let mut w = Mp4Writer::create(&video, 16, 16, FrameRate::new(25, 1), true).expect("video");
        for f in 0..100 {
            w.write(&[90; 16 * 16 * 4]).expect("frame");
            let loud = if (25..75).contains(&f) { 0.8 } else { 0.0 };
            let sound = tone(f * FRAME, FRAME, 1000.0, loud);
            w.write_audio(&sound, &sound).expect("sound");
        }
        w.finish().expect("video");

        let mut mixer = Mixer::new(&voice, Volumes::default());
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for f in 0..125 {
            // Held for two seconds, then from 0.52 seconds on, with a frame
            // that comes twice and one left out.
            let shown = match f {
                0..50 => None,
                90 => Some(f - 50 + 12),
                _ => Some(f - 50 + 13),
            };
            let heard = shown.map(|s| (video.as_path(), f64::from(s) / 25.0));
            mixer.add(FRAME, heard, &mut left, &mut right).expect("mix");
        }
        assert_eq!((left.len(), right.len()), (125 * FRAME, 125 * FRAME));
        let part = |from: f64, to: f64| {
            let at = |t: f64| (t * f64::from(RATE)) as usize;
            loudest(&left[at(from)..at(to)])
        };
        assert!(part(0.0, 0.9) < 0.02, "{}", part(0.0, 0.9));
        assert!((part(1.1, 1.9) - 0.5).abs() < 0.05);
        // The video's own silence, then its sound at 2.0 + (1.0 - 0.52).
        assert!(part(2.1, 2.44) < 0.02, "{}", part(2.1, 2.44));
        assert!((part(2.6, 4.4) - 0.2).abs() < 0.03, "{}", part(2.6, 4.4));
        assert!(part(4.55, 5.0) < 0.02, "{}", part(4.55, 5.0));
        // No clicks where a frame came twice.
        let steps = left[(2.6 * 48000.0) as usize..(4.4 * 48000.0) as usize].windows(2);
        let jump = steps.map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(jump < 0.05, "{jump}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
