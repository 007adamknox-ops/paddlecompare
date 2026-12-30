//! PNG still / MP4 export: builds frame descriptions with the same
//! `build_compare_frame` the live view uses, then hands them to the export
//! worker and tracks its progress.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use rfd::AsyncFileDialog;
use slint::ComponentHandle;

use super::compare::{BankOpts, CompareOpts, SolidOpts, build_compare_frame, wipe_line};
use super::convert::counted;
use super::jobs::Job;
use super::{Controller, with_controller};
use crate::app::notes_ui::NotesShown;
use crate::export::{self, ExportEvent, ExportFrame, ExportJob, ExportKind, Volumes};
use crate::model::{NotesPlaying, Pace, Project, Reel};
use crate::overlay::hud_scene;
use crate::{AppWindow, CompareBridge};

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let cmp = ui.global::<CompareBridge>();
    on!(ctrl, cmp, on_export_png, |c| c
        .spawn(|c| c.export(Out::Png)));
    on!(ctrl, cmp, on_export_mp4, |c| c
        .spawn(|c| c.export(Out::Mp4)));
    on!(ctrl, cmp, on_export_phone, |c| c
        .spawn(|c| c.export(Out::Phone)));
    on!(ctrl, cmp, on_export_gif, |c| c
        .spawn(|c| c.export(Out::Gif)));
    on!(ctrl, cmp, on_export_batch, |c| c
        .spawn(|c| c.export_batch()));
    on!(ctrl, cmp, on_export_mark_in, |c| c.set_export_point(true));
    on!(ctrl, cmp, on_export_mark_out, |c| c.set_export_point(false));
    on!(ctrl, cmp, on_export_clear_range, |c| {
        {
            let mut st = c.state.borrow_mut();
            st.compare.export_in = None;
            st.compare.export_out = None;
        }
        c.refresh_export_range();
    });
}

/// Master frames a video export covers: the comparison, narrowed to the
/// In/Out points if set.
fn export_frames(
    p: &Project,
    export_in: Option<i64>,
    export_out: Option<i64>,
    timing: crate::model::Timing,
) -> (i64, i64) {
    super::compare::section(p.comparison_range(timing), export_in, export_out)
}

/// A file-name-safe version of a run's name.
pub(super) fn file_stem(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let s = s.trim_matches('_').to_owned();
    if s.is_empty() { "layer".to_owned() } else { s }
}

/// One export frame: composite spec plus overlays, HUD and wipe divider baked
/// into a single scene.
pub(super) fn export_frame(project: &Project, master: i64, opts: &CompareOpts) -> ExportFrame {
    let bundle = build_compare_frame(project, master, opts);
    let mut scene = bundle.scene;
    wipe_line(&mut scene, opts);
    scene.extend(hud_scene(&bundle.hud));
    ExportFrame {
        spec: bundle.spec,
        scene,
        heard: None,
        // Pauses and frames held at the ends are silent.
        real: (bundle.samples.first().copied().flatten())
            .is_some_and(|s| !s.held && s.paused_remaining.is_none()),
    }
}

/// A job writing master frames `lo..=hi` of `project`.
fn export_job(
    kind: ExportKind,
    mut project: Project,
    (lo, hi): (i64, i64),
    opts: CompareOpts,
    volumes: Volumes,
) -> ExportJob {
    let still = matches!(kind, ExportKind::Png(_));
    if matches!(kind, ExportKind::Gif(_)) || volumes == Volumes::MUTE {
        // It would wait for a voice that nobody hears.
        for clip in &mut project.clips {
            clip.silence_notes();
        }
    }
    let (mut stops, mut pace) = (Vec::new(), Pace::default());
    if !still && opts.notes != NotesShown::Off {
        stops = project.note_stops(opts.timing);
    }
    if !still && opts.paces {
        pace = project.pace(opts.timing);
    }
    let rate = project.master_fps().standardize().as_f64().max(1.0);
    let reel = Reel::new(&stops, &pace, (lo, hi), rate, 1.0);
    let mut sources = project.source_paths();
    sources.extend(reel.said.iter().map(|s| s.voice.sound.clone()));
    ExportJob {
        kind,
        output: opts.output,
        sources,
        count: reel.len(),
        fps: project.master_fps(),
        ghost_reach: opts
            .ghosts
            .map_or(0, |g| u64::from(g.count) * u64::from(g.spacing)),
        volumes,
        voice: None,
        said: reel.said.clone(),
        frame: Box::new(move |i| {
            let picture = reel.picture(i);
            let mut opts = opts;
            if !still {
                opts.notes = opts.notes.in_video(NotesPlaying {
                    speed: 1.0,
                    paces: opts.paces,
                    freezes: true,
                    waited: picture.waited.unwrap_or(0.0),
                });
            }
            let frame = export_frame(&project, picture.frame, &opts);
            ExportFrame {
                real: frame.real && picture.real,
                ..frame
            }
        }),
    }
}

/// What an export writes.
#[derive(Clone, Copy, PartialEq)]
enum Out {
    Png,
    Mp4,
    /// 720p MP4 for phones and messaging apps.
    Phone,
    Gif,
}

/// Asks where an export goes. The second is true if the file is there and the
/// user was not asked about replacing it.
pub(super) async fn export_path(
    title: &str,
    (filter, ext): (&str, &str),
    name: &str,
) -> Option<(PathBuf, bool)> {
    let file = AsyncFileDialog::new()
        .set_title(title)
        .add_filter(filter, &[ext])
        .set_file_name(name)
        .save_file()
        .await?;
    Some(with_ending(file.path(), ext))
}

/// The name typed for a file, with the ending `ext` if it has another or none:
/// "Run 1.2" is no `.2` file. The second is true if there is a file of that
/// name already, which the file dialog did not ask about.
pub(super) fn with_ending(typed: &Path, ext: &str) -> (PathBuf, bool) {
    if typed
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
    {
        return (typed.to_path_buf(), false);
    }
    let mut name = typed.as_os_str().to_owned();
    name.push(format!(".{ext}"));
    let path = PathBuf::from(name);
    let unasked = path.exists();
    (path, unasked)
}

impl Controller {
    async fn export(self: Rc<Self>, out: Out) {
        let video = out != Out::Png;
        if self.exporting() {
            self.set_status("An export is already running");
            return;
        }
        if self.state.borrow().project.comparison.is_empty() {
            self.set_status("Add at least one layer before exporting");
            return;
        }
        if video && !cfg!(feature = "ffmpeg") {
            self.set_status("MP4 export needs the ffmpeg feature");
            return;
        }
        self.pause_compare();
        let (ext, name, filter, title) = match out {
            Out::Png => ("png", "comparison.png", "PNG image", "Export still"),
            Out::Mp4 => ("mp4", "comparison.mp4", "MP4 video", "Export video"),
            Out::Phone => (
                "mp4",
                "comparison-phone.mp4",
                "MP4 video",
                "Export video for phones",
            ),
            Out::Gif => ("gif", "comparison.gif", "GIF animation", "Export GIF"),
        };
        // As it is now, whatever is done while the file window is open. Exports
        // render every tile at full source resolution.
        let (opts, volumes) = (self.export_opts(), self.export_volumes());
        let (project, range) = {
            let st = self.state.borrow();
            let p = &st.project;
            let range = if video {
                export_frames(p, st.compare.export_in, st.compare.export_out, opts.timing)
            } else {
                (st.compare.master, st.compare.master)
            };
            (p.clone(), range)
        };
        let Some((path, unasked)) = export_path(title, (filter, ext), name).await else {
            return;
        };
        let kind = match out {
            Out::Png => ExportKind::Png(path),
            Out::Mp4 => ExportKind::Mp4(path),
            Out::Phone => ExportKind::PhoneMp4(path),
            Out::Gif => ExportKind::Gif(path),
        };
        let job = export_job(kind, project, range, opts, volumes);
        self.start_exports(vec![job], unasked).await;
    }

    /// How loud videos of the comparison are: not at all, if their sound is
    /// switched off on the Export page.
    fn export_volumes(&self) -> Volumes {
        let on = |ui: AppWindow| {
            !cfg!(feature = "ffmpeg") || ui.global::<CompareBridge>().get_export_sound()
        };
        if self.ui.upgrade().is_some_and(on) {
            self.volumes()
        } else {
            Volumes::MUTE
        }
    }

    /// Runs `jobs` one after another. Refuses to write over the project's
    /// videos, and with `ask` checks before replacing other files.
    pub(super) async fn start_exports(self: Rc<Self>, mut jobs: Vec<ExportJob>, ask: bool) {
        for job in &jobs {
            if let Err(e) = export::target::refuse_sources(job.kind.path(), &job.sources) {
                self.set_error(format!("Nothing was exported: {e}"));
                return;
            }
            if let Some(s) = job.said.iter().find(|s| !s.voice.sound.is_file()) {
                self.set_error(format!(
                    "Nothing was exported: the sound of a voice note is not where it was: {}. Remove its voice first",
                    s.voice.sound.display()
                ));
                return;
            }
        }
        if ask && !self.may_replace(jobs.iter().map(|j| j.kind.path())).await {
            self.set_status("Nothing was exported");
            return;
        }
        if self.exporting() {
            self.set_status("An export is already running"); // begun while the user was asked
            return;
        }
        let total = jobs.len();
        jobs.reverse();
        let Some(first) = jobs.pop() else { return };
        *self.export_queue.borrow_mut() = (jobs, total);
        self.renamed_exports.borrow_mut().clear();
        self.start_export(first);
    }

    /// Asks before replacing those of `paths` that are already there.
    pub(super) async fn may_replace(&self, paths: impl Iterator<Item = &Path>) -> bool {
        let there: Vec<_> = paths
            .filter(|p| p.exists())
            .filter_map(|p| Some(p.file_name()?.to_string_lossy().into_owned()))
            .collect();
        if there.is_empty() {
            return true;
        }
        let text = format!(
            "Already in this folder: {}. What {} now will be lost.",
            there.join(", "),
            if there.len() == 1 {
                "it holds"
            } else {
                "they hold"
            }
        );
        self.agreed(
            &format!("Replace {}?", counted(there.len(), "file")),
            &text,
            "Replace",
        )
        .await
    }

    /// The comparison as shown, at full resolution and with nothing left to
    /// learn in the background.
    pub(super) fn export_opts(&self) -> CompareOpts {
        let opts = self.compare_opts();
        CompareOpts {
            max_width: None,
            solid: opts.solid.map(|s| SolidOpts { wait: true, ..s }),
            banks: opts.banks.map(|_| BankOpts { wait: true }),
            ..opts
        }
    }

    fn start_export(&self, job: ExportJob) {
        let count = job.count;
        let sink = |e: ExportEvent| {
            let _ =
                slint::invoke_from_event_loop(move || with_controller(|c| c.on_export_event(e)));
        };
        let prefix = self.batch_prefix();
        match export::spawn(job, sink) {
            Ok(handle) => {
                *self.export.borrow_mut() = Some(handle);
                self.job_running(
                    Job::Export,
                    format!("{prefix}Exporting {}", counted(count, "frame")),
                    Some(0.0),
                );
            }
            Err(e) => {
                self.export_queue.borrow_mut().0.clear();
                self.job_ended(Job::Export);
                self.set_error(format!("The export could not start: {e:#}"));
            }
        }
    }

    /// "Video 2 of 4 · " while a batch runs, else empty.
    fn batch_prefix(&self) -> String {
        let q = self.export_queue.borrow();
        if q.1 > 1 {
            format!("Video {} of {} · ", q.1 - q.0.len(), q.1)
        } else {
            String::new()
        }
    }

    /// Sets the export In (or Out) point at the playhead.
    fn set_export_point(&self, is_in: bool) {
        self.end_replay();
        {
            let mut st = self.state.borrow_mut();
            let m = st.compare.master;
            if is_in {
                st.compare.export_in = Some(m);
                st.compare.export_out = st.compare.export_out.filter(|&o| o > m);
            } else {
                st.compare.export_out = Some(m);
                st.compare.export_in = st.compare.export_in.filter(|&i| i < m);
            }
        }
        self.refresh_export_range();
    }

    pub(super) fn refresh_export_range(&self) {
        let label = {
            let st = self.state.borrow();
            let (a, b) = (st.compare.export_in, st.compare.export_out);
            if a.is_none() && b.is_none() {
                None
            } else {
                let fps = st.project.master_fps();
                let t = |f: Option<i64>, end: &str| {
                    f.map_or_else(
                        || end.to_owned(),
                        |f| format!("{:.2} s", fps.frame_to_seconds(f)),
                    )
                };
                Some(format!("Video range {} → {}", t(a, "start"), t(b, "end")))
            }
        };
        self.with_ui(|ui| {
            let b = ui.global::<CompareBridge>();
            b.set_export_range_set(label.is_some());
            b.set_export_range_label(
                label
                    .unwrap_or_else(|| "Whole comparison".to_owned())
                    .into(),
            );
        });
    }

    /// Exports the comparison and then each layer on its own into one folder.
    async fn export_batch(self: Rc<Self>) {
        if self.exporting() {
            self.set_status("An export is already running");
            return;
        }
        if self.state.borrow().project.comparison.is_empty() {
            self.set_status("Add at least one layer before exporting");
            return;
        }
        if !cfg!(feature = "ffmpeg") {
            self.set_status("MP4 export needs the ffmpeg feature");
            return;
        }
        self.pause_compare();
        // As it is now, as for a single export.
        let (opts, volumes) = (self.export_opts(), self.export_volumes());
        let (project, ein, eout) = {
            let st = self.state.borrow();
            let c = &st.compare;
            (st.project.clone(), c.export_in, c.export_out)
        };
        let Some(dir) = AsyncFileDialog::new()
            .set_title("Batch export: pick a folder")
            .pick_folder()
            .await
        else {
            return;
        };
        let dir = dir.path().to_path_buf();
        let jobs = {
            let p = &project;
            let mut jobs = Vec::new();
            let range = export_frames(p, ein, eout, opts.timing);
            jobs.push(export_job(
                ExportKind::Mp4(dir.join("comparison.mp4")),
                p.clone(),
                range,
                opts,
                volumes,
            ));
            for (i, layer) in p.comparison.iter().enumerate() {
                let Some(clip) = p.clip(layer.clip_id) else {
                    continue;
                };
                // That layer alone, solid, in its own colour, on the same clock.
                let mut solo = p.clone();
                let mut only = layer.clone();
                only.visible = true;
                only.opacity = 1.0;
                only.color = Some(p.layer_rgb(i));
                solo.comparison = vec![only];
                let solo_opts = CompareOpts {
                    layout: crate::render::Layout::Overlay,
                    wipe: None,
                    ..opts
                };
                let range = export_frames(&solo, ein, eout, solo_opts.timing);
                let name = if clip.run.paddler_name.is_empty() {
                    &clip.name
                } else {
                    &clip.run.paddler_name
                };
                let path = dir.join(format!("{:02}_{}.mp4", i + 1, file_stem(name)));
                jobs.push(export_job(
                    ExportKind::Mp4(path),
                    solo,
                    range,
                    solo_opts,
                    volumes,
                ));
            }
            jobs
        };
        self.start_exports(jobs, true).await;
    }

    /// Whether an export is being written, or more of a batch is to come.
    pub(super) fn exporting(&self) -> bool {
        self.export
            .borrow()
            .as_ref()
            .is_some_and(|h| !h.is_finished())
            || !self.export_queue.borrow().0.is_empty()
            || self.share_job.borrow().is_some()
    }

    pub(super) fn cancel_export(&self) {
        self.export_queue.borrow_mut().0.clear();
        if let Some(h) = self.export.borrow().as_ref() {
            h.cancel();
        }
    }

    fn on_export_event(&self, event: ExportEvent) {
        let finished = |label: String| {
            self.job_ended(Job::Export);
            self.set_status(label);
        };
        match event {
            ExportEvent::Progress(p) => self.job_progress(Job::Export, p),
            ExportEvent::Done(written) => {
                if let Some(note) = written.note() {
                    self.renamed_exports.borrow_mut().push(note);
                }
                let path = &written.path;
                let next = self.export_queue.borrow_mut().0.pop();
                match next {
                    Some(job) => self.start_export(job),
                    None => {
                        let total = self.export_queue.borrow().1;
                        if total > 1 {
                            let dir = path
                                .parent()
                                .map_or_else(String::new, |d| d.display().to_string());
                            finished(format!("Exported {total} videos to {dir}"));
                        } else {
                            finished(format!("Exported {}", path.display()));
                        }
                        let renamed = self.renamed_exports.take();
                        if !renamed.is_empty() {
                            self.set_error(renamed.join(". "));
                        }
                    }
                }
            }
            ExportEvent::Failed(msg) => {
                self.export_queue.borrow_mut().0.clear();
                self.job_ended(Job::Export);
                self.set_error(format!("Export failed: {msg}"));
            }
            ExportEvent::Cancelled => finished("Export cancelled".to_owned()),
        }
    }
}

#[cfg(all(test, feature = "ffmpeg"))]
mod tests {
    use std::process::Command;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;
    use crate::model::Pt;
    use crate::model::{
        Annotation, ClipCut, ComparisonLayer, FrameRate, HullKeyFrame, SourceId, SourceVideo,
        TelestratorShape,
    };
    use crate::render::Wipe;

    const LOUD: Volumes = Volumes {
        videos: 1.0,
        voices: 1.0,
    };

    #[test]
    fn a_name_with_a_dot_in_it_still_gets_its_ending() {
        let named = |n: &str| with_ending(Path::new(n), "mp4").0;
        assert_eq!(named("/v/Run 1.2"), Path::new("/v/Run 1.2.mp4"));
        assert_eq!(named("/v/run"), Path::new("/v/run.mp4"));
        assert_eq!(named("/v/run.MP4"), Path::new("/v/run.MP4"));
    }

    #[test]
    fn a_video_keeps_a_note_for_a_while_and_a_picture_shows_what_is_there() {
        let mut p = Project::new();
        let source = p.add_source(SourceVideo {
            id: SourceId(0),
            file_path: "/tmp/a.mp4".into(),
            display_name: "a".into(),
            total_frames: 200,
            fps: FrameRate::new(25, 1),
            width: 320,
            height: 180,
            rotation: 0,
            lens: None,
            relative_path: None,
        });
        let mut clip = ClipCut::new(p.new_clip_id(), source);
        clip.out_frame = 199;
        clip.set_note(20, "Late");
        p.comparison.push(ComparisonLayer::new(clip.id, 1.0));
        p.upsert_clip(clip);
        let noted = |kind: fn(PathBuf) -> ExportKind, notes| -> Vec<usize> {
            let opts = CompareOpts {
                notes,
                ..CompareOpts::default()
            };
            let job = export_job(kind("/tmp/x".into()), p.clone(), (0, 199), opts, LOUD);
            (0..job.count)
                .filter(|i| !(job.frame)(*i).scene.notes.is_empty())
                .collect()
        };
        let here = NotesShown::Here;
        // All the time it lasts, as in the window where it stands still.
        assert_eq!(noted(ExportKind::Png, here), (20..95).collect::<Vec<_>>());
        for kind in [ExportKind::Mp4, ExportKind::PhoneMp4, ExportKind::Gif] {
            assert_eq!(noted(kind, here), (20..95).collect::<Vec<_>>());
            assert!(noted(kind, NotesShown::Off).is_empty());
        }

        // For one the video waits, and the frame it waits at comes that often.
        let note = &mut p.clips[0].moment_notes[0];
        (note.freeze, note.seconds) = (true, Some(2.0));
        let job = |p: &Project, kind: fn(PathBuf) -> ExportKind, notes| {
            let opts = CompareOpts {
                notes,
                paces: true,
                ..CompareOpts::default()
            };
            export_job(kind("/tmp/x".into()), p.clone(), (10, 199), opts, LOUD)
        };
        let shown = |job: &ExportJob| {
            let frames = (0..job.count).map(|i| (job.frame)(i));
            let noted = frames
                .enumerate()
                .filter(|(_, f)| !f.scene.notes.is_empty());
            noted
                .map(|(i, f)| (i, f.spec.layers[0].frame))
                .collect::<Vec<_>>()
        };
        for kind in [ExportKind::Mp4, ExportKind::PhoneMp4, ExportKind::Gif] {
            let j = job(&p, kind, here);
            let want: Vec<_> = (10..=60).map(|i| (i, 20)).collect();
            assert_eq!((j.count, shown(&j)), (190 + 50, want));
            assert_eq!(job(&p, kind, NotesShown::Off).count, 190);
        }
        assert_eq!(job(&p, ExportKind::Png, here).count, 190);
        // Slow motion makes the runs longer, and not what is written. Their last
        // frame ends them.
        let mut slow = p.clone();
        slow.clips[0].set_whole_speed(0.5);
        assert_eq!(job(&slow, ExportKind::Mp4, here).count, 2 * 189 + 1 + 50);
        slow.clips[0].set_whole_speed(1.0);
        assert_eq!(job(&slow, ExportKind::Mp4, here).count, 190 + 50);

        // A voice is in the sound, and nobody hears it in a GIF.
        let note = &mut p.clips[0].moment_notes[0];
        (note.text, note.seconds) = (String::new(), None);
        note.voice = Some(crate::model::NoteVoice {
            sound: "/tmp/voice-1.m4a".into(),
            relative_path: None,
            seconds: 4.0,
        });
        let j = job(&p, ExportKind::Mp4, here);
        assert_eq!((j.count, j.said.len(), j.said[0].from), (290, 1, 0.4));
        assert!(j.sources.contains(&"/tmp/voice-1.m4a".into()));
        assert!(shown(&j).is_empty(), "nothing is written");
        let j = job(&p, ExportKind::Gif, here);
        assert_eq!((j.count, j.said.len()), (190, 0));
        // Nor in a video without sound.
        let opts = CompareOpts {
            notes: here,
            ..CompareOpts::default()
        };
        let kind = ExportKind::Mp4("/tmp/x".into());
        let j = export_job(kind, p.clone(), (10, 199), opts, Volumes::MUTE);
        assert_eq!((j.count, j.said.len(), j.volumes), (190, 0, Volumes::MUTE));

        // A slow part takes longer, and the note is seen for as long as before.
        let clip = &mut p.clips[0];
        clip.moment_notes[0] = crate::model::MomentNote::written(60, "Wide");
        clip.add_speed_part(50, 50, 0.25);
        clip.add_speed_part(120, 40, 4.0);
        let j = job(&p, ExportKind::Mp4, here);
        assert_eq!(j.count, 190 + 3 * 50 - 30);
        let noted = shown(&j);
        // (In whole pictures of the video, each of which shows four times.)
        assert_eq!(
            (noted.len(), noted[0], noted[75]),
            (76, (80, 60), (155, 78))
        );
        // Only what goes on as it was filmed can be heard.
        let heard = (0..j.count).filter(|i| (j.frame)(*i).real).count();
        assert_eq!(heard, 190 - 50 - 40);
        // Unless they are switched off.
        let opts = CompareOpts {
            paces: false,
            ..CompareOpts::default()
        };
        let kind = ExportKind::Mp4("/tmp/x".into());
        assert_eq!(
            export_job(kind, p.clone(), (10, 199), opts, LOUD).count,
            190
        );
    }

    /// Runs `job` to its end.
    fn finish(job: ExportJob) {
        let (tx, rx) = mpsc::channel();
        let _handle = export::spawn(job, move |e| {
            if !matches!(e, ExportEvent::Progress(_)) {
                let _ = tx.send(e);
            }
        })
        .expect("spawn");
        match rx.recv_timeout(Duration::from_secs(120)) {
            Ok(ExportEvent::Done(_)) => {}
            Ok(ExportEvent::Failed(m)) => panic!("the export failed: {m}"),
            _ => panic!("the export did not finish"),
        }
    }

    /// A project that compares `runs` clips of the whole of `path`.
    fn comparing(path: &Path, runs: usize) -> Project {
        let info = crate::video::probe(path).expect("probe");
        let mut p = Project::new();
        let source = p.add_source(SourceVideo {
            id: SourceId(0),
            file_path: path.into(),
            display_name: "a".into(),
            total_frames: info.total_frames,
            fps: info.fps,
            width: info.width,
            height: info.height,
            rotation: info.rotation,
            lens: None,
            relative_path: None,
        });
        for _ in 0..runs {
            let mut clip = ClipCut::new(p.new_clip_id(), source);
            clip.out_frame = info.total_frames - 1;
            p.comparison.push(ComparisonLayer::new(clip.id, 1.0));
            p.upsert_clip(clip);
        }
        p
    }

    #[test]
    fn exports_keep_sound_and_picture_together() {
        use crate::export::audio::tests::{flash_and_tone, flashes};
        crate::video::init_backend().expect("video");
        let dir = std::env::temp_dir().join(format!("rvc-export-clock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        for video in flashes(&dir) {
            let out = dir.join("out.mp4");
            let p = comparing(&video, 1);
            let kind = ExportKind::Mp4(out.clone());
            finish(export_job(kind, p, (20, 80), CompareOpts::default(), LOUD));
            let (white, tone) = flash_and_tone(&out);
            assert_eq!(white, 30, "{}", video.display());
            assert!((tone - 30.0).abs() < 0.7, "{}: {tone}", video.display());
            // Also after the video has waited for a note.
            let mut p = comparing(&video, 1);
            p.clips[0].put_note(crate::model::MomentNote {
                freeze: true,
                seconds: Some(1.0),
                ..crate::model::MomentNote::written(40, "Here")
            });
            let waited = p.master_fps().as_f64().round() as u64;
            let kind = ExportKind::Mp4(out.clone());
            let opts = CompareOpts {
                notes: NotesShown::Here,
                ..CompareOpts::default()
            };
            finish(export_job(kind, p, (20, 80), opts, LOUD));
            let (white, tone) = flash_and_tone(&out);
            assert_eq!(white, 30 + waited, "{}", video.display());
            let late = tone - (30 + waited) as f64;
            assert!(late.abs() < 0.7, "{}: {tone}", video.display());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Three videos beside each other are 5760 pixels wide, and the file for
    /// phones 1280.
    #[test]
    fn notes_can_be_read_on_a_phone() {
        crate::video::init_backend().expect("video");
        let dir = std::env::temp_dir().join(format!("rvc-export-notes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let video = dir.join("a.mp4");
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .args(["color=black:s=1920x1080:r=25:d=0.4", "-c:v", "mpeg4"])
            .arg(&video)
            .status();
        if !made.is_ok_and(|s| s.success()) {
            return; // no ffmpeg program
        }
        let mut p = comparing(&video, 3);
        // Letters as high as they get, with nothing below the line.
        p.clips[1].set_note(0, "HHHH");
        let opts = CompareOpts {
            layout: crate::render::Layout::SideBySide,
            notes: NotesShown::Here,
            ..CompareOpts::default()
        };
        let out = dir.join("out.mp4");
        finish(export_job(
            ExportKind::PhoneMp4(out.clone()),
            p,
            (0, 4),
            opts,
            LOUD,
        ));
        let mut d = crate::video::open_decoder(&out, crate::video::DecodeOptions::export())
            .expect("decoder");
        let f = d.frame(2).expect("frame");
        assert_eq!((f.width, f.height), (1280, 240));
        let white = |p: &[u8]| p[..3].iter().all(|v| *v > 200);
        let rows = f
            .pixels()
            .chunks(f.width as usize * 4)
            .filter(|row| row.as_chunks::<4>().0.iter().any(|p| white(p)))
            .count();
        // Capital letters are some 0.7 of the size.
        assert!((11..20).contains(&rows), "letters {rows} pixels high");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Full export path: two layers (one with a simulated 2 s slalom pause),
    /// hull trails, telestrator, HUD and wipe → PNG still and H.264 MP4.
    #[test]
    fn exports_png_and_mp4_with_pause_extended_timeline() {
        let dir = std::env::temp_dir().join(format!("rvc-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let src = dir.join("src.mp4");
        let ok = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x180:rate=25:duration=2",
            ])
            .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=2"])
            .args([
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-shortest",
            ])
            .arg(&src)
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            eprintln!("ffmpeg CLI/libx264 unavailable; skipping");
            return;
        }

        let mut p = Project::new();
        let sid = p.add_source(SourceVideo {
            id: SourceId(0),
            file_path: src.clone(),
            display_name: "src.mp4".into(),
            total_frames: 50,
            fps: FrameRate::new(25, 1),
            width: 320,
            height: 180,
            rotation: 0,
            lens: None,
            relative_path: None,
        });
        let mut ids = Vec::new();
        for (i, pause) in [(0u64, None), (1, Some(10u64))] {
            let id = p.new_clip_id();
            let mut c = ClipCut::new(id, sid);
            c.name = format!("run {i}");
            c.out_frame = 49;
            if let Some(f) = pause {
                c.toggle_pause(f);
            }
            for f in [0u64, 49] {
                let x = 0.1 + 0.015 * f as f32;
                c.upsert_hull_key(HullKeyFrame {
                    frame: f,
                    bow: Pt::new(x + 0.05, 0.5),
                    stern: Pt::new(x - 0.05, 0.52),
                    score: None,
                });
            }
            p.upsert_clip(c);
            ids.push(id);
        }
        p.comparison = ids
            .iter()
            .enumerate()
            .map(|(i, &id)| ComparisonLayer::new(id, if i == 0 { 1.0 } else { 0.5 }))
            .collect();
        p.annotations.push(Annotation {
            shape: TelestratorShape::Arrow {
                from: Pt::new(0.2, 0.2),
                to: Pt::new(0.6, 0.7),
                color: [255, 0, 0],
            },
            clip: None,
        });

        let opts = CompareOpts {
            timing: crate::model::Timing::pauses(true),
            trails: true,
            hull: true,
            hud: true,
            annotations: true,
            wipe: Some(Wipe {
                vertical: true,
                position: 0.5,
            }),
            ..CompareOpts::default()
        };
        let (lo, hi) = p.comparison_range(opts.timing);
        // 50 frames plus the 2 s (50-frame) pause on layer 2.
        assert_eq!(hi - lo + 1, 100);

        let run_job = |job: ExportJob| {
            let (tx, rx) = mpsc::channel();
            let handle = export::spawn(job, move |e| {
                if !matches!(e, ExportEvent::Progress(_)) {
                    let _ = tx.send(e);
                }
            })
            .expect("spawn");
            let event = rx
                .recv_timeout(Duration::from_secs(120))
                .expect("export finished");
            drop(handle);
            event
        };
        let slower = |speed: f64| {
            let mut slow = p.clone();
            for clip in &mut slow.clips {
                clip.set_whole_speed(speed);
            }
            let opts = CompareOpts {
                paces: true,
                ..opts
            };
            (slow, opts)
        };
        let run = |kind: ExportKind, range: (i64, i64)| {
            run_job(export_job(kind, p.clone(), range, opts, LOUD))
        };

        let png = dir.join("still.png");
        let event = run(ExportKind::Png(png.clone()), (20, 20));
        assert!(matches!(event, ExportEvent::Done(_)), "png export failed");
        assert!(std::fs::metadata(&png).expect("png written").len() > 1000);

        // Half-speed phone clip: twice the frames, and no buzzing sound.
        let phone = dir.join("phone.mp4");
        let part = (lo, lo + 24);
        let (slow, slow_opts) = slower(0.5);
        let kind = ExportKind::PhoneMp4(phone.clone());
        match run_job(export_job(kind, slow, part, slow_opts, LOUD)) {
            ExportEvent::Done(_) => {}
            ExportEvent::Failed(m) => panic!("phone export failed: {m}"),
            _ => panic!("unexpected export event"),
        }
        let probe = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_type,nb_frames,duration",
                "-of",
                "csv=p=0",
            ])
            .arg(&phone)
            .output()
            .expect("ffprobe");
        let out = String::from_utf8_lossy(&probe.stdout);
        assert!(
            out.contains("video,") && out.contains(",50"),
            "phone video: {out}"
        );
        assert!(!out.contains("audio"), "sound in slow motion: {out}");
        // Nor at normal speed when the sound is switched off.
        let mute = dir.join("mute.mp4");
        let kind = ExportKind::Mp4(mute.clone());
        let event = run_job(export_job(kind, p.clone(), part, opts, Volumes::MUTE));
        assert!(matches!(event, ExportEvent::Done(_)), "no video");
        let probe = Command::new("ffprobe")
            .args(["-v", "error", "-show_entries", "stream=codec_type"])
            .args(["-of", "csv=p=0"])
            .arg(&mute)
            .output()
            .expect("ffprobe");
        assert_eq!(String::from_utf8_lossy(&probe.stdout).trim(), "video");
        let gif = dir.join("clip.gif");
        match run(ExportKind::Gif(gif.clone()), part) {
            ExportEvent::Done(_) => {}
            ExportEvent::Failed(m) => panic!("gif export failed: {m}"),
            _ => panic!("unexpected export event"),
        }
        assert_eq!(&std::fs::read(&gif).expect("gif written")[..4], b"GIF8");

        let mp4 = dir.join("compare.mp4");
        match run(ExportKind::Mp4(mp4.clone()), (lo, hi)) {
            ExportEvent::Done(_) => {}
            ExportEvent::Failed(m) => panic!("mp4 export failed: {m}"),
            _ => panic!("unexpected export event"),
        }
        let probe = Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "v:0", "-count_frames"])
            .args([
                "-show_entries",
                "stream=codec_name,width,height,nb_read_frames",
                "-of",
                "csv=p=0",
            ])
            .arg(&mp4)
            .output()
            .expect("ffprobe");
        let out = String::from_utf8_lossy(&probe.stdout);
        assert_eq!(out.trim(), "h264,320,180,100", "ffprobe: {out}");
        // The base run's sound is passed through as AAC covering the video.
        let probe = Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "a:0"])
            .args([
                "-show_entries",
                "stream=codec_name,sample_rate,duration",
                "-of",
                "csv=p=0",
            ])
            .arg(&mp4)
            .output()
            .expect("ffprobe");
        let out = String::from_utf8_lossy(&probe.stdout);
        let fields: Vec<&str> = out.trim().split(',').collect();
        assert_eq!(
            fields.get(..2),
            Some(&["aac", "48000"][..]),
            "ffprobe audio: {out}"
        );
        let secs: f64 = fields
            .get(2)
            .and_then(|d| d.parse().ok())
            .expect("audio duration");
        assert!((secs - 4.0).abs() < 0.1, "audio duration {secs}");
        // Real tone in the first second, not silence.
        let vol = Command::new("ffmpeg")
            .args(["-v", "info", "-t", "1", "-i"])
            .arg(&mp4)
            .args(["-af", "volumedetect", "-vn", "-f", "null", "-"])
            .output()
            .expect("ffmpeg volumedetect");
        let log = String::from_utf8_lossy(&vol.stderr);
        let mean: f64 = log
            .lines()
            .find_map(|l| l.split("mean_volume:").nth(1))
            .and_then(|v| v.trim().trim_end_matches("dB").trim().parse().ok())
            .expect("mean volume");
        assert!(mean > -40.0, "audio is silent: {mean} dB");

        // Side-by-side still: two full-resolution tiles next to each other.
        let sbs = dir.join("sbs.png");
        let tiled = CompareOpts {
            layout: crate::render::Layout::SideBySide,
            ..opts
        };
        let event = run_job(export_job(
            ExportKind::Png(sbs.clone()),
            p.clone(),
            (20, 20),
            tiled,
            LOUD,
        ));
        assert!(
            matches!(event, ExportEvent::Done(_)),
            "side-by-side export failed"
        );
        let decoder = png::Decoder::new(std::io::BufReader::new(
            std::fs::File::open(&sbs).expect("open"),
        ));
        let info = decoder.read_info().expect("png header");
        assert_eq!((info.info().width, info.info().height), (640, 180));

        // Pairs: each tile is exactly the overlay of those two runs.
        let mut three = p.clone();
        let mut third = p.comparison[1].clone();
        (third.frame_offset, third.opacity) = (-9, 1.0 / 3.0);
        three.comparison.push(third);
        let mut renderer = crate::render::Renderer::new(crate::video::DecodeOptions {
            max_width: None,
            cache_radius: 1,
            cache_budget_bytes: 16 << 20,
            hardware: false,
            proxy_epoch: 0,
        });
        let mut show = |p: &Project, layout| {
            let opts = CompareOpts {
                layout,
                ..CompareOpts::default()
            };
            let c = renderer
                .composite::<Vec<u8>>(&build_compare_frame(p, 20, &opts).spec)
                .expect("picture");
            assert!(c.errors.is_empty(), "{:?}", c.errors);
            (c.width as usize, c.pixels)
        };
        let (width, both) = show(&three, crate::render::Layout::Pairs);
        assert_eq!((width, both.len()), (640, 640 * 180 * 4));
        for (tile, other) in [(0, 1), (1, 2)] {
            let mut pair = three.clone();
            pair.comparison = vec![three.comparison[0].clone(), three.comparison[other].clone()];
            pair.comparison[1].opacity = 0.5;
            let (_, alone) = show(&pair, crate::render::Layout::Overlay);
            let side: Vec<u8> = both
                .as_chunks::<{ 320 * 4 }>()
                .0
                .iter()
                .skip(tile)
                .step_by(2)
                .flatten()
                .copied()
                .collect();
            assert!(
                side == alone,
                "tile {tile} is not the overlay of its two runs"
            );
        }
        // A source video is never written over, and a cancelled export leaves
        // the file that was there and nothing half-written.
        let before = std::fs::read(&src).expect("source");
        for kind in [
            ExportKind::Mp4(src.clone()),
            ExportKind::Png(src.clone()),
            ExportKind::Gif(src.clone()),
        ] {
            let ExportEvent::Failed(why) = run(kind, (lo, lo + 5)) else {
                panic!("exported over a source video")
            };
            assert!(why.contains("choose another name"), "{why}");
        }
        assert!(
            std::fs::read(&src).expect("source") == before,
            "the source video changed"
        );
        let (tx, rx) = mpsc::channel();
        let old = std::fs::read(&mp4).expect("old export");
        let (slow, slow_opts) = slower(0.25);
        let kind = ExportKind::Mp4(mp4.clone());
        let handle = export::spawn(
            export_job(kind, slow, (lo, hi), slow_opts, LOUD),
            move |e| {
                let _ = tx.send(e);
            },
        )
        .expect("spawn");
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(60)),
            Ok(ExportEvent::Progress(_))
        ));
        handle.cancel();
        assert!(matches!(rx.iter().last(), Some(ExportEvent::Cancelled)));
        drop(handle);
        assert!(
            std::fs::read(&mp4).expect("old export") == old,
            "cancelling changed the file that was there"
        );
        let parts = std::fs::read_dir(&dir)
            .expect("dir")
            .flatten()
            .filter(|f| f.file_name().to_string_lossy().contains(".part."))
            .count();
        assert_eq!(parts, 0, "half-written files left behind");
        if std::env::var_os("RVC_KEEP_EXPORT").is_none() {
            let _ = std::fs::remove_dir_all(&dir);
        } else {
            eprintln!("kept export in {}", dir.display());
        }
    }
}
