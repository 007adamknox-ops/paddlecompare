//! UI controllers: own the project state on the UI thread, translate Slint
//! callbacks into model edits, and hand work to the render, metrics and
//! export workers.

/// Connects a bridge callback to the controller without keeping it alive:
/// `on!(ctrl, bridge, on_step, |c, d: i32| c.step(d))`.
macro_rules! on {
    ($ctrl:expr, $bridge:expr, $setter:ident, |$c:ident $(, $arg:ident $(: $ty:ty)?)*| $body:expr) => {{
        let weak = Rc::downgrade($ctrl);
        $bridge.$setter(move |$($arg $(: $ty)?),*| {
            if let Some($c) = weak.upgrade() {
                $body;
            }
        });
    }};
}

mod autosplit_ui;
#[cfg(test)]
mod by_keyboard;
mod clock;
mod compare;
mod convert;
mod editor;
// Stands in for programs only Linux has, such as pw-cat.
mod banks_ui;
#[cfg(all(test, feature = "ffmpeg", target_os = "linux"))]
mod end_to_end;
mod export_ui;
mod fonts;
mod handles;
mod history;
mod jobs;
mod leaderboard;
mod lens_ui;
mod note_play;
#[cfg(feature = "ffmpeg")]
mod note_voice;
mod notes_ui;
pub mod problem;
mod project_io;
mod proxies_ui;
#[cfg(test)]
mod readable;
mod report;
mod results_ui;
pub mod session;
pub mod settings;
mod setups;
mod shapes_ui;
mod share_ui;
mod solid_ui;
mod sound_ui;
mod soundsync_ui;
mod speed_ui;
mod telemetry_ui;
mod thumbs;
mod tools;
mod tracking_ui;
mod unsaved;
mod updates_ui;
mod view;
mod voice_ui;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use anyhow::Result;
use slint::{ComponentHandle, Image, ModelRc, SharedString, Timer, VecModel};

use self::convert::project_name;
use crate::engine::{RenderEngine, RenderEvent, RenderTarget};
use crate::export::ExportHandle;
use crate::metrics::{MetricsEngine, QualitySample};
use crate::model::{ClipCut, ClipId, Project, Pt, SourceId, TelestratorShape};
use crate::video::DecodeOptions;
use crate::{
    AppBridge, AppWindow, CompareBridge, EditorBridge, HudLine, JobItem, LayerItem, NoteArea,
    NotesBridge, OverlayLabel, OverlayPath, ViewerWindow,
};

pub use fonts::add_symbols;
pub use project_io::{command_line_answer, open_files};
pub use tools::Tool;
pub use unsaved::may_quit;

thread_local! {
    /// Lets worker results posted with `invoke_from_event_loop` (which must be
    /// `Send`) reach the UI-thread controller.
    static CONTROLLER: RefCell<Weak<Controller>> = const { RefCell::new(Weak::new()) };
}

/// Runs `f` with the controller, if it is still alive (UI thread only).
pub fn with_controller(f: impl FnOnce(&Rc<Controller>)) {
    if let Some(c) = CONTROLLER.with(|c| c.borrow().upgrade()) {
        f(&c);
    }
}

/// Preview sizes offered on the toolbar (`None` = full resolution).
pub const PROXY_WIDTHS: [Option<u32>; 4] = [Some(960), Some(1280), Some(1920), None];

/// Where 720p (which reads the saved proxy files) and 1080p are in the list.
const SMALL: i32 = 1;
const LARGE: i32 = 2;

/// Index of the preview size a new installation starts with: 1080p, or 720p
/// (which can use the saved proxy files) on a computer with little to spare.
pub fn default_proxy() -> i32 {
    static INDEX: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
    *INDEX.get_or_init(|| {
        if crate::sys::is_modest() {
            SMALL
        } else {
            LARGE
        }
    })
}

pub fn proxy_options(index: i32) -> DecodeOptions {
    let width = usize::try_from(index)
        .ok()
        .and_then(|i| PROXY_WIDTHS.get(i).copied())
        .unwrap_or(Some(1920));
    DecodeOptions::proxy(width)
}

struct EditorSession {
    active: Option<SourceId>,
    frame: u64,
    mark_in: Option<u64>,
    mark_out: Option<u64>,
    mark_sync: Option<u64>,
    /// Clip being re-edited; `None` while drafting a new clip.
    editing: Option<ClipId>,
    /// Working copy of the clip: run metadata, pauses, gate crossings, hull
    /// keys and per-clip setup. Committed to the project live when editing.
    draft: ClipCut,
    tool: Tool,
    drag: Option<(Pt, Pt)>,
    /// Existing point being moved with no tool active.
    grab: Option<handles::Handle>,
    /// From where the box of the picture shape was grabbed to its middle.
    grab_from: Pt,
    /// In-progress multi-click shape (water polyline, plane quad, bow before stern).
    points: Vec<Pt>,
    /// Signed shuttle speed (frames per tick); 0 = stopped.
    shuttle: i32,
    /// The frame shown was played to, not gone to: notes just gone by stay.
    rolling: bool,
    /// Clips listed in the open "copy to other clips" dialog.
    copy_ids: Vec<ClipId>,
}

impl EditorSession {
    /// A new clip is being cut and showing another one would lose it. What a
    /// deleted clip leaves behind keeps its number and does not count. Nor do
    /// a name and run details as long as nothing is marked.
    fn has_unsaved_clip(&self) -> bool {
        let marked = self.mark_in.or(self.mark_out).or(self.mark_sync).is_some();
        let untouched = |d: &ClipCut| {
            *d == ClipCut {
                name: d.name.clone(),
                run: d.run.clone(),
                ..ClipCut::new(d.id, d.source_video_id)
            }
        };
        self.active.is_some()
            && self.editing.is_none()
            && self.draft.id == ClipId(0)
            && (marked || !untouched(&self.draft))
    }
}

impl Default for EditorSession {
    fn default() -> Self {
        Self {
            active: None,
            frame: 0,
            mark_in: None,
            mark_out: None,
            mark_sync: None,
            editing: None,
            draft: ClipCut::new(ClipId(0), SourceId(0)),
            tool: Tool::Off,
            drag: None,
            grab: None,
            grab_from: Pt::default(),
            points: Vec::new(),
            shuttle: 0,
            rolling: false,
            copy_ids: Vec::new(),
        }
    }
}

#[derive(Default)]
struct CompareSession {
    /// Master clock position in base-layer frames relative to sync (0 = t 0.0 s).
    master: i64,
    shuttle: i32,
    /// Where playing last got to. While it is still shown, notes just gone by
    /// stay.
    played_to: Option<i64>,
    tele_draft: Option<TelestratorShape>,
    /// Tile, clip and zoom the current drawing started in.
    tele_target: compare::TeleTarget,
    tele_points: Vec<Pt>,
    /// Group narrowing the clip picker (`None` = all clips).
    group: Option<u64>,
    /// Clip behind each row of the clip picker.
    picker: Vec<ClipId>,
    /// Clips that can be added to the selected group.
    candidates: Vec<ClipId>,
    metrics: Vec<QualitySample>,
    metrics_generation: u64,
    /// Video export in/out points on the master clock (`None` = from the
    /// start / to the end).
    export_in: Option<i64>,
    export_out: Option<i64>,
    /// Section of the master clock that looped playback repeats.
    loop_in: Option<i64>,
    loop_out: Option<i64>,
    /// What each layer shows on the frame last drawn (as drawn: no crops in
    /// picture-in-picture mode).
    samples: Vec<Option<crate::model::LayerSample>>,
    /// From the view each layer is brought to there, to its own picture.
    warps: Vec<Option<crate::model::Warp>>,
    /// Layer offsets before the last sync by sound.
    sound_undo: Option<Vec<(ClipId, i64)>>,
    /// How far "next worst frame" has stepped through the worst list.
    worst_seen: usize,
    /// Timing the timeline and graphs were last worked out for.
    shown_timing: Option<crate::model::Timing>,
    /// The voice-over being replayed, shown instead of the project.
    replay: Option<voice_ui::Replayed>,
    /// The drawings of a voice-over being recorded, shown instead of the
    /// project's.
    drawings: Option<Vec<crate::model::Annotation>>,
}

/// Rows of an overlay on screen, updated in place from frame to frame.
#[derive(Default)]
struct OverlayRows {
    paths: Rc<VecModel<OverlayPath>>,
    labels: Rc<VecModel<OverlayLabel>>,
    notes: Rc<VecModel<NoteArea>>,
    /// The notes in there.
    noted: RefCell<Vec<crate::overlay::VNotes>>,
}

impl OverlayRows {
    fn show(&self, scene: &crate::overlay::Scene) {
        let (paths, labels) = convert::scene_rows(scene);
        convert::sync_model(&self.paths, paths);
        convert::sync_model(&self.labels, labels);
        // A note stays for many frames: laid out once.
        if *self.noted.borrow() != scene.notes {
            self.notes.set_vec(notes_ui::note_rows(&scene.notes));
            self.noted.borrow_mut().clone_from(&scene.notes);
        }
    }
}

/// What to do once the user agrees to a question.
type Confirmed = Box<dyn FnOnce(&Rc<Controller>)>;

struct AppState {
    project: Project,
    path: Option<PathBuf>,
    /// What the project file held when it was last read or written here
    /// ([`Project::fingerprint`]). `None` if that is not known.
    on_disk: Option<u64>,
    dirty: bool,
    editor: EditorSession,
    compare: CompareSession,
    leaderboard_sort: (usize, bool),
    leaderboard_order: Vec<ClipId>,
}

impl AppState {
    /// What the comparison shows: the project, or a voice-over being replayed.
    fn shown(&self) -> &Project {
        self.compare
            .replay
            .as_ref()
            .map_or(&self.project, |r| &r.project)
    }

    /// The drawings on the comparison: while a voice-over is recorded, its own.
    fn drawings(&self) -> &[crate::model::Annotation] {
        self.compare
            .drawings
            .as_deref()
            .unwrap_or(&self.shown().annotations)
    }
}

pub struct Controller {
    ui: slint::Weak<AppWindow>,
    engine: RenderEngine,
    metrics: MetricsEngine,
    export: RefCell<Option<ExportHandle>>,
    /// Batch export: jobs still to run after the current one, and how many
    /// the batch had in total.
    export_queue: RefCell<(Vec<crate::export::ExportJob>, usize)>,
    /// The last error messages, for a report.
    recent_errors: RefCell<std::collections::VecDeque<String>>,
    share_job: RefCell<Option<share_ui::ShareJob>>,
    /// Stops the shared project being unpacked.
    unpacking: RefCell<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// Exports of the running batch that got another name than asked for.
    renamed_exports: RefCell<Vec<String>>,
    /// Where this copy of the app keeps its unsaved work.
    recovery: RefCell<Option<session::RecoverySlot>>,
    /// What to do after the "Save changes?" question is answered.
    pending: RefCell<Option<unsaved::Pending>>,
    /// The work that "Don't save" was answered about.
    let_go: RefCell<Option<unsaved::Work>>,
    /// The app is closing and unsaved work was given up.
    leaving: Cell<bool>,
    /// Clips still to track for "Track all clips" (next one last).
    track_queue: RefCell<Vec<ClipId>>,
    /// Pop-out comparison viewer (second window), if open.
    viewer: RefCell<Option<ViewerWindow>>,
    /// Running auto-tracker and what it is tracking.
    tracker: RefCell<Option<tracking_ui::Tracking>>,
    history: RefCell<history::History>,
    history_timer: Timer,
    autosave_timer: Timer,
    thumbs: RefCell<thumbs::Thumbs>,
    /// Running auto-split, with its [`run`](Self::next_run).
    splitter: RefCell<Option<(u64, crate::autosplit::SplitHandle)>>,
    proxy_job: RefCell<Option<proxies_ui::ProxyJob>>,
    /// Playback fell behind and uses the small copies for now.
    eased: Cell<bool>,
    /// The user went back to the bigger preview after that: it stays.
    keep_preview: Cell<bool>,
    state: RefCell<AppState>,
    layers: Rc<VecModel<LayerItem>>,
    hud: Rc<VecModel<HudLine>>,
    editor_overlay: OverlayRows,
    compare_overlay: OverlayRows,
    waiting_step: RefCell<Option<compare::CompareStep>>,
    jobs: Rc<VecModel<JobItem>>,
    confirm: RefCell<Option<Confirmed>>,
    /// Counts project openings, so a cancelled one is ignored when it ends.
    opening: Cell<u64>,
    /// Counts the projects shown, so work begun for one is never added to the
    /// next.
    project_no: Cell<u64>,
    /// Numbers background jobs, so a stopped one's last words are not taken
    /// for its successor's.
    runs: Cell<u64>,
    /// The running VMAF measurement.
    vmaf: RefCell<Option<compare::VmafRun>>,
    /// Stops the running sound-sync worker.
    sound_cancel: RefCell<Option<Arc<AtomicBool>>>,
    learning: RefCell<solid_ui::Learning>,
    matching: RefCell<banks_ui::Matching>,
    /// Last problem the render worker reported, so it is shown once.
    render_error: RefCell<String>,
    /// The last error about saving or opening a project.
    file_error: RefCell<SharedString>,
    /// The note that the graphics card cannot decode video was shown.
    gpu_note_shown: Cell<bool>,
    editor_timer: Timer,
    compare_timer: Timer,
    /// Sound of the view that is playing.
    sound: RefCell<Option<sound_ui::Playing>>,
    #[cfg(feature = "ffmpeg")]
    voice: voice_ui::Voice,
    /// What notes do while a video plays, for each [`sound_ui::Owner`].
    note_play: [RefCell<note_play::NotePlay>; 2],
    #[cfg(feature = "ffmpeg")]
    note_mic: note_voice::NoteMic,
    updates: RefCell<updates_ui::Updates>,
    /// What is in the open "Official times" window.
    results: RefCell<Option<results_ui::Session>>,
    /// The note being written, while its field is open.
    writing: RefCell<Option<notes_ui::Writing>>,
}

impl Controller {
    pub fn install(ui: &AppWindow, engine: RenderEngine) -> Result<Rc<Self>> {
        let metrics = MetricsEngine::spawn(|event| {
            let _ = slint::invoke_from_event_loop(move || {
                with_controller(|c| c.on_metrics_event(event))
            });
        })?;
        let this = Rc::new(Self {
            ui: ui.as_weak(),
            engine,
            metrics,
            export: RefCell::new(None),
            export_queue: RefCell::default(),
            recent_errors: RefCell::default(),
            share_job: RefCell::default(),
            unpacking: RefCell::default(),
            renamed_exports: RefCell::default(),
            recovery: RefCell::new(None),
            pending: RefCell::new(None),
            let_go: RefCell::new(None),
            leaving: Cell::new(false),
            track_queue: RefCell::default(),
            viewer: RefCell::new(None),
            tracker: RefCell::new(None),
            history: RefCell::default(),
            history_timer: Timer::default(),
            autosave_timer: Timer::default(),
            thumbs: RefCell::new(thumbs::Thumbs::spawn()),
            splitter: RefCell::new(None),
            proxy_job: RefCell::new(None),
            eased: Cell::new(false),
            keep_preview: Cell::new(false),
            state: RefCell::new(AppState {
                project: Project::new(),
                path: None,
                on_disk: None,
                dirty: false,
                editor: EditorSession::default(),
                compare: CompareSession::default(),
                leaderboard_sort: (7, true),
                leaderboard_order: Vec::new(),
            }),
            layers: Rc::default(),
            hud: Rc::default(),
            editor_overlay: OverlayRows::default(),
            compare_overlay: OverlayRows::default(),
            waiting_step: RefCell::default(),
            jobs: Rc::default(),
            confirm: RefCell::new(None),
            opening: Cell::new(0),
            project_no: Cell::new(0),
            runs: Cell::new(0),
            vmaf: RefCell::new(None),
            sound_cancel: RefCell::new(None),
            learning: RefCell::default(),
            matching: RefCell::default(),
            render_error: RefCell::default(),
            file_error: RefCell::default(),
            gpu_note_shown: Cell::new(false),
            editor_timer: Timer::default(),
            compare_timer: Timer::default(),
            sound: RefCell::new(None),
            #[cfg(feature = "ffmpeg")]
            voice: voice_ui::Voice::default(),
            note_play: Default::default(),
            #[cfg(feature = "ffmpeg")]
            note_mic: note_voice::NoteMic::default(),
            updates: RefCell::default(),
            results: RefCell::default(),
            writing: RefCell::default(),
        });
        CONTROLLER.with(|c| *c.borrow_mut() = Rc::downgrade(&this));

        let compare = ui.global::<CompareBridge>();
        compare.set_layers(ModelRc::from(this.layers.clone()));
        compare.set_hud_lines(ModelRc::from(this.hud.clone()));
        compare.set_overlay_paths(ModelRc::from(this.compare_overlay.paths.clone()));
        compare.set_overlay_labels(ModelRc::from(this.compare_overlay.labels.clone()));
        let editor = ui.global::<EditorBridge>();
        editor.set_overlay_paths(ModelRc::from(this.editor_overlay.paths.clone()));
        editor.set_overlay_labels(ModelRc::from(this.editor_overlay.labels.clone()));
        let notes = ui.global::<NotesBridge>();
        notes.set_clip_shown(ModelRc::from(this.editor_overlay.notes.clone()));
        notes.set_compared_shown(ModelRc::from(this.compare_overlay.notes.clone()));
        jobs::bind(&this, ui);
        convert::init_static_models(ui);
        project_io::bind(&this, ui);
        editor::bind(&this, ui);
        compare::bind(&this, ui);
        export_ui::bind(&this, ui);
        share_ui::bind(&this, ui);
        problem::bind(&this, ui);
        view::bind(&this, ui);
        tracking_ui::bind(&this, ui);
        history::bind(&this, ui);
        session::bind(&this, ui);
        settings::bind(&this, ui);
        autosplit_ui::bind(&this, ui);
        report::bind(&this, ui);
        proxies_ui::bind(&this, ui);
        leaderboard::bind(&this, ui);
        setups::bind(&this, ui);
        shapes_ui::bind(&this, ui);
        sound_ui::bind(&this, ui);
        soundsync_ui::bind(&this, ui);
        unsaved::bind(&this, ui);
        #[cfg(windows)]
        unsaved::watch_sign_out(&this);
        telemetry_ui::bind(&this, ui);
        lens_ui::bind(&this, ui);
        updates_ui::bind(&this, ui);
        notes_ui::bind(&this, ui);
        speed_ui::bind(&this, ui);
        voice_ui::bind(&this, ui);
        results_ui::bind(&this, ui);
        this.refresh_all();
        project_io::open_arguments(&this);
        Ok(this)
    }

    /// A number no earlier background job has.
    fn next_run(&self) -> u64 {
        self.runs.set(self.runs.get() + 1);
        self.runs.get()
    }

    fn with_ui(&self, f: impl FnOnce(&AppWindow)) {
        if let Some(ui) = self.ui.upgrade() {
            f(&ui);
        }
    }

    fn set_status(&self, message: impl Into<SharedString>) {
        let message = message.into();
        self.with_ui(|ui| ui.global::<AppBridge>().set_status(message));
    }

    /// A video that cannot be read reports it for every frame asked for: say
    /// it once.
    fn show_render_error(&self, message: String) {
        if *self.render_error.borrow() != message {
            self.set_error(message.as_str());
            *self.render_error.borrow_mut() = message;
        }
    }

    /// Says once that the graphics card cannot decode video, after any notice
    /// about the project itself.
    fn note_gpu(&self) {
        // Building proxies tries the card too, but says nothing if it fails.
        if self.gpu_note_shown.get()
            || !crate::video::hardware_decoding()
            || !crate::video::hardware_failed()
        {
            return;
        }
        self.with_ui(|ui| {
            let app = ui.global::<AppBridge>();
            app.set_hw_failed(true);
            if app.get_notice().is_empty() {
                self.gpu_note_shown.set(true);
                self.show_notice(gpu_note(), false);
            }
        });
    }

    fn mark_dirty(&self) {
        // What a voice-over shows is not what was changed.
        self.end_replay();
        self.mark_changed();
    }

    /// The same for changes nobody makes by hand at that moment, such as those
    /// of a job in the background: a voice-over being played goes on.
    fn mark_changed(&self) {
        self.state.borrow_mut().dirty = true;
        self.refresh_title();
    }

    fn refresh_title(&self) {
        let state = self.state.borrow();
        let name = project_name(state.path.as_deref()).unwrap_or_else(|| "Untitled".to_owned());
        let title = if state.dirty {
            format!("{name} •")
        } else {
            name
        };
        self.with_ui(|ui| ui.global::<AppBridge>().set_project_name(title.into()));
    }

    fn refresh_all(&self) {
        self.refresh_title();
        self.refresh_sources();
        self.refresh_clips();
        self.refresh_editor();
        self.refresh_compare_structure();
        self.refresh_compare_frame();
        self.refresh_leaderboard();
        self.refresh_voices();
    }
}

/// Why the processor decodes the video although GPU decoding is on.
fn gpu_note() -> &'static str {
    if crate::sys::lacks_nvidia_decoder() {
        "The graphics card can't decode video yet, so the processor does it. Install the part of the NVIDIA driver for it (on Fedora xorg-x11-drv-nvidia-cuda-libs), or turn off GPU decoding in Settings."
    } else {
        "The graphics card can't decode video here, so the processor does it. To hide this note, turn off GPU decoding in Settings."
    }
}

/// Applies a render-worker result on the UI thread. `slint::Image` is not
/// `Send`, so the worker ships a `SharedPixelBuffer` and it is wrapped here.
pub fn apply_render_event(ui: &AppWindow, event: RenderEvent) {
    with_controller(|c| c.note_gpu());
    match event {
        RenderEvent::Frame {
            target: RenderTarget::Editor,
            buffer,
        } => {
            ui.global::<EditorBridge>()
                .set_frame(Image::from_rgba8(buffer));
        }
        RenderEvent::Frame {
            target: RenderTarget::Compare,
            buffer,
        } => {
            let image = Image::from_rgba8(buffer);
            ui.global::<CompareBridge>().set_frame(image.clone());
            with_controller(|c| {
                c.viewer_frame(&image);
                c.show_waiting_step();
            });
        }
        RenderEvent::Cleared(RenderTarget::Editor) => {
            ui.global::<EditorBridge>().set_frame(Image::default())
        }
        RenderEvent::Cleared(RenderTarget::Compare) => {
            ui.global::<CompareBridge>().set_frame(Image::default())
        }
        RenderEvent::Error { target, message } => {
            let view = match target {
                RenderTarget::Editor => "Editor",
                RenderTarget::Compare => "Compare",
            };
            with_controller(|c| c.show_render_error(format!("{view}: {message}")));
        }
    }
}

fn to_i32<T: TryInto<i32>>(value: T) -> i32 {
    value.try_into().unwrap_or(i32::MAX)
}

fn opt_i32(value: Option<u64>) -> i32 {
    value.map_or(-1, to_i32)
}

/// Converts a Slint row index into a `usize`, rejecting the `-1` "none" sentinel.
fn row(index: i32) -> Option<usize> {
    usize::try_from(index).ok()
}

fn format_seconds(seconds: f64) -> String {
    let sign = if seconds < 0.0 { "-" } else { "+" };
    let s = seconds.abs();
    format!("{sign}{:02}:{:06.3}", (s / 60.0).floor() as u64, s % 60.0)
}

/// Next shuttle speed for J/K/L: repeated presses double up to 8×; the
/// opposite key first reverses at 1×.
fn next_shuttle(current: i32, key: i32) -> i32 {
    match key.signum() {
        0 => 0,
        1 if current > 0 => (current * 2).min(8),
        1 => 1,
        _ if current < 0 => (current * 2).max(-8),
        _ => -1,
    }
}
