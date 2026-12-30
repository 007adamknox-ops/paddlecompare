//! Preferences kept between runs (`$XDG_CONFIG_HOME/paddlecompare/settings.json`)
//! and the Settings page that edits them.
//!
//! The page edits the bridges' own properties (so the quick toggles on the
//! Overlay & Compare strips and the page always agree); whenever anything
//! changes the current values are read back from the UI and written out if
//! they differ from what is on disk.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, TimerMode};

use super::Controller;
use super::session::write_atomic;
use crate::{AppBridge, AppWindow, CompareBridge, EditorBridge, SettingsBridge};

fn settings_file() -> Option<PathBuf> {
    crate::dirs::config().map(|d| d.join("settings.json"))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // Video
    pub hardware_decoding: bool,
    /// Missing from a file means the file predates 540p, where 1 was the
    /// default (1080p); `sanitized` moves it to the current list.
    #[serde(default = "old_default_proxy")]
    pub proxy_index: i32,
    /// Which list `proxy_index` refers to: 0 = the old three sizes (720p,
    /// 1080p, full), 2 = the current list that starts with 540p.
    #[serde(default)]
    pub proxy_list: u32,
    // General
    /// Minutes between crash-recovery saves; 0 = off.
    pub autosave_minutes: i32,
    /// Opacity a clip gets when added as a new comparison layer.
    pub layer_opacity: f32,
    // Bow & stern points (Clip Editor)
    /// Opacity of keys on other frames while placing keys.
    pub key_opacity: f32,
    /// Point size multiplier.
    pub key_size: f32,
    /// While placing keys, show only this frame's key (no other keys, no track line).
    pub clean_keys: bool,
    /// Draw the track line in the Clip Editor.
    pub editor_track_line: bool,
    /// Border around the picture for points that have left it (share of the frame).
    pub key_border: f32,
    /// Frames to step after placing the stern (also the auto-track key spacing).
    pub hull_step: i32,
    // Zoom-follow defaults for new zoom paths
    pub zoom_fill: f32,
    pub zoom_smoothing: f32,
    // Overlay & Compare display
    pub show_track_line: bool,
    pub show_pitch: bool,
    pub show_sync_markers: bool,
    pub show_gates: bool,
    pub show_water: bool,
    pub show_hud: bool,
    pub show_notes: bool,
    pub mirror_drawings: bool,
    /// Thickness multiplier for every overlay line (both tabs and exports).
    pub line_scale: f32,
    /// Runs of different shapes beside each other: 0 dark bars, 1 all get the
    /// shape of the lowest layer.
    pub one_shape: i32,
    // Appearance
    pub light_theme: bool,
    /// How the window is drawn: 0 automatic, 1 graphics card, 2 processor.
    /// Used from the next start.
    pub renderer: i32,
    /// Use the proxy files when playback cannot keep up.
    pub ease_playback: bool,
    /// Build proxy files in the background after importing videos.
    pub auto_proxies: bool,
    /// Most space proxy files may take, in GB; 0 = no limit.
    pub proxy_limit_gb: i32,
    /// Play the sound of the video (speaker button).
    pub play_sound: bool,
    /// How loud the videos, and the voice notes and voice-overs, are: playing
    /// and in exports, 0 to 1.
    pub video_volume: f32,
    pub voice_volume: f32,
    /// How large the text of notes is: 0 small, 1 medium, 2 large, 3 very large.
    pub note_size: i32,
    /// How fast the drawings of a new note come up, by its place in the list.
    pub note_pen: i32,
    /// Text and line size on the pop-out viewer.
    pub viewer_scale: f32,
    /// Ask GitHub for a new version when the app starts.
    pub check_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hardware_decoding: false,
            proxy_index: super::default_proxy(),
            proxy_list: 2,
            autosave_minutes: 1,
            layer_opacity: 0.5,
            key_opacity: 0.3,
            key_size: 1.0,
            clean_keys: false,
            editor_track_line: true,
            key_border: 0.15,
            hull_step: 5,
            zoom_fill: 0.45,
            zoom_smoothing: 0.5,
            show_track_line: true,
            show_pitch: true,
            show_sync_markers: true,
            show_gates: true,
            show_water: true,
            show_hud: true,
            show_notes: true,
            mirror_drawings: true,
            line_scale: 1.0,
            one_shape: 0,
            light_theme: false,
            renderer: 0,
            ease_playback: true,
            auto_proxies: true,
            proxy_limit_gb: 20,
            play_sound: true,
            video_volume: 1.0,
            voice_volume: 1.0,
            note_size: 1,
            note_pen: crate::model::PenPace::default().index(),
            viewer_scale: 1.5,
            check_updates: true,
        }
    }
}

fn old_default_proxy() -> i32 {
    1
}

impl Settings {
    /// Keeps hand-edited or old files within sensible ranges.
    fn sanitized(mut self) -> Self {
        if self.proxy_list < 2 {
            // 540p was added in front of the old list.
            self.proxy_index += 1;
            self.proxy_list = 2;
        }
        self.proxy_index = self
            .proxy_index
            .clamp(0, super::PROXY_WIDTHS.len() as i32 - 1);
        self.autosave_minutes = self.autosave_minutes.clamp(0, 60);
        self.layer_opacity = self.layer_opacity.clamp(0.0, 1.0);
        self.key_opacity = self.key_opacity.clamp(0.0, 1.0);
        self.key_size = self.key_size.clamp(0.5, 3.0);
        self.key_border = self.key_border.clamp(0.0, 0.3);
        self.hull_step = self.hull_step.clamp(0, 100);
        self.zoom_fill = self.zoom_fill.clamp(0.15, 0.9);
        self.zoom_smoothing = self.zoom_smoothing.clamp(0.0, 2.0);
        self.line_scale = self.line_scale.clamp(0.5, 3.0);
        self.one_shape = self.one_shape.clamp(0, 1);
        self.renderer = self.renderer.clamp(0, 2);
        self.proxy_limit_gb = self.proxy_limit_gb.clamp(0, 10_000);
        self.video_volume = self.video_volume.clamp(0.0, 1.0);
        self.voice_volume = self.voice_volume.clamp(0.0, 1.0);
        self.note_size = self.note_size.clamp(0, 3);
        self.note_pen = self.note_pen.clamp(0, 5);
        self.viewer_scale = self.viewer_scale.clamp(1.0, 3.0);
        self
    }
}

thread_local! {
    /// Whether this run draws the window on the processor.
    static DRAWS_ON_CPU: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// What is on disk, so unchanged values are not rewritten.
    static SAVED: RefCell<Option<Settings>> = const { RefCell::new(None) };
}

/// What the settings file holds: the defaults if there is none, and `Err`
/// with the reason if there is one that cannot be read.
fn read_file(file: &Path) -> Result<Settings, String> {
    match fs::read_to_string(file) {
        Ok(text) => serde_json::from_str::<Settings>(&text)
            .map(Settings::sanitized)
            .map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default().sanitized()),
        Err(e) => Err(e.to_string()),
    }
}

/// The saved settings, or the defaults.
pub fn load() -> Settings {
    settings_file()
        .and_then(|f| read_file(&f).ok())
        .unwrap_or_default()
        .sanitized()
}

/// Moves a settings file that cannot be read out of the way, so the next save
/// does not wipe it out. Returns what to tell the user.
fn keep_damaged(file: &Path) -> Option<String> {
    let why = read_file(file).err()?;
    let kept = file
        .parent()
        .map(|d| super::session::free_file(d, "settings-damaged"))?;
    let place = match fs::rename(file, &kept) {
        Ok(()) => format!("The old file was kept as {}", kept.display()),
        Err(_) => format!("The file is {}", file.display()),
    };
    Some(format!(
        "Your settings could not be read, so they are back to the defaults. {place} ({why})"
    ))
}

/// Applies saved preferences that must be in place before decoders and the
/// window open.
pub fn apply_startup() {
    let settings = load();
    crate::video::set_hardware_decoding(settings.hardware_decoding);
    // An explicit SLINT_BACKEND wins over the setting.
    if std::env::var_os("SLINT_BACKEND").is_some() {
        return;
    }
    let on_cpu = draws_on_cpu(settings.renderer, crate::sys::has_gpu());
    let name = if on_cpu { "software" } else { "femtovg" };
    // If that renderer cannot start, Slint picks one that can.
    if slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name(name.into())
        .select()
        .is_ok()
    {
        DRAWS_ON_CPU.with(|c| c.set(on_cpu));
    }
}

fn draws_on_cpu(choice: i32, has_gpu: bool) -> bool {
    match choice {
        1 => false,
        2 => true,
        _ => !has_gpu,
    }
}

/// The current settings as shown in the UI.
pub fn read(ui: &AppWindow) -> Settings {
    let s = ui.global::<SettingsBridge>();
    let a = ui.global::<AppBridge>();
    let c = ui.global::<CompareBridge>();
    let e = ui.global::<EditorBridge>();
    Settings {
        hardware_decoding: a.get_hw_decode(),
        proxy_index: a.get_proxy_index(),
        proxy_list: 2,
        autosave_minutes: s.get_autosave_minutes(),
        layer_opacity: s.get_layer_opacity(),
        key_opacity: s.get_key_opacity(),
        key_size: s.get_key_size(),
        clean_keys: s.get_clean_keys(),
        editor_track_line: s.get_editor_track_line(),
        key_border: s.get_key_border(),
        hull_step: e.get_hull_step(),
        zoom_fill: s.get_zoom_fill(),
        zoom_smoothing: s.get_zoom_smoothing(),
        show_track_line: c.get_show_trails(),
        show_pitch: c.get_show_hull(),
        show_sync_markers: c.get_show_markers(),
        show_gates: c.get_show_gates(),
        show_water: c.get_show_water(),
        show_hud: c.get_show_hud(),
        show_notes: ui.global::<crate::NotesBridge>().get_show(),
        mirror_drawings: c.get_mirror_drawings(),
        line_scale: s.get_line_scale(),
        one_shape: s.get_one_shape(),
        light_theme: s.get_light_theme(),
        renderer: s.get_renderer(),
        ease_playback: a.get_ease_playback(),
        auto_proxies: s.get_auto_proxies(),
        proxy_limit_gb: s.get_proxy_limit_gb(),
        play_sound: a.get_sound_on(),
        video_volume: s.get_video_volume(),
        voice_volume: s.get_voice_volume(),
        note_size: ui.global::<crate::NotesBridge>().get_usual_size(),
        note_pen: ui.global::<crate::NotesBridge>().get_usual_pen_pace(),
        viewer_scale: s.get_viewer_scale(),
        check_updates: s.get_check_updates(),
    }
    .sanitized()
}

fn push(ui: &AppWindow, v: &Settings) {
    let s = ui.global::<SettingsBridge>();
    let a = ui.global::<AppBridge>();
    let c = ui.global::<CompareBridge>();
    let e = ui.global::<EditorBridge>();
    a.set_hw_decode(crate::video::hardware_decoding());
    a.set_proxy_index(v.proxy_index);
    s.set_autosave_minutes(v.autosave_minutes);
    s.set_layer_opacity(v.layer_opacity);
    s.set_key_opacity(v.key_opacity);
    s.set_key_size(v.key_size);
    s.set_clean_keys(v.clean_keys);
    s.set_editor_track_line(v.editor_track_line);
    s.set_key_border(v.key_border);
    e.set_hull_step(v.hull_step);
    s.set_zoom_fill(v.zoom_fill);
    s.set_zoom_smoothing(v.zoom_smoothing);
    e.set_zoom_fill(v.zoom_fill);
    e.set_zoom_smoothing(v.zoom_smoothing);
    c.set_show_trails(v.show_track_line);
    c.set_show_hull(v.show_pitch);
    c.set_show_markers(v.show_sync_markers);
    c.set_show_gates(v.show_gates);
    c.set_show_water(v.show_water);
    c.set_show_hud(v.show_hud);
    ui.global::<crate::NotesBridge>().set_show(v.show_notes);
    c.set_mirror_drawings(v.mirror_drawings);
    s.set_line_scale(v.line_scale);
    s.set_one_shape(v.one_shape);
    s.set_light_theme(v.light_theme);
    s.set_renderer(v.renderer);
    a.set_ease_playback(v.ease_playback);
    s.set_auto_proxies(v.auto_proxies);
    s.set_proxy_limit_gb(v.proxy_limit_gb);
    if a.get_sound_on() != v.play_sound {
        a.set_sound_on(v.play_sound);
        c.set_export_sound(v.play_sound);
    }
    s.set_video_volume(v.video_volume);
    s.set_voice_volume(v.voice_volume);
    set_volumes(v);
    ui.global::<crate::NotesBridge>()
        .set_usual_size(v.note_size);
    ui.global::<crate::NotesBridge>()
        .set_usual_pen_pace(v.note_pen);
    s.set_viewer_scale(v.viewer_scale);
    s.set_check_updates(v.check_updates);
}

/// What plays now gets louder or quieter at once.
fn set_volumes(v: &Settings) {
    #[cfg(feature = "ffmpeg")]
    {
        crate::sound::VIDEOS.set(v.video_volume);
        crate::sound::VOICES.set(v.voice_volume);
    }
    #[cfg(not(feature = "ffmpeg"))]
    let _ = v;
}

/// Writes the UI's current settings to disk if they changed.
pub fn save(ui: &AppWindow) {
    let now = read(ui);
    let changed = SAVED.with(|s| s.borrow().as_ref() != Some(&now));
    if !changed {
        return;
    }
    if let (Some(file), Ok(text)) = (settings_file(), serde_json::to_string_pretty(&now)) {
        let _ = write_atomic(&file, &text);
    }
    SAVED.with(|s| *s.borrow_mut() = Some(now));
}

/// The settings last written to disk (what undo tracks: slider previews are
/// not steps of their own).
pub(super) fn saved() -> Option<Settings> {
    SAVED.with(|s| s.borrow().clone())
}

/// Puts back earlier settings (undo / redo). The preview size and hardware
/// decoding are left alone: they reopen every decoder and are on the toolbar.
pub(super) fn restore(c: &Rc<Controller>, v: &Settings) {
    let Some(ui) = c.ui.upgrade() else { return };
    let keep = read(&ui);
    let v = Settings {
        hardware_decoding: keep.hardware_decoding,
        proxy_index: keep.proxy_index,
        ..v.clone()
    };
    push(&ui, &v);
    apply(c, true);
}

/// Current settings without touching the UI (falls back to defaults).
pub(super) fn current(c: &Controller) -> Settings {
    c.ui.upgrade()
        .map_or_else(Settings::default, |ui| read(&ui))
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    if let Some(problem) = settings_file().and_then(|f| keep_damaged(&f)) {
        ctrl.set_error(problem);
    }
    let saved = load();
    push(ui, &saved);
    SAVED.with(|s| *s.borrow_mut() = Some(saved.clone()));
    ctrl.engine
        .set_options(super::proxy_options(saved.proxy_index));
    restart_autosave(ctrl, saved.autosave_minutes);

    let s = ui.global::<SettingsBridge>();
    s.set_version(env!("CARGO_PKG_VERSION").into());
    s.set_author(env!("CARGO_PKG_AUTHORS").into());
    s.set_drawing_on_cpu(DRAWS_ON_CPU.with(std::cell::Cell::get));
    on!(ctrl, s, on_changed, |c| apply(&c, true));
    on!(ctrl, s, on_preview, |c| apply(&c, false));
    on!(ctrl, s, on_volume_moved, |c| set_volumes(&current(&c)));
    on!(ctrl, s, on_volume_chosen, |c| {
        set_volumes(&current(&c));
        c.with_ui(save);
    });
    on!(ctrl, s, on_reset, |c| {
        let Some(ui) = c.ui.upgrade() else { return };
        let keep = read(&ui);
        // Video choices stay as they are; they are on the toolbar too.
        let fresh = Settings {
            hardware_decoding: keep.hardware_decoding,
            proxy_index: keep.proxy_index,
            ..Settings::default()
        };
        push(&ui, &fresh);
        ui.global::<SettingsBridge>().invoke_changed();
        c.set_status("Settings reset to their defaults");
    });
    on!(ctrl, s, on_clear_recent, |c| {
        super::session::clear_recent();
        c.refresh_recent();
        c.set_status("Recent projects list cleared");
    });
}

/// Applies the UI's settings everywhere; `save` also writes them to disk.
fn apply(c: &Rc<Controller>, save: bool) {
    let Some(ui) = c.ui.upgrade() else { return };
    let before = SAVED.with(|s| s.borrow().clone()).unwrap_or_default();
    let now = read(&ui);
    // New zoom paths start from the defaults.
    let e = ui.global::<EditorBridge>();
    if !e.get_zoom_enabled() {
        e.set_zoom_fill(now.zoom_fill);
        e.set_zoom_smoothing(now.zoom_smoothing);
    }
    if save {
        if before.autosave_minutes != now.autosave_minutes {
            restart_autosave(c, now.autosave_minutes);
        }
        self::save(&ui);
    }
    c.refresh_editor_overlay();
    c.sync_viewer();
    c.state.borrow_mut().compare.tele_points.clear();
    c.refresh_compare_frame();
}

fn restart_autosave(ctrl: &Rc<Controller>, minutes: i32) {
    ctrl.autosave_timer.stop();
    if minutes <= 0 {
        return;
    }
    let weak = Rc::downgrade(ctrl);
    let every = Duration::from_secs(60 * u64::from(minutes.unsigned_abs()));
    ctrl.autosave_timer
        .start(TimerMode::Repeated, every, move || {
            if let Some(c) = weak.upgrade() {
                let _ = c.autosave();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_choice_overrides_detection() {
        assert!(draws_on_cpu(0, false) && !draws_on_cpu(0, true));
        assert!(draws_on_cpu(2, true) && !draws_on_cpu(1, false));
    }

    #[test]
    fn a_damaged_file_is_kept_and_reported() {
        let dir = std::env::temp_dir().join(format!("rvc-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("settings.json");
        assert_eq!(keep_damaged(&file), None, "no file yet is no damage");
        fs::write(&file, r#"{"light_theme":true}"#).expect("write");
        assert_eq!(keep_damaged(&file), None);
        assert!(read_file(&file).expect("fine").light_theme);
        for (n, kept) in ["settings-damaged.json", "settings-damaged-2.json"]
            .into_iter()
            .enumerate()
        {
            let text = format!("{{\"light_theme\":tru {n}");
            fs::write(&file, &text).expect("write");
            let told = keep_damaged(&file).expect("reported");
            assert!(told.contains(kept) && !file.exists(), "{told}");
            assert_eq!(fs::read_to_string(dir.join(kept)).expect("kept"), text);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_files_keep_their_choice_and_get_defaults() {
        // The settings file used to hold only the GPU choice.
        let old = serde_json::from_str::<Settings>(r#"{"hardware_decoding":true}"#)
            .expect("parse")
            .sanitized();
        assert!(old.hardware_decoding);
        // An old "Proxy 1080p" (index 1 of three) stays 1080p in the longer list.
        let p = serde_json::from_str::<Settings>(r#"{"proxy_index":1}"#)
            .expect("parse")
            .sanitized();
        assert_eq!(
            super::super::PROXY_WIDTHS[p.proxy_index as usize],
            Some(1920)
        );
        // The default preview size depends on the computer.
        assert_eq!(
            super::super::PROXY_WIDTHS[old.proxy_index as usize],
            Some(1920)
        );
        assert_eq!(
            Settings {
                hardware_decoding: false,
                proxy_index: Settings::default().proxy_index,
                ..old.clone()
            },
            Settings::default()
        );
        // Out-of-range hand edits are pulled back in.
        let wild: Settings =
            serde_json::from_str(r#"{"key_opacity":4.0,"key_size":0.0,"proxy_index":99}"#)
                .expect("parse");
        let s = wild.sanitized();
        assert_eq!(s.key_opacity, 1.0);
        assert_eq!(s.key_size, 0.5);
        assert!(usize::try_from(s.proxy_index).is_ok_and(|i| i < crate::app::PROXY_WIDTHS.len()));
    }
}
