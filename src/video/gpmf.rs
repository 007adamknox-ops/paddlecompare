//! GoPro telemetry (GPMF): GPS speed and accelerometer samples from the
//! `gpmd` data track that GoPro cameras write into their MP4s.
//!
//! The track holds one KLV payload per second or so: 4-character key, type
//! byte, element size, repeat count (big-endian), data padded to 4 bytes,
//! with type 0 meaning "nested KLV". `SCAL` divides the values of the
//! stream that follows it. Only original camera files carry the track;
//! copies re-saved by phones or cloud services usually lose it.

/// Telemetry found in one file, timed in seconds from the start of the file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Telemetry {
    /// Ground speed from GPS, m/s.
    pub gps_speed: Vec<(f64, f64)>,
    /// Accelerometer, m/s², in the camera's axis order.
    pub accel: Vec<(f64, [f32; 3])>,
}

impl Telemetry {
    pub fn is_empty(&self) -> bool {
        self.gps_speed.is_empty() && self.accel.is_empty()
    }
}

/// Samples of one payload: GPS speeds and accelerations, untimed, in order.
#[derive(Debug, Default, PartialEq)]
pub struct Payload {
    pub gps_speed: Vec<f64>,
    pub accel: Vec<[f32; 3]>,
}

/// Parses one GPMF payload.
pub fn parse_payload(data: &[u8]) -> Payload {
    let mut out = Payload::default();
    walk(data, &mut Vec::new(), &mut out);
    out
}

struct Klv<'a> {
    key: [u8; 4],
    kind: u8,
    size: usize,
    repeat: usize,
    data: &'a [u8],
}

/// Splits `data` into KLV entries (stops at the first malformed one).
fn entries(data: &[u8]) -> Vec<Klv<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 8 <= data.len() {
        let key = [data[at], data[at + 1], data[at + 2], data[at + 3]];
        let kind = data[at + 4];
        let size = usize::from(data[at + 5]);
        let repeat = usize::from(u16::from_be_bytes([data[at + 6], data[at + 7]]));
        let len = size * repeat;
        let padded = len.div_ceil(4) * 4;
        let start = at + 8;
        if start + len > data.len() {
            break;
        }
        out.push(Klv {
            key,
            kind,
            size,
            repeat,
            data: &data[start..start + len],
        });
        at = start + padded;
    }
    out
}

/// Big-endian numbers of a KLV entry as f64, by type character.
fn numbers(klv: &Klv<'_>) -> Vec<f64> {
    let width = match klv.kind {
        b'b' | b'B' => 1,
        b's' | b'S' => 2,
        b'l' | b'L' | b'f' => 4,
        b'd' | b'j' | b'J' => 8,
        _ => return Vec::new(),
    };
    klv.data
        .chunks_exact(width)
        .map(|c| match klv.kind {
            b'b' => f64::from(c[0] as i8),
            b'B' => f64::from(c[0]),
            b's' => f64::from(i16::from_be_bytes([c[0], c[1]])),
            b'S' => f64::from(u16::from_be_bytes([c[0], c[1]])),
            b'l' => f64::from(i32::from_be_bytes([c[0], c[1], c[2], c[3]])),
            b'L' => f64::from(u32::from_be_bytes([c[0], c[1], c[2], c[3]])),
            b'f' => f64::from(f32::from_be_bytes([c[0], c[1], c[2], c[3]])),
            b'd' => f64::from_be_bytes(c.try_into().unwrap_or([0; 8])),
            b'j' => i64::from_be_bytes(c.try_into().unwrap_or([0; 8])) as f64,
            _ => u64::from_be_bytes(c.try_into().unwrap_or([0; 8])) as f64,
        })
        .collect()
}

/// Walks nested KLV; `scal` holds the stream's current scale factors.
fn walk(data: &[u8], scal: &mut Vec<f64>, out: &mut Payload) {
    for klv in entries(data) {
        if klv.kind == 0 {
            // A new nested stream starts without a scale.
            let mut inner = Vec::new();
            walk(klv.data, &mut inner, out);
            continue;
        }
        let per_sample = if klv.size > 0 { klv.size } else { continue };
        match &klv.key {
            b"SCAL" => *scal = numbers(&klv),
            b"GPS5" | b"GPS9" => {
                let values = numbers(&klv);
                let fields = values.len() / klv.repeat.max(1);
                for row in values.chunks_exact(fields.max(1)) {
                    // Field 3 is the 2-D ground speed.
                    if let Some(&raw) = row.get(3) {
                        let scale = scal
                            .get(3)
                            .or(scal.first())
                            .copied()
                            .filter(|s| *s != 0.0)
                            .unwrap_or(1.0);
                        out.gps_speed.push(raw / scale);
                    }
                }
            }
            b"ACCL" => {
                let values = numbers(&klv);
                let fields = values.len() / klv.repeat.max(1);
                if fields >= 3 {
                    for row in values.chunks_exact(fields) {
                        let s = |i: usize| {
                            scal.get(i)
                                .or(scal.first())
                                .copied()
                                .filter(|s| *s != 0.0)
                                .unwrap_or(1.0)
                        };
                        out.accel.push([
                            (row[0] / s(0)) as f32,
                            (row[1] / s(1)) as f32,
                            (row[2] / s(2)) as f32,
                        ]);
                    }
                }
            }
            _ => {}
        }
        let _ = per_sample;
    }
}

/// Reads every telemetry payload in `path`. `Ok(None)` when the file has no
/// GoPro data track.
#[cfg(feature = "ffmpeg")]
pub fn read(path: &std::path::Path) -> anyhow::Result<Option<Telemetry>> {
    use ffmpeg_next as ff;
    let mut ictx = ff::format::input(path)?;
    let stream = ictx.streams().find(|s| {
        let tag = unsafe { (*s.parameters().as_ptr()).codec_tag };
        tag.to_le_bytes() == *b"gpmd"
    });
    let Some(stream) = stream else {
        return Ok(None);
    };
    let index = stream.index();
    let tb = f64::from(stream.time_base());
    let mut telemetry = Telemetry::default();
    let mut payloads: Vec<(f64, f64, Payload)> = Vec::new();
    for (s, packet) in ictx.packets() {
        if s.index() != index {
            continue;
        }
        let (Some(data), Some(pts)) = (packet.data(), packet.pts()) else {
            continue;
        };
        let t = pts as f64 * tb;
        let duration = (packet.duration() as f64 * tb).max(0.0);
        payloads.push((t, duration, parse_payload(data)));
    }
    for (t, duration, p) in payloads {
        // Samples spread evenly over the payload's duration (about 1 s).
        let duration = if duration > 0.0 { duration } else { 1.0 };
        let spread = |n: usize, i: usize| t + duration * i as f64 / n.max(1) as f64;
        let n = p.gps_speed.len();
        telemetry.gps_speed.extend(
            p.gps_speed
                .into_iter()
                .enumerate()
                .map(|(i, v)| (spread(n, i), v)),
        );
        let n = p.accel.len();
        telemetry.accel.extend(
            p.accel
                .into_iter()
                .enumerate()
                .map(|(i, v)| (spread(n, i), v)),
        );
    }
    Ok(Some(telemetry))
}

#[cfg(not(feature = "ffmpeg"))]
pub fn read(_path: &std::path::Path) -> anyhow::Result<Option<Telemetry>> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn klv(key: &[u8; 4], kind: u8, size: u8, repeat: u16, data: &[u8]) -> Vec<u8> {
        let mut v = key.to_vec();
        v.push(kind);
        v.push(size);
        v.extend_from_slice(&repeat.to_be_bytes());
        v.extend_from_slice(data);
        while !v.len().is_multiple_of(4) {
            v.push(0);
        }
        v
    }

    #[test]
    fn reads_scaled_gps_speed_and_accelerometer() {
        // GPS5: lat, lon, alt, speed2d, speed3d with scales 1e7,1e7,1000,1000,100.
        let scal: Vec<u8> = [10_000_000i32, 10_000_000, 1000, 1000, 100]
            .iter()
            .flat_map(|v| v.to_be_bytes())
            .collect();
        let row = |speed: i32| -> Vec<u8> {
            [515_000_000i32, -1_000_000, 50_000, speed, 0]
                .iter()
                .flat_map(|v| v.to_be_bytes())
                .collect()
        };
        let mut gps = row(4_250);
        gps.extend(row(4_500));
        let mut strm = klv(b"SCAL", b'l', 4, 5, &scal);
        strm.extend(klv(b"GPS5", b'l', 20, 2, &gps));
        // Accelerometer stream: scale 418, two samples.
        let mut accl_data: Vec<u8> = Vec::new();
        for v in [418i16, 0, -836, 209, 418, 0] {
            accl_data.extend(v.to_be_bytes());
        }
        let mut strm2 = klv(b"SCAL", b's', 2, 1, &418i16.to_be_bytes());
        strm2.extend(klv(b"ACCL", b's', 6, 2, &accl_data));
        let mut devc_body = klv(
            b"STRM",
            0,
            1,
            u16::try_from(strm.len()).expect("len"),
            &strm,
        );
        devc_body.extend(klv(
            b"STRM",
            0,
            1,
            u16::try_from(strm2.len()).expect("len"),
            &strm2,
        ));
        let payload = klv(
            b"DEVC",
            0,
            1,
            u16::try_from(devc_body.len()).expect("len"),
            &devc_body,
        );

        let p = parse_payload(&payload);
        assert_eq!(p.gps_speed, vec![4.25, 4.5]);
        assert_eq!(p.accel, vec![[1.0, 0.0, -2.0], [0.5, 1.0, 0.0]]);
    }

    #[test]
    fn malformed_data_is_ignored() {
        assert_eq!(parse_payload(&[1, 2, 3]), Payload::default());
        assert_eq!(parse_payload(b"GPS5l\\x14\\xff\\xff"), Payload::default());
    }
}
