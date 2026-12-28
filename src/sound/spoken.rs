//! Plays a voice-over. Here the voice is the clock and the picture follows:
//! nothing that was said is skipped, and [`Spoken::position`] tells what is
//! being heard.

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, bounded};

use super::{MAX_AHEAD, OUTPUT_DELAY, Output, Plan, RATE, SLICE, Span, Stopper, VOICES};
use crate::voice::AS_RECORDED;

/// Between two reports from the output, the voice goes on by itself for this
/// long at most.
const BETWEEN: f64 = 0.1;
/// A write that takes this long, in seconds, had to wait for the output.
const WAITED: f64 = 0.001;
/// How much a sound card may be ahead of the clock for each such write: far
/// more than any is, and so little that a wrong guess does no harm.
const CATCH_UP: f64 = 0.0001;

/// How far the voice is, in seconds from where it was started.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Heard {
    seconds: f64,
    /// Everything is with the output: nothing holds the voice up any more
    /// until this many seconds, its end.
    to: Option<f64>,
}

/// Why no more is heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// It was all said.
    Done,
    /// The output went away, for instance unplugged headphones.
    BrokeOff,
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    heard: Mutex<Option<(Instant, Heard)>>,
    end: Mutex<Option<End>>,
}

/// A voice being heard; stops at once when dropped.
pub struct Spoken {
    from: f64,
    shared: Arc<Shared>,
    output: Arc<Stopper>,
}

impl Spoken {
    /// Plays the sound file at `path`, which is `seconds` long, starting
    /// `from` seconds into it. `failed` hears why if it cannot be played.
    pub fn start(
        path: PathBuf,
        from: f64,
        seconds: f64,
        failed: impl FnOnce(String) + Send + 'static,
    ) -> Self {
        let shared = Arc::new(Shared::default());
        let output = Arc::new(Stopper::default());
        let (tx, rx) = bounded::<Vec<f32>>(2);
        let plan = Plan {
            path,
            lead: vec![Span {
                from: Some(from),
                seconds: (seconds - from).max(0.0),
            }],
            repeat: Vec::new(),
        };
        let _ = thread::Builder::new()
            .name("voice-decode".into())
            .spawn(move || plan.decode(|piece| tx.send(piece).is_ok()));
        let (state, stopper) = (Arc::clone(&shared), Arc::clone(&output));
        let _ = thread::Builder::new()
            .name("voice-play".into())
            .spawn(move || {
                let stopped = || state.stop.load(Ordering::Relaxed);
                let end = |end| {
                    *state.end.lock().unwrap_or_else(PoisonError::into_inner) = Some(end);
                };
                // Decoded before the output starts, so it never waits for it.
                let Ok(first) = rx.recv() else {
                    end(End::Done);
                    return;
                };
                if stopped() {
                    return;
                }
                let mut out = match Output::open(&stopper) {
                    Ok(o) => o,
                    Err(e) => {
                        failed(e);
                        return;
                    }
                };
                let started = Instant::now();
                let buffered = out.buffered();
                let tell = |heard| {
                    let mut slot = state.heard.lock().unwrap_or_else(PoisonError::into_inner);
                    *slot = Some((Instant::now(), heard));
                };
                let clock = || started.elapsed().as_secs_f64();
                let broke_off = speak(first, &rx, &mut out, clock, buffered, &state.stop, tell);
                out.finish();
                end(if broke_off { End::BrokeOff } else { End::Done });
            });
        Self {
            from,
            shared,
            output,
        }
    }

    /// Seconds since it was started, and where its end is once that is known.
    fn heard(&self) -> (f64, Option<f64>) {
        let heard = self.shared.heard.lock();
        let heard = *heard.unwrap_or_else(PoisonError::into_inner);
        heard.map_or((0.0, None), |(at, h)| {
            (now_heard(h, at.elapsed().as_secs_f64()), h.to)
        })
    }

    /// Seconds into the sound file that are being heard now.
    pub fn position(&self) -> f64 {
        self.from + self.heard().0
    }

    /// Whether nothing more will be heard, and why.
    pub fn end(&self) -> Option<End> {
        let end = self.shared.end.lock();
        let end = *end.unwrap_or_else(PoisonError::into_inner);
        // An output can have all of it a moment before it was heard.
        let (now, to) = self.heard();
        end.filter(|e| *e == End::BrokeOff || to.is_none_or(|to| now >= to))
    }
}

impl Drop for Spoken {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.output.stop();
    }
}

/// What is heard `since` seconds after `h` was reported.
fn now_heard(h: Heard, since: f64) -> f64 {
    match h.to {
        Some(end) => (h.seconds + since).min(end),
        // Before the first word there is nothing to go on with.
        None if h.seconds <= 0.0 => 0.0,
        None => h.seconds + since.min(BETWEEN),
    }
}

/// Writes the voice to the output, all of it and in order, and tells how far
/// it is heard. `clock` is any clock in seconds; the output holds `buffered`
/// samples when a write had to wait. `true` if the output went away.
fn speak(
    first: Vec<f32>,
    rx: &Receiver<Vec<f32>>,
    out: &mut impl Write,
    clock: impl Fn() -> f64,
    buffered: usize,
    stop: &AtomicBool,
    tell: impl Fn(Heard),
) -> bool {
    let seconds = |samples: usize| samples as f64 / f64::from(RATE);
    // What was heard of that many samples if the output is full.
    let arrived = |written: usize| seconds(written.saturating_sub(buffered)) - OUTPUT_DELAY;
    let mut queue = first;
    let mut written = 0;
    // When the voice would have begun if it had never been held up.
    let mut began = clock();
    loop {
        while queue.len() < SLICE * 2 {
            match rx.recv() {
                Ok(piece) => queue.extend(piece),
                Err(_) => break,
            }
        }
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        // More than was written cannot have been heard: the output ran dry
        // while the computer was busy or asleep.
        began = began.max(clock() - seconds(written));
        // Nor what still waits on the way there.
        let heard = (clock() - began).min(arrived(written)).max(0.0);
        if queue.is_empty() {
            tell(Heard {
                seconds: heard,
                to: Some(seconds(written)),
            });
            return false;
        }
        tell(Heard {
            seconds: heard,
            to: None,
        });
        // An output that takes sound faster than it plays it.
        if seconds(written) > clock() - began + MAX_AHEAD {
            thread::sleep(Duration::from_millis(10));
            continue;
        }
        let n = SLICE.min(queue.len() / 2);
        let loud = VOICES.get();
        let bytes: Vec<u8> = queue
            .drain(..n * 2)
            .flat_map(|s: f32| ((s * AS_RECORDED).clamp(-1.0, 1.0) * loud).to_ne_bytes())
            .collect();
        let before = clock();
        if out.write_all(&bytes).is_err() {
            return !stop.load(Ordering::Relaxed);
        }
        written += n;
        let now = clock();
        if now - before > WAITED {
            // It is full. A card that plays a little faster than the clock
            // runs would otherwise leave the picture behind in a long talk.
            began -= (arrived(written) - (now - began)).clamp(0.0, CATCH_UP);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    /// A sound card with a made-up clock that holds 2048 samples. The level of
    /// the sound is a hundredth of its time.
    struct Card<'a> {
        now: &'a Cell<f64>,
        /// When everything written so far has been played.
        ends: f64,
        /// How much faster it plays than the clock runs.
        fast: f64,
        /// When the computer sleeps, and for how long.
        sleeps: Option<(f64, f64)>,
        /// When each piece is heard, and what time it says.
        said: Vec<(f64, f64)>,
    }

    impl Write for Card<'_> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let rate = f64::from(RATE) * self.fast;
            let length = bytes.len() as f64 / 8.0 / rate;
            let holds = 2048.0 / rate;
            let mut now = self.now.get().max(self.ends + length - holds);
            if let Some((_, long)) = self.sleeps.take_if(|(at, _)| now >= *at) {
                now += long;
            }
            self.now.set(now);
            let plays_at = self.ends.max(now);
            let says = f32::from_ne_bytes(bytes.as_chunks::<4>().0[0]);
            self.said
                .push((plays_at + OUTPUT_DELAY, f64::from(says) * 100.0));
            self.ends = plays_at + length;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_picture_is_told_what_is_being_heard() {
        // One that takes a moment to begin, one that takes half a minute, and
        // one that gains 0.15 seconds.
        for (wakes, sleeps, fast, long) in [
            (0.25, None, 1.0, 3u32),
            (0.25, Some((1.0, 30.0)), 1.0, 3),
            (0.0, None, 1.005, 30),
        ] {
            let (tx, rx) = bounded(1000);
            for piece in 0..long * 10 {
                let sound = (0..4800u32)
                    .flat_map(|k| [f64::from(piece * 4800 + k) / f64::from(RATE); 2])
                    .map(|t| t as f32 / 100.0 / AS_RECORDED)
                    .collect();
                tx.send(sound).expect("room");
            }
            drop(tx);
            let first = rx.recv().expect("first");
            let now = Cell::new(100.0);
            let mut card = Card {
                now: &now,
                ends: 100.0 + wakes,
                fast,
                sleeps,
                said: Vec::new(),
            };
            let told = RefCell::new(Vec::new());
            let stop = AtomicBool::new(false);
            let broke_off = speak(
                first,
                &rx,
                &mut card,
                || now.get(),
                2048,
                &stop,
                |h| told.borrow_mut().push((now.get(), h)),
            );
            assert!(!broke_off);
            // Every word is said, in order and without a gap.
            let words: Vec<f64> = card.said.iter().map(|s| s.1).collect();
            let pieces = long as usize * RATE as usize / SLICE;
            assert!(
                words.is_sorted() && words.len() >= pieces,
                "{}",
                words.len()
            );
            assert!(words.windows(2).all(|w| w[1] - w[0] < 0.011), "{words:?}");
            // What is told is what is heard at that moment.
            let told = told.into_inner();
            for (at, h) in told.iter().filter(|(_, h)| h.seconds > 0.0) {
                let heard = card.said.iter().rfind(|s| s.0 <= at + 1e-9);
                let heard = heard.map_or(0.0, |s| s.1 + (at - s.0).min(0.011));
                assert!((h.seconds - heard).abs() < 0.03, "{at}: {h:?}, not {heard}");
            }
            assert!(told.is_sorted_by(|a, b| a.1.seconds <= b.1.seconds));
            // Then it runs to the end by itself.
            let last = told.last().expect("told").1;
            let end = f64::from(long);
            assert_eq!(last.to, Some(end));
            assert!((now_heard(last, 0.05) - last.seconds - 0.05).abs() < 1e-9);
            assert_eq!(now_heard(last, 60.0), end);
        }
    }

    #[test]
    fn a_voice_held_up_holds_the_picture() {
        let h = |seconds| Heard { seconds, to: None };
        assert_eq!(now_heard(h(0.0), 5.0), 0.0);
        assert_eq!(now_heard(h(2.0), 0.03), 2.03);
        assert_eq!(now_heard(h(2.0), 5.0), 2.0 + BETWEEN);
    }

    #[test]
    fn an_output_that_takes_everything_is_fed_in_real_time() {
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
        let told = Cell::new(0.0);
        let mut out = Vec::new();
        let clock = || started.elapsed().as_secs_f64();
        speak(first, &rx, &mut out, clock, 2048, &stop, |h| {
            // A write held up by a busy computer looks like a full output, and
            // each moves it on by `CATCH_UP`.
            assert!(h.seconds <= clock() + 0.02);
            told.set(h.seconds);
        });
        let passed = clock();
        assert!(told.get() > 0.2, "{}", told.get());
        let limit = (passed + MAX_AHEAD + 0.1) * f64::from(RATE) * 8.0;
        assert!((out.len() as f64) < limit, "{} bytes", out.len());
        drop(rx);
        let _ = (source.join(), timer.join());
    }

    #[test]
    fn an_output_that_goes_away_is_told_from_the_end() {
        struct Unplugged;
        impl Write for Unplugged {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let (tx, rx) = bounded::<Vec<f32>>(1);
        drop(tx);
        let stop = AtomicBool::new(false);
        let sound = || vec![0.5; 4096];
        assert!(speak(
            sound(),
            &rx,
            &mut Unplugged,
            || 0.0,
            2048,
            &stop,
            |_| {}
        ));
        assert!(!speak(
            sound(),
            &rx,
            &mut Vec::new(),
            || 0.0,
            2048,
            &stop,
            |_| {}
        ));
    }
}
