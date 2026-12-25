//! Audio passthrough for MP4 export: decodes the base layer's soundtrack for
//! the exported range, resampled to planar stereo f32 at 48 kHz.

use std::path::Path;

use anyhow::{Context, Result};
use ff::ChannelLayout;
use ff::format::Sample;
use ff::format::sample::Type as SampleType;
use ffmpeg_next as ff;

pub const RATE: u32 = 48_000;

/// Planar stereo samples; index 0 is `t0` seconds into the source.
#[derive(Default)]
pub struct Track {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Track {
    /// `n` samples starting at sample `at`, zero-padded past the decoded data.
    pub fn slice(&self, at: i64, n: usize, left: &mut Vec<f32>, right: &mut Vec<f32>) {
        for k in 0..n as i64 {
            let i = at + k;
            let get = |v: &Vec<f32>| {
                usize::try_from(i)
                    .ok()
                    .and_then(|i| v.get(i))
                    .copied()
                    .unwrap_or(0.0)
            };
            left.push(get(&self.left));
            right.push(get(&self.right));
        }
    }
}

impl Track {
    /// The same sound `factor` times longer at the same pitch (overlap-add
    /// of Hann-windowed 40 ms grains), for slow-motion exports.
    pub fn stretched(&self, factor: u32) -> Track {
        Track {
            left: stretch(&self.left, factor),
            right: stretch(&self.right, factor),
        }
    }
}

/// Length of the grains sound is stretched with (40 ms), and how far apart
/// they are laid down.
pub const GRAIN: usize = 1920;
pub const HOP_OUT: usize = GRAIN / 4;

/// Time-stretch by an integer factor keeping pitch.
pub fn stretch(input: &[f32], factor: u32) -> Vec<f32> {
    let factor = factor.max(1) as usize;
    if factor == 1 || input.is_empty() {
        return input.to_vec();
    }
    let hop_in = (HOP_OUT / factor).max(1);
    let window: Vec<f32> = (0..GRAIN)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / GRAIN as f32).cos())
        .collect();
    let out_len = input.len() * factor;
    let mut out = vec![0.0f32; out_len + GRAIN];
    let mut norm = vec![0.0f32; out_len + GRAIN];
    let (mut a, mut s) = (0usize, 0usize);
    while s < out_len {
        for k in 0..GRAIN {
            let x = input.get(a + k).copied().unwrap_or(0.0);
            out[s + k] += x * window[k];
            norm[s + k] += window[k];
        }
        a += hop_in;
        s += HOP_OUT;
    }
    out.truncate(out_len);
    out.iter()
        .zip(&norm)
        .map(|(v, n)| if *n > 1e-3 { v / n } else { 0.0 })
        .collect()
}

fn f32s(bytes: &[u8], n: usize) -> impl Iterator<Item = f32> + '_ {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .take(n)
        .map(|b| f32::from_ne_bytes(*b))
}

/// When the first frame of the video is shown, on the clock of the file: 0 in
/// most, but over a second in recordings of some cameras (.ts, .m2ts, .mts).
fn video_start(input: &ff::format::context::Input) -> f64 {
    input
        .streams()
        .best(ff::media::Type::Video)
        .filter(|s| s.start_time() != ff::ffi::AV_NOPTS_VALUE)
        .map_or(0.0, |s| s.start_time() as f64 * f64::from(s.time_base()))
}

/// Decodes `t0..t1` seconds of `path`'s best audio stream, or `None` if the
/// file has no audio. As for frames, 0 is where the video begins.
pub fn decode_range(path: &Path, t0: f64, t1: f64) -> Result<Option<Track>> {
    let mut ictx =
        ff::format::input(path).with_context(|| format!("opening {}", path.display()))?;
    let Some(stream) = ictx.streams().best(ff::media::Type::Audio) else {
        return Ok(None);
    };
    let index = stream.index();
    let tb = f64::from(stream.time_base());
    let start = video_start(&ictx);
    let mut decoder = ff::codec::context::Context::from_parameters(stream.parameters())?
        .decoder()
        .audio()?;
    let layout = if decoder.channel_layout().is_empty() {
        ChannelLayout::default(i32::from(decoder.channels().max(1)))
    } else {
        decoder.channel_layout()
    };
    let rate = decoder.rate();
    let mut resampler = ff::software::resampling::Context::get(
        decoder.format(),
        layout,
        rate,
        Sample::F32(SampleType::Planar),
        ChannelLayout::STEREO,
        RATE,
    )?;
    let seek_to = (((t0 - 1.0).max(0.0) + start) * 1_000_000.0) as i64;
    let _ = ictx.seek(seek_to, ..seek_to);

    let len = ((t1 - t0).max(0.0) * f64::from(RATE)).ceil() as usize;
    let mut track = Track {
        left: vec![0.0; len],
        right: vec![0.0; len],
    };
    let mut decoded = ff::frame::Audio::empty();
    let mut out = ff::frame::Audio::empty();
    // The resampler holds a few samples back between calls, so its output is
    // one continuous stream: write it contiguously from the first frame's
    // timestamp instead of placing every chunk at its own frame's time (which
    // leaves gaps). A real jump in the timestamps re-anchors the stream.
    let mut cursor: Option<i64> = None;
    let mut place = |decoded: &ff::frame::Audio,
                     out: &mut ff::frame::Audio,
                     track: &mut Track|
     -> Result<bool> {
        let Some(pts) = decoded.pts().or(decoded.timestamp()) else {
            return Ok(false);
        };
        let t = pts as f64 * tb - start;
        if t > t1 + 0.5 {
            return Ok(true);
        }
        let delay = resampler.delay().map_or(0, |d| d.output);
        // With room for no more than came in, sound of a lower rate than ours
        // would pile up inside, and its end never come out.
        let room = decoded.samples() * RATE as usize / rate.max(1) as usize;
        let room = room + delay.max(0) as usize + 64;
        *out = ff::frame::Audio::new(Sample::F32(SampleType::Planar), room, ChannelLayout::STEREO);
        resampler.run(decoded, out)?;
        let n = out.samples();
        let expected = ((t - t0) * f64::from(RATE)).round() as i64 - delay;
        let start = match cursor {
            Some(c) if (c - expected).abs() < i64::from(RATE) / 10 => c,
            _ => expected,
        };
        cursor = Some(start + n as i64);
        for (ch, dst) in [&mut track.left, &mut track.right].into_iter().enumerate() {
            for (k, s) in f32s(out.data(ch), n).enumerate() {
                if let Some(slot) = usize::try_from(start + k as i64)
                    .ok()
                    .and_then(|i| dst.get_mut(i))
                {
                    *slot = s;
                }
            }
        }
        Ok(false)
    };
    'read: for (s, packet) in ictx.packets() {
        if s.index() != index {
            continue;
        }
        if decoder.send_packet(&packet).is_err() {
            continue;
        }
        while decoder.receive_frame(&mut decoded).is_ok() {
            // Files that do not say which speakers their channels are for.
            if decoded.channel_layout().is_empty() {
                decoded.set_channel_layout(layout);
            }
            if place(&decoded, &mut out, &mut track)? {
                break 'read;
            }
        }
    }
    Ok(Some(track))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;
    use std::process::Command;

    use super::*;

    /// 4 s of black that turns white two seconds in (frame 50), when a tone
    /// starts too. In files whose sound or picture begins later than the
    /// other, or whose clock does not begin at 0. Empty without the ffmpeg
    /// program.
    pub(crate) fn flashes(dir: &Path) -> Vec<PathBuf> {
        const PICTURE: &str =
            "color=black:s=64x48:r=25:d=4,drawbox=color=white:t=fill:enable='gte(t,1.99)'";
        let make = |name: &str, starts: [&str; 2], tone: f64, codecs: [&str; 2]| {
            let path = dir.join(name);
            let sound = format!("aevalsrc='0.8*gte(t,{tone})*sin(6283*t)':s=48000:d=4");
            let mut run = Command::new("ffmpeg");
            run.args(["-v", "error", "-y"]);
            for (start, input) in starts.into_iter().zip([PICTURE, &sound]) {
                run.args(["-itsoffset", start, "-f", "lavfi", "-i", input]);
            }
            run.args(["-map", "0:v", "-map", "1:a"])
                .args(["-c:v", codecs[0], "-c:a", codecs[1]])
                .args(["-g", "10", "-b:a", "128k"])
                .arg(&path);
            run.status().is_ok_and(|s| s.success()).then_some(path)
        };
        let of_cameras = ["mpeg2video", "aac"];
        let usual = ["mpeg4", "aac"];
        [
            make("plain.mp4", ["0", "0"], 2.0, usual),
            make("late sound.mp4", ["0", "1"], 1.0, usual),
            make("late picture.mp4", ["0.5", "0"], 2.5, usual),
            make("camera.ts", ["0", "0"], 2.0, of_cameras),
            make("camera.m2ts", ["0", "0"], 2.0, of_cameras),
            make("hours on.ts", ["7200", "7200"], 2.0, of_cameras),
        ]
        .into_iter()
        .collect::<Option<_>>()
        .unwrap_or_default()
    }

    /// Seconds until the first loud sample.
    pub(crate) fn loud_at(samples: &[f32]) -> Option<f64> {
        let at = samples.iter().position(|s| s.abs() > 0.3)?;
        Some(at as f64 / f64::from(RATE))
    }

    /// The first white frame of a file, and when its tone starts, in frames.
    pub(crate) fn flash_and_tone(path: &Path) -> (u64, f64) {
        let mut video = crate::video::open_decoder(path, crate::video::DecodeOptions::export())
            .expect("decoder");
        let info = video.info();
        let white = (0..info.total_frames)
            .find(|i| video.frame(*i).expect("frame").pixels()[0] > 128)
            .expect("a flash");
        let sound = decode_range(path, 0.0, 6.0).expect("read").expect("sound");
        let tone = loud_at(&sound.left).expect("a tone") * info.fps.as_f64();
        (white, tone)
    }

    #[test]
    fn sound_belongs_to_its_picture_in_every_file() {
        crate::video::init_backend().expect("init");
        let dir = std::env::temp_dir().join(format!("rvc-clock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        for path in flashes(&dir) {
            let (white, tone) = flash_and_tone(&path);
            assert_eq!(white, 50, "{}", path.display());
            assert!((tone - 50.0).abs() < 0.5, "{}: {tone}", path.display());
            // From somewhere in the middle too.
            let part = decode_range(&path, 1.7, 3.0).expect("read").expect("sound");
            let tone = loud_at(&part.left).expect("a tone") + 1.7;
            assert!((tone - 2.0).abs() < 0.02, "{}: {tone} s", path.display());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// As many action cameras record: 44.1 kHz.
    #[test]
    fn sound_of_another_rate_is_there_to_the_end() {
        crate::video::init_backend().expect("init");
        let path = std::env::temp_dir().join(format!("rvc-rate-{}.wav", std::process::id()));
        for rate in [16_000u32, 44_100, 96_000] {
            let sound: Vec<u8> = (0..rate * 12)
                .map(|k| (std::f32::consts::TAU * 440.0 * k as f32 / rate as f32).sin())
                .flat_map(|s| ((s * 16_000.0) as i16).to_le_bytes())
                .collect();
            let (n, two, one) = (sound.len() as u32, 2u16.to_le_bytes(), 1u16.to_le_bytes());
            let mut wav = [b"RIFF", &(n + 36).to_le_bytes()[..], b"WAVEfmt "].concat();
            wav.extend([&16u32.to_le_bytes()[..], &one, &one, &rate.to_le_bytes()].concat());
            wav.extend([&(rate * 2).to_le_bytes()[..], &two, &16u16.to_le_bytes()].concat());
            wav.extend([b"data", &n.to_le_bytes()[..], &sound].concat());
            std::fs::write(&path, wav).expect("write");
            let track = decode_range(&path, 1.0, 11.5)
                .expect("read")
                .expect("sound");
            for (k, tenth) in track.left.chunks(RATE as usize / 10).enumerate() {
                let loud = tenth.iter().fold(0.0f32, |a, s| a.max(s.abs()));
                assert!(loud > 0.3, "{rate} Hz is silent after {k} tenths");
            }
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn stretch_keeps_pitch_and_scales_length() {
        // 440 Hz tone, 0.5 s.
        let tone: Vec<f32> = (0..24_000)
            .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / RATE as f32).sin())
            .collect();
        let out = stretch(&tone, 2);
        assert_eq!(out.len(), 48_000);
        // Count upward zero crossings in the middle second-half: still ~440 Hz.
        let mid = &out[12_000..36_000];
        let ups = mid.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        let hz = ups as f32 / (mid.len() as f32 / RATE as f32);
        assert!((hz - 440.0).abs() < 25.0, "{hz}");
        assert_eq!(stretch(&tone, 1), tone);
    }
}
