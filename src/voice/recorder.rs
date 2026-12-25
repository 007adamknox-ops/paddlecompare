//! Writes what a [`Source`] hears to a file, on a thread of its own. The sound
//! that has come so far is the clock of the recording.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, bounded};

use super::Source;
use crate::export::VoiceWriter;
use crate::export::audio::RATE;

/// Without any sound for this long the microphone is gone.
const GONE: Duration = Duration::from_secs(3);
/// And for this long at the start there is none. A Mac asks the user first
/// whether the app may listen.
const NONE: Duration = Duration::from_secs(if cfg!(target_os = "macos") { 60 } else { 6 });
/// Sound pieces come many times a second: the clock runs on by itself for
/// this long at most.
const BETWEEN: f64 = 0.25;
/// Quieter than any microphone in use (about −50 dB).
const FAINT: f32 = 0.003;
/// After this long without a sound the user is told.
const SILENT: f64 = 3.0;
/// How often in a row a microphone that broke off is opened again, and how
/// long one has to give sound, in seconds, for that to have worked.
const TRIES: u32 = 2;
const LASTED: f64 = 2.0;
/// Something that was just plugged in is not ready at once.
const BEFORE_LAST_TRY: Duration = Duration::from_millis(500);

/// What has been heard so far.
#[derive(Debug, Clone, Copy, Default)]
struct Heard {
    samples: u64,
    /// When the last of them came.
    at: Option<Instant>,
    /// The loudest of the last piece, `0..=1`.
    level: f32,
    /// Whether there was anything louder than [`FAINT`] yet.
    any: bool,
    /// How many came before the last one that was not exactly silent.
    alive: u64,
}

/// A finished recording.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ended {
    /// How long it is. With 0 there is no file.
    pub seconds: f64,
    /// What to tell the user if it ended by itself.
    pub why: Option<String>,
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    heard: Mutex<Heard>,
}

impl Shared {
    fn heard(&self) -> Heard {
        *self.heard.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A recording being made; ends when dropped.
pub struct Recorder {
    shared: Arc<Shared>,
    ended: Receiver<Ended>,
}

impl Recorder {
    /// Records what `open` gives to `path`, from the first sound that comes.
    /// It is asked again when a microphone breaks off.
    pub fn start(
        open: impl FnMut() -> Result<Box<dyn Source>, String> + Send + 'static,
        path: PathBuf,
    ) -> Self {
        let shared = Arc::new(Shared::default());
        let (tx, ended) = bounded(1);
        let work = Arc::clone(&shared);
        let _ = thread::Builder::new()
            .name("voice".into())
            .spawn(move || tx.send(record(open, path, &work)));
        Self { shared, ended }
    }

    /// Seconds into the recording; `None` before the first sound.
    pub fn clock(&self) -> Option<f64> {
        let heard = self.shared.heard();
        let since = heard.at?.elapsed().as_secs_f64();
        Some(seconds(heard.samples) + since.min(BETWEEN))
    }

    /// How loud it is just now, `0..=1`.
    pub fn level(&self) -> f32 {
        self.shared.heard().level
    }

    /// Whether the microphone gives nothing that could be a voice.
    pub fn is_silent(&self) -> bool {
        let h = self.shared.heard();
        seconds(h.samples) > SILENT && !h.any || seconds(h.samples - h.alive) > SILENT
    }

    /// The end, if it came by itself. Only told once.
    pub fn ended(&self) -> Option<Ended> {
        match self.ended.try_recv() {
            Err(crossbeam_channel::TryRecvError::Disconnected) => Some(Ended::default()),
            other => other.ok(),
        }
    }

    /// Ends the recording and waits until its file is complete.
    pub fn finish(self) -> Ended {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.ended
            .recv_timeout(Duration::from_secs(5))
            // The disk takes its time. What is written can be used as it is.
            .unwrap_or_else(|_| Ended {
                seconds: seconds(self.shared.heard().samples),
                why: None,
            })
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

fn seconds(samples: u64) -> f64 {
    samples as f64 / f64::from(RATE)
}

/// The microphone in use. When it breaks off, for instance because headphones
/// with another one were plugged in, the recording goes on with the one that
/// is chosen in the system's settings by then.
struct Microphone<F> {
    open: F,
    /// `None` after it broke off, for the reason in `why`.
    now: Option<Box<dyn Source>>,
    why: String,
    /// How often in a row one was opened again, and what the latest gave.
    tries: u32,
    samples: u64,
}

impl<F: FnMut() -> Result<Box<dyn Source>, String>> Microphone<F> {
    fn new(mut open: F) -> Result<Self, String> {
        Ok(Self {
            now: Some(open()?),
            open,
            why: String::new(),
            tries: 0,
            samples: 0,
        })
    }
}

impl<F: FnMut() -> Result<Box<dyn Source>, String>> Source for Microphone<F> {
    fn next(&mut self) -> Result<Vec<f32>, String> {
        match self.now.as_mut().map(|source| source.next()) {
            Some(Ok(piece)) => {
                self.samples += piece.len() as u64;
                return Ok(piece);
            }
            Some(Err(why)) => {
                if seconds(self.samples) > LASTED {
                    self.tries = 0;
                }
                // Let go of before the next is opened.
                (self.now, self.why, self.samples) = (None, why, 0);
            }
            None => {}
        }
        if self.tries == TRIES {
            return Err(std::mem::take(&mut self.why));
        }
        self.tries += 1;
        if self.tries == TRIES {
            thread::sleep(BEFORE_LAST_TRY);
        }
        self.now = (self.open)().ok();
        Ok(Vec::new())
    }
}

fn record(
    open: impl FnMut() -> Result<Box<dyn Source>, String>,
    path: PathBuf,
    shared: &Shared,
) -> Ended {
    let mut source = match Microphone::new(open) {
        Ok(source) => source,
        Err(why) => {
            return Ended {
                seconds: 0.0,
                why: Some(why),
            };
        }
    };
    let mut file: Option<VoiceWriter> = None;
    let mut samples = 0;
    let mut last = Instant::now();
    let why = loop {
        if shared.stop.load(Ordering::Relaxed) {
            break None;
        }
        let piece = match source.next() {
            Ok(piece) => piece,
            Err(why) => break Some(why),
        };
        if piece.is_empty() {
            match (samples, last.elapsed()) {
                (0, quiet) if quiet > NONE => {
                    break Some("No sound comes from a microphone. Check that one is plugged in and chosen in the system's sound settings.".to_owned());
                }
                (1.., quiet) if quiet > GONE => {
                    break Some("The microphone stopped giving sound.".to_owned());
                }
                _ => continue,
            }
        }
        let written = match &mut file {
            Some(file) => file.write(&piece),
            None => VoiceWriter::create(&path).and_then(|f| file.insert(f).write(&piece)),
        };
        if let Err(e) = written {
            break Some(format!("The recording could not be written: {e:#}."));
        }
        last = Instant::now();
        samples += piece.len() as u64;
        let level = piece.iter().fold(0.0f32, |a, s| a.max(s.abs())).min(1.0);
        let mut heard = shared.heard.lock().unwrap_or_else(PoisonError::into_inner);
        heard.samples = samples;
        heard.at = Some(last);
        heard.level = level;
        heard.any |= level > FAINT;
        if level > 0.0 {
            heard.alive = samples;
        }
    };
    // The microphone is let go of first.
    drop(source);
    let failed = file.and_then(|f| f.finish().err());
    Ended {
        seconds: seconds(samples),
        why: why
            .or_else(|| failed.map(|e| format!("The recording could not be completed: {e:#}."))),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use super::*;
    use crate::export::audio::decode_range;

    /// Made-up sound: pieces of 20 ms as fast as they are asked for, each as
    /// loud as `level` says, until `pieces` of them went out.
    struct MadeUp {
        sent: usize,
        pieces: usize,
        level: fn(usize) -> f32,
        /// What comes after the last piece.
        then: Result<(), &'static str>,
    }

    const PIECE: usize = 960;

    impl Source for MadeUp {
        fn next(&mut self) -> Result<Vec<f32>, String> {
            if self.sent == self.pieces {
                thread::sleep(Duration::from_millis(5));
                return self.then.map(|()| Vec::new()).map_err(str::to_owned);
            }
            let level = (self.level)(self.sent);
            let first = self.sent * PIECE;
            self.sent += 1;
            Ok((first..first + PIECE)
                .map(|k| level * (k as f32 * std::f32::consts::TAU * 440.0 / RATE as f32).sin())
                .collect())
        }
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rvc-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        crate::video::init_backend().expect("init");
        dir
    }

    fn until(done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(20), "waited too long");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn made_up(source: MadeUp, path: &Path) -> Recorder {
        one_after_the_other(vec![source], path)
    }

    /// Whenever one breaks off the next is there, until there is none.
    fn one_after_the_other(sources: Vec<MadeUp>, path: &Path) -> Recorder {
        let mut sources = sources.into_iter();
        let open = move || {
            let next = sources.next().ok_or("no other")?;
            Ok(Box::new(next) as Box<dyn Source>)
        };
        Recorder::start(open, path.to_path_buf())
    }

    fn end_of(r: &Recorder) -> Ended {
        let end = std::cell::RefCell::new(None);
        until(|| {
            let mut end = end.borrow_mut();
            *end = r.ended().or(end.take());
            end.is_some()
        });
        end.take().expect("the end")
    }

    /// The loudest in every tenth of a second, as it is played.
    fn loudness(path: &Path, seconds: f64) -> Vec<f32> {
        let sound = decode_range(path, 0.0, seconds)
            .expect("read")
            .expect("sound");
        sound
            .left
            .chunks(RATE as usize / 10)
            .map(|c| c.iter().fold(0.0f32, |a, s| a.max(s.abs())) * crate::voice::AS_RECORDED)
            .collect()
    }

    #[test]
    fn a_voice_is_written_as_it_was_spoken() {
        let dir = folder("voice");
        let path = dir.join("talk.m4a");
        // Loud between 1 and 2 seconds.
        let source = MadeUp {
            sent: 0,
            pieces: 150,
            level: |k| if (50..100).contains(&k) { 0.5 } else { 0.0 },
            then: Ok(()),
        };
        let r = made_up(source, &path);
        until(|| r.clock().is_some_and(|c| c >= 3.0));
        assert!(r.clock().expect("clock") <= 3.0 + BETWEEN);
        assert!(!r.is_silent());
        assert_eq!(r.ended(), None);
        assert_eq!(
            r.finish(),
            Ended {
                seconds: 3.0,
                why: None
            }
        );
        let loud = loudness(&path, 3.0);
        for (k, l) in loud.iter().enumerate() {
            let want = if (10..20).contains(&k) { 0.5 } else { 0.0 };
            // Coded sound rings a little around where it starts and ends.
            let edge = [9, 10, 19, 20].contains(&k);
            assert!((l - want).abs() < 0.06 || edge, "{k}: {l} in {loud:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// As after a crash: nobody told the file that it is complete.
    #[test]
    fn a_recording_cut_off_can_be_heard() {
        let dir = folder("voice-crash");
        let (path, copy) = (dir.join("talk.m4a"), dir.join("copy.m4a"));
        let source = MadeUp {
            sent: 0,
            pieces: 500,
            level: |_| 0.4,
            then: Ok(()),
        };
        let r = made_up(source, &path);
        until(|| r.clock().is_some_and(|c| c >= 10.0));
        std::fs::copy(&path, &copy).expect("copy");
        assert!((9.0..=10.1).contains(&crate::voice::length(&copy).expect("a length")));
        let loud = loudness(&copy, 10.0);
        let heard = loud.iter().filter(|l| (**l - 0.4).abs() < 0.1).count();
        assert!(heard >= 85, "{heard} tenths of 100: {loud:?}");
        drop(r);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_was_said_is_kept_when_the_microphone_goes() {
        let dir = folder("voice-gone");
        let path = dir.join("talk.m4a");
        let gone = MadeUp {
            sent: 0,
            pieces: 100,
            level: |_| 0.4,
            then: Err("unplugged"),
        };
        assert_eq!(
            end_of(&made_up(gone, &path)),
            Ended {
                seconds: 2.0,
                why: Some("unplugged".into())
            }
        );
        assert_eq!(loudness(&path, 2.0).len(), 20);

        // Refused from the start: no file is left behind.
        let none = dir.join("none.m4a");
        let r = Recorder::start(|| Err("not allowed".into()), none.clone());
        let end = r.finish();
        assert_eq!(
            (end.seconds, end.why.as_deref()),
            (0.0, Some("not allowed"))
        );
        assert!(!none.exists());
        // Nor by one that is stopped before any sound came.
        let quiet = MadeUp {
            sent: 0,
            pieces: 0,
            level: |_| 0.0,
            then: Ok(()),
        };
        let r = made_up(quiet, &none);
        thread::sleep(Duration::from_millis(30));
        assert_eq!(r.clock(), None);
        assert_eq!(r.finish(), Ended::default());
        assert!(!none.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Headphones with a microphone are plugged in: that one is used from then
    /// on, in the same file.
    #[test]
    fn another_microphone_takes_over() {
        let dir = folder("voice-another");
        let path = dir.join("talk.m4a");
        type Level = fn(usize) -> f32;
        let source = |pieces: usize, level: Level, then| MadeUp {
            sent: 0,
            pieces,
            level,
            then,
        };
        let gone = Err("unplugged");
        let r = one_after_the_other(
            vec![source(100, |_| 0.2, gone), source(100, |_| 0.6, Ok(()))],
            &path,
        );
        until(|| r.clock().is_some_and(|c| c >= 4.0));
        assert_eq!(
            r.finish(),
            Ended {
                seconds: 4.0,
                why: None
            }
        );
        let loud = loudness(&path, 4.0);
        assert!((loud[10] - 0.2).abs() < 0.06 && (loud[30] - 0.6).abs() < 0.06);

        // Again and again is not a microphone; now and then is one.
        let end = |pieces: usize, times: usize| {
            let all = (0..times).map(|_| source(pieces, |_| 0.4, gone)).collect();
            end_of(&one_after_the_other(all, &path))
        };
        assert_eq!(end(10, 9).seconds, 0.6, "the first and two more");
        assert_eq!(end(150, 4).seconds, 12.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_microphone_that_is_off_is_noticed() {
        let dir = folder("voice-silent");
        type Level = fn(usize) -> f32;
        let levels: [(Level, bool); 4] = [
            // Muted, or not allowed on a Mac; a room with nobody speaking;
            (|_| 0.0, true),
            (|_| 0.01, false),
            // a cable without a microphone; and muted after a while.
            (|_| 0.0005, true),
            (|k| if k < 100 { 0.4 } else { 0.0 }, true),
        ];
        for (n, (level, silent)) in levels.into_iter().enumerate() {
            let source = MadeUp {
                sent: 0,
                pieces: 300,
                level,
                then: Ok(()),
            };
            let r = made_up(source, &dir.join(format!("{n}.m4a")));
            until(|| r.clock().is_some_and(|c| c >= 6.0));
            assert_eq!(r.is_silent(), silent, "{n}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Other programs can open the file too, if one is wanted.
    #[test]
    fn the_file_is_an_ordinary_one() {
        let dir = folder("voice-file");
        let path = dir.join("talk.m4a");
        let source = MadeUp {
            sent: 0,
            pieces: 100,
            level: |_| 0.4,
            then: Ok(()),
        };
        let r = made_up(source, &path);
        until(|| r.clock().is_some_and(|c| c >= 2.0));
        r.finish();
        let out = Command::new("ffprobe")
            .args(["-v", "error", "-show_entries"])
            .arg("stream=codec_name,channels,sample_rate:format=duration")
            .args(["-of", "csv=p=0"])
            .arg(&path)
            .output();
        if let Ok(out) = out {
            let text = String::from_utf8_lossy(&out.stdout);
            // Windows ends its lines in another way.
            let told: Vec<&str> = text.lines().collect();
            assert!(
                matches!(told[..], ["aac,48000,1", long] if long.starts_with("2.0")),
                "{text}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
