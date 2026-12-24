//! Sound during playback: decodes the soundtrack ahead on one thread and
//! feeds it to `pw-cat` (PipeWire's own player) from another, which keeps it
//! in step with the picture's clock. Slow playback stretches the sound at the
//! same pitch, like slow-motion exports.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, bounded};

use crate::export::audio::{GRAIN, HOP_OUT, RATE, decode_range, stretch};

/// Output samples decoded at a time (2 s).
const CHUNK: u64 = 2 * RATE as u64;
/// Samples handed to the player at a time.
const SLICE: usize = 512;
/// Pipe to the player, in bytes: small, so little sound is under way.
const PIPE: i32 = 16 << 10;
/// Sound that has left the pipe but not reached the speakers yet.
const OUTPUT_DELAY: f64 = 0.03;
/// Being further than this from the picture is corrected by a small skip.
const MAX_DRIFT: f64 = 0.045;
/// Most sound written ahead of the clock, in seconds.
const MAX_AHEAD: f64 = 0.5;

/// A stretch of playback: sound from `from` seconds into the video, or
/// silence, for `seconds` of the picture's own time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub from: Option<f64>,
    pub seconds: f64,
}

/// What to play: `lead` once, then `repeat` over and over.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub path: PathBuf,
    pub lead: Vec<Span>,
    pub repeat: Vec<Span>,
    /// 1 = normal speed, 2 = half speed, …
    pub slow: u32,
}

/// Joins the video frame shown at each step (`None` = held or paused) into spans.
pub fn spans(frames: impl IntoIterator<Item = Option<u64>>, fps: f64) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let mut previous: Option<Option<u64>> = None;
    for f in frames {
        let goes_on = match (previous, f) {
            (Some(Some(p)), Some(f)) => f == p + 1,
            (Some(None), None) => true,
            _ => false,
        };
        match out.last_mut().filter(|_| goes_on) {
            Some(s) => s.seconds += 1.0 / fps,
            None => out.push(Span {
                from: f.map(|f| f as f64 / fps),
                seconds: 1.0 / fps,
            }),
        }
        previous = Some(f);
    }
    out
}

impl Plan {
    /// Where in the video the sound should be `elapsed` real seconds after
    /// the start: `None` once the plan is over, `Some(None)` = silence.
    pub fn at(&self, elapsed: f64) -> Option<Option<f64>> {
        let find = |spans: &[Span], mut t: f64| {
            for s in spans {
                if t < s.seconds {
                    return Ok(s.from.map(|f| f + t));
                }
                t -= s.seconds;
            }
            Err(t)
        };
        let t = elapsed.max(0.0) / f64::from(self.slow.max(1));
        match find(&self.lead, t) {
            Ok(at) => Some(at),
            Err(rest) => {
                let len: f64 = self.repeat.iter().map(|s| s.seconds).sum();
                (len > 0.0).then(|| find(&self.repeat, rest % len).unwrap_or(None))
            }
        }
    }

    /// Calls `emit` with the sound, piece by piece (interleaved stereo),
    /// until the plan is over or `emit` returns `false`.
    fn decode(&self, mut emit: impl FnMut(Vec<f32>) -> bool) {
        let slow = self.slow.max(1);
        // Where the sound should be, so rounded lengths never add up.
        let (mut ideal, mut sent) = (0.0f64, 0u64);
        let mut repeats = 0u64;
        loop {
            let spans = if repeats == 0 {
                &self.lead
            } else {
                &self.repeat
            };
            for s in spans {
                ideal += s.seconds * f64::from(slow) * f64::from(RATE);
                let total = (ideal.round() as u64).saturating_sub(sent);
                let mut done = 0;
                while done < total {
                    let n = CHUNK.min(total - done);
                    let piece = s
                        .from
                        .and_then(|from| self.piece(from, done, n))
                        .unwrap_or_else(|| vec![0.0; n as usize * 2]);
                    if !emit(piece) {
                        return;
                    }
                    done += n;
                }
                sent += total;
            }
            repeats += 1;
            if self.repeat.iter().map(|s| s.seconds).sum::<f64>() <= 0.0 {
                return;
            }
        }
    }

    /// `n` output samples starting `at` samples into the sound that begins
    /// `from` seconds into the video. `None` if the video has no sound.
    fn piece(&self, from: f64, at: u64, n: u64) -> Option<Vec<f32>> {
        let rate = f64::from(RATE);
        let slow = self.slow.max(1);
        let (left, right, skip) = if slow == 1 {
            let t0 = from + at as f64 / rate;
            let track = decode_range(&self.path, t0, t0 + (n + 1) as f64 / rate).ok()??;
            (track.left, track.right, 0)
        } else {
            // Start a few grains early, on the grid the stretch works in, so
            // pieces join without a seam.
            let hop = HOP_OUT as u64;
            let hop_in = hop / u64::from(slow);
            let first = (at / hop).saturating_sub(4);
            let skip = at - first * hop;
            let t0 = from + (first * hop_in) as f64 / rate;
            let input = (skip + n).div_ceil(hop) * hop_in + GRAIN as u64;
            let track = decode_range(&self.path, t0, t0 + input as f64 / rate).ok()??;
            (
                stretch(&track.left, slow),
                stretch(&track.right, slow),
                skip as usize,
            )
        };
        let get = |v: &[f32], i: usize| v.get(skip + i).copied().unwrap_or(0.0);
        Some(
            (0..n as usize)
                .flat_map(|i| [get(&left, i), get(&right, i)])
                .collect(),
        )
    }
}

/// Writes decoded sound to the player. `clock` is seconds since playback
/// began; the pipe holds `buffered` samples when a write had to wait. Sound
/// that is late is skipped, sound that is early waits.
fn pump(
    first: Vec<f32>,
    rx: &Receiver<Vec<f32>>,
    out: &mut impl Write,
    clock: impl Fn() -> f64,
    buffered: usize,
    stop: &AtomicBool,
) {
    let mut queue = first;
    // Samples of the plan that are written or were skipped.
    let mut position = 0i64;
    let mut written = 0usize;
    loop {
        while queue.len() < SLICE * 2 {
            match rx.recv() {
                Ok(piece) => queue.extend(piece),
                Err(_) => break,
            }
        }
        if queue.is_empty() || stop.load(Ordering::Relaxed) {
            return;
        }
        // Until the pipe has been full once nothing is known about the player.
        let heard =
            (position - buffered.min(written) as i64) as f64 / f64::from(RATE) - OUTPUT_DELAY;
        let late = clock() - heard;
        if late > MAX_DRIFT && (written == 0 || written > buffered) {
            let mut skip = (late * f64::from(RATE)) as usize;
            while queue.len() < skip * 2 {
                let Ok(piece) = rx.recv() else { break };
                queue.extend(piece);
            }
            skip = skip.min(queue.len() / 2);
            queue.drain(..skip * 2);
            position += skip as i64;
            continue;
        }
        // A player that takes sound faster than it plays it is not fed more
        // than this ahead of time.
        if written as f64 / f64::from(RATE) > clock() + MAX_AHEAD {
            thread::sleep(Duration::from_millis(10));
            continue;
        }
        let silence = [0.0f32; SLICE * 2];
        let early = late < -MAX_DRIFT && written > buffered;
        let n = if early {
            SLICE
        } else {
            SLICE.min(queue.len() / 2)
        };
        let slice = if early { &silence[..] } else { &queue[..n * 2] };
        let bytes: Vec<u8> = slice.iter().flat_map(|s| s.to_ne_bytes()).collect();
        if out.write_all(&bytes).is_err() {
            return;
        }
        written += n;
        if !early {
            queue.drain(..n * 2);
            position += n as i64;
        }
    }
}

/// Sound being played; stops at once when dropped.
pub struct Player {
    pub plan: Plan,
    started: Instant,
    stop: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
}

impl Player {
    /// Starts playing `plan`, whose picture starts now. `failed` hears why if
    /// the sound cannot be played.
    pub fn start(plan: Plan, failed: impl FnOnce(String) + Send + 'static) -> Self {
        let started = Instant::now();
        let stop = Arc::new(AtomicBool::new(false));
        let child = Arc::new(Mutex::new(None));
        let (tx, rx) = bounded::<Vec<f32>>(2);
        let work = plan.clone();
        let _ = thread::Builder::new()
            .name("sound-decode".into())
            .spawn(move || work.decode(|piece| tx.send(piece).is_ok()));
        let (flag, slot) = (Arc::clone(&stop), Arc::clone(&child));
        let _ = thread::Builder::new().name("sound".into()).spawn(move || {
            // Decoded before the player starts, so it never waits for the first sound.
            let Ok(first) = rx.recv() else { return };
            if flag.load(Ordering::Relaxed) {
                return;
            }
            let spawned = Command::new("pw-cat")
                .args([
                    "--playback",
                    "--raw",
                    "--rate",
                    "48000",
                    "--channels",
                    "2",
                    "--format",
                    "f32",
                ])
                .args(["--latency", "30ms", "--media-role", "Movie", "-"])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            let mut player = match spawned {
                Ok(p) => p,
                Err(e) => {
                    failed(format!(
                        "Sound needs the pw-cat program (package pipewire-utils): {e}"
                    ));
                    return;
                }
            };
            let Some(mut pipe) = player.stdin.take() else {
                return;
            };
            // SAFETY: plain fcntl on a pipe we own.
            let bytes = unsafe {
                libc::fcntl(
                    std::os::fd::AsRawFd::as_raw_fd(&pipe),
                    libc::F_SETPIPE_SZ,
                    PIPE,
                )
            };
            let buffered = if bytes > 0 { bytes as usize } else { 64 << 10 } / 8;
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(player);
            if !flag.load(Ordering::Relaxed) {
                pump(
                    first,
                    &rx,
                    &mut pipe,
                    || started.elapsed().as_secs_f64(),
                    buffered,
                    &flag,
                );
            }
            drop(pipe);
            // Let the last sound finish, then collect the program.
            for _ in 0..50 {
                let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
                match slot.as_mut().map(Child::try_wait) {
                    Some(Ok(None)) => {}
                    _ => {
                        slot.take();
                        return;
                    }
                }
                drop(slot);
                thread::sleep(Duration::from_millis(20));
            }
            end(&slot);
        });
        Self {
            plan,
            started,
            stop,
            child,
        }
    }

    /// Seconds since playback began.
    pub fn elapsed(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// Whether the picture is where the sound expects it: at `source` seconds
    /// of the video, or held (`None`).
    pub fn fits(&self, source: Option<f64>) -> bool {
        const SLACK: f64 = 0.12;
        let now = self.elapsed();
        [0.0, -SLACK, SLACK]
            .into_iter()
            .any(|d| match (self.plan.at(now + d), source) {
                (None, _) | (Some(None), None) => true,
                (Some(Some(a)), Some(b)) => (a - b).abs() <= SLACK,
                _ => false,
            })
    }
}

fn end(slot: &Mutex<Option<Child>>) {
    if let Some(mut c) = slot.lock().unwrap_or_else(PoisonError::into_inner).take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        end(&self.child);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FPS: f64 = 25.0;

    /// A video whose sound says what time it is: the level at `t` is `t / 10`.
    fn ramp(dir: &std::path::Path) -> Option<PathBuf> {
        let path = dir.join("ramp.mkv");
        let ok = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=black:s=64x36:r=25:d=8",
                "-f",
                "lavfi",
                "-i",
                "aevalsrc=t/10|t/10:s=48000:d=8",
            ])
            .args(["-c:v", "mpeg4", "-c:a", "pcm_f32le"])
            .arg(&path)
            .status()
            .is_ok_and(|s| s.success());
        ok.then_some(path)
    }

    #[test]
    fn frames_join_into_spans() {
        let frames = [
            None,
            None,
            Some(10),
            Some(11),
            Some(12),
            None,
            Some(13),
            Some(14),
            Some(3),
        ];
        let s = spans(frames, 2.0);
        let want = [
            (None, 1.0),
            (Some(5.0), 1.5),
            (None, 0.5),
            (Some(6.5), 1.0),
            (Some(1.5), 0.5),
        ];
        assert_eq!(s, want.map(|(from, seconds)| Span { from, seconds }));
    }

    #[test]
    fn sound_follows_pauses_loops_and_slow_motion() {
        let dir = std::env::temp_dir().join(format!("rvc-sound-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        crate::video::init_backend().expect("init");
        let Some(path) = ramp(&dir) else { return };
        let still = std::iter::repeat_n(None, 25);
        let lead = spans(
            (50..100).map(Some).chain(still).chain((100..120).map(Some)),
            FPS,
        );
        let repeat = spans((75..100).map(Some), FPS);
        for slow in [1, 2, 4, 10] {
            let plan = Plan {
                path: path.clone(),
                lead: lead.clone(),
                repeat: repeat.clone(),
                slow,
            };
            // The lead takes 3.8 s of picture time; look at one and a half loops more.
            let want = (5.3 * f64::from(slow) * f64::from(RATE)) as usize;
            let mut heard = Vec::new();
            plan.decode(|p| {
                heard.extend(p.as_chunks::<2>().0.iter().map(|s| s[0]));
                heard.len() < want
            });
            let mut checked = 0;
            // The very first grain of stretched sound fades in.
            for k in (0..want).step_by(4801).skip(1) {
                let t = k as f64 / f64::from(RATE);
                let at = |d: f64| plan.at(t + d);
                // Not within 50 ms of a jump, where a stretched grain mixes both sides.
                let steady = matches!((at(-0.05), at(0.05)), (Some(Some(a)), Some(Some(b))) if b > a && b - a < 0.11)
                    || (at(-0.05), at(0.05)) == (Some(None), Some(None));
                if !steady {
                    continue;
                }
                let expected = at(0.0).flatten().map_or(0.0, |s| s / 10.0);
                assert!(
                    (f64::from(heard[k]) - expected).abs() < 0.0045,
                    "slow {slow}, {t:.2} s: {} not {expected}",
                    heard[k]
                );
                checked += 1;
            }
            assert!(checked > 40, "slow {slow}: {checked}");
        }
        // A video without sound is silent, and a plan without a loop ends.
        let mute = Plan {
            path: dir.join("missing.mkv"),
            lead: spans((0..25).map(Some), FPS),
            repeat: Vec::new(),
            slow: 1,
        };
        let mut n = 0;
        mute.decode(|p| {
            assert!(p.iter().all(|&s| s == 0.0));
            n += p.len() / 2;
            true
        });
        assert_eq!(n, RATE as usize);
        assert_eq!(mute.at(1.1), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sound card that takes a while to wake up, then plays in real time.
    struct SlowCard {
        started: Instant,
        wakes: f64,
        written: usize,
        heard: Vec<(f64, f32)>,
    }

    impl Write for SlowCard {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let n = bytes.len() / 8;
            // Room comes free as sound is played.
            let room_at =
                self.wakes + (self.written + n).saturating_sub(2048) as f64 / f64::from(RATE);
            let now = self.started.elapsed().as_secs_f64();
            if self.written + n > 2048 && room_at > now {
                thread::sleep(Duration::from_secs_f64(room_at - now));
            }
            let plays_at = self.wakes + self.written as f64 / f64::from(RATE) + OUTPUT_DELAY;
            let b = bytes.as_chunks::<4>().0[0];
            self.heard.push((plays_at, f32::from_ne_bytes(b)));
            self.written += n;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn sound_catches_up_with_the_picture() {
        // The level is the time, so what is heard shows how far it is off.
        let (tx, rx) = bounded(2);
        let source = thread::spawn(move || {
            for piece in 0..30u32 {
                let v = (0..4800u32)
                    .flat_map(|k| [f64::from(piece * 4800 + k) / f64::from(RATE); 2])
                    .map(|t| t as f32)
                    .collect();
                if tx.send(v).is_err() {
                    return;
                }
            }
        });
        let first = rx.recv().expect("first");
        let started = Instant::now();
        let mut card = SlowCard {
            started,
            wakes: 0.24,
            written: 0,
            heard: Vec::new(),
        };
        let stop = AtomicBool::new(false);
        pump(
            first,
            &rx,
            &mut card,
            || started.elapsed().as_secs_f64(),
            2048,
            &stop,
        );
        drop(rx);
        source.join().expect("source");
        let late: Vec<f64> = card
            .heard
            .iter()
            .filter(|(at, _)| (0.6..1.5).contains(at))
            .map(|&(at, v)| at - f64::from(v))
            .collect();
        assert!(late.len() > 40);
        assert!(late.iter().all(|d| d.abs() < 0.08), "{late:?}");
    }

    #[test]
    fn a_greedy_player_is_fed_in_real_time() {
        let (tx, rx) = bounded(2);
        let source = thread::spawn(move || while tx.send(vec![0.5; 9600]).is_ok() {});
        let first = rx.recv().expect("first");
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let timer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(400));
            flag.store(true, Ordering::Relaxed);
        });
        let started = Instant::now();
        let mut out = Vec::new();
        pump(
            first,
            &rx,
            &mut out,
            || started.elapsed().as_secs_f64(),
            2048,
            &stop,
        );
        let limit = (started.elapsed().as_secs_f64() + MAX_AHEAD + 0.1) * f64::from(RATE) * 8.0;
        assert!((out.len() as f64) < limit, "{} bytes", out.len());
        drop(rx);
        let _ = (source.join(), timer.join());
    }
}
