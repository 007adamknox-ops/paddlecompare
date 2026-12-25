//! Windows and macOS: the default microphone, through `cpal`.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded};

use super::resample::Resampler;
use super::{MOMENT, Source, WAITING};

/// A piece of sound at the device's own rate, or why there will be no more.
type Piece = Result<Vec<f32>, String>;

struct Microphone {
    /// Listens for as long as it is there.
    _stream: cpal::Stream,
    sound: Receiver<Piece>,
    resampler: Resampler,
}

/// Opens the microphone. Fails with what to tell the user.
pub fn open() -> Result<Box<dyn Source>, String> {
    let device = cpal::default_host()
        .default_input_device()
        .ok_or("There is no microphone on this computer. Plug one in and record again.")?;
    let format = device.default_input_config().map_err(refused)?;
    let config = format.config();
    let (tx, sound) = bounded(WAITING);
    let stream = match format.sample_format() {
        SampleFormat::I8 => listen::<i8>(&device, config, tx),
        SampleFormat::I16 => listen::<i16>(&device, config, tx),
        SampleFormat::I24 => listen::<cpal::I24>(&device, config, tx),
        SampleFormat::I32 => listen::<i32>(&device, config, tx),
        SampleFormat::U8 => listen::<u8>(&device, config, tx),
        SampleFormat::U16 => listen::<u16>(&device, config, tx),
        SampleFormat::F32 => listen::<f32>(&device, config, tx),
        SampleFormat::F64 => listen::<f64>(&device, config, tx),
        other => {
            return Err(format!(
                "The microphone gives a kind of sound the app cannot use ({other})."
            ));
        }
    }
    .map_err(refused)?;
    stream.play().map_err(refused)?;
    Ok(Box::new(Microphone {
        _stream: stream,
        sound,
        resampler: Resampler::new(config.sample_rate)?,
    }))
}

fn refused(e: cpal::Error) -> String {
    let settings = if cfg!(windows) {
        "Settings, Privacy & security, Microphone"
    } else {
        "System Settings, Privacy & Security, Microphone"
    };
    format!(
        "The microphone could not be used: {e}. Check that PaddleCompare may use it ({settings})."
    )
}

fn listen<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    to: Sender<Piece>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels.max(1));
    let broken = to.clone();
    device.build_input_stream(
        config,
        move |sound: &[T], _: &_| {
            // A box with sockets for more has the voice on one of the first two.
            let voices = channels.min(2);
            let mixed = sound
                .chunks_exact(channels)
                .map(|all| {
                    let sum: f32 = all[..voices].iter().map(|&s| f32::from_sample_(s)).sum();
                    sum / voices as f32
                })
                .collect();
            // Never waits: the system would lose sound.
            let _ = to.try_send(Ok(mixed));
        },
        move |e: cpal::Error| {
            // After these the sound goes on. After any other the default
            // microphone of that moment is opened: Windows, for instance, stays
            // with the old one when another becomes the default.
            use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
            if !matches!(e.kind(), DeviceChanged | RealtimeDenied | Xrun) {
                let _ = broken.try_send(Err(format!("The microphone stopped: {e}.")));
            }
        },
        None,
    )
}

impl Source for Microphone {
    fn next(&mut self) -> Result<Vec<f32>, String> {
        match self.sound.recv_timeout(MOMENT) {
            Ok(piece) => self.resampler.run(&piece?),
            Err(RecvTimeoutError::Timeout) => Ok(Vec::new()),
            Err(RecvTimeoutError::Disconnected) => Err("The microphone stopped.".into()),
        }
    }
}
