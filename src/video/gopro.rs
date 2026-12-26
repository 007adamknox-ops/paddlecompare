//! What a GoPro says about itself in its files: which camera it is and how wide
//! its lens saw. It is in the box `moov/udta/GPMF`, in the form [`gpmf`]
//! describes. Copies that were edited or re-saved usually lose it.
//!
//! [`gpmf`]: super::gpmf

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use super::gpmf::entries;
use crate::model::Lens;

/// Boxes bigger than this are not what is looked for.
const MOST: u64 = 1 << 20;

/// How a video was filmed.
#[derive(Debug, Clone, PartialEq)]
pub struct Filmed {
    /// Such as "HERO8 Black".
    pub camera: String,
    pub lens: Lens,
    /// The camera already made straight lines straight ("Linear").
    pub straight: bool,
    /// The camera also stretched the sides ("SuperView", "HyperView"), which
    /// stays.
    pub stretched: bool,
}

/// What the camera wrote into `path`, if it is a GoPro's own file.
pub fn filmed(path: &Path) -> Option<Filmed> {
    let mut file = File::open(path).ok()?;
    let end = file.seek(SeekFrom::End(0)).ok()?;
    let moov = find(&mut file, 0..end, *b"moov").ok()??;
    let udta = find(&mut file, moov, *b"udta").ok()??;
    let facts = find(&mut file, udta, *b"GPMF").ok()??;
    let len = facts.end - facts.start;
    if len > MOST {
        return None;
    }
    let mut data = vec![0; len as usize];
    file.seek(SeekFrom::Start(facts.start)).ok()?;
    file.read_exact(&mut data).ok()?;
    parse(&data)
}

/// Where the contents of the first box `name` between `within` are.
fn find(
    file: &mut (impl Read + Seek),
    within: std::ops::Range<u64>,
    name: [u8; 4],
) -> io::Result<Option<std::ops::Range<u64>>> {
    let mut at = within.start;
    while at + 8 <= within.end {
        file.seek(SeekFrom::Start(at))?;
        let mut head = [0; 8];
        file.read_exact(&mut head)?;
        let mut size = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
        let mut start = at + 8;
        if size == 1 {
            // Too big for four bytes, as the pictures of long videos are.
            let mut long = [0; 8];
            file.read_exact(&mut long)?;
            size = u64::from_be_bytes(long);
            start += 8;
        } else if size == 0 {
            size = within.end - at;
        }
        let Some(end) = at.checked_add(size).filter(|e| *e >= start) else {
            break;
        };
        if head[4..] == name {
            return Ok(Some(start..end.min(within.end)));
        }
        at = end;
    }
    Ok(None)
}

fn parse(data: &[u8]) -> Option<Filmed> {
    let mut camera = String::new();
    let (mut angle, mut view, mut flat) = (None, b'W', true);
    for device in entries(data).iter().filter(|d| d.key == *b"DEVC") {
        for fact in entries(device.data) {
            let text = || String::from_utf8_lossy(fact.data);
            match &fact.key {
                b"MINF" => camera = text().trim_matches(['\0', ' ']).to_owned(),
                b"VFOV" => view = *fact.data.first()?,
                // Not a picture through one lens, but the whole way round.
                b"PRJT" => flat = fact.data == b"GPRO",
                b"ZFOV" if fact.kind == b'f' => {
                    angle = fact.data.first_chunk().map(|b| f32::from_be_bytes(*b));
                }
                _ => {}
            }
        }
    }
    let angle = f64::from(angle.filter(|a| (20.0..180.0).contains(a))?);
    (flat && !camera.is_empty()).then(|| Filmed {
        camera,
        lens: Lens::new(angle),
        // A narrow part of the picture hardly has a bend.
        straight: view == b'L' || angle < f64::from(Lens::NARROWEST),
        stretched: matches!(view, b'S' | b'H' | b'X'),
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn fact(key: &[u8; 4], kind: u8, size: u8, data: &[u8]) -> Vec<u8> {
        let repeat = (data.len() / usize::from(size.max(1))) as u16;
        let mut v = [&key[..], &[kind, size], &repeat.to_be_bytes(), data].concat();
        v.resize(v.len().next_multiple_of(4), 0);
        v
    }

    fn boxed(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let size = (body.len() + 8) as u32;
        [&size.to_be_bytes(), &name[..], body].concat()
    }

    /// The end of a file as a HERO8 writes it, to put after any MP4's own.
    fn facts(view: u8, angle: f32, projection: &[u8; 4]) -> Vec<u8> {
        let list = [
            fact(b"DVNM", b'c', 1, b"Global Settings"),
            fact(b"MINF", b'c', 1, b"HERO8 Black         "),
            fact(b"VFOV", b'c', 1, &[view]),
            fact(b"ZFOV", b'f', 4, &angle.to_be_bytes()),
            fact(b"PRJT", b'F', 4, projection),
        ]
        .concat();
        fact(b"DEVC", 0, 1, &list)
    }

    /// Makes the MP4 `path` say that a HERO8 filmed it. For the tests of the
    /// window, which only run on Linux.
    #[cfg(all(feature = "ffmpeg", target_os = "linux"))]
    pub fn claim(path: &Path, view: u8, angle: f32) {
        let mut data = std::fs::read(path).expect("video");
        let mut file = io::Cursor::new(&data);
        let moov = find(&mut file, 0..data.len() as u64, *b"moov")
            .expect("read")
            .expect("moov");
        // Only one with nothing behind it can grow.
        assert_eq!(moov.end, data.len() as u64);
        let more = boxed(b"udta", &boxed(b"GPMF", &facts(view, angle, b"GPRO")));
        let size = (moov.end - moov.start + 8) as u32 + more.len() as u32;
        let head = moov.start as usize - 8;
        data[head..head + 4].copy_from_slice(&size.to_be_bytes());
        // Another list of the same kind would be found first.
        if let Some(i) = data[head..].windows(4).position(|w| w == b"udta") {
            data[head + i..head + i + 4].copy_from_slice(b"free");
        }
        data.extend(more);
        std::fs::write(path, data).expect("video");
    }

    #[test]
    fn a_camera_file_says_what_filmed_it() {
        let f = parse(&facts(b'W', 123.155_76, b"GPRO")).expect("facts");
        assert_eq!((f.camera.as_str(), f.lens.degrees()), ("HERO8 Black", 123));
        assert!(!f.straight && !f.stretched);
        assert!(parse(&facts(b'L', 90.0, b"GPRO")).expect("facts").straight);
        assert!(
            parse(&facts(b'S', 140.0, b"GPRO"))
                .expect("facts")
                .stretched
        );
        assert_eq!(parse(&facts(b'W', 123.0, b"EACO")), None, "all around");
        assert_eq!(parse(&facts(b'W', f32::NAN, b"GPRO")), None);
        assert_eq!(parse(b"nothing of the kind"), None);
    }

    #[test]
    fn the_facts_are_found_behind_a_long_video() {
        let inner = boxed(b"GPMF", &facts(b'W', 137.4, b"GPRO"));
        let udta = boxed(b"udta", &[boxed(b"FIRM", b"HD8"), inner].concat());
        let moov = boxed(b"moov", &[boxed(b"mvhd", &[0; 20]), udta].concat());
        // The pictures' size is written the long way.
        let pictures = [
            &1u32.to_be_bytes(),
            &b"mdat"[..],
            &116u64.to_be_bytes(),
            &[7; 100],
        ]
        .concat();
        let file = std::env::temp_dir().join(format!("rvc-gopro-{}.mp4", std::process::id()));
        let whole = [boxed(b"ftyp", b"mp41"), pictures, moov].concat();
        std::fs::write(&file, &whole).expect("write");
        assert_eq!(filmed(&file).expect("found").lens.degrees(), 137);
        // Cut off, as after a copy that was stopped.
        std::fs::write(&file, &whole[..whole.len() - 30]).expect("write");
        assert_eq!(filmed(&file), None);
        let _ = std::fs::remove_file(&file);
        assert_eq!(filmed(&file), None);
    }
}
