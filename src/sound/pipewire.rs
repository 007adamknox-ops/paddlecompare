//! Linux: a pipe to `pw-cat`, PipeWire's own player.

use std::io::Write;
use std::os::fd::AsRawFd;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

/// Silences an [`Output`] at once, from any thread.
#[derive(Default)]
pub struct Stopper(Mutex<Option<Child>>);

impl Stopper {
    pub fn stop(&self) {
        let child = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(mut c) = child {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

pub struct Output {
    pipe: ChildStdin,
    buffered: usize,
    player: Arc<Stopper>,
}

impl Output {
    /// Starts the player. Fails with what to tell the user.
    pub fn open(player: &Arc<Stopper>) -> Result<Self, String> {
        let mut child = Command::new("pw-cat")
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
            .spawn()
            .map_err(|e| format!("Sound needs the pw-cat program (package pipewire-utils, or pipewire-bin on Debian and Ubuntu): {e}"))?;
        let pipe = child.stdin.take();
        *player.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(child);
        let pipe = pipe.ok_or("Sound could not be sent to pw-cat")?;
        // SAFETY: plain fcntl on a pipe we own.
        let bytes =
            unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_SETPIPE_SZ, super::PIPE as i32) };
        let bytes = usize::try_from(bytes).ok().filter(|&b| b > 0);
        Ok(Self {
            pipe,
            buffered: bytes.unwrap_or(64 << 10) / 8,
            player: Arc::clone(player),
        })
    }

    /// Samples the pipe holds when it is full.
    pub fn buffered(&self) -> usize {
        self.buffered
    }

    /// Lets the last sound finish, then collects the program.
    pub fn finish(self) {
        drop(self.pipe);
        for _ in 0..50 {
            let mut slot = self.player.0.lock().unwrap_or_else(PoisonError::into_inner);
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
        self.player.stop();
    }
}

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.pipe.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.pipe.flush()
    }
}
