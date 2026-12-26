//! A project with its videos in one file, to send to somebody else: a zip file
//! with `project.json`, the videos beside it in `videos/` and the sound of
//! voice-overs in `voices/`. Opening one unpacks it into a folder of its own,
//! next to it.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, anyhow, bail};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::export::target::{PartFile, Written};
use crate::model::{Project, fnv1a};
#[cfg(feature = "ffmpeg")]
use crate::video;
use crate::voice::files;

/// What the names of shared projects end in.
pub const EXTENSION: &str = "paddlecompare";

const PROJECT: &str = "project.json";
const VIDEOS: &str = "videos/";
const VOICES: &str = "voices/";
/// In the folder with the unpacked videos: says which shared project they are
/// from, once all of them are there.
const ORIGIN: &str = "shared-from.txt";

/// Seconds of video kept before and after a run.
#[cfg(feature = "ffmpeg")]
const SPARE_S: f64 = 1.0;
/// Runs are at most this wide.
#[cfg(feature = "ffmpeg")]
const RUN_WIDTH: u32 = 1920;

/// Far more than any project needs, so that a made-up file cannot fill the
/// memory.
const PROJECT_LIMIT: u64 = 256 << 20;

pub fn is_shared(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

/// Writes `project` with its videos to `dest`: `whole` ones as they are, else
/// only what its clips show. `None` if cancelled. The project's own videos,
/// `protected`, are only read.
pub fn write(
    mut project: Project,
    whole: bool,
    dest: &Path,
    protected: &[PathBuf],
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<Option<Written>> {
    if !whole {
        // The other videos do not go in, and need not be there.
        let all: Vec<_> = project.clips.iter().map(|c| c.id).collect();
        project.keep_clips(&all);
    }
    for s in &project.sources {
        if !s.file_path.is_file() {
            bail!("{} was not found. Locate it first", s.display_name);
        }
    }
    for v in project.sounds_mut() {
        // Never another file, whatever a project from somebody else says.
        let ours = v.sound.file_name().and_then(|n| n.to_str());
        if !ours.is_some_and(files::is_name) || !v.sound.is_file() {
            bail!(
                "the sound of {} was not found. Remove it on the Coach page first",
                v.name
            );
        }
    }
    let part = PartFile::new(dest, "zip", protected)?;
    let file = File::create(part.path()).with_context(|| format!("creating {}", dest.display()))?;
    let mut zip = ZipWriter::new(BufWriter::new(file));
    let done = if whole {
        add_whole(&mut project, &mut zip, cancel, progress)?
    } else {
        add_runs(&mut project, &mut zip, dest, cancel, progress)?
    };
    if !done || !add_voices(&mut project, &mut zip, cancel)? {
        return Ok(None);
    }
    project.version = project.version_needed();
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    zip.start_file(PROJECT, options)?;
    zip.write_all(&serde_json::to_vec(&project)?)?;
    let file = zip.finish()?.into_inner().map_err(|e| e.into_error())?;
    drop(file);
    part.commit().map(Some)
}

/// The name of video `n` in the file. Its own is part of it, for whoever looks
/// into the folder.
fn entry_name(n: usize, path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let end = path.extension().unwrap_or_default().to_string_lossy();
    // The app finds out by itself what is in a video.
    let end = if VIDEO_ENDS.iter().any(|v| end.eq_ignore_ascii_case(v)) {
        end.to_lowercase()
    } else {
        "video".to_owned()
    };
    let stem: String = stem
        .chars()
        .map(|c| if is_plain(c) { c } else { '_' })
        .take(80)
        .collect();
    format!("{:02} {}.{end}", n + 1, stem.trim())
}

const VIDEO_ENDS: [&str; 10] = [
    "mp4", "m4v", "mkv", "mov", "webm", "avi", "mts", "m2ts", "ts", "video",
];

fn is_plain(c: char) -> bool {
    c.is_alphanumeric() || " -_()".contains(c)
}

/// Whether a name in a file from somebody else is one [`entry_name`] could
/// have given: it stays in the folder and is a video.
fn is_entry_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, end)| {
        stem.starts_with(|c: char| c.is_ascii_digit())
            && stem.chars().all(is_plain)
            && VIDEO_ENDS.contains(&end)
    })
}

/// Copies until the end; `false` if cancelled. `tick` hears of every piece.
fn copy(
    from: &mut impl Read,
    to: &mut impl Write,
    cancel: &AtomicBool,
    mut tick: impl FnMut(u64),
) -> io::Result<bool> {
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        match from.read(&mut buffer)? {
            0 => return Ok(true),
            n => {
                to.write_all(&buffer[..n])?;
                tick(n as u64);
            }
        }
    }
}

type Zip = ZipWriter<BufWriter<File>>;

/// Adds the video at `path`.
fn add_video(
    zip: &mut Zip,
    name: &str,
    path: &Path,
    cancel: &AtomicBool,
    tick: impl FnMut(u64),
) -> Result<bool> {
    add_file(zip, &format!("{VIDEOS}{name}"), path, cancel, tick)
}

/// Adds the sound of the voice-overs and voice notes. Small beside the videos: no progress.
fn add_voices(project: &mut Project, zip: &mut Zip, cancel: &AtomicBool) -> Result<bool> {
    let own_name = |sound: &PathBuf| {
        let own = sound.file_name()?.to_str()?;
        files::is_name(own).then(|| own.to_owned())
    };
    let own: Vec<_> = project.sounds().map(own_name).collect();
    let mut used: Vec<String> = Vec::new();
    for (v, name) in project.sounds_mut().zip(&own) {
        // Its own name is no other recording's, in whatever project it ends up.
        let free = |n: &String| !used.contains(n);
        let made_up = || {
            (1..)
                .map(|n| format!("voice-{n}.m4a"))
                .find(|n| free(n) && !own.iter().flatten().any(|o| o == n))
        };
        let name = name.clone().filter(free).or_else(made_up);
        let name = name.context("no name for a recording")?;
        let entry = format!("{VOICES}{name}");
        used.push(name);
        if !add_file(zip, &entry, v.sound, cancel, |_| {})? {
            return Ok(false);
        }
        *v.sound = entry.into();
        *v.relative_path = None;
    }
    Ok(true)
}

/// Adds the file at `path`; videos and sound are small already and go in as
/// they are.
fn add_file(
    zip: &mut Zip,
    entry: &str,
    path: &Path,
    cancel: &AtomicBool,
    tick: impl FnMut(u64),
) -> Result<bool> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .large_file(true);
    zip.start_file(entry, options)?;
    let mut from = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    copy(&mut from, zip, cancel, tick).with_context(|| format!("copying {}", path.display()))
}

fn add_whole(
    project: &mut Project,
    zip: &mut Zip,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<bool> {
    let total = size_of_videos(project).max(1);
    let mut done = 0;
    for (n, source) in project.sources.iter_mut().enumerate() {
        let name = entry_name(n, &source.file_path);
        let copied = add_video(zip, &name, &source.file_path, cancel, |bytes| {
            done += bytes;
            progress(done as f32 / total as f32);
        })?;
        if !copied {
            return Ok(false);
        }
        put_beside(source, &name);
    }
    Ok(true)
}

/// Where the video is once unpacked, and nothing of where it was here.
fn put_beside(source: &mut crate::model::SourceVideo, name: &str) {
    source.file_path = format!("{VIDEOS}{name}").into();
    source.relative_path = Some(source.file_path.clone());
}

/// What the whole videos of a project take, in bytes.
pub fn size_of_videos(project: &Project) -> u64 {
    project
        .sources
        .iter()
        .filter_map(|s| fs::metadata(&s.file_path).ok())
        .map(|m| m.len())
        .sum()
}

#[cfg(not(feature = "ffmpeg"))]
fn add_runs(
    _: &mut Project,
    _: &mut Zip,
    _: &Path,
    _: &AtomicBool,
    _: &dyn Fn(f32),
) -> Result<bool> {
    bail!("cutting videos needs the ffmpeg feature")
}

#[cfg(feature = "ffmpeg")]
fn add_runs(
    project: &mut Project,
    zip: &mut Zip,
    dest: &Path,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<bool> {
    let parts = project.cut_videos(SPARE_S);
    let total: u64 = parts.iter().map(|p| p.last - p.first + 1).sum();
    let mut before = 0;
    for (n, part) in parts.iter().enumerate() {
        let made = PartFile::new(dest, "mp4", &[])?;
        let report = |frames: u64| progress((before + frames) as f32 / total.max(1) as f32);
        let on_card = video::proxy_cache::card_can_help(&part.from);
        let mut done = write_run(part, made.path(), on_card, cancel, &report);
        if done.is_err() && on_card {
            done = write_run(part, made.path(), false, cancel, &report);
        }
        if !done.with_context(|| format!("cutting {}", part.from.display()))? {
            return Ok(false);
        }
        let info = video::probe(made.path())?;
        let frames = part.last - part.first + 1;
        if info.total_frames != frames {
            bail!(
                "{} came out {} frames long instead of {frames}",
                part.from.display(),
                info.total_frames
            );
        }
        let source = project
            .sources
            .iter_mut()
            .find(|s| s.id == part.source)
            .ok_or_else(|| anyhow!("a video went missing"))?;
        // The same frames, so every mark stays where it is.
        (source.width, source.height, source.fps) = (info.width, info.height, info.fps);
        let name = entry_name(n, &part.from.with_extension("mp4"));
        if !add_video(zip, &name, made.path(), cancel, |_| {})? {
            return Ok(false);
        }
        put_beside(source, &name);
        before += frames;
    }
    Ok(true)
}

/// Writes the frames of `part` with their sound as a video of their own;
/// `false` if cancelled.
#[cfg(feature = "ffmpeg")]
fn write_run(
    part: &crate::model::VideoPart,
    to: &Path,
    on_card: bool,
    cancel: &AtomicBool,
    report: &dyn Fn(u64),
) -> Result<bool> {
    use crate::export::{Mp4Writer, audio};
    /// Sound is read this many seconds at a time.
    const PIECE_S: f64 = 60.0;
    let mut decoder = video::open_decoder(
        &part.from,
        video::DecodeOptions {
            max_width: Some(RUN_WIDTH),
            cache_radius: 2,
            cache_budget_bytes: 128 << 20,
            hardware: on_card,
            proxy_epoch: 0,
        },
    )?;
    let fps = decoder.info().fps;
    let (rate, out_rate) = (fps.as_f64().max(1.0), fps.standardize().as_f64().max(1.0));
    let start = part.first as f64 / rate;
    let piece = |n: u64| {
        let from = start + n as f64 * PIECE_S;
        audio::decode_range(&part.from, from, from + PIECE_S)
            .ok()
            .flatten()
    };
    let piece_len = (PIECE_S * f64::from(audio::RATE)) as i64;
    let mut sound = piece(0).map(|track| (0, track));
    let mut writer: Option<Mp4Writer> = None;
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for k in 0..=part.last - part.first {
        if cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let f = decoder.frame(part.first + k)?;
        let w = match writer.as_mut() {
            Some(w) => w,
            None => writer.insert(Mp4Writer::create_shared(
                to,
                f.width,
                f.height,
                fps,
                sound.is_some(),
            )?),
        };
        w.write(f.pixels())?;
        if let Some((n, track)) = &mut sound {
            let at = |k: u64| (k as f64 * f64::from(audio::RATE) / out_rate).round() as i64;
            let (mut from, to) = (at(k), at(k + 1));
            left.clear();
            right.clear();
            while from < to {
                if from / piece_len != *n {
                    *n = from / piece_len;
                    *track = piece(*n as u64).unwrap_or_default();
                }
                let until = to.min((*n + 1) * piece_len);
                track.slice(
                    from - *n * piece_len,
                    (until - from) as usize,
                    &mut left,
                    &mut right,
                );
                from = until;
            }
            w.write_audio(&left, &right)?;
        }
        if k % 10 == 0 {
            report(k);
        }
    }
    writer.context("empty video")?.finish()?;
    Ok(true)
}

/// A shared project on the disk.
#[derive(Debug, PartialEq)]
pub struct Unpacked {
    /// The project file, for opening.
    pub project: PathBuf,
    /// It was unpacked before, and may have been changed since.
    pub again: bool,
}

/// Unpacks the shared project `file` into a folder with its name, next to it
/// or in `into`. `None` if cancelled.
pub fn unpack(
    file: &Path,
    into: Option<&Path>,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<Option<Unpacked>> {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let folder = into.or(file.parent()).context("no folder")?;
    let reader = BufReader::new(File::open(file)?);
    unpack_from(reader, folder, &stem, cancel, progress)
}

/// [`unpack`] from anything that can be read. A project unpacked there before
/// is used again: the user may have worked on it.
pub fn unpack_from(
    reader: impl Read + Seek,
    folder: &Path,
    name: &str,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<Option<Unpacked>> {
    const NOT_ONE: &str = "this is not a shared project, or it did not arrive complete";
    let mut zip = ZipArchive::new(reader).context(NOT_ONE)?;
    // Many videos made of the same bytes could fill the disk.
    if zip.has_overlapping_files().context(NOT_ONE)? {
        bail!(NOT_ONE);
    }
    let mut json = Vec::new();
    zip.by_name(PROJECT)
        .context(NOT_ONE)?
        .take(PROJECT_LIMIT)
        .read_to_end(&mut json)
        .context(NOT_ONE)?;
    let origin = format!("{:016x}", fnv1a(&json));
    let project_name = format!("{name}.vcproj.json");
    for n in 1..1000 {
        let dir = folder.join(if n == 1 {
            name.to_owned()
        } else {
            format!("{name} ({n})")
        });
        let project = dir.join(&project_name);
        match fs::create_dir(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                let there = fs::read_to_string(dir.join(VIDEOS).join(ORIGIN));
                if project.is_file() && there.is_ok_and(|t| t.trim() == origin) {
                    return Ok(Some(Unpacked {
                        project,
                        again: true,
                    }));
                }
                continue;
            }
            Err(e) => return Err(e).with_context(|| format!("creating {}", dir.display())),
        }
        let done =
            unpack_into(&mut zip, &json, &project, &dir, cancel, progress).and_then(|done| {
                if done {
                    fs::write(dir.join(VIDEOS).join(ORIGIN), &origin)?;
                }
                Ok(done)
            });
        if !matches!(done, Ok(true)) {
            // Made above, so there is nothing else in it.
            let _ = fs::remove_dir_all(&dir);
        }
        return Ok(done?.then_some(Unpacked {
            project,
            again: false,
        }));
    }
    bail!("too many folders named {name}")
}

fn unpack_into(
    zip: &mut ZipArchive<impl Read + Seek>,
    json: &[u8],
    project_file: &Path,
    dir: &Path,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<bool> {
    // First: a project from a newer version of the app says so at once.
    fs::write(project_file, json)?;
    let mut project = Project::load(project_file)?;
    fs::create_dir(dir.join(VIDEOS))?;
    let total: u64 = (0..zip.len())
        .filter_map(|i| zip.by_index_raw(i).ok().map(|f| f.compressed_size()))
        .sum();
    let mut done = 0;
    let voices = files::beside(project_file);
    if project.sounds().next().is_some() {
        fs::create_dir(&voices)?;
    }
    // Each with what the user knows it as.
    let mut wanted = Vec::new();
    for s in &mut project.sources {
        s.relative_path = None;
        wanted.push((s.display_name.clone(), s.file_path.clone(), false));
    }
    for v in project.sounds_mut() {
        *v.relative_path = None;
        wanted.push((v.name, v.sound.clone(), true));
    }
    let mut places = Vec::new();
    for (title, path, is_voice) in wanted {
        let (prefix, folder, is_ours) = if is_voice {
            (VOICES, voices.clone(), files::is_name as fn(&str) -> bool)
        } else {
            (VIDEOS, dir.join(VIDEOS), is_entry_name as fn(&str) -> bool)
        };
        // Only the name counts, wherever the project says the file is.
        let name = path
            .to_str()
            .and_then(|p| p.strip_prefix(prefix))
            .filter(|n| is_ours(n))
            .ok_or_else(|| anyhow!("{title} is not in the file"))?
            .to_owned();
        let to = folder.join(&name);
        let mut from = zip
            .by_name(&format!("{prefix}{name}"))
            .with_context(|| format!("{title} is not in the file"))?;
        // Packed videos could turn out thousands of times as big.
        if from.compression() != CompressionMethod::Stored {
            bail!("{title} is packed in an unknown way");
        }
        let mut file = File::options().write(true).create_new(true).open(&to)?;
        let copied = copy(&mut from, &mut file, cancel, |bytes| {
            done += bytes;
            progress(done as f32 / total.max(1) as f32);
        })
        .with_context(|| format!("unpacking {title}"))?;
        if !copied {
            return Ok(false);
        }
        places.push(to);
    }
    let mut places = places.into_iter();
    for (s, to) in project.sources.iter_mut().zip(&mut places) {
        s.file_path = to;
    }
    for (v, to) in project.sounds_mut().zip(&mut places) {
        *v.sound = to;
    }
    project.save(project_file)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::model::{
        ClipCut, ClipId, ComparisonLayer, FrameRate, SourceId, SourceVideo, TalkView, VoiceOver,
    };

    static GO: AtomicBool = AtomicBool::new(false);

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("rvc-share-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("there")).expect("dir");
            Self(dir)
        }

        fn names(&self, folder: &str) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(self.0.join(folder))
                .expect("dir")
                .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn add(p: &mut Project, path: &Path, frames: u64) -> SourceId {
        p.add_source(SourceVideo {
            id: SourceId(0),
            file_path: path.into(),
            display_name: path.file_name().expect("name").to_string_lossy().into(),
            total_frames: frames,
            fps: FrameRate::new(25, 1),
            width: 64,
            height: 48,
            rotation: 0,
            lens: None,
            relative_path: None,
        })
    }

    #[cfg(feature = "ffmpeg")]
    fn clip(p: &mut Project, source: SourceId, name: &str, [i, s, o]: [u64; 3]) {
        let mut c = ClipCut::new(p.new_clip_id(), source);
        c.name = name.into();
        (c.in_frame, c.sync_frame, c.out_frame) = (i, s, o);
        p.upsert_clip(c);
    }

    fn unpacked(file: &Path) -> Unpacked {
        unpack(file, None, &GO, &|_| {})
            .expect("unpack")
            .expect("not cancelled")
    }

    #[test]
    fn whole_videos_arrive_as_they_were() {
        let dir = Dir::new("whole");
        let mut p = Project::new();
        for (name, content) in [("Run: 1?.MP4", "first"), ("run.exe", "second")] {
            let path = dir.0.join(name);
            fs::write(&path, content).expect("video");
            add(&mut p, &path, 100);
        }
        let sources = p.source_paths();
        let to = dir.0.join("there/Sunday test.paddlecompare");
        let written = write(p.clone(), true, &to, &sources, &GO, &|_| {})
            .expect("write")
            .expect("not cancelled");
        assert_eq!(written.path, to);

        // Nothing of the sender's folders goes along.
        let mut zip = ZipArchive::new(File::open(&to).expect("open")).expect("zip");
        let mut json = String::new();
        zip.by_name(PROJECT)
            .expect("project")
            .read_to_string(&mut json)
            .expect("text");
        assert!(!json.contains(&*dir.0.file_name().expect("name").to_string_lossy()));

        let first = unpacked(&to);
        assert_eq!(
            first.project,
            dir.0.join("there/Sunday test/Sunday test.vcproj.json")
        );
        let there = Project::load(&first.project).expect("load");
        let videos = there.source_paths();
        assert_eq!(fs::read(&videos[0]).expect("video"), b"first");
        assert_eq!(fs::read(&videos[1]).expect("video"), b"second");
        assert_eq!(there.sources[0].display_name, "Run: 1?.MP4");
        assert_eq!(
            dir.names("there/Sunday test/videos"),
            ["01 Run_ 1_.mp4", "02 run.video", ORIGIN]
        );

        // Opened again it is the same copy, with what was done to it since.
        let mut there = there;
        there.sources[0].display_name = "changed".into();
        there.save(&first.project).expect("save");
        let again = unpacked(&to);
        assert!(again.again && !first.again);
        let there = Project::load(&again.project).expect("load");
        assert_eq!(there.sources[0].display_name, "changed");

        // A newer one with the same name goes into a folder of its own.
        p.sources.pop();
        write(p, true, &to, &sources, &GO, &|_| {}).expect("write");
        let other = unpacked(&to);
        assert!(!other.again);
        assert_eq!(
            dir.names("there"),
            [
                "Sunday test",
                "Sunday test (2)",
                "Sunday test.paddlecompare"
            ]
        );
    }

    #[test]
    fn stopping_leaves_nothing_behind() {
        let dir = Dir::new("stop");
        let mut p = Project::new();
        let video = dir.0.join("a.mp4");
        fs::write(&video, "video").expect("video");
        add(&mut p, &video, 100);
        let to = dir.0.join("there/a.paddlecompare");
        let stop = AtomicBool::new(true);
        let done = write(p.clone(), true, &to, &[], &stop, &|_| {}).expect("write");
        assert!(done.is_none());
        assert!(dir.names("there").is_empty());

        write(p.clone(), true, &to, &[], &GO, &|_| {}).expect("write");
        let done = unpack(&to, None, &stop, &|_| {}).expect("unpack");
        assert_eq!(done, None);
        assert_eq!(dir.names("there"), ["a.paddlecompare"]);

        // Neither does one that did not arrive complete.
        let bytes = fs::read(&to).expect("read");
        fs::write(&to, &bytes[..bytes.len() - 30]).expect("write");
        assert!(unpack(&to, None, &GO, &|_| {}).is_err());
        assert_eq!(dir.names("there"), ["a.paddlecompare"]);

        // A project video is never written over.
        assert!(
            write(
                p.clone(),
                true,
                &video,
                std::slice::from_ref(&video),
                &GO,
                &|_| {}
            )
            .is_err()
        );
        assert_eq!(fs::read(&video).expect("read"), b"video");
        fs::remove_file(&video).expect("remove");
        let gone = write(p, true, &to, &[], &GO, &|_| {}).expect_err("missing");
        assert!(gone.to_string().contains("a.mp4 was not found"), "{gone}");
    }

    fn voice_over(name: &str, sound: PathBuf, clips: &[u64]) -> VoiceOver {
        VoiceOver {
            id: 9,
            name: name.into(),
            sound,
            relative_path: None,
            seconds: 1.0,
            layers: clips
                .iter()
                .map(|&c| ComparisonLayer::new(ClipId(c), 1.0))
                .collect(),
            view: TalkView::default(),
            changes: Vec::new(),
            picture: Vec::new(),
            drawings: Vec::new(),
            clips: Vec::new(),
            clip_gone: false,
        }
    }

    #[test]
    fn voice_overs_go_along() {
        let dir = Dir::new("voices");
        let mut p = Project::new();
        let video = dir.0.join("a.mp4");
        fs::write(&video, "video").expect("video");
        let source = add(&mut p, &video, 100);
        for _ in 0..2 {
            let c = ClipCut::new(p.new_clip_id(), source);
            p.upsert_clip(c);
        }
        let [a, b] = [p.clips[0].id.0, p.clips[1].id.0];
        for (name, file, clips) in [
            ("One", "voice-1.m4a", &[a][..]),
            ("Both", "voice-5.m4a", &[a, b]),
            ("Again", "elsewhere/voice-1.m4a", &[a, b]),
        ] {
            let sound = dir.0.join(file);
            fs::create_dir_all(sound.parent().expect("folder")).expect("folder");
            fs::write(&sound, name).expect("sound");
            p.voice_overs.push(voice_over(name, sound, clips));
        }
        // A note of the second run is spoken.
        let sound = dir.0.join("voice-7.m4a");
        fs::write(&sound, "Note").expect("sound");
        p.clips[1].put_note(crate::model::MomentNote {
            frame: 5,
            voice: Some(crate::model::NoteVoice {
                sound,
                relative_path: None,
                seconds: 1.0,
            }),
            ..Default::default()
        });
        let to = dir.0.join("there/day.paddlecompare");
        write(p.clone(), true, &to, &[], &GO, &|_| {}).expect("write");
        let first = unpacked(&to);
        let there = Project::load(&first.project).expect("load");
        let folder = dir.0.join("there/day/day voice-overs");
        let sounds: Vec<_> = there
            .sounds()
            .map(|sound| (sound.clone(), fs::read_to_string(sound).expect("read")))
            .collect();
        assert_eq!(
            sounds,
            [
                (folder.join("voice-1.m4a"), "One".to_owned()),
                (folder.join("voice-5.m4a"), "Both".to_owned()),
                (folder.join("voice-2.m4a"), "Again".to_owned()),
                (folder.join("voice-7.m4a"), "Note".to_owned())
            ]
        );
        // They are where saving puts them.
        let paths: Vec<_> = sounds.into_iter().map(|(path, _)| path).collect();
        assert!(
            files::bring(&paths, &first.project)
                .expect("bring")
                .is_empty()
        );

        // Another file is never taken for a recording.
        let mut other = p.clone();
        other.voice_overs[0].sound = video.clone();
        let refused = write(other, true, &to, &[], &GO, &|_| {}).expect_err("a video");
        assert!(refused.to_string().contains("sound of One"), "{refused}");

        // Only one run: what is said about both stays here.
        p.keep_clips(&[ClipId(a)]);
        assert_eq!((p.voice_overs.len(), p.sounds().count()), (1, 1));
        fs::remove_file(&p.voice_overs[0].sound).expect("remove");
        let gone = write(p, true, &to, &[], &GO, &|_| {}).expect_err("missing");
        assert!(gone.to_string().contains("sound of One"), "{gone}");
    }

    #[test]
    fn made_up_names_of_sounds_are_refused() {
        let dir = Dir::new("hostile-voice");
        let there = dir.0.join("there");
        let make = |claimed: &str, entry: &str, method: CompressionMethod| {
            let mut p = Project::new();
            p.voice_overs.push(voice_over("One", claimed.into(), &[1]));
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            let options = SimpleFileOptions::default().compression_method(method);
            zip.start_file(PROJECT, options).expect("start");
            zip.write_all(&serde_json::to_vec(&p).expect("json"))
                .expect("json");
            zip.start_file(entry, options).expect("start");
            zip.write_all(&[7; 5000]).expect("sound");
            zip.finish().expect("zip")
        };
        let (stored, packed) = (CompressionMethod::Stored, CompressionMethod::Deflated);
        for (claimed, entry, method) in [
            (
                "voices/../../voice-1.m4a",
                "voices/../../voice-1.m4a",
                stored,
            ),
            ("/tmp/voice-1.m4a", "/tmp/voice-1.m4a", stored),
            ("voices/voice-/1.m4a", "voices/voice-/1.m4a", stored),
            ("voices/voice-1.sh", "voices/voice-1.sh", stored),
            ("voices/voice-1.m4a", "voices/voice-2.m4a", stored),
            ("voices/voice-1.m4a", "voices/voice-1.m4a", packed),
        ] {
            let zip = make(claimed, entry, method);
            let done = unpack_from(zip, &there, "x", &GO, &|_| {});
            assert!(done.is_err(), "{claimed}");
            assert!(dir.names("there").is_empty(), "{claimed}");
            assert_eq!(dir.names(""), ["there"], "{claimed}");
        }
        let zip = make("voices/voice-1.m4a", "voices/voice-1.m4a", stored);
        assert!(unpack_from(zip, &there, "x", &GO, &|_| {}).is_ok());
    }

    #[test]
    fn a_made_up_file_stays_in_its_folder() {
        let dir = Dir::new("hostile");
        let there = dir.0.join("there");
        let make = |claimed: &str, entry: &str, method: CompressionMethod| {
            let mut p = Project::new();
            add(&mut p, Path::new("/x/a.mp4"), 100);
            p.sources[0].file_path = claimed.into();
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            let options = SimpleFileOptions::default().compression_method(method);
            zip.start_file(PROJECT, options).expect("start");
            zip.write_all(&serde_json::to_vec(&p).expect("json"))
                .expect("json");
            zip.start_file(entry, options).expect("start");
            zip.write_all(&[7; 5000]).expect("video");
            zip.finish().expect("zip")
        };
        let (stored, packed) = (CompressionMethod::Stored, CompressionMethod::Deflated);
        for (claimed, entry, method) in [
            ("videos/../../evil.mp4", "videos/../../evil.mp4", stored),
            ("/tmp/evil.mp4", "/tmp/evil.mp4", stored),
            ("videos//tmp/evil.mp4", "videos//tmp/evil.mp4", stored),
            ("videos/1\\..\\evil.mp4", "videos/1\\..\\evil.mp4", stored),
            ("videos/1:evil.mp4", "videos/1:evil.mp4", stored),
            ("videos/01 a.desktop", "videos/01 a.desktop", stored),
            ("videos/01 a.mp4", "videos/02 b.mp4", stored),
            ("videos/01 a.mp4", "videos/01 a.mp4", packed),
        ] {
            let zip = make(claimed, entry, method);
            let done = unpack_from(zip, &there, "x", &GO, &|_| {});
            assert!(done.is_err(), "{claimed}");
            assert!(dir.names("there").is_empty(), "{claimed}");
            assert_eq!(dir.names(""), ["there"], "{claimed}");
        }
        let zip = make("videos/01 a.mp4", "videos/01 a.mp4", stored);
        assert!(unpack_from(zip, &there, "x", &GO, &|_| {}).is_ok());
        let text = Cursor::new(b"not a zip".to_vec());
        assert!(unpack_from(text, &there, "y", &GO, &|_| {}).is_err());
        assert_eq!(dir.names("there"), ["x"]);
    }

    /// Every frame of the test video has a grey of its own.
    #[cfg(feature = "ffmpeg")]
    #[test]
    fn runs_keep_their_pictures_and_sound() {
        use crate::export::{Mp4Writer, audio};
        const FRAMES: u64 = 200;
        let grey = |f: u64| 24 + (f % 25) as u8 * 8;
        crate::video::init_backend().expect("video");
        let dir = Dir::new("runs");
        let video = dir.0.join("long.mp4");
        let fps = FrameRate::new(25, 1);
        let mut w = Mp4Writer::create(&video, 64, 48, fps, true).expect("writer");
        let per_frame = audio::RATE as usize / 25;
        for f in 0..FRAMES {
            let g = grey(f);
            w.write(&[g, g, g, 255].repeat(64 * 48)).expect("frame");
            // A click at frame 120.
            let mut sound = vec![0.0; per_frame];
            if f == 120 {
                sound[..480].fill(0.8);
            }
            w.write_audio(&sound, &sound).expect("sound");
        }
        w.finish().expect("finish");

        let mut p = Project::new();
        let source = add(&mut p, &video, FRAMES);
        add(&mut p, &dir.0.join("not there and not used.mp4"), 10);
        clip(&mut p, source, "early", [0, 5, 20]);
        clip(&mut p, source, "late", [110, 120, 199]);
        let to = dir.0.join("there/runs.paddlecompare");
        let last = std::cell::Cell::new(0.0);
        write(p, false, &to, &[], &GO, &|p| last.set(p))
            .expect("write")
            .expect("not cancelled");
        assert!(last.get() > 0.8 && last.get() <= 1.0);
        assert_eq!(dir.names("there"), ["runs.paddlecompare"]);

        let there = Project::load(&unpacked(&to).project).expect("load");
        assert_eq!(there.sources.len(), 2);
        for (name, old) in [("early", [0, 5, 20]), ("late", [110, 120, 199])] {
            let c = there.clips.iter().find(|c| c.name == name).expect("clip");
            let s = there.clip_source(c).expect("video");
            let info = video::probe(&s.file_path).expect("probe");
            assert_eq!((info.total_frames, info.fps), (s.total_frames, s.fps));
            let mut d =
                video::open_decoder(&s.file_path, video::DecodeOptions::export()).expect("decoder");
            for (f, old) in [c.in_frame, c.sync_frame, c.out_frame].into_iter().zip(old) {
                let g = d.frame(f).expect("frame").pixels()[0];
                assert!(g.abs_diff(grey(old)) <= 3, "{name}: {g} for frame {old}");
            }
            if name == "late" {
                let t = c.sync_frame as f64 / 25.0;
                let track = audio::decode_range(&s.file_path, t - 0.2, t + 0.2)
                    .expect("sound")
                    .expect("a track");
                let at = track.left.iter().position(|v| *v > 0.4).expect("click");
                let off = at as f64 / f64::from(audio::RATE) - 0.2;
                assert!(off.abs() < 0.01, "the click is {off} s off");
            }
        }
    }

    /// Files of cameras whose clock does not begin at 0.
    #[cfg(feature = "ffmpeg")]
    #[test]
    fn shared_runs_keep_sound_and_picture_together() {
        use crate::export::audio::tests::{flash_and_tone, flashes};
        crate::video::init_backend().expect("video");
        let dir = Dir::new("clocks");
        for (n, video) in flashes(&dir.0).into_iter().enumerate() {
            let mut p = Project::new();
            let source = add(&mut p, &video, 100);
            clip(&mut p, source, "run", [40, 50, 75]);
            let to = dir.0.join(format!("there/{n}.paddlecompare"));
            write(p, false, &to, &[], &GO, &|_| {})
                .expect("write")
                .expect("not cancelled");
            let there = Project::load(&unpacked(&to).project).expect("load");
            let sync = there.clips[0].sync_frame;
            let (white, tone) = flash_and_tone(&there.sources[0].file_path);
            assert_eq!(white, sync, "{}", video.display());
            let off = tone - sync as f64;
            assert!(off.abs() < 0.7, "{}: {off} frames", video.display());
        }
    }

    /// A video that says it is longer than it is, up to its end.
    #[cfg(feature = "ffmpeg")]
    #[test]
    fn a_run_at_the_end_of_a_cut_video_can_be_shared() {
        crate::video::init_backend().expect("video");
        let dir = Dir::new("cut");
        let Some(whole) = crate::export::audio::tests::flashes(&dir.0)
            .into_iter()
            .next()
        else {
            return; // no ffmpeg program
        };
        let cut = dir.0.join("cut.mp4");
        let made = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-ss", "1.32", "-i"])
            .arg(&whole)
            .args(["-c", "copy"])
            .arg(&cut)
            .status();
        assert!(made.is_ok_and(|s| s.success()));
        let frames = video::probe(&cut).expect("probe").total_frames;
        assert!(frames > 67, "the test needs a file that says too much");
        let mut p = Project::new();
        let source = add(&mut p, &cut, frames);
        clip(&mut p, source, "run", [10, 17, frames - 1]);
        let to = dir.0.join("there/cut.paddlecompare");
        write(p, false, &to, &[], &GO, &|_| {})
            .expect("write")
            .expect("not cancelled");
        let there = Project::load(&unpacked(&to).project).expect("load");
        let c = &there.clips[0];
        assert_eq!(c.out_frame - c.in_frame, frames - 11);
    }
}
