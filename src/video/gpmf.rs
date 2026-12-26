//! GoPro telemetry (GPMF): GPS speed and accelerometer samples from the
//! `gpmd` data track that GoPro cameras write into their MP4s.
//!
//! The track holds one KLV payload per second or so: 4-character key, type
//! byte, element size, repeat count (big-endian), data padded to 4 bytes,
//! with type 0 meaning "nested KLV". `SCAL` divides the values of the
//! stream that follows it, and `TYPE` lists the types of the numbers in a
//! sample whose own type is `?` ("mixed"). Only original camera files carry the track;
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
    /// `None` where the camera did not know its position.
    pub gps_speed: Vec<Option<f64>>,
    pub accel: Vec<[f32; 3]>,
}

/// Parses one GPMF payload.
pub fn parse_payload(data: &[u8]) -> Payload {
    let mut found = Found::default();
    walk(data, &mut Stream::default(), &mut found);
    // The HERO11 writes the same GPS readings both ways.
    let gps_speed = if found.gps9.is_empty() {
        found.gps5
    } else {
        found.gps9
    };
    Payload {
        gps_speed,
        accel: found.accel,
    }
}

/// What [`walk`] collects.
#[derive(Default)]
struct Found {
    /// Speeds as cameras up to the HERO11 write them …
    gps5: Vec<Option<f64>>,
    /// … and as the HERO11 and the HERO13 do. (The HERO12 has no GPS.)
    gps9: Vec<Option<f64>>,
    accel: Vec<[f32; 3]>,
}

/// What a stream says about the samples that follow.
#[derive(Default)]
struct Stream {
    /// `SCAL`: one number to divide by for all fields, or one for each.
    scale: Vec<f64>,
    /// `TYPE`: the type of each field.
    types: Vec<u8>,
}

impl Stream {
    /// The samples of `klv`, each as its fields in their own units.
    fn samples(&self, klv: &Klv<'_>) -> Vec<Vec<f64>> {
        let one = [klv.kind];
        let types = if klv.kind == b'?' {
            &self.types[..]
        } else {
            &one[..]
        };
        let scale = |i: usize| {
            let s = self.scale.get(i).or(self.scale.first()).copied();
            s.filter(|s| *s != 0.0).unwrap_or(1.0)
        };
        (klv.data.chunks_exact(klv.size))
            .filter_map(|sample| numbers(sample, types))
            .map(|raw| raw.iter().enumerate().map(|(i, v)| v / scale(i)).collect())
            .collect()
    }
}

pub struct Klv<'a> {
    pub key: [u8; 4],
    pub kind: u8,
    size: usize,
    pub data: &'a [u8],
}

/// Splits `data` into KLV entries (stops at the first malformed one).
pub fn entries(data: &[u8]) -> Vec<Klv<'_>> {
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
            data: &data[start..start + len],
        });
        at = start + padded;
    }
    out
}

/// The big-endian numbers in `data`, whose types are `types` over and over.
/// `None` if one of them is not a number or `data` ends in the middle of one.
fn numbers(data: &[u8], types: &[u8]) -> Option<Vec<f64>> {
    let mut out = Vec::new();
    let mut rest = data;
    let mut types = types.iter().cycle();
    while !rest.is_empty() {
        let kind = *types.next()?;
        let width = match kind {
            b'b' | b'B' => 1,
            b's' | b'S' => 2,
            b'l' | b'L' | b'f' => 4,
            b'd' | b'j' | b'J' => 8,
            _ => return None,
        };
        let (c, after) = rest.split_at_checked(width)?;
        rest = after;
        out.push(match kind {
            b'b' => f64::from(c[0] as i8),
            b'B' => f64::from(c[0]),
            b's' => f64::from(i16::from_be_bytes([c[0], c[1]])),
            b'S' => f64::from(u16::from_be_bytes([c[0], c[1]])),
            b'l' => f64::from(i32::from_be_bytes([c[0], c[1], c[2], c[3]])),
            b'L' => f64::from(u32::from_be_bytes([c[0], c[1], c[2], c[3]])),
            b'f' => f64::from(f32::from_be_bytes([c[0], c[1], c[2], c[3]])),
            b'd' => f64::from_be_bytes(c.try_into().ok()?),
            b'j' => i64::from_be_bytes(c.try_into().ok()?) as f64,
            _ => u64::from_be_bytes(c.try_into().ok()?) as f64,
        });
    }
    Some(out)
}

/// Walks nested KLV; `stream` is what the stream said so far.
fn walk(data: &[u8], stream: &mut Stream, out: &mut Found) {
    for klv in entries(data) {
        if klv.kind == 0 {
            walk(klv.data, &mut Stream::default(), out);
            continue;
        }
        if klv.size == 0 {
            continue;
        }
        match &klv.key {
            b"SCAL" => stream.scale = numbers(klv.data, &[klv.kind]).unwrap_or_default(),
            b"TYPE" => stream.types = klv.data.to_vec(),
            // Latitude, longitude, height, speed over the ground, speed in space.
            b"GPS5" => {
                let samples = stream.samples(&klv);
                out.gps5.extend(samples.iter().map(|s| s.get(3).copied()));
            }
            // The same and days, seconds, precision, and whether it knew its
            // position: 0 (no), 2 or 3 (also the height).
            b"GPS9" => {
                let samples = stream.samples(&klv);
                let known = |s: &Vec<f64>| s.get(8).is_none_or(|fix| *fix >= 2.0);
                let speed = |s: &Vec<f64>| s.get(3).copied().filter(|_| known(s));
                out.gps9.extend(samples.iter().map(speed));
            }
            b"ACCL" => {
                let samples = stream.samples(&klv);
                let axes = |s: &Vec<f64>| Some([*s.first()?, *s.get(1)?, *s.get(2)?]);
                let axes = samples.iter().filter_map(axes);
                out.accel.extend(axes.map(|a| a.map(|v| v as f32)));
            }
            _ => {}
        }
    }
}

/// The payloads, each with its time and duration in seconds, as one recording.
/// Samples are spread evenly over their payload's duration (about 1 s).
fn timed(payloads: Vec<(f64, f64, Payload)>) -> Telemetry {
    let mut telemetry = Telemetry::default();
    for (t, duration, p) in payloads {
        let duration = if duration > 0.0 { duration } else { 1.0 };
        let spread = |n: usize, i: usize| t + duration * i as f64 / n.max(1) as f64;
        let n = p.gps_speed.len();
        let speeds = p.gps_speed.into_iter().enumerate();
        (telemetry.gps_speed).extend(speeds.filter_map(|(i, v)| Some((spread(n, i), v?))));
        let n = p.accel.len();
        let accel = p.accel.into_iter().enumerate();
        (telemetry.accel).extend(accel.map(|(i, v)| (spread(n, i), v)));
    }
    telemetry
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
    Ok(Some(timed(payloads)))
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
        assert_eq!(p.gps_speed, vec![Some(4.25), Some(4.5)]);
        assert_eq!(p.accel, vec![[1.0, 0.0, -2.0], [0.5, 1.0, 0.0]]);
    }

    /// A stream of the newer GPS data, with `(speed, fix)` in mm/s for each
    /// sample, as the HERO13 writes it.
    fn gps9(samples: &[(i32, u16)]) -> Vec<u8> {
        let scal: Vec<u8> = [10_000_000i32, 10_000_000, 1000, 1000, 100, 1, 1000, 100, 1]
            .iter()
            .flat_map(|v| v.to_be_bytes())
            .collect();
        let mut data = Vec::new();
        for &(speed, fix) in samples {
            for v in [515_000_000, -1_000_000, 50_000, speed, 0, 9_000, 43_200_000] {
                data.extend(v.to_be_bytes());
            }
            for v in [150, fix] {
                data.extend(v.to_be_bytes());
            }
        }
        let mut strm = klv(b"TYPE", b'c', 1, 9, b"lllllllSS");
        strm.extend(klv(b"SCAL", b'l', 4, 9, &scal));
        let repeat = u16::try_from(samples.len()).expect("few");
        strm.extend(klv(b"GPS9", b'?', 32, repeat, &data));
        strm
    }

    fn nested(key: &[u8; 4], body: &[u8]) -> Vec<u8> {
        klv(key, 0, 1, u16::try_from(body.len()).expect("len"), body)
    }

    #[test]
    fn reads_the_speed_of_newer_cameras() {
        let p = parse_payload(&nested(b"STRM", &gps9(&[(4_250, 3), (0, 0), (4_500, 2)])));
        // The one in the middle did not know where it was.
        assert_eq!(p.gps_speed, vec![Some(4.25), None, Some(4.5)]);
        // The others keep their times.
        let t = timed(vec![(10.0, 0.9, p)]);
        assert_eq!(t.gps_speed.len(), 2);
        assert!((t.gps_speed[0].0 - 10.0).abs() < 1e-9);
        assert!((t.gps_speed[1].0 - 10.6).abs() < 1e-9);
    }

    #[test]
    fn a_speed_written_both_ways_counts_once() {
        let mut old = klv(b"SCAL", b'l', 4, 1, &1000i32.to_be_bytes());
        let row: Vec<u8> = [0i32, 0, 0, 4_000, 0]
            .iter()
            .flat_map(|v| v.to_be_bytes())
            .collect();
        old.extend(klv(b"GPS5", b'l', 20, 1, &row));
        let mut both = nested(b"STRM", &old);
        both.extend(nested(b"STRM", &gps9(&[(4_100, 3)])));
        assert_eq!(parse_payload(&both).gps_speed, vec![Some(4.1)]);
    }

    #[test]
    fn mixed_data_without_its_types_is_ignored() {
        let stream = gps9(&[(4_250, 3)]);
        let without_types = &stream[klv(b"TYPE", b'c', 1, 9, b"lllllllSS").len()..];
        assert_eq!(parse_payload(without_types), Payload::default());
    }

    #[test]
    fn malformed_data_is_ignored() {
        assert_eq!(parse_payload(&[1, 2, 3]), Payload::default());
        assert_eq!(parse_payload(b"GPS5l\\x14\\xff\\xff"), Payload::default());
    }
}
