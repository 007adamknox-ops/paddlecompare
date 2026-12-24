//! Windows and macOS: the default sound device, through `cpal`. The device
//! asks for sound when it needs some and gets it from a short queue, which
//! holds a writer up while it is full, like a pipe.

use std::collections::VecDeque;
use std::io::{ErrorKind, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::export::audio::RATE;

/// Values (two per sample) the queue holds.
const ROOM: usize = super::PIPE / 4;

/// Silences an [`Output`] at once, from any thread.
#[derive(Default)]
pub struct Stopper {
    queue: Mutex<VecDeque<f32>>,
    /// Told whenever the device has taken sound.
    taken: Condvar,
    stopped: AtomicBool,
}

impl Stopper {
    pub fn stop(&self) {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        // Under the lock, so a writer about to wait cannot miss it.
        self.stopped.store(true, Ordering::Relaxed);
        queue.clear();
        drop(queue);
        self.taken.notify_all();
    }

    /// Takes whole values only, and as many as there is room for. Waits while
    /// there is none.
    fn queue_up(&self, bytes: &[u8]) -> std::io::Result<usize> {
        let stopped = || self.stopped.load(Ordering::Relaxed);
        let queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        let mut queue = self
            .taken
            .wait_while(queue, |q| q.len() >= ROOM && !stopped())
            .unwrap_or_else(PoisonError::into_inner);
        if stopped() {
            return Err(ErrorKind::BrokenPipe.into());
        }
        let values = bytes.as_chunks::<4>().0;
        let n = values.len().min(ROOM - queue.len());
        queue.extend(values[..n].iter().map(|&b| f32::from_ne_bytes(b)));
        Ok(n * 4)
    }

    /// Fills `out` from the queue, and with silence where that is empty.
    fn give(&self, out: &mut [f32]) {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        let n = out.len().min(queue.len());
        for (o, s) in out.iter_mut().zip(queue.drain(..n)) {
            *o = s;
        }
        out[n..].fill(0.0);
        drop(queue);
        self.taken.notify_all();
    }
}

pub struct Output {
    stream: cpal::Stream,
    shared: Arc<Stopper>,
}

impl Output {
    /// Opens the device. Fails with what to tell the user.
    pub fn open(shared: &Arc<Stopper>) -> Result<Self, String> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("There is no sound output on this computer")?;
        // The system converts this to what the device plays.
        let config = cpal::StreamConfig {
            channels: 2,
            sample_rate: RATE,
            buffer_size: cpal::BufferSize::Default,
        };
        let (source, broken) = (Arc::clone(shared), Arc::clone(shared));
        let stream = device
            .build_output_stream(
                config,
                move |out: &mut [f32], _: &_| source.give(out),
                move |e: cpal::Error| {
                    // After these the sound goes on.
                    use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
                    if !matches!(e.kind(), DeviceChanged | RealtimeDenied | Xrun) {
                        broken.stop();
                    }
                },
                None,
            )
            .map_err(|e| format!("The sound output could not be opened: {e}"))?;
        stream
            .play()
            .map_err(|e| format!("The sound output could not be started: {e}"))?;
        Ok(Self {
            stream,
            shared: Arc::clone(shared),
        })
    }

    /// Samples the queue holds when it is full.
    pub fn buffered(&self) -> usize {
        ROOM / 2
    }

    /// Lets the last sound finish, then closes the device.
    pub fn finish(self) {
        let empty = || {
            self.shared
                .queue
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty()
        };
        for _ in 0..50 {
            if empty() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        if !self.shared.stopped.load(Ordering::Relaxed) {
            // What the device has taken but not played.
            thread::sleep(Duration::from_secs_f64(2.0 * super::OUTPUT_DELAY));
        }
        drop(self.stream);
    }
}

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.shared.queue_up(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_writer_waits_for_the_device_and_nothing_is_lost() {
        let shared = Arc::new(Stopper::default());
        let writer = Arc::clone(&shared);
        let count = 3 * ROOM;
        let work = thread::spawn(move || {
            let bytes: Vec<u8> = (1..=count).flat_map(|k| (k as f32).to_ne_bytes()).collect();
            let mut rest = &bytes[..];
            while !rest.is_empty() {
                let n = writer.queue_up(rest).expect("not stopped");
                rest = &rest[n..];
            }
        });
        let mut heard: Vec<f32> = Vec::new();
        let mut piece = [0.0f32; 960];
        for _ in 0..1000 {
            shared.give(&mut piece);
            assert!(shared.queue.lock().expect("queue").len() <= ROOM);
            heard.extend(piece.iter().filter(|&&s| s != 0.0));
            if heard.len() == count {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        work.join().expect("writer");
        assert!(heard.iter().copied().eq((1..=count).map(|k| k as f32)));
        shared.give(&mut piece);
        assert!(piece.iter().all(|&s| s == 0.0), "silence once it is empty");
    }

    #[test]
    fn stopping_lets_a_waiting_writer_go() {
        let shared = Arc::new(Stopper::default());
        let full = vec![0u8; ROOM * 4];
        assert_eq!(shared.queue_up(&full).expect("room"), full.len());
        let writer = Arc::clone(&shared);
        let work = thread::spawn(move || writer.queue_up(&[0; 4]).is_err());
        thread::sleep(Duration::from_millis(50));
        assert!(!work.is_finished(), "it waits while the queue is full");
        shared.stop();
        assert!(work.join().expect("writer"));
    }
}
