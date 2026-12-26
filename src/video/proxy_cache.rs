//! Saved proxy files: 1280-wide, short-GOP H.264 copies of each source in
//! `$XDG_CACHE_HOME/paddlecompare/proxies`, frame-for-frame with the original.
//! Live views with a proxy size of 1280 px or less decode these instead of
//! 4K long-GOP camera files, which makes scrubbing and seeking much faster.
//! Exports and metrics always read the originals.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

/// Proxy width; live views at or below this use the saved proxy.
pub const PROXY_WIDTH: u32 = 1280;

/// Changes whenever proxies come out differently (v2: right way up, tagged
/// colours; v3: 30 fps no longer taken for 29.97), so ones made by older
/// builds are not used.
const PREFIX: &str = "v3-";

static EPOCH: AtomicU32 = AtomicU32::new(0);

/// Bumped whenever a proxy appears, so decoder pools reopen and pick it up.
pub fn epoch() -> u32 {
    EPOCH.load(Ordering::Relaxed)
}

fn cache_dir() -> Option<PathBuf> {
    crate::dirs::cache().map(|d| d.join("proxies"))
}

/// Stable FNV-1a over the path, size and modification time, so an edited or
/// replaced source never matches a stale proxy.
fn key(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    feed(canonical.as_os_str().as_encoded_bytes());
    feed(&meta.len().to_le_bytes());
    feed(&mtime.to_le_bytes());
    Some(format!("{h:016x}"))
}

fn proxy_file(path: &Path) -> Option<PathBuf> {
    Some(cache_dir()?.join(format!("{PREFIX}{}.mp4", key(path)?)))
}

/// The finished proxy for `path`, if one has been built.
pub fn lookup(path: &Path) -> Option<PathBuf> {
    proxy_file(path).filter(|p| p.is_file())
}

/// A proxy file of this app, finished or not, from this or an older version.
fn is_ours(name: &str) -> bool {
    let name = name
        .strip_suffix(".part.mp4")
        .or_else(|| name.strip_suffix(".mp4"));
    let hash = name.map(|n| n.rsplit_once('-').map_or(n, |(_, hash)| hash));
    hash.is_some_and(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Every proxy file: path, size and when it was last used.
fn files(dir: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(is_ours))
        .filter_map(|e| {
            let meta = e.metadata().ok().filter(fs::Metadata::is_file)?;
            Some((
                e.path(),
                meta.len(),
                meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            ))
        })
        .collect()
}

/// Bytes taken by all proxy files.
pub fn usage() -> u64 {
    cache_dir().map_or(0, |d| files(&d).iter().map(|f| f.1).sum())
}

/// Tidies the proxy folder: files this version cannot use and unfinished
/// ones left by a crash go, then the longest unused until at most `limit`
/// bytes are left. The proxies of `in_use` (videos) always stay and count as
/// used now.
pub fn tidy(in_use: &[PathBuf], limit: Option<u64>) {
    if let Some(dir) = cache_dir() {
        let keep: Vec<PathBuf> = in_use.iter().filter_map(|p| lookup(p)).collect();
        for f in &keep {
            let _ = fs::File::options()
                .append(true)
                .open(f)
                .and_then(|f| f.set_modified(SystemTime::now()));
        }
        tidy_dir(&dir, &keep, limit);
    }
}

fn tidy_dir(dir: &Path, keep: &[PathBuf], limit: Option<u64>) {
    let mut left = Vec::new();
    for (path, size, used) in files(dir) {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        // One still being written (perhaps by another window) is recent.
        let idle = used.elapsed().is_ok_and(|t| t > Duration::from_secs(3600));
        let useless = if name.ends_with(".part.mp4") {
            idle
        } else {
            !name.starts_with(PREFIX)
        };
        if !useless || fs::remove_file(&path).is_err() {
            left.push((path, size, used));
        }
    }
    let Some(limit) = limit else { return };
    let mut total: u64 = left.iter().map(|f| f.1).sum();
    left.sort_by_key(|f| f.2);
    for (path, size, _) in left {
        if total <= limit {
            break;
        }
        let writing = path.to_str().is_some_and(|p| p.ends_with(".part.mp4"));
        if !writing && !keep.contains(&path) && fs::remove_file(&path).is_ok() {
            total -= size;
        }
    }
}

/// Deletes every proxy file. Returns the bytes freed.
pub fn clear() -> u64 {
    let freed = cache_dir().map_or(0, |d| {
        files(&d)
            .iter()
            .filter(|f| fs::remove_file(&f.0).is_ok())
            .map(|f| f.1)
            .sum()
    });
    // Decoders reading a deleted proxy go back to the original.
    EPOCH.fetch_add(1, Ordering::Relaxed);
    freed
}

/// Deletes every proxy file and then their folders, unless something else is
/// in there: the app is being removed.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn remove_all() {
    clear();
    if let Some(dir) = cache_dir() {
        let _ = fs::remove_dir(&dir);
        if let Some(parent) = dir.parent() {
            let _ = fs::remove_dir(parent);
        }
    }
}

/// Builds the proxy for `path` (no-op if it exists). `progress` gets 0..=1;
/// returns `Ok(false)` if cancelled. Leaves nothing half-done behind.
#[cfg(feature = "ffmpeg")]
pub fn build(path: &Path, cancel: &AtomicBool, progress: &dyn Fn(f32)) -> anyhow::Result<bool> {
    use anyhow::Context;
    let folder = cache_dir().context("no cache directory")?;
    let target = proxy_file(path).context("the video cannot be read")?;
    if target.is_file() {
        return Ok(true);
    }
    fs::create_dir_all(folder)?;
    let part = target.with_extension("part.mp4");
    let mut done = Err(anyhow::anyhow!("not tried"));
    if card_can_help(path) {
        done = write_proxy(path, &part, true, cancel, progress);
    }
    // Without a graphics card, or when it gave up halfway: the processor.
    if done.is_err() {
        done = write_proxy(path, &part, false, cancel, progress);
    }
    if !matches!(done, Ok(true)) {
        let _ = fs::remove_file(&part);
        return done;
    }
    fs::rename(&part, &target)?;
    EPOCH.fetch_add(1, Ordering::Relaxed);
    Ok(true)
}

/// Decoding for a proxy: the original itself (never a proxy), one frame after
/// the other.
#[cfg(feature = "ffmpeg")]
const fn reading(hardware: bool) -> super::DecodeOptions {
    super::DecodeOptions {
        max_width: Some(PROXY_WIDTH),
        cache_radius: 2,
        cache_budget_bytes: 64 << 20,
        hardware,
        proxy_epoch: 0,
    }
}

/// Whether the graphics card can decode this video, and gives the pictures
/// the processor gives. A proxy is kept and used for months, so a driver that
/// shows something else must not make it.
#[cfg(feature = "ffmpeg")]
pub fn card_can_help(path: &Path) -> bool {
    if !super::hardware_available() {
        return false;
    }
    use super::FrameDecoder;
    let first_frames = |hardware| -> Option<(Vec<super::RgbaFrame>, bool)> {
        let mut decoder = super::ffmpeg::FfmpegDecoder::open(path, reading(hardware)).ok()?;
        let last = decoder.info().total_frames.saturating_sub(1);
        let frames: Option<Vec<_>> = (0..=last.min(2)).map(|i| decoder.frame(i).ok()).collect();
        Some((frames?, decoder.on_card()))
    };
    // A format the card does not know is decoded by the processor either way,
    // and faster when it was not asked for the card first.
    let Some((card, true)) = first_frames(true) else {
        return false;
    };
    first_frames(false)
        .is_some_and(|(plain, _)| card.iter().zip(&plain).all(|(a, b)| same_picture(a, b)))
}

/// Equal but for rounding: decoders may differ by a shade when scaling.
#[cfg(feature = "ffmpeg")]
fn same_picture(a: &super::RgbaFrame, b: &super::RgbaFrame) -> bool {
    if (a.width, a.height) != (b.width, b.height) || a.pixels().is_empty() {
        return false;
    }
    let apart: u64 = a
        .pixels()
        .iter()
        .zip(b.pixels())
        .map(|(x, y)| u64::from(x.abs_diff(*y)))
        .sum();
    apart / a.pixels().len() as u64 <= 1
}

#[cfg(feature = "ffmpeg")]
fn write_proxy(
    path: &Path,
    part: &Path,
    hardware: bool,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> anyhow::Result<bool> {
    use anyhow::Context;
    let mut decoder = super::open_decoder(path, reading(hardware))?;
    let info = decoder.info();
    let mut writer: Option<crate::export::Mp4Writer> = None;
    for i in 0..info.total_frames {
        if cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let f = decoder.frame(i)?;
        let w = match writer.as_mut() {
            Some(w) => w,
            None => writer.insert(crate::export::Mp4Writer::create_proxy(
                part, f.width, f.height, info.fps,
            )?),
        };
        w.write(f.pixels())?;
        if i % 25 == 0 {
            progress(i as f32 / info.total_frames.max(1) as f32);
        }
    }
    writer.context("empty video")?.finish()?;
    Ok(true)
}

#[cfg(not(feature = "ffmpeg"))]
pub fn build(_: &Path, _: &AtomicBool, _: &dyn Fn(f32)) -> anyhow::Result<bool> {
    anyhow::bail!("proxy files need the ffmpeg feature")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "ffmpeg")]
    use std::process::Command;

    #[test]
    fn tidying_keeps_what_is_used_and_never_touches_other_files() {
        let dir = std::env::temp_dir().join(format!("rvc-proxy-tidy-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("dir");
        let file = |name: &str, size: usize, hours: u64| {
            let path = dir.join(name);
            fs::write(&path, vec![0u8; size]).expect("write");
            let at = SystemTime::now() - Duration::from_secs(hours * 3600);
            fs::File::options()
                .append(true)
                .open(&path)
                .and_then(|f| f.set_modified(at))
                .expect("time");
            path
        };
        let there = || {
            let mut n: Vec<String> = fs::read_dir(&dir)
                .expect("dir")
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            n.sort();
            n
        };
        let open = file("v3-00000000000000aa.mp4", 100, 90);
        file("v3-00000000000000bb.mp4", 100, 50);
        file("v3-00000000000000cc.mp4", 100, 10);
        file("v3-00000000000000dd.part.mp4", 100, 5);
        file("v3-00000000000000ee.part.mp4", 100, 0);
        file("00000000000000ff.mp4", 100, 1);
        file("holiday.mp4", 100, 900);
        file("v3-notes.mp4", 100, 900);
        // No limit: only the old kind and the abandoned part go.
        tidy_dir(&dir, std::slice::from_ref(&open), None);
        assert_eq!(
            there(),
            [
                "holiday.mp4",
                "v3-00000000000000aa.mp4",
                "v3-00000000000000bb.mp4",
                "v3-00000000000000cc.mp4",
                "v3-00000000000000ee.part.mp4",
                "v3-notes.mp4"
            ]
        );
        // Room for three: the longest unused goes, but not the open project's.
        tidy_dir(&dir, std::slice::from_ref(&open), Some(300));
        assert_eq!(
            there(),
            [
                "holiday.mp4",
                "v3-00000000000000aa.mp4",
                "v3-00000000000000cc.mp4",
                "v3-00000000000000ee.part.mp4",
                "v3-notes.mp4"
            ]
        );
        tidy_dir(&dir, &[open], Some(0));
        assert_eq!(
            there(),
            [
                "holiday.mp4",
                "v3-00000000000000aa.mp4",
                "v3-00000000000000ee.part.mp4",
                "v3-notes.mp4"
            ]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "ffmpeg")]
    #[test]
    fn proxy_matches_original_frame_count_and_is_used_by_pool() {
        let dir = std::env::temp_dir().join(format!("rvc-proxy-cache-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("dir");
        let src = dir.join("long_gop.mp4");
        let ok = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1920x1080:rate=25:duration=3",
            ])
            .args(["-c:v", "libx264", "-g", "250", "-pix_fmt", "yuv420p"])
            .arg(&src)
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return;
        }
        // Keep the test away from the real cache.
        unsafe { std::env::set_var("XDG_CACHE_HOME", dir.join("cache")) };
        super::super::init_backend().expect("init");
        assert!(lookup(&src).is_none());
        assert!(build(&src, &AtomicBool::new(false), &|_| {}).expect("build"));
        let proxy = lookup(&src).expect("proxy exists");
        let a = super::super::probe(&src).expect("probe src");
        let b = super::super::probe(&proxy).expect("probe proxy");
        assert_eq!((a.total_frames, a.fps), (b.total_frames, b.fps));
        assert_eq!((b.width, b.height), (1280, 720));
        let _ = fs::remove_dir_all(&dir);
    }

    /// How long a proxy takes with and without the graphics card, and how fast
    /// the videos play side by side with and without one:
    /// `RVC_VIDEOS=a.mp4:b.mp4 cargo test how_fast -- --ignored --nocapture`
    #[cfg(feature = "ffmpeg")]
    #[test]
    #[ignore = "measures; needs RVC_VIDEOS"]
    fn how_fast_proxies_are_built_and_played() {
        use super::super::{DecoderKey, DecoderPool, FrameRequest, Lane};
        use crate::model::SourceId;
        use std::time::Instant;
        let videos: Vec<PathBuf> =
            std::env::split_paths(&std::env::var_os("RVC_VIDEOS").expect("RVC_VIDEOS")).collect();
        let dir = std::env::temp_dir().join(format!("rvc-proxy-speed-{}", std::process::id()));
        // Keep the test away from the real cache.
        unsafe { std::env::set_var("XDG_CACHE_HOME", &dir) };
        super::super::init_backend().expect("init");
        fs::create_dir_all(&dir).expect("dir");
        println!("the card helps: {}", card_can_help(&videos[0]));
        for hardware in [false, true] {
            let started = Instant::now();
            let part = dir.join("part.mp4");
            write_proxy(
                &videos[0],
                &part,
                hardware,
                &AtomicBool::new(false),
                &|_| {},
            )
            .expect("built");
            println!("built, card {hardware}: {:.2?}", started.elapsed());
        }
        for v in &videos {
            build(v, &AtomicBool::new(false), &|_| {}).expect("build");
        }
        for width in [1920, PROXY_WIDTH] {
            let mut pool = DecoderPool::new(super::super::DecodeOptions {
                max_width: Some(width),
                ..reading(false)
            });
            let mut show = |index| {
                let requests = videos.iter().enumerate().map(|(i, path)| FrameRequest {
                    lens: None,
                    key: DecoderKey {
                        source: SourceId(i as u64),
                        lane: Lane::Layer(i),
                    },
                    path,
                    index,
                    extras: Vec::new(),
                });
                for f in pool.frames(requests.collect()) {
                    f.expect("frame");
                }
            };
            show(0);
            let started = Instant::now();
            (1..=200).for_each(&mut show);
            let rate = 200.0 / started.elapsed().as_secs_f64();
            println!("played at {width}: {rate:.0} pictures a second");
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
