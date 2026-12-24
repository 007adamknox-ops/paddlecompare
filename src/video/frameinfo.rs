//! Per-frame encode info for compression inspection: frame type (I/P/B)
//! and compressed size, read from the packets without decoding.
//!
//! H.264 slice types come from the first slice header in each packet
//! (length-prefixed NAL units as stored in MP4). Other codecs only report
//! key frames, shown as I, and everything else as P.

/// Frame type as stored by the encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    I,
    P,
    B,
}

impl FrameKind {
    pub fn letter(self) -> char {
        match self {
            Self::I => 'I',
            Self::P => 'P',
            Self::B => 'B',
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameInfo {
    pub kind: FrameKind,
    pub bytes: u32,
}

/// Encode info for every frame of a file, in display order (by frame
/// number), plus the average bit rate in bits per second.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EncodeInfo {
    pub frames: Vec<FrameInfo>,
    pub codec: String,
}

impl EncodeInfo {
    /// Mean bits per second over the file at `fps`.
    pub fn bitrate(&self, fps: f64) -> f64 {
        if self.frames.is_empty() {
            return 0.0;
        }
        self.frames
            .iter()
            .map(|f| f64::from(f.bytes) * 8.0)
            .sum::<f64>()
            / self.frames.len() as f64
            * fps
    }

    /// Mean distance between I frames, in frames.
    pub fn gop(&self) -> Option<f64> {
        let keys: Vec<usize> = self
            .frames
            .iter()
            .enumerate()
            .filter(|(_, f)| f.kind == FrameKind::I)
            .map(|(i, _)| i)
            .collect();
        (keys.len() >= 2).then(|| (keys[keys.len() - 1] - keys[0]) as f64 / (keys.len() - 1) as f64)
    }
}

/// Reads an unsigned Exp-Golomb number at bit `pos`.
fn read_ue(data: &[u8], pos: &mut usize) -> Option<u32> {
    let bit =
        |p: usize| -> Option<u32> { data.get(p / 8).map(|b| u32::from((b >> (7 - p % 8)) & 1)) };
    let mut zeros = 0;
    while bit(*pos)? == 0 {
        zeros += 1;
        *pos += 1;
        if zeros > 31 {
            return None;
        }
    }
    *pos += 1;
    let mut value = 0u32;
    for _ in 0..zeros {
        value = (value << 1) | bit(*pos)?;
        *pos += 1;
    }
    Some((1u32 << zeros) - 1 + value)
}

/// Slice type of the first coded slice in an H.264 packet made of 4-byte
/// length-prefixed NAL units.
pub fn h264_kind(packet: &[u8]) -> Option<FrameKind> {
    let mut at = 0;
    while at + 5 <= packet.len() {
        let len = u32::from_be_bytes([packet[at], packet[at + 1], packet[at + 2], packet[at + 3]])
            as usize;
        let nal = packet.get(at + 4..at + 4 + len)?;
        let nal_type = nal.first()? & 0x1f;
        if nal_type == 5 {
            return Some(FrameKind::I);
        }
        if nal_type == 1 {
            // Header byte, then first_mb_in_slice and slice_type (ue(v)).
            // Emulation-prevention bytes cannot occur this early.
            let mut pos = 8;
            read_ue(nal, &mut pos)?;
            return Some(match read_ue(nal, &mut pos)? % 5 {
                0 | 3 => FrameKind::P,
                1 => FrameKind::B,
                _ => FrameKind::I,
            });
        }
        at += 4 + len;
    }
    None
}

/// Scans every video packet of `path`.
#[cfg(feature = "ffmpeg")]
pub fn scan(path: &std::path::Path) -> anyhow::Result<EncodeInfo> {
    use ffmpeg_next as ff;
    let mut ictx = ff::format::input(path)?;
    let stream = ictx
        .streams()
        .best(ff::media::Type::Video)
        .ok_or_else(|| anyhow::anyhow!("no video stream"))?;
    let index = stream.index();
    let codec_id = stream.parameters().id();
    let is_h264 = codec_id == ff::codec::Id::H264;
    let tb = f64::from(stream.time_base());
    let rate = f64::from(stream.avg_frame_rate());
    let start = stream.start_time();
    let start = if start == ff::ffi::AV_NOPTS_VALUE {
        0
    } else {
        start
    };
    let mut by_frame: Vec<(i64, FrameInfo)> = Vec::new();
    for (s, packet) in ictx.packets() {
        if s.index() != index {
            continue;
        }
        let Some(data) = packet.data() else { continue };
        let kind = if is_h264 { h264_kind(data) } else { None }.unwrap_or(if packet.is_key() {
            FrameKind::I
        } else {
            FrameKind::P
        });
        let pts = packet.pts().or(packet.dts()).unwrap_or(0);
        let frame = if rate > 0.0 {
            ((pts - start) as f64 * tb * rate).round() as i64
        } else {
            by_frame.len() as i64
        };
        by_frame.push((
            frame,
            FrameInfo {
                kind,
                bytes: u32::try_from(data.len()).unwrap_or(u32::MAX),
            },
        ));
    }
    by_frame.sort_by_key(|(f, _)| *f);
    Ok(EncodeInfo {
        frames: by_frame.into_iter().map(|(_, i)| i).collect(),
        codec: format!("{codec_id:?}").to_lowercase(),
    })
}

#[cfg(not(feature = "ffmpeg"))]
pub fn scan(_path: &std::path::Path) -> anyhow::Result<EncodeInfo> {
    anyhow::bail!("built without FFmpeg")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes `values` as Exp-Golomb after an 8-bit NAL header.
    fn slice_nal(header: u8, values: &[u32]) -> Vec<u8> {
        let mut bits: Vec<u8> = (0..8).rev().map(|i| (header >> i) & 1).collect();
        for &v in values {
            let code = v + 1;
            let width = 32 - code.leading_zeros();
            bits.extend(std::iter::repeat_n(0, width as usize - 1));
            bits.extend((0..width).rev().map(|i| ((code >> i) & 1) as u8));
        }
        bits.push(1); // stop bit
        while !bits.len().is_multiple_of(8) {
            bits.push(0);
        }
        let nal: Vec<u8> = bits
            .chunks(8)
            .map(|c| c.iter().fold(0, |a, b| (a << 1) | b))
            .collect();
        let mut out = u32::try_from(nal.len())
            .expect("len")
            .to_be_bytes()
            .to_vec();
        out.extend(nal);
        out
    }

    #[test]
    fn reads_h264_slice_types() {
        // first_mb_in_slice 0, then slice type 0 P / 1 B / 7 I (all slices).
        assert_eq!(h264_kind(&slice_nal(0x41, &[0, 0])), Some(FrameKind::P));
        assert_eq!(h264_kind(&slice_nal(0x01, &[0, 6])), Some(FrameKind::B));
        assert_eq!(h264_kind(&slice_nal(0x41, &[3, 7])), Some(FrameKind::I));
        assert_eq!(h264_kind(&slice_nal(0x65, &[0, 7])), Some(FrameKind::I));
        // SEI (type 6) first, then a B slice.
        let mut p = slice_nal(0x06, &[5]);
        p.extend(slice_nal(0x01, &[0, 1]));
        assert_eq!(h264_kind(&p), Some(FrameKind::B));
        assert_eq!(h264_kind(&[0, 0, 0, 9, 1]), None);
    }

    #[test]
    fn bitrate_and_gop() {
        let f = |kind, bytes| FrameInfo { kind, bytes };
        let info = EncodeInfo {
            frames: vec![
                f(FrameKind::I, 1000),
                f(FrameKind::P, 250),
                f(FrameKind::B, 125),
                f(FrameKind::I, 1000),
                f(FrameKind::P, 125),
            ],
            codec: "h264".into(),
        };
        assert_eq!(info.gop(), Some(3.0));
        assert!((info.bitrate(25.0) - 2500.0 * 8.0 / 5.0 * 25.0).abs() < 1e-9);
    }
}
