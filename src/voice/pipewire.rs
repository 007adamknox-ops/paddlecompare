//! Linux: a pipe from `pw-record`, PipeWire's own recorder.

use std::io::Read;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::thread;

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded};

use super::{MOMENT, Source, WAITING};

struct Microphone {
    program: Child,
    sound: Receiver<Vec<f32>>,
}

/// Starts the recorder. Fails with what to tell the user.
pub fn open() -> Result<Box<dyn Source>, String> {
    let mut program = Command::new("pw-record")
        .args(["--raw", "--rate", "48000", "--channels", "1"])
        .args(["--format", "f32", "--latency", "20ms", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Recording needs the pw-record program (package pipewire-utils, or pipewire-bin on Debian and Ubuntu): {e}."))?;
    let pipe = program.stdout.take();
    let (tx, sound) = bounded(WAITING);
    // Without a microphone the program waits, and a read with it.
    if let Some(pipe) = pipe {
        thread::spawn(move || pass_on(pipe, &tx));
    }
    Ok(Box::new(Microphone { program, sound }))
}

/// Sends what comes through `pipe` until either end is closed.
fn pass_on(mut pipe: ChildStdout, to: &Sender<Vec<f32>>) {
    let mut bytes = vec![0; 16 << 10];
    let mut held = 0;
    while let Ok(n @ 1..) = pipe.read(&mut bytes[held..]) {
        held += n;
        let values = bytes[..held].as_chunks::<4>().0;
        let whole = values.len() * 4;
        let piece: Vec<f32> = values.iter().map(|&b| f32::from_ne_bytes(b)).collect();
        if !piece.is_empty() && to.send(piece).is_err() {
            return;
        }
        // Part of a value, if the pipe was cut there.
        bytes.copy_within(whole..held, 0);
        held -= whole;
    }
}

impl Source for Microphone {
    fn next(&mut self) -> Result<Vec<f32>, String> {
        match self.sound.recv_timeout(MOMENT) {
            Ok(piece) => Ok(piece),
            Err(RecvTimeoutError::Timeout) => Ok(Vec::new()),
            Err(RecvTimeoutError::Disconnected) => Err(
                "The system's sound service (PipeWire) gives no sound from a microphone.".into(),
            ),
        }
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}
