//! H.264 MP4 writer (libx264 when available, else FFmpeg's default H.264 encoder).

use std::path::Path;

use anyhow::{Context, Result, anyhow};
use ff::format::Pixel;
use ff::software::scaling;
use ff::util::frame::Video as AvFrame;
use ff::{Dictionary, Packet, Rational};
use ffmpeg_next as ff;

use crate::model::FrameRate;
use crate::video::ffmpeg::{default_matrix, set_colours};

/// AAC track fed from planar f32 at [`super::audio::RATE`]: stereo, or the
/// left channel alone.
struct AudioOut {
    encoder: ff::encoder::Audio,
    layout: ff::ChannelLayout,
    stream_index: usize,
    enc_tb: Rational,
    ost_tb: Rational,
    frame_size: usize,
    left: Vec<f32>,
    right: Vec<f32>,
    next_pts: i64,
}

/// What a video is made for.
#[derive(Clone, Copy)]
enum Purpose {
    Export,
    /// The long side at most this.
    Small(u32),
    Proxy,
    Shared,
}

pub struct Mp4Writer {
    audio: Option<AudioOut>,
    octx: ff::format::context::Output,
    encoder: ff::encoder::Video,
    scaler: scaling::Context,
    stream_index: usize,
    enc_tb: Rational,
    ost_tb: Rational,
    rgba: AvFrame,
    yuv: AvFrame,
    next_pts: i64,
}

impl Mp4Writer {
    /// `w × h` is the RGBA input size; output is cropped/scaled to even
    /// dimensions because 4:2:0 chroma needs them.
    pub fn create(path: &Path, w: u32, h: u32, fps: FrameRate, with_audio: bool) -> Result<Self> {
        Self::create_with(path, w, h, fps, with_audio, Purpose::Export)
    }

    /// Small file for phones and messaging apps: long side at most
    /// `max_side`, higher compression, playable while downloading.
    pub fn create_small(
        path: &Path,
        w: u32,
        h: u32,
        fps: FrameRate,
        with_audio: bool,
        max_side: u32,
    ) -> Result<Self> {
        Self::create_with(path, w, h, fps, with_audio, Purpose::Small(max_side))
    }

    /// Fast-seeking proxy: short GOP (12 frames), no B-frames, quick preset.
    pub fn create_proxy(path: &Path, w: u32, h: u32, fps: FrameRate) -> Result<Self> {
        Self::create_with(path, w, h, fps, false, Purpose::Proxy)
    }

    /// For somebody else to look at closely: good quality, quick to seek in,
    /// and a frame for a frame.
    pub fn create_shared(
        path: &Path,
        w: u32,
        h: u32,
        fps: FrameRate,
        with_audio: bool,
    ) -> Result<Self> {
        Self::create_with(path, w, h, fps, with_audio, Purpose::Shared)
    }

    fn create_with(
        path: &Path,
        w: u32,
        h: u32,
        fps: FrameRate,
        with_audio: bool,
        purpose: Purpose,
    ) -> Result<Self> {
        let max_side = match purpose {
            Purpose::Small(side) => Some(side),
            _ => None,
        };
        // Never let an odd container rate become the file's clock.
        let fps = fps.standardize();
        let scale = max_side.map_or(1.0, |m| (f64::from(m) / f64::from(w.max(h))).min(1.0));
        let (sw, sh) = (
            (f64::from(w) * scale).round() as u32,
            (f64::from(h) * scale).round() as u32,
        );
        let (ew, eh) = ((sw & !1).max(2), (sh & !1).max(2));
        let mut octx =
            ff::format::output(path).with_context(|| format!("creating {}", path.display()))?;
        let global_header = octx
            .format()
            .flags()
            .contains(ff::format::Flags::GLOBAL_HEADER);
        let codec = ff::encoder::find_by_name("libx264")
            .or_else(|| ff::encoder::find(ff::codec::Id::H264))
            .ok_or_else(|| anyhow!("no H.264 encoder in this FFmpeg build"))?;

        let mut enc = ff::codec::context::Context::new_with_codec(codec)
            .encoder()
            .video()?;
        // One tick per output frame.
        let enc_tb = Rational::new(fps.den as i32, fps.num as i32);
        enc.set_width(ew);
        enc.set_height(eh);
        enc.set_format(Pixel::YUV420P);
        enc.set_time_base(enc_tb);
        enc.set_frame_rate(Some(Rational::new(fps.num as i32, fps.den as i32)));
        if global_header {
            enc.set_flags(ff::codec::Flags::GLOBAL_HEADER);
        }
        let mut opts = Dictionary::new();
        match purpose {
            Purpose::Proxy => {
                enc.set_gop(12);
                enc.set_max_b_frames(0);
                opts.set("crf", "20");
                opts.set("preset", "veryfast");
            }
            Purpose::Shared => {
                enc.set_gop(48);
                enc.set_max_b_frames(0);
                opts.set("crf", "21");
                opts.set("preset", "fast");
            }
            Purpose::Small(_) => {
                opts.set("crf", "26");
                opts.set("preset", "medium");
                // Widest phone support.
                opts.set("profile", "high");
                opts.set("level", "4.0");
            }
            Purpose::Export => {
                opts.set("crf", "18");
                opts.set("preset", "medium");
            }
        }
        // Say which colours the file holds: untagged HD video is shown with
        // different ones by different players.
        let matrix = default_matrix(ew, eh);
        // SAFETY: plain fields of a context that is not opened yet.
        unsafe {
            use ff::ffi::{
                AVColorPrimaries as P, AVColorRange as R, AVColorSpace as S,
                AVColorTransferCharacteristic as T,
            };
            let raw = enc.as_mut_ptr();
            let hd = matrix == 1;
            (*raw).colorspace = if hd {
                S::AVCOL_SPC_BT709
            } else {
                S::AVCOL_SPC_SMPTE170M
            };
            (*raw).color_primaries = if hd {
                P::AVCOL_PRI_BT709
            } else {
                P::AVCOL_PRI_SMPTE170M
            };
            (*raw).color_trc = if hd {
                T::AVCOL_TRC_BT709
            } else {
                T::AVCOL_TRC_SMPTE170M
            };
            (*raw).color_range = R::AVCOL_RANGE_MPEG;
        }
        let encoder = enc.open_with(opts).context("opening H.264 encoder")?;

        let stream_index = {
            let mut ost = octx.add_stream(codec)?;
            ost.set_parameters(&encoder);
            ost.set_time_base(enc_tb);
            ost.index()
        };
        let audio = if with_audio {
            Some(add_audio(
                &mut octx,
                global_header,
                ff::ChannelLayout::STEREO,
            )?)
        } else {
            None
        };
        if max_side.is_some() {
            let mut mux = Dictionary::new();
            mux.set("movflags", "+faststart");
            octx.write_header_with(mux).context("writing MP4 header")?;
        } else {
            octx.write_header().context("writing MP4 header")?;
        }
        let ost_tb = octx
            .stream(stream_index)
            .map(|s| s.time_base())
            .unwrap_or(enc_tb);
        let audio = audio.map(|mut a| {
            a.ost_tb = octx
                .stream(a.stream_index)
                .map(|s| s.time_base())
                .unwrap_or(a.enc_tb);
            a
        });

        let mut scaler = scaling::Context::get(
            Pixel::RGBA,
            w,
            h,
            Pixel::YUV420P,
            ew,
            eh,
            scaling::Flags::BICUBIC,
        )?;
        set_colours(&mut scaler, (matrix, false), true);
        let mut yuv = AvFrame::new(Pixel::YUV420P, ew, eh);
        // SAFETY: plain fields of a frame we own.
        unsafe {
            let (raw, from) = (yuv.as_mut_ptr(), encoder.as_ptr());
            (*raw).colorspace = (*from).colorspace;
            (*raw).color_primaries = (*from).color_primaries;
            (*raw).color_trc = (*from).color_trc;
            (*raw).color_range = (*from).color_range;
        }
        Ok(Self {
            audio,
            octx,
            encoder,
            scaler,
            stream_index,
            enc_tb,
            ost_tb,
            rgba: AvFrame::new(Pixel::RGBA, w, h),
            yuv,
            next_pts: 0,
        })
    }

    /// Appends one tightly packed RGBA frame of the size given to [`create`](Self::create).
    pub fn write(&mut self, pixels: &[u8]) -> Result<()> {
        let row = self.rgba.width() as usize * 4;
        let stride = self.rgba.stride(0);
        let dst = self.rgba.data_mut(0);
        for (y, src) in pixels.chunks_exact(row).enumerate() {
            dst[y * stride..y * stride + row].copy_from_slice(src);
        }
        self.scaler.run(&self.rgba, &mut self.yuv)?;
        self.yuv.set_pts(Some(self.next_pts));
        self.next_pts += 1;
        self.encoder.send_frame(&self.yuv)?;
        self.drain()
    }

    fn drain(&mut self) -> Result<()> {
        let mut packet = Packet::empty();
        while self.encoder.receive_packet(&mut packet).is_ok() {
            packet.set_stream(self.stream_index);
            // Frames carry no duration, so encoders may emit 0; without it the
            // MP4 muxer's edit list drops the final frame on playback.
            if packet.duration() <= 0 {
                packet.set_duration(1);
            }
            packet.rescale_ts(self.enc_tb, self.ost_tb);
            packet.write_interleaved(&mut self.octx)?;
        }
        Ok(())
    }

    /// Queues audio for the frame just written (no-op without an audio track).
    pub fn write_audio(&mut self, left: &[f32], right: &[f32]) -> Result<()> {
        let Some(a) = self.audio.as_mut() else {
            return Ok(());
        };
        a.left.extend_from_slice(left);
        a.right.extend_from_slice(right);
        while a.left.len() >= a.frame_size {
            encode_audio_chunk(a, &mut self.octx, a.frame_size)?;
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        self.encoder.send_eof()?;
        self.drain()?;
        if let Some(a) = self.audio.as_mut() {
            end_audio(a, &mut self.octx)?;
        }
        self.octx.write_trailer().context("finalising MP4")?;
        Ok(())
    }
}

/// A voice on its own: one channel of AAC in an `.m4a` file.
pub struct VoiceWriter {
    audio: AudioOut,
    octx: ff::format::context::Output,
}

impl VoiceWriter {
    pub fn create(path: &Path) -> Result<Self> {
        let mut octx =
            ff::format::output(path).with_context(|| format!("creating {}", path.display()))?;
        let mut audio = add_audio(&mut octx, true, ff::ChannelLayout::MONO)?;
        let mut mux = Dictionary::new();
        // On the disk second by second, so that a crash leaves what was said
        // up to then. Made an ordinary file at the end. The late `moov` knows
        // where the sound begins: without it everything is heard 21 ms late.
        mux.set("movflags", "+hybrid_fragmented+delay_moov");
        mux.set("frag_duration", "1000000");
        mux.set("flush_packets", "1");
        octx.write_header_with(mux)
            .with_context(|| format!("writing {}", path.display()))?;
        audio.ost_tb = octx
            .stream(audio.stream_index)
            .map_or(audio.enc_tb, |s| s.time_base());
        Ok(Self { audio, octx })
    }

    pub fn write(&mut self, sound: &[f32]) -> Result<()> {
        let a = &mut self.audio;
        a.left.extend_from_slice(sound);
        while a.left.len() >= a.frame_size {
            encode_audio_chunk(a, &mut self.octx, a.frame_size)?;
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        end_audio(&mut self.audio, &mut self.octx)?;
        self.octx.write_trailer().context("finalising the sound")?;
        Ok(())
    }
}

fn add_audio(
    octx: &mut ff::format::context::Output,
    global_header: bool,
    layout: ff::ChannelLayout,
) -> Result<AudioOut> {
    use ff::format::Sample;
    use ff::format::sample::Type;
    let rate = super::audio::RATE;
    let codec = ff::encoder::find(ff::codec::Id::AAC)
        .ok_or_else(|| anyhow!("no AAC encoder in this FFmpeg build"))?;
    let mut enc = ff::codec::context::Context::new_with_codec(codec)
        .encoder()
        .audio()?;
    let enc_tb = Rational::new(1, rate as i32);
    enc.set_rate(rate as i32);
    enc.set_channel_layout(layout);
    enc.set_format(Sample::F32(Type::Planar));
    enc.set_bit_rate(if layout.channels() == 1 {
        96_000
    } else {
        160_000
    });
    enc.set_time_base(enc_tb);
    if global_header {
        enc.set_flags(ff::codec::Flags::GLOBAL_HEADER);
    }
    let encoder = enc.open_as(codec).context("opening AAC encoder")?;
    let frame_size = (encoder.frame_size() as usize).max(1024);
    let stream_index = {
        let mut ost = octx.add_stream(codec)?;
        ost.set_parameters(&encoder);
        ost.set_time_base(enc_tb);
        ost.index()
    };
    Ok(AudioOut {
        encoder,
        layout,
        stream_index,
        enc_tb,
        ost_tb: enc_tb,
        frame_size,
        left: Vec::new(),
        right: Vec::new(),
        next_pts: 0,
    })
}

/// Encodes what is left.
fn end_audio(a: &mut AudioOut, octx: &mut ff::format::context::Output) -> Result<()> {
    if !a.left.is_empty() {
        let n = a.left.len();
        encode_audio_chunk(a, octx, n)?;
    }
    a.encoder.send_eof()?;
    drain_audio(a, octx)
}

/// Encodes the first `n` queued samples as one AAC frame (zero-padded to the
/// encoder's frame size).
fn encode_audio_chunk(
    a: &mut AudioOut,
    octx: &mut ff::format::context::Output,
    n: usize,
) -> Result<()> {
    use ff::format::Sample;
    use ff::format::sample::Type;
    let mut frame = ff::frame::Audio::new(Sample::F32(Type::Planar), a.frame_size, a.layout);
    frame.set_rate(super::audio::RATE);
    let channels = a.layout.channels() as usize;
    for (ch, src) in [&a.left, &a.right].into_iter().take(channels).enumerate() {
        let dst = frame.data_mut(ch);
        for (k, chunk) in dst
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .take(a.frame_size)
            .enumerate()
        {
            let s = if k < n { src[k] } else { 0.0 };
            chunk.copy_from_slice(&s.to_ne_bytes());
        }
    }
    a.left.drain(..n);
    a.right.drain(..n.min(a.right.len()));
    frame.set_pts(Some(a.next_pts));
    a.next_pts += a.frame_size as i64;
    a.encoder.send_frame(&frame)?;
    drain_audio(a, octx)
}

fn drain_audio(a: &mut AudioOut, octx: &mut ff::format::context::Output) -> Result<()> {
    let mut packet = Packet::empty();
    while a.encoder.receive_packet(&mut packet).is_ok() {
        packet.set_stream(a.stream_index);
        packet.rescale_ts(a.enc_tb, a.ost_tb);
        packet.write_interleaved(octx)?;
    }
    Ok(())
}
