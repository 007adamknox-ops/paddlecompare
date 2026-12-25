//! Sound at the rate of a microphone, brought to the rate of the app.

use ffmpeg_next as ff;

use ff::ChannelLayout;
use ff::format::sample::{Sample, Type};
use ff::frame::Audio;

use crate::export::audio::RATE;

/// One channel from the microphone's rate to [`RATE`].
pub struct Resampler {
    rate: u32,
    /// `None` = nothing to do.
    convert: Option<ff::software::resampling::Context>,
}

const FORMAT: Sample = Sample::F32(Type::Packed);

impl Resampler {
    pub fn new(rate: u32) -> Result<Self, String> {
        let mono = ChannelLayout::MONO;
        let convert = (rate != RATE)
            .then(|| ff::software::resampling::Context::get(FORMAT, mono, rate, FORMAT, mono, RATE))
            .transpose()
            .map_err(|e| {
                format!("The microphone gives sound at {rate} Hz, which the app cannot use: {e}.")
            })?;
        Ok(Self { rate, convert })
    }

    /// The next piece. A few milliseconds come only with the one after.
    pub fn run(&mut self, piece: &[f32]) -> Result<Vec<f32>, String> {
        let Some(convert) = self.convert.as_mut().filter(|_| !piece.is_empty()) else {
            return Ok(piece.to_vec());
        };
        let mut from = Audio::new(FORMAT, piece.len(), ChannelLayout::MONO);
        from.set_rate(self.rate);
        for (to, s) in from
            .data_mut(0)
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(piece)
        {
            *to = s.to_ne_bytes();
        }
        // With less room, sound of a lower rate would pile up inside.
        let room = piece.len() * RATE as usize / self.rate as usize;
        let waiting = convert.delay().map_or(0, |d| d.output.max(0) as usize);
        let mut out = Audio::new(FORMAT, room + waiting + 64, ChannelLayout::MONO);
        convert
            .run(&from, &mut out)
            .map_err(|e| format!("The sound of the microphone could not be used: {e}."))?;
        let n = out.samples();
        if n == 0 {
            return Ok(Vec::new());
        }
        let values = out.data(0).as_chunks::<4>().0;
        Ok(values
            .iter()
            .take(n)
            .map(|&b| f32::from_ne_bytes(b))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_microphone_of_any_rate_keeps_its_pitch_and_time() {
        crate::video::init_backend().expect("init");
        for rate in [16_000, 44_100, 48_000, 96_000] {
            let mut r = Resampler::new(rate).expect("resampler");
            let tone = |k: u32| (k as f32 * std::f32::consts::TAU * 440.0 / rate as f32).sin();
            let sound: Vec<f32> = (0..2 * rate).map(tone).collect();
            let mut out = Vec::new();
            for piece in sound.chunks(441) {
                out.extend(r.run(piece).expect("run"));
            }
            let missing = 2 * RATE as usize - out.len();
            assert!(missing < 200, "{rate}: {missing} missing");
            let ups = out.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
            assert!((878..=881).contains(&ups), "{rate}: {ups}");
            assert!(out[1000..].iter().all(|s| s.abs() < 1.05), "{rate}");
        }
    }
}
