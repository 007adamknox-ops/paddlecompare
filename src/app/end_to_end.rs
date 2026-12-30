//! The whole app without a screen: its real window and controller, driven the
//! way a user would through one session, a crash and the next sessions.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::{Duration, Instant};
use std::{env, fs};

use i_slint_backend_testing::{AccessibleRole, ElementQuery};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model};

use super::Controller;
use super::session::RecoverySlot;
use crate::engine::RenderEngine;
use crate::export::{ExportEvent, ExportFrame, ExportJob, ExportKind};
use crate::model::{HullKeyFrame, Project, Pt};
use crate::updates::Update;
use crate::{
    AppBridge, AppWindow, CompareBridge, EditorBridge, LeaderboardBridge, NoteArea, NoteItem,
    NotesBridge, ResultsBridge, SettingsBridge, TeleTool, VoiceBridge,
};

const DIR: &str = "RVC_TEST_DIR";

mod any_order;
mod several;
mod shapes;
mod theatre;
mod together;

/// A test video with a tone; `false` if there is no ffmpeg program here.
fn video(path: &Path, picture: &str, rate: u32, seconds: u32, tone: u32) -> bool {
    Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc2=size={picture}:rate={rate}:duration={seconds}"),
        ])
        .args([
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency={tone}:duration={seconds}"),
            "-c:v",
            "mpeg4",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(path)
        .status()
        .is_ok_and(|s| s.success())
}

/// A red and blue boat 120 px long with its paddler, that goes behind a rock
/// wider than itself. The tracker loses it there.
fn rock_video(path: &Path) -> bool {
    Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg("color=c=0x6b7568:size=640x360:rate=25:duration=6")
        .args(["-f", "lavfi", "-i"])
        .arg("color=c=0xd02020:size=120x16:rate=25:duration=6")
        .args(["-filter_complex", "[1]pad=120:56:0:40:0x6b7568,drawbox=x=60:y=40:w=60:h=16:color=0x2846dc:t=fill,drawbox=x=46:y=8:w=18:h=32:color=0xf0c828:t=fill[b];[0][b]overlay=x='40+60*t':y=132:eval=frame,drawbox=x=260:y=60:w=200:h=240:color=0x8a8076:t=fill"])
        .args(["-c:v", "mpeg4", "-q:v", "3"])
        .arg(path)
        .status()
        .is_ok_and(|s| s.success())
}

/// A stand-in for a program the app runs.
fn program(path: &Path, script: &str) {
    fs::write(path, format!("#!/bin/sh\n{script}\n")).expect("program");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("program");
}

/// Runs the ignored test `name` in a process of its own: Slint has one event
/// loop per process, and the app's folders are chosen by environment
/// variables. `prepare` fills the test's folder first.
fn run_apart(name: &str, prepare: impl FnOnce(&Path) -> bool) {
    let folder = name.replace("::", "-");
    let dir = env::temp_dir().join(format!("rvc-{folder}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("bin")).expect("dir");
    if !prepare(&dir) {
        return; // no ffmpeg program here
    }
    // Never the speakers or the microphone of this computer: a test that has
    // no stand-ins of its own is silent.
    for (name, script) in [("pw-cat", "exec cat > /dev/null"), ("pw-record", "exit 1")] {
        let own = dir.join("bin").join(name);
        if !own.exists() {
            program(&own, script);
        }
    }
    let path = env::join_paths(
        std::iter::once(dir.join("bin"))
            .chain(env::split_paths(&env::var_os("PATH").unwrap_or_default())),
    )
    .expect("path");
    let run = Command::new(env::current_exe().expect("test program"))
        .args([
            &format!("app::end_to_end::{name}"),
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(DIR, &dir)
        .env("PATH", path)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        // No graphics card can decode video with these.
        .env("CUDA_VISIBLE_DEVICES", "")
        .env("LIBVA_DRIVERS_PATH", dir.join("bin"))
        .env("LIBVA_DRIVER_NAME", "none")
        // No file dialogs on the screen: without the desktop's own, the app
        // runs `zenity`, and a test can have a stand-in for that.
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nowhere")
        .output()
        .expect("start");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
    assert!(
        run.status.success() && text.contains("SESSION COMPLETE"),
        "{text}"
    );
    assert!(
        !["vaapi", "cuda"]
            .iter()
            .any(|w| text.to_lowercase().contains(w)),
        "FFmpeg complained about the graphics card: {text}"
    );
}

/// The other half of [`run_apart`]: plays `script` inside the event loop.
fn play<F: Future<Output = ()> + 'static>(script: impl FnOnce(PathBuf) -> F + 'static) {
    let Some(dir) = env::var_os(DIR).map(PathBuf::from) else {
        return;
    };
    // Never the user's own folders.
    assert!(crate::dirs::data().is_some_and(|d| d.starts_with(&dir)));
    i_slint_backend_testing::init_integration_test_with_system_time();
    crate::video::init_backend().expect("video");
    slint::spawn_local(async move {
        script(dir).await;
        println!("SESSION COMPLETE");
        let _ = slint::quit_event_loop();
    })
    .expect("event loop");
    slint::run_event_loop_until_quit().expect("event loop");
}

/// The sound goes to a stand-in that writes it to files.
#[test]
fn the_app_from_import_to_reopening() {
    run_apart("session", |dir| {
        let event = dir.join("event");
        fs::create_dir_all(&event).expect("dir");
        program(
            &dir.join("bin/pw-cat"),
            &format!("exec cat > '{}'/sound-$$.raw", dir.display()),
        );
        video(&event.join("run1.mp4"), "320x180", 25, 4, 440)
            && video(&event.join("run2.mp4"), "320x180", 50, 4, 660)
    });
}

#[test]
fn background_work_stays_with_its_clip_and_project() {
    run_apart("jobs", |dir| {
        let made = video(&dir.join("long.mp4"), "1280x720", 25, 12, 440)
            && video(&dir.join("short.mp4"), "320x180", 25, 2, 440)
            && rock_video(&dir.join("rock.mp4"));
        // Stands in for a long VMAF measurement.
        program(
            &dir.join("bin/ffmpeg"),
            &format!("echo $$ >> '{}'/measuring\nexec sleep 60", dir.display()),
        );
        made
    });
}

#[test]
fn closing_the_window_ends_the_app_with_the_viewer_open() {
    run_apart("closing", |_| true);
}

#[test]
fn nothing_unsaved_is_lost_unasked() {
    run_apart("keeping", |dir| {
        video(&dir.join("a.mp4"), "320x180", 25, 4, 440)
    });
}

/// The sound output goes away while a video plays, as when headphones are
/// unplugged. This stand-in lasts for some three seconds of sound, and once
/// there is a file `broken` for none.
#[test]
fn the_sound_comes_back_after_its_output_went_away() {
    run_apart("unplugging", |dir| {
        program(
            &dir.join("bin/pw-cat"),
            &format!(
                "cd '{}'\ntest -e broken && exit 1\nexec head -c 1200000 > sound-$$.raw",
                dir.display()
            ),
        );
        video(&dir.join("a.mp4"), "320x180", 25, 2, 440)
    });
}

/// The installer's own program is a stand-in that writes down what it is told.
#[test]
fn an_update_never_closes_work_unasked() {
    run_apart("updating", |dir| {
        fs::create_dir_all(dir.join("app")).expect("dir");
        program(
            &dir.join("app/Update"),
            &format!(
                "printf '%s\\n' \"$@\" > '{0}'/told.part\nmv '{0}'/told.part '{0}'/told",
                dir.display()
            ),
        );
        true
    });
}

/// The file dialog is a stand-in that waits for the test's `answer`.
#[test]
fn a_project_is_saved_under_its_own_name() {
    run_apart("saving", |dir| {
        program(
            &dir.join("bin/zenity"),
            &format!(
                "cd '{}'\ntouch asked\nwhile [ ! -f answer ]; do sleep 0.05; done\ncat answer\nrm answer asked",
                dir.display()
            ),
        );
        video(&dir.join("run.mp4"), "320x180", 25, 4, 440)
            && video(&dir.join("shorter.mp4"), "320x180", 25, 2, 440)
    });
}

#[test]
fn open_lists_keep_the_keyboard() {
    run_apart("lists", |_| true);
}

#[test]
fn the_clip_editor_fits_in_the_smallest_window() {
    run_apart("small_window", |_| true);
}

#[test]
fn slow_playback_uses_the_small_copies() {
    run_apart("slow_playback", |dir| {
        video(&dir.join("a.mp4"), "1920x1080", 25, 6, 440)
            && video(&dir.join("b.mp4"), "1920x1080", 25, 6, 880)
    });
}

/// The file dialog is a stand-in that chooses what is written in `answer`.
#[test]
fn a_project_goes_to_somebody_else_in_one_file() {
    run_apart("sharing", |dir| {
        fs::create_dir_all(dir.join("mail")).expect("dir");
        program(
            &dir.join("bin/zenity"),
            &format!("cat '{}/answer'", dir.display()),
        );
        video(&dir.join("a.mp4"), "320x180", 25, 8, 440)
            && video(&dir.join("b.mp4"), "320x180", 25, 4, 880)
    });
}

#[test]
fn notes_belong_to_a_moment_of_a_run() {
    run_apart("notes", |dir| {
        video(&dir.join("a.mp4"), "320x180", 25, 8, 440)
            && video(&dir.join("b.mp4"), "320x180", 50, 6, 880)
    });
}

#[test]
fn a_note_being_written_is_never_lost_unasked() {
    run_apart("typing", |dir| {
        video(&dir.join("a.mp4"), "320x180", 25, 8, 440)
            && video(&dir.join("b.mp4"), "320x180", 50, 6, 880)
    });
}

/// The file dialog is a stand-in that chooses what is written in `answer`.
#[test]
fn official_times_come_beside_the_measured_ones() {
    run_apart("official", |dir| {
        program(
            &dir.join("bin/zenity"),
            &format!("cat '{}/answer'", dir.display()),
        );
        let list = crate::results::tests::race_pdf();
        fs::write(dir.join("results.pdf"), &list).expect("list");
        fs::write(dir.join("half.pdf"), &list[..list.len() / 2]).expect("half");
        video(&dir.join("run.mp4"), "320x180", 25, 4, 440)
    });
}

/// The microphone is a stand-in with a tone of 440 Hz, or gives nothing once
/// there is a file `broken`; the file dialog one that chooses what is written
/// in `answer`.
#[test]
fn a_coach_talks_over_the_comparison() {
    run_apart("speaking", |dir| {
        let at = dir.display();
        program(
            &dir.join("bin/pw-cat"),
            &format!("exec cat > '{at}'/sound-$$.raw"),
        );
        program(
            &dir.join("bin/pw-record"),
            &format!(
                "test -e '{at}/broken' && exit 1\nexec ffmpeg -v error -re -f lavfi -i 'sine=frequency=440:sample_rate=48000:samples_per_frame=480' -af volume=12dB -ac 1 -f f32le -flush_packets 1 -"
            ),
        );
        program(&dir.join("bin/zenity"), &format!("cat '{at}/answer'"));
        video(&dir.join("a.mp4"), "320x180", 25, 6, 880)
            && video(&dir.join("b.mp4"), "320x180", 25, 6, 880)
    });
}

struct App {
    ui: AppWindow,
    c: Rc<Controller>,
}

/// Starts the app the way `main` does.
fn start() -> App {
    let ui = AppWindow::new().expect("window");
    let weak = ui.as_weak();
    let engine = RenderEngine::spawn(super::proxy_options(super::default_proxy()), move |event| {
        let weak = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                super::apply_render_event(&ui, event);
            }
        });
    })
    .expect("engine");
    let c = Controller::install(&ui, engine).expect("controller");
    ui.show().expect("show");
    App { ui, c }
}

async fn wait(ms: u64) {
    let (tx, rx) = futures_channel::oneshot::channel();
    slint::Timer::single_shot(Duration::from_millis(ms), move || {
        let _ = tx.send(());
    });
    let _ = rx.await;
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    // Long: a computer with few cores runs all the tests at once.
    let start = Instant::now();
    while !done() {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "waited too long: {what}"
        );
        wait(10).await;
    }
}

impl App {
    fn project(&self) -> Project {
        self.c.state.borrow().project.clone()
    }

    fn status(&self) -> String {
        self.ui.global::<AppBridge>().get_status().into()
    }

    fn title(&self) -> String {
        self.ui.global::<AppBridge>().get_project_name().into()
    }

    fn key(&self, key: impl Into<slint::SharedString>) {
        let text = key.into();
        let window = self.ui.window();
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window.dispatch_event(WindowEvent::KeyReleased { text });
    }

    /// Ctrl+Enter, which writes the note in the open field.
    fn save_note(&self) {
        use slint::platform::Key;
        let window = self.ui.window();
        let text: slint::SharedString = Key::Control.into();
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        self.key(Key::Return);
        window.dispatch_event(WindowEvent::KeyReleased { text });
    }

    fn type_text(&self, text: &str) {
        text.chars().for_each(|c| self.key(c));
    }

    /// Where a control is, by what a screen reader calls it.
    fn place(&self, label: &str) -> [f32; 4] {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&self.ui, label)
            .next()
            .map(|e| place(&e))
            .unwrap_or_else(|| panic!("no control called {label}"))
    }

    /// Goes to a control with the Tab key, and presses it with Space.
    async fn press_by_key(&self, label: &str) {
        let to = self.place(label);
        for _ in 0..200 {
            self.key(slint::platform::Key::Tab);
            wait(1).await;
            let ring = ElementQuery::from_root(&self.ui)
                .match_descendants()
                .match_type_name("FocusRing")
                .find_all()
                .into_iter()
                // Its frame is only there with the keyboard.
                .find(|r| r.query_descendants().find_first().is_some());
            if ring.is_some_and(|r| place(&r) == to) {
                self.key(" ");
                wait(20).await;
                return;
            }
        }
        panic!("Tab does not reach {label}");
    }

    /// Opens a workspace. Without a screen Slint does not notice the change
    /// by itself, so the app is told.
    fn show_tab(&self, tab: i32) {
        self.ui.set_current_tab(tab);
        self.ui.global::<AppBridge>().invoke_tab_changed(tab);
    }

    /// Cuts a clip from video `source`: in, sync and out frames.
    fn cut(&self, source: i32, name: &str, [i, s, o]: [i32; 3]) {
        let b = self.ui.global::<EditorBridge>();
        b.invoke_select_source(source);
        b.invoke_new_clip();
        b.invoke_jump_to(i);
        b.invoke_set_in();
        b.invoke_jump_to(o);
        b.invoke_set_out();
        b.invoke_jump_to(s);
        b.invoke_set_sync();
        b.set_clip_name(name.into());
        b.invoke_save_clip();
    }

    /// Buttons, fields, lists and sliders without a name for a screen reader.
    fn unnamed_controls(&self) -> Vec<String> {
        let roles = [
            AccessibleRole::Button,
            AccessibleRole::Checkbox,
            AccessibleRole::Slider,
            AccessibleRole::Tab,
            AccessibleRole::ListItem,
            AccessibleRole::TextInput,
            AccessibleRole::Combobox,
            AccessibleRole::Spinbox,
        ];
        // "✕" on its own says nothing either.
        let nameless = |e: &i_slint_backend_testing::ElementHandle| {
            !e.accessible_label()
                .is_some_and(|l| l.chars().any(char::is_alphanumeric))
        };
        let mut found: Vec<String> = ElementQuery::from_root(&self.ui)
            .match_descendants()
            .match_predicate(move |e| {
                e.accessible_role().is_some_and(|r| roles.contains(&r)) && nameless(e)
            })
            .find_all()
            .iter()
            .map(|e| {
                let at = e.absolute_position();
                format!(
                    "{} {} “{}” at {:.0}, {:.0}",
                    e.type_name().unwrap_or_default(),
                    e.id().unwrap_or_default(),
                    e.accessible_label().unwrap_or_default(),
                    at.x,
                    at.y
                )
            })
            .collect();
        found.sort();
        found.dedup();
        found
    }
}

/// Left, top, width and height.
fn place(e: &i_slint_backend_testing::ElementHandle) -> [f32; 4] {
    let (at, size) = (e.absolute_position(), e.size());
    [at.x, at.y, size.width, size.height]
}

/// Clicks the button a screen reader calls `label`.
fn press(app: &App, label: &str) {
    let found: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app.ui, label).collect();
    assert!(!found.is_empty(), "no control called {label}");
    found[0].invoke_accessible_default_action();
}

/// Clicks a button of the popup with the mouse, as a person does.
fn click(app: &App, label: &str) {
    let found = i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app.ui, label);
    let button = found.last().unwrap_or_else(|| panic!("no {label}"));
    let (at, size) = (button.absolute_position(), button.size());
    let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        app.ui.window().dispatch_event(event);
    }
}

/// Drags with the mouse from one place of the window to another.
async fn drag(app: &App, from: (f32, f32), to: (f32, f32)) {
    let button = PointerEventButton::Left;
    let at = |part: f32| {
        let along = |a: f32, b: f32| a + (b - a) * part;
        LogicalPosition::new(along(from.0, to.0), along(from.1, to.1))
    };
    let send = |event| app.ui.window().dispatch_event(event);
    send(WindowEvent::PointerMoved { position: at(0.0) });
    send(WindowEvent::PointerPressed {
        position: at(0.0),
        button,
    });
    for part in [0.3, 0.6, 1.0] {
        wait(10).await;
        send(WindowEvent::PointerMoved { position: at(part) });
    }
    wait(10).await;
    send(WindowEvent::PointerReleased {
        position: at(1.0),
        button,
    });
    wait(20).await;
}

/// Places of the elements a component calls `id`, for example `Card::title`.
fn places_of(app: &App, id: &str) -> Vec<[f32; 4]> {
    let all = ElementQuery::from_root(&app.ui).match_descendants();
    let mut all: Vec<_> = all.match_id(id).find_all().iter().map(place).collect();
    // The search finds what is repeated more than once.
    let mut seen = Vec::new();
    all.retain(|p| {
        let new = !seen.contains(p);
        seen.push(*p);
        new
    });
    all
}

fn middle([x, y, w, h]: [f32; 4]) -> (f32, f32) {
    (x + w / 2.0, y + h / 2.0)
}

#[test]
#[ignore = "started by the_app_from_import_to_reopening"]
fn session() {
    play(|dir| async move { script(&dir).await });
}

#[test]
#[ignore = "run by background_work_stays_with_its_clip_and_project"]
fn jobs() {
    play(|dir| async move { jobs_script(&dir).await });
}

#[test]
#[ignore = "run by the_sound_comes_back_after_its_output_went_away"]
fn unplugging() {
    play(|dir| async move {
        let app = start();
        let (e, a) = (
            app.ui.global::<EditorBridge>(),
            app.ui.global::<AppBridge>(),
        );
        app.ui.global::<SettingsBridge>().set_auto_proxies(false);
        let video = vec![dir.join("a.mp4")];
        app.c.spawn(move |c| c.import_paths(video));
        until("import", || app.project().sources.len() == 1).await;
        let outputs = || {
            fs::read_dir(&dir)
                .expect("dir")
                .flatten()
                .filter(|f| f.file_name().to_string_lossy().starts_with("sound-"))
                .count()
        };
        e.set_loop_enabled(true);
        e.invoke_toggle_play();
        until("sound", || outputs() == 1).await;
        until("sound on another output", || outputs() == 2).await;
        assert!(e.get_playing() && a.get_sound_on() && a.get_error().is_empty());
        assert!(heard(&dir));
        // An output that never works is not tried for ever, and it is said.
        fs::write(dir.join("broken"), "").expect("write");
        until("the end of trying", || !a.get_sound_on()).await;
        assert!(
            a.get_error().contains("keeps stopping"),
            "{}",
            a.get_error()
        );
        assert!(e.get_playing(), "the picture goes on");
        assert_eq!(outputs(), 2);
        e.invoke_toggle_play();
    });
}

#[test]
#[ignore = "run by nothing_unsaved_is_lost_unasked"]
fn keeping() {
    play(|dir| async move { keeping_script(&dir).await });
}

async fn keeping_script(dir: &Path) {
    let clips = |p: &Project| {
        p.clips
            .iter()
            .map(|c| (c.name.clone(), c.in_frame, c.out_frame))
            .collect::<Vec<_>>()
    };
    let clip = |name: &str, from, to| (name.to_owned(), from, to);
    let kept = || {
        let dir = crate::dirs::data().expect("folder");
        let text = fs::read_to_string(dir.join("recovery.json")).ok()?;
        let recovery: serde_json::Value = serde_json::from_str(&text).expect("json");
        Some(
            recovery["project"]["clips"]
                .as_array()
                .expect("clips")
                .len(),
        )
    };
    let file = dir.join("day.json");
    let app = start();
    let (e, a) = (
        app.ui.global::<EditorBridge>(),
        app.ui.global::<AppBridge>(),
    );
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    let video = vec![dir.join("a.mp4")];
    app.c.spawn(move |c| c.import_paths(video));
    until("import", || app.project().sources.len() == 1).await;
    app.cut(0, "Base", [0, 5, 40]);
    app.c.state.borrow_mut().path = Some(file.clone());
    assert!(Rc::clone(&app.c).save_project(false).await);
    let there = || clips(&Project::load(&file).expect("load"));

    // A name alone is no work, but any mark on a new clip is.
    e.invoke_select_source(0);
    e.set_paddler("Ann".into());
    e.invoke_run_edited();
    assert!(!app.c.has_unsaved_work() && !app.c.autosave());
    e.invoke_jump_to(20);
    e.invoke_toggle_stroke();
    assert!(app.c.has_unsaved_work());
    assert!(app.c.autosave());
    assert_eq!(
        kept(),
        Some(2),
        "the clip being cut is in the recovery file"
    );
    assert_eq!(
        app.project().clips.len(),
        1,
        "but not saved behind one's back"
    );
    app.ui.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(a.get_unsaved_prompt().contains("clip you are cutting"));
    assert!(app.ui.window().is_visible());
    click(&app, "Cancel");
    assert!(a.get_unsaved_prompt().is_empty(), "the button did nothing");
    // Started afresh, there is nothing left to keep.
    e.invoke_new_clip();
    assert!(!app.c.autosave() && kept().is_none());

    // "Save" keeps the clip, up to the end of the video where Out is missing.
    e.set_paddler("Ann".into());
    e.invoke_run_edited();
    e.invoke_jump_to(20);
    e.invoke_set_in();
    assert!(Rc::clone(&app.c).save_project(false).await);
    assert!(
        app.status().contains("without the clip"),
        "{}",
        app.status()
    );
    assert_eq!(there().len(), 1);
    a.invoke_new_project();
    assert!(!a.get_unsaved_prompt().is_empty());
    click(&app, "Save");
    until("a new project", || app.project().sources.is_empty()).await;
    assert_eq!(there(), [clip("Base", 0, 40), clip("Ann - Run", 20, 99)]);

    // "Don't save", but then the other project cannot be opened.
    app.c.open_path(file.clone());
    until("open", || app.project().clips.len() == 2).await;
    app.cut(0, "An hour of work", [7, 8, 30]);
    assert!(app.c.autosave());
    let broken = dir.join("broken.json");
    fs::write(&broken, "{").expect("write");
    let open = |path: &Path| super::open_files(vec![path.to_path_buf()]);
    let asked = || !a.get_unsaved_prompt().is_empty();
    open(&broken);
    until("question", asked).await;
    click(&app, "Don't save");
    until("refusal", || !a.get_error().is_empty()).await;
    assert_eq!(app.project().clips.len(), 3);
    assert_eq!(kept(), Some(3), "the recovery file went too early");
    app.ui.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(asked(), "closed without a question");
    a.invoke_unsaved_cancel();
    // An answer counts for the work as it was, not for what is done later.
    open(&file);
    until("question", asked).await;
    a.invoke_unsaved_discard();
    app.cut(0, "Meanwhile", [7, 8, 30]);
    until("another question", asked).await;
    assert_eq!(app.project().clips.len(), 4);
    a.invoke_unsaved_discard();
    until("open again", || app.project().clips.len() == 2).await;
    assert!(!asked() && kept().is_none());

    // Tracking, which goes on changing the project, does not bring the
    // question back.
    e.invoke_select_clip(0);
    app.c.edit_draft(|ed| {
        ed.draft.hull_keys = vec![HullKeyFrame::manual(
            0,
            Pt::new(0.45, 0.5),
            Pt::new(0.3, 0.5),
        )]
    });
    e.invoke_jump_to(0);
    e.invoke_auto_track();
    assert!(e.get_tracking());
    open(&file);
    until("question", asked).await;
    a.invoke_unsaved_discard();
    let tracked = || !app.project().clips[0].hull_keys.is_empty();
    until("open while tracking", || !tracked() || asked()).await;
    assert!(!asked() && !tracked());

    // The file was changed elsewhere: another window, or a folder in step
    // with another computer.
    let mut other = Project::load(&file).expect("load");
    other.clips[0].name = "From the other window".into();
    other.save(&file).expect("save");
    app.cut(0, "From this window", [7, 8, 30]);
    let theirs = there();
    let replace = || !a.get_confirm_text().is_empty();
    a.invoke_save_project();
    until("the warning", replace).await;
    assert!(a.get_confirm_title().contains("day.json"));
    a.invoke_confirm_no();
    until("answer", || app.status() == "Not saved").await;
    assert_eq!(there(), theirs);
    assert!(app.c.state.borrow().dirty);
    a.invoke_save_project();
    until("the warning again", replace).await;
    a.invoke_confirm_yes();
    until("saved", || !app.c.state.borrow().dirty).await;
    assert_eq!(there(), clips(&app.project()));
    // Its own saves are no news, nor is a file that is gone.
    for gone in [false, true] {
        if gone {
            fs::remove_file(&file).expect("remove");
        }
        app.c.mark_dirty();
        a.invoke_save_project();
        until("saved again", || !app.c.state.borrow().dirty || replace()).await;
        assert!(!replace());
    }

    // Given up on closing, nothing is offered at the next start.
    app.cut(0, "Not wanted", [7, 8, 30]);
    assert!(app.c.autosave());
    assert!(!super::may_quit() && asked());
    app.c.leave();
    app.c.shutdown();
    assert!(kept().is_none());
}

#[test]
#[ignore = "run by an_update_never_closes_work_unasked"]
fn updating() {
    play(|dir| async move { updating_script(&dir).await });
}

#[test]
#[ignore = "run by a_project_is_saved_under_its_own_name"]
fn saving() {
    play(|dir| async move { saving_script(&dir).await });
}

#[test]
#[ignore = "run by open_lists_keep_the_keyboard"]
fn lists() {
    play(|_| async move { lists_script().await });
}

#[test]
#[ignore = "run by the_clip_editor_fits_in_the_smallest_window"]
fn small_window() {
    play(|_| async move { small_window_script().await });
}

#[test]
#[ignore = "run by slow_playback_uses_the_small_copies"]
fn slow_playback() {
    play(|dir| async move { slow_playback_script(&dir).await });
}

#[test]
#[ignore = "run by a_project_goes_to_somebody_else_in_one_file"]
fn sharing() {
    play(|dir| async move { sharing_script(&dir).await });
}

#[test]
#[ignore = "run by notes_belong_to_a_moment_of_a_run"]
fn notes() {
    play(|dir| async move { notes_script(&dir).await });
}

async fn notes_script(dir: &Path) {
    use slint::platform::Key;
    let app = start();
    let (e, k, n) = (
        app.ui.global::<EditorBridge>(),
        app.ui.global::<CompareBridge>(),
        app.ui.global::<NotesBridge>(),
    );
    let (a, s) = (
        app.ui.global::<AppBridge>(),
        app.ui.global::<SettingsBridge>(),
    );
    s.set_auto_proxies(false);
    app.ui
        .window()
        .dispatch_event(WindowEvent::WindowActiveChanged(true));
    let write = async |text: &str| {
        app.key("a");
        assert!(n.get_writing() >= 0, "{}", app.status());
        wait(20).await;
        for c in text.chars() {
            app.key(c);
        }
        app.save_note();
        wait(20).await;
        assert_eq!(n.get_writing(), -1);
    };
    // Frame and text of a clip's notes in the project.
    let notes = |clip: usize| -> Vec<(u64, String)> {
        app.project().clips[clip]
            .moment_notes
            .iter()
            .map(|n| (n.frame, n.text.clone()))
            .collect()
    };
    let note = |frame: u64, text: &str| (frame, text.to_owned());
    let list = |m: slint::ModelRc<NoteItem>| -> Vec<String> {
        m.iter()
            .map(|n| format!("{} {} {}", n.time, n.who, n.text))
            .collect()
    };
    let over = |m: slint::ModelRc<NoteArea>| -> Vec<(f32, String)> {
        m.iter()
            .flat_map(|a| {
                let notes: Vec<_> = a.notes.iter().map(|n| (a.x, n.text.into())).collect();
                notes
            })
            .collect()
    };
    let ticks = |m: slint::ModelRc<crate::TimelineGrip>| m.iter().filter(|g| g.kind == 0).count();
    let s = app.ui.global::<crate::SpeedBridge>();
    let frame = || app.c.state.borrow().editor.frame;
    let master = || app.c.state.borrow().compare.master;

    app.key("a");
    assert_eq!(app.status(), "Select a source video first");
    let videos = vec![dir.join("a.mp4"), dir.join("b.mp4")];
    app.c.spawn(move |c| c.import_paths(videos));
    until("import", || app.project().sources.len() == 2).await;

    // On a clip that is not saved yet; saving keeps it.
    e.invoke_select_source(0);
    e.invoke_new_clip();
    e.invoke_jump_to(35);
    write("Early").await;
    assert!(app.c.has_unsaved_work(), "a note is work");
    for (at, set) in [(10, 0), (180, 1), (30, 2)] {
        e.invoke_jump_to(at);
        match set {
            0 => e.invoke_set_in(),
            1 => e.invoke_set_out(),
            _ => e.invoke_set_sync(),
        }
    }
    e.set_clip_name("One".into());
    e.set_paddler("Ann".into());
    e.invoke_run_edited();
    e.invoke_save_clip();
    assert_eq!(notes(0), [note(35, "Early")]);

    // On a saved one straight into the project, letters that are keys too.
    e.invoke_jump_to(80);
    write("Late, as before.").await;
    assert_eq!(notes(0)[1], note(80, "Late, as before."));
    assert_eq!(app.status(), "Note written");
    assert_eq!(
        list(n.get_clip_notes()),
        ["+00:00.200  Early", "+00:02.000  Late, as before."]
    );
    assert_eq!(ticks(s.get_clip_grips()), 2);
    let shown = || over(n.get_clip_shown());
    // Standing still, each of them for the three seconds it lasts.
    let (early, late) = (
        || (0.0, "Early".to_owned()),
        || (0.0, "Late, as before.".to_owned()),
    );
    assert_eq!(shown(), [early(), late()]);
    app.key(Key::RightArrow);
    assert_eq!(shown(), [early(), late()]);
    for (at, there) in [
        (34, vec![]),
        (79, vec![early()]),
        (109, vec![early(), late()]),
        (110, vec![late()]),
        (155, vec![]),
    ] {
        e.invoke_jump_to(at);
        assert_eq!(shown(), there, "at {at}");
    }
    app.key(",");
    assert_eq!(frame(), 80);
    app.key(",");
    app.key(",");
    assert_eq!(
        (frame(), app.status().as_str()),
        (35, "That was the first note")
    );
    app.key(".");
    assert_eq!(frame(), 80);

    // Undo and redo.
    wait(1200).await;
    app.key("a");
    assert!(n.get_changing());
    assert_eq!(n.get_text(), "Late, as before.");
    // Writing goes on at the end.
    wait(20).await;
    app.key("!");
    assert_eq!(n.get_text(), "Late, as before.!");
    n.set_text("Late".into());
    wait(20).await;
    app.save_note();
    assert_eq!(notes(0)[1], note(80, "Late"));
    wait(1200).await;
    a.invoke_undo();
    assert_eq!(notes(0)[1], note(80, "Late, as before."));
    assert!(list(n.get_clip_notes())[1].ends_with("as before."));
    a.invoke_redo();
    assert_eq!(notes(0)[1], note(80, "Late"));
    assert_eq!(
        app.c.state.borrow().editor.draft.moment_notes[1].text,
        "Late"
    );

    // Esc leaves it as it was, and the keys belong to the video again.
    app.key("a");
    wait(20).await;
    app.key("x");
    app.key(Key::Escape);
    wait(20).await;
    assert_eq!((n.get_writing(), notes(0).len()), (-1, 2));
    app.key(Key::RightArrow);
    assert_eq!((frame(), &notes(0)[1]), (81, &note(80, "Late")));
    // Not outside the clip.
    e.invoke_jump_to(190);
    app.key("a");
    assert_eq!(n.get_writing(), -1);
    assert_eq!(app.status(), "Notes must lie between In and Out");
    // The field goes with its clip.
    e.invoke_jump_to(90);
    app.key("a");
    assert_eq!(n.get_writing(), 0);
    app.cut(1, "Two", [0, 50, 250]);
    assert_eq!((n.get_writing(), notes(1).len()), (-1, 0));

    // Played to, a note stays for a while, also when paused there.
    e.invoke_select_clip(0);
    e.invoke_jump_to(77);
    assert_eq!(shown().len(), 1);
    app.key("l");
    until("both notes", || shown().len() == 2).await;
    until("a later frame", || frame() > 84).await;
    app.key("k");
    assert_eq!(shown().len(), 2);
    app.key(Key::RightArrow);
    assert_eq!(shown().len(), 2);

    // In the comparison: the second video has twice the frames.
    app.show_tab(1);
    k.invoke_add_layer(0);
    k.invoke_add_layer(1);
    k.set_side_tab(3);
    wait(20).await;
    assert_eq!(
        list(n.get_compared_notes()),
        ["+00:00.200 Ann Early", "+00:02.000 Ann Late"]
    );
    app.c.seek_master(25);
    app.key("a");
    assert_eq!((n.get_writing(), n.get_runs().row_count()), (1, 2));
    assert_eq!(n.get_run(), 0);
    wait(20).await;
    press(&app, "Note for Two");
    assert_eq!(n.get_run(), 1);
    wait(20).await;
    for c in "Too far left".chars() {
        app.key(c);
    }
    app.save_note();
    wait(20).await;
    assert_eq!(notes(1), [note(100, "Too far left")]);
    assert_eq!(
        list(n.get_compared_notes())[1],
        "+00:01.000 Two Too far left"
    );
    assert_eq!(ticks(s.get_compared_grips()), 3);
    app.key(".");
    assert_eq!(master(), 50);
    app.key(",");
    assert_eq!(master(), 25);

    // Side by side each is on its own run's picture; the switch hides them,
    // and is remembered.
    let shown = || over(n.get_compared_shown());
    assert_eq!(shown(), [early(), (0.0, "Too far left".into())]);
    k.set_layout(1);
    k.invoke_toggles_changed();
    assert_eq!(shown(), [early(), (0.5, "Too far left".into())]);
    k.set_tool_group(3);
    wait(20).await;
    press(&app, "Notes");
    assert!(shown().is_empty());
    assert!(!super::settings::load().show_notes);
    press(&app, "Notes");
    assert_eq!(shown().len(), 2);

    // The viewer for a second screen has it too, and lets it go with the rest.
    a.invoke_pop_out_viewer();
    let second = || {
        let viewer = app.c.viewer.borrow();
        over(viewer.as_ref().expect("viewer").get_overlay_notes())
    };
    assert_eq!(second(), shown());
    app.c.seek_master(0);
    assert!(second().is_empty());
    app.c.seek_master(25);
    assert_eq!(second().len(), 2);
    app.c
        .viewer
        .borrow_mut()
        .take()
        .expect("viewer")
        .hide()
        .expect("hide");

    // Before its start a run cannot be chosen; the first one can.
    app.c.seek_master(-22);
    app.key("a");
    let can: Vec<bool> = n.get_runs().iter().map(|r| r.can).collect();
    assert_eq!(can, [false, true]);
    assert_eq!(n.get_run(), 1);
    app.key(Key::Escape);
    wait(20).await;

    // From the list, with the clip open in the Clip Editor.
    press(&app, "Change the note: Ann, +00:02.000");
    assert_eq!(
        (master(), n.get_run(), n.get_text().as_str()),
        (50, 0, "Late")
    );
    n.set_text("  Late on the left ".into());
    wait(20).await;
    app.save_note();
    assert_eq!(notes(0)[1], note(80, "Late on the left"));
    assert_eq!(
        app.c.state.borrow().editor.draft.moment_notes[1].text,
        "Late on the left"
    );
    wait(20).await;
    press(&app, "Remove the note: Ann, +00:00.200");
    assert_eq!(notes(0), [note(80, "Late on the left")]);
    assert_eq!(app.c.state.borrow().editor.draft.moment_notes.len(), 1);

    // Everything has a name, also with the field open.
    app.key("a");
    wait(20).await;
    assert_eq!(app.unnamed_controls(), Vec::<String>::new());
    app.key(Key::Escape);
    wait(20).await;
    // Theatre mode has the field and the notes too.
    a.set_theatre(true);
    wait(50).await;
    app.c.seek_master(60);
    app.key("a");
    wait(20).await;
    for c in "Good".chars() {
        app.key(c);
    }
    app.save_note();
    wait(20).await;
    assert_eq!(notes(0)[1], note(90, "Good"));
    a.set_theatre(false);
    wait(20).await;
    app.show_tab(0);
    wait(20).await;
    app.key("a");
    wait(20).await;
    assert_eq!(app.unnamed_controls(), Vec::<String>::new());
    app.key(Key::Escape);

    app.c.state.borrow_mut().dirty = false;
    app.c.shutdown();
    app.ui.hide().expect("hide");
}

#[test]
#[ignore = "run by a_note_being_written_is_never_lost_unasked"]
fn typing() {
    play(|dir| async move { typing_script(&dir).await });
}

async fn typing_script(dir: &Path) {
    use slint::platform::Key;
    let app = start();
    let (e, k, n, a) = (
        app.ui.global::<EditorBridge>(),
        app.ui.global::<CompareBridge>(),
        app.ui.global::<NotesBridge>(),
        app.ui.global::<AppBridge>(),
    );
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    let window = app.ui.window();
    window.dispatch_event(WindowEvent::WindowActiveChanged(true));
    let videos = vec![dir.join("a.mp4"), dir.join("b.mp4")];
    app.c.spawn(move |c| c.import_paths(videos));
    until("import", || app.project().sources.len() == 2).await;
    app.cut(0, "One", [10, 30, 180]);
    app.cut(1, "Two", [0, 50, 250]);
    let notes = |clip: usize| -> Vec<(u64, String)> {
        let notes = app.project().clips[clip].moment_notes.clone();
        notes.into_iter().map(|n| (n.frame, n.text)).collect()
    };
    let note = |frame: u64, text: &str| (frame, text.to_owned());
    let frame = || app.c.state.borrow().editor.frame;
    let master = || app.c.state.borrow().compare.master;
    // Opens the field in the Clip Editor and types.
    let begin = async |at: i32, text: &str| {
        e.invoke_jump_to(at);
        app.key("a");
        wait(20).await;
        app.type_text(text);
        assert_eq!((n.get_writing(), n.get_text().as_str()), (0, text));
    };
    // As a click on the video does.
    let to_video = async || {
        a.set_focus_request(a.get_focus_request() + 1);
        wait(20).await;
    };

    // A second A goes on with the note, also somewhere else in the video.
    e.invoke_select_clip(0);
    begin(80, "Left").await;
    to_video().await;
    app.key(Key::RightArrow);
    assert_eq!((frame(), n.get_text().as_str()), (81, "Left"));
    app.key("a");
    wait(20).await;
    app.type_text(" hand");
    app.save_note();
    wait(20).await;
    assert_eq!(notes(0), [note(80, "Left hand")]);

    // Another note is opened from the list: the first one is written.
    begin(100, "Good").await;
    press(&app, "Change the note: +00:02.000");
    wait(20).await;
    app.key("!");
    assert_eq!((frame(), n.get_text().as_str()), (80, "Left hand!"));
    press(&app, "Change the note: +00:02.000");
    wait(20).await;
    app.key("!");
    app.save_note();
    wait(20).await;
    assert_eq!(notes(0), [note(80, "Left hand!!"), note(100, "Good")]);

    // Removed with the keyboard, the video has it again.
    app.press_by_key("Remove the note: +00:02.800").await;
    assert_eq!(notes(0), [note(80, "Left hand!!")]);
    app.key(Key::RightArrow);
    assert_eq!(frame(), 81);

    // Saving the clip, starting another and opening another keep the text.
    begin(120, "Saved").await;
    e.invoke_save_clip();
    assert_eq!((n.get_writing(), &notes(0)[1]), (-1, &note(120, "Saved")));
    assert_eq!(app.status(), "Note written, and clip “One” saved");
    begin(121, "New").await;
    e.invoke_new_clip();
    assert_eq!(notes(0)[2], note(121, "New"));
    assert!(app.c.state.borrow().editor.draft.moment_notes.is_empty());
    assert_eq!(app.status(), "Note written");
    e.invoke_select_clip(0);
    begin(122, "Clip").await;
    e.invoke_select_clip(1);
    assert_eq!(
        (notes(0)[3].clone(), notes(1).len()),
        (note(122, "Clip"), 0)
    );
    e.invoke_select_clip(0);
    begin(123, "Video").await;
    e.invoke_select_source(1);
    assert_eq!(notes(0)[4], note(123, "Video"));

    // Of a clip that was not saved, undo brings it back with the clip.
    begin(40, "Draft").await;
    e.invoke_select_clip(0);
    assert!(app.status().contains("was not saved"), "{}", app.status());
    a.invoke_undo();
    let draft = || {
        let draft = &app.c.state.borrow().editor.draft;
        let texts = draft.moment_notes.iter().map(|n| n.text.clone());
        texts.collect::<Vec<_>>()
    };
    assert_eq!(draft(), ["Draft"]);
    e.invoke_new_clip();

    // So it does with the note of a deleted clip.
    e.invoke_select_clip(0);
    begin(124, "Deleted").await;
    e.invoke_delete_clip(0);
    assert_eq!(app.project().clips.len(), 1);
    a.invoke_undo();
    assert_eq!(notes(0)[5], note(124, "Deleted"));

    // A note after Out, when that was moved, is marked in the list.
    e.invoke_select_clip(0);
    let marked = "+00:02.000, outside In and Out: Left hand!!";
    let is_marked = || {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app.ui, marked)
            .next()
            .is_some()
    };
    wait(20).await;
    assert!(!is_marked());
    e.invoke_jump_to(70);
    e.invoke_set_out();
    wait(20).await;
    assert!(is_marked());
    e.invoke_jump_to(180);
    e.invoke_set_out();
    wait(20).await;
    assert!(!is_marked());

    // Another workspace; the view there has the keyboard.
    begin(125, "Tab").await;
    app.show_tab(1);
    assert_eq!((n.get_writing(), &notes(0)[6]), (-1, &note(125, "Tab")));
    for clip in [0, 1] {
        k.invoke_add_layer(clip);
    }
    wait(20).await;
    app.c.seek_master(20);
    app.key(Key::RightArrow);
    assert_eq!(master(), 21);

    // A run chosen with the keyboard: typing goes on.
    app.key("a");
    wait(20).await;
    app.type_text("Too ");
    app.press_by_key("Note for Two").await;
    app.type_text("far");
    assert_eq!((n.get_run(), n.get_text().as_str()), (1, "Too far"));
    let run = |label: &str| {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app.ui, label)
            .next()
            .map(|r| (r.accessible_checkable(), r.accessible_checked()))
    };
    let radio = |on| Some((Some(true), Some(on)));
    assert_eq!(
        (run("Note for One"), run("Note for Two")),
        (radio(false), radio(true))
    );
    // Its run is taken out of the comparison.
    k.invoke_remove_layer(1);
    until("the note", || n.get_writing() == -1).await;
    assert_eq!(notes(1), [note(92, "Too far")]);
    k.invoke_add_layer(1);

    // Many runs are on several lines, all of them in the field.
    app.key("a");
    wait(20).await;
    let name = |i: usize| format!("A paddler with a long name, run {i}");
    let runs: Vec<_> = (0..9)
        .map(|i| crate::NoteRun {
            name: name(i).into(),
            can: true,
            ..Default::default()
        })
        .collect();
    n.set_runs(slint::ModelRc::from(runs.as_slice()));
    wait(20).await;
    let [_, bottom, ..] = app.place("Text of the note");
    let places: Vec<_> = (0..9)
        .map(|i| app.place(&format!("Note for {}", name(i))))
        .collect();
    let [left, top, ..] = places[0];
    for (i, [x, y, w, h]) in places.iter().enumerate() {
        assert!(*w >= 130.0 && *x >= left && x + w <= left + 660.0 && *y >= top);
        assert!(y + h <= bottom, "{places:?} and {bottom}");
        let covered = |[x2, y2, w2, h2]: &[f32; 4]| {
            x < &(x2 + w2) && x2 < &(x + w) && y < &(y2 + h2) && y2 < &(y + h)
        };
        assert!(!places[..i].iter().any(covered), "{places:?}");
    }
    app.key(Key::Escape);
    wait(20).await;
    assert_eq!(n.get_writing(), -1);

    // The viewer goes from note to note, whatever the main window shows.
    app.show_tab(0);
    a.invoke_pop_out_viewer();
    let to_viewer = |key: &str| {
        let viewer = app.c.viewer.borrow();
        let window = viewer.as_ref().expect("viewer").window();
        window.dispatch_event(WindowEvent::KeyPressed { text: key.into() });
        window.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    };
    if let Some(viewer) = app.c.viewer.borrow().as_ref() {
        let event = WindowEvent::WindowActiveChanged(true);
        viewer.window().dispatch_event(event);
    }
    wait(20).await;
    app.c.seek_master(0);
    to_viewer(".");
    assert_eq!(master(), 21);
    to_viewer(".");
    assert_eq!(master(), 50);
    to_viewer(",");
    assert_eq!(master(), 21);
    to_viewer("a");
    wait(20).await;
    assert_eq!(n.get_writing(), -1);
    let viewer = app.c.viewer.borrow_mut().take().expect("viewer");
    viewer.hide().expect("hide");

    // Another project, or closing: the note is work, and the question has the
    // keyboard.
    e.invoke_select_clip(0);
    for (at, leave) in [(126, false), (127, true)] {
        app.c.state.borrow_mut().dirty = false;
        begin(at, "Work").await;
        if leave {
            window.dispatch_event(WindowEvent::CloseRequested);
        } else {
            a.invoke_new_project();
        }
        assert!(!a.get_unsaved_prompt().is_empty());
        wait(20).await;
        assert_eq!(notes(0).last(), Some(&note(at as u64, "Work")));
        app.key(Key::Escape);
        assert!(a.get_unsaved_prompt().is_empty());
        wait(20).await;
        app.key(Key::RightArrow);
        assert_eq!(frame(), at as u64 + 1);
    }
    // Without a word in it, it is none.
    app.c.state.borrow_mut().dirty = false;
    begin(130, "").await;
    assert!(super::may_quit());
    app.ui.hide().expect("hide");
}

#[test]
#[ignore = "run by official_times_come_beside_the_measured_ones"]
fn official() {
    play(|dir| async move { official_script(&dir).await });
}

async fn official_script(dir: &Path) {
    use crate::model::{GateKind, LineSeg, TriggerGate};
    use slint::platform::Key;
    let app = start();
    let (a, e) = (
        app.ui.global::<AppBridge>(),
        app.ui.global::<EditorBridge>(),
    );
    let (r, l) = (
        app.ui.global::<ResultsBridge>(),
        app.ui.global::<LeaderboardBridge>(),
    );
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    app.ui
        .window()
        .dispatch_event(WindowEvent::WindowActiveChanged(true));
    r.invoke_start();
    assert!(!r.get_open(), "there is no run yet");
    let run = vec![dir.join("run.mp4")];
    app.c.spawn(move |c| c.import_paths(run));
    until("import", || app.project().sources.len() == 1).await;
    // Three seconds from start to finish; the second one stays open.
    for (id, kind) in [(901, GateKind::Start), (902, GateKind::Finish)] {
        app.c
            .state
            .borrow_mut()
            .project
            .setup
            .gates
            .push(TriggerGate {
                id,
                name: "Gate".into(),
                kind,
                line: LineSeg::default(),
                distance_m: None,
            });
    }
    for name in ["One", "Two"] {
        app.cut(0, name, [0, 10, 90]);
        e.set_paddler("EXAMPLE, Ann".into());
        e.invoke_run_edited();
        app.c
            .state
            .borrow_mut()
            .editor
            .draft
            .gate_frames
            .extend([(901, 5), (902, 80)]);
        app.c.commit_draft();
    }
    wait(1000).await; // an undo step of its own
    let official = || {
        let p = app.project();
        let runs = p.clips.iter().map(|c| c.run.official.clone());
        runs.map(|o| o.map(|o| (o.run, o.seconds)))
            .collect::<Vec<_>>()
    };

    r.invoke_start();
    assert!(r.get_open());
    fs::write(
        dir.join("answer"),
        dir.join("results.pdf").display().to_string(),
    )
    .expect("answer");
    press(&app, "Choose a results list…");
    until("the list", || !r.get_title().is_empty()).await;
    assert_eq!(r.get_title(), "Weir Cup 2030 · 8 boats in 3 classes");
    assert_eq!((r.get_rows().row_count(), r.get_problem()), (8, "".into()));
    wait(20).await;
    assert!(
        app.unnamed_controls().is_empty(),
        "{:?}",
        app.unnamed_controls()
    );
    let clip = |i| r.get_clips().row_data(i).expect("clip");
    assert_eq!(clip(0).measured, "measured 3.00");
    assert_eq!(clip(0).official, "59.22 (+56.22)");
    assert_eq!(clip(1).source, "Ann Example · WK1, run 2, place 1 of 3");
    let which = "Check which run this is";
    assert_eq!([clip(0).check, clip(1).check], [which; 2], "only a part");

    // Another choice, by hand; the search finds it whatever the accents.
    r.set_search("bea muhlen".into());
    r.invoke_filter();
    assert_eq!(r.get_rows().row_count(), 1);
    r.set_search("".into());
    r.set_class_index(2);
    r.invoke_filter();
    assert_eq!(r.get_rows().row_count(), 3, "all of MC2");
    r.set_class_index(0);
    r.invoke_filter();
    r.set_clip_index(1);
    wait(20).await;
    press(&app, "Bèa Sämple, run 1, 60.69");
    assert_eq!(clip(1).official, "60.69 (+57.69)");
    assert_eq!(clip(1).check, "", "chosen by hand");
    press(&app, "Take away the official time of One");
    assert_eq!(clip(0).official, "");
    r.set_clip_index(0);
    wait(20).await;
    press(&app, "Ann Example, run 1, 59.22");

    // Nothing is kept before Enter, the main button; then only the two times.
    assert_eq!(official(), [None, None]);
    app.key(Key::Return);
    assert!(!r.get_open(), "{}", app.status());
    let both = [Some((1, Some(59.22))), Some((1, Some(60.69)))];
    assert_eq!(official(), both);
    assert!(app.c.results.borrow().is_none() && r.get_rows().row_count() == 0);
    e.invoke_add_gate_penalty(3, 2);
    assert_eq!(official(), both, "the clip in the editor has it too");
    let file = dir.join("race.json");
    app.project().save(&file).expect("save");
    let saved = fs::read_to_string(&file).expect("read");
    assert!(saved.contains("Weir Cup 2030"));
    a.invoke_report_problem();
    a.set_problem_open(false);
    let report = a.get_problem_text();
    for name in [
        "Specimen",
        "Placeholder",
        "Tester",
        "Sample",
        "Sämple",
        "Upper Weir",
    ] {
        assert!(!saved.contains(name) && !report.contains(name), "{name}");
    }

    // The leaderboard has a column more, beside the measured time.
    app.show_tab(2);
    let cells = |i: usize| {
        let row = l.get_rows().row_data(i).expect("row");
        row.iter().map(|c| String::from(c.text)).collect::<Vec<_>>()
    };
    assert_eq!(cells(0)[6..8], ["3.00", "59.22 (+56.22)"]);
    l.invoke_sort_by(7, false);
    assert_eq!(cells(0)[7], "60.69 (+57.69)");
    // Its column fits too in the smallest window: the table ends 8 px before
    // the edge.
    let window = app.ui.window();
    let size = window.size();
    window.set_size(slint::LogicalSize::new(1200.0, 700.0));
    wait(20).await;
    let mut headings: Vec<_> = ElementQuery::from_root(&app.ui)
        .match_descendants()
        .match_type_name("TableViewColumn")
        .find_all()
        .iter()
        .map(place)
        .collect();
    // Each is found several times.
    headings.sort_by(|a, b| a[0].total_cmp(&b[0]));
    headings.dedup();
    assert_eq!(headings.len(), 13, "{headings:?}");
    let end = headings
        .iter()
        .map(|[x, _, w, _]| x + w)
        .fold(0.0, f32::max);
    assert!(end <= 1192.0, "the headings end at {end}");
    window.set_size(size);

    // It can be undone, and taken away again.
    wait(1000).await;
    a.invoke_undo();
    assert_eq!(official(), [None, None]);
    app.show_tab(2);
    assert_eq!(cells(0).len(), 12);
    a.invoke_redo();
    assert_eq!(official(), both);
    r.invoke_start();
    wait(20).await;
    assert_eq!(clip(0).source, "Weir Cup 2030 · WK1, run 1, place 1 of 3");
    press(&app, "Take away the official time of Two");
    press(&app, "Use these times");
    assert_eq!(official(), [both[0], None]);
    wait(20).await;
    // Without a screen Slint only takes the window down when it looks for it,
    // and one that was never gone does not take the keyboard again.
    let mut left = i_slint_backend_testing::ElementHandle::find_by_accessible_label(
        &app.ui,
        "Use these times",
    );
    assert!(left.next().is_none());

    // Dropped on the window, a list leaves what is there as it is and offers
    // the other run to the other clip.
    super::open_files(vec![dir.join("results.pdf")]);
    until("the dropped list", || !r.get_title().is_empty()).await;
    assert_eq!(clip(0).official, "59.22 (+56.22)");
    assert_eq!(clip(1).official, "60.65 (+57.65)");

    // One that cannot be read says so there, and changes nothing.
    super::open_files(vec![dir.join("half.pdf")]);
    until("the problem", || !r.get_problem().is_empty()).await;
    assert!(r.get_problem().contains("half.pdf"), "{}", r.get_problem());
    assert_eq!((r.get_rows().row_count(), a.get_error()), (8, "".into()));
    app.key(Key::Escape);
    assert!(!r.get_open());
    assert_eq!(official(), [both[0], None]);

    // The clip was of somebody else, so the time it has is not theirs.
    let rename = |name: &str| {
        let run = &mut app.c.state.borrow_mut().project.clips[0].run;
        run.paddler_name = name.into();
    };
    rename("Cal Tester");
    super::open_files(vec![dir.join("results.pdf")]);
    until("the list again", || !r.get_title().is_empty()).await;
    assert_eq!(clip(0).official, "59.22 (+56.22)");
    assert!(clip(0).check.contains("Cal Tester"), "{}", clip(0).check);
    app.key(Key::Escape);
    rename("EXAMPLE, Ann");

    // Another project closes the window.
    r.invoke_start();
    app.c.state.borrow_mut().dirty = false;
    app.c.open_path(file);
    until("the project", || app.title() == "race").await;
    assert!(!r.get_open());
    app.c.state.borrow_mut().dirty = false;
    app.c.shutdown();
    app.ui.hide().expect("hide");
}

#[test]
#[ignore = "run by a_coach_talks_over_the_comparison"]
fn speaking() {
    play(|dir| async move { speaking_script(&dir).await });
}

#[test]
fn a_video_waits_for_notes_that_are_written_or_spoken() {
    run_apart("freezing", |dir| {
        let at = dir.display();
        program(
            &dir.join("bin/pw-cat"),
            &format!("exec cat > '{at}'/sound-$$.raw"),
        );
        program(
            &dir.join("bin/pw-record"),
            &format!(
                "test -e '{at}/broken' && exit 1\nexec ffmpeg -v error -re -f lavfi -i 'sine=frequency=440:sample_rate=48000:samples_per_frame=480' -af volume=12dB -ac 1 -f f32le -flush_packets 1 -"
            ),
        );
        program(&dir.join("bin/zenity"), &format!("cat '{at}/answer'"));
        video(&dir.join("a.mp4"), "320x180", 25, 6, 880)
            && video(&dir.join("b.mp4"), "320x180", 25, 6, 660)
    });
}

#[test]
#[ignore = "run by a_video_waits_for_notes_that_are_written_or_spoken"]
fn freezing() {
    play(|dir| async move { freezing_script(&dir).await });
}

/// Plays from `from` on, and says at which frame the comparison stood still
/// for longest, for how many seconds, and where it was after `ms`.
async fn stands_still(app: &App, from: i64, ms: u64) -> (i64, f64, i64) {
    let master = || app.c.state.borrow().compare.master;
    app.c.seek_master(from);
    app.ui.global::<CompareBridge>().invoke_toggle_play();
    let (began, mut since, mut longest) = (Instant::now(), Instant::now(), (from, 0.0));
    let mut at = from;
    while began.elapsed() < Duration::from_millis(ms) {
        wait(5).await;
        if master() != at {
            (at, since) = (master(), Instant::now());
        }
        let still = since.elapsed().as_secs_f64();
        if still > longest.1 {
            longest = (at, still);
        }
    }
    app.c.pause_compare();
    (longest.0, longest.1, master())
}

async fn freezing_script(dir: &Path) {
    use slint::platform::Key;
    let app = start();
    let a = app.ui.global::<AppBridge>();
    let k = app.ui.global::<CompareBridge>();
    let n = app.ui.global::<NotesBridge>();
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    let videos = vec![dir.join("a.mp4"), dir.join("b.mp4")];
    app.c.spawn(move |c| c.import_paths(videos));
    until("import", || app.project().sources.len() == 2).await;
    app.cut(0, "Ann", [0, 10, 140]);
    app.cut(1, "Bea", [0, 10, 140]);
    app.show_tab(1);
    k.set_side_tab(3);
    k.invoke_add_layer(0);
    k.invoke_add_layer(1);
    until("the picture", || k.get_frame().size().width > 0).await;
    let notes = |clip: usize| app.project().clips[clip].moment_notes.clone();
    let sounds = || {
        let all = fs::read_dir(dir.join("data/paddlecompare/voice-overs"));
        all.map_or(0, |all| all.flatten().count())
    };
    let played = || {
        let all = fs::read_dir(dir).expect("dir").flatten();
        all.filter(|f| f.file_name().to_string_lossy().starts_with("sound-"))
            .count()
    };
    let field = async || {
        app.key("a");
        wait(20).await;
        assert_eq!(n.get_writing(), 1);
    };

    // Written, for one second in which the video waits: all with the mouse.
    app.c.seek_master(20);
    field().await;
    assert_eq!(app.unnamed_controls(), [""; 0]);
    app.type_text("Low");
    assert_eq!(n.invoke_time_by_itself(n.get_text(), 0, 0.0, 0.0), "3");
    click(&app, "The video freezes");
    n.set_seconds("1".into());
    click(&app, "Save note");
    let note = &notes(0)[0];
    assert_eq!((note.text.as_str(), note.freeze), ("Low", true));
    assert_eq!((note.frame, note.seconds), (30, Some(1.0)));
    let row = n.get_compared_notes().row_data(0).expect("row");
    assert_eq!(row.about, "freezes 1 s");
    // Playing waits there, shows it, and goes on by itself.
    let (at, still, to) = stands_still(&app, 10, 2400).await;
    assert_eq!(at, 20);
    assert!((0.95..1.4).contains(&still), "{still}");
    assert!(to > 30, "{to}");
    app.c.seek_master(15);
    k.invoke_toggle_play();
    until("the note", || app.c.state.borrow().compare.master == 20).await;
    wait(100).await;
    assert!(k.get_playing() && n.get_compared_shown().row_count() == 1);
    // Paused there, playing goes on without waiting again.
    k.invoke_toggle_play();
    k.invoke_toggle_play();
    until("going on", || app.c.state.borrow().compare.master > 22).await;
    assert_eq!(n.get_compared_shown().row_count(), 0);
    k.invoke_toggle_play();
    // Hidden notes hold nothing up, and nor does fast playback.
    n.set_show(false);
    assert!(stands_still(&app, 10, 900).await.1 < 0.5);
    n.set_show(true);

    // Spoken: recorded in the field, heard there, and kept with the note.
    app.c.seek_master(40);
    field().await;
    click(&app, "Record a voice for this note");
    assert!(n.get_recording() && n.get_waiting());
    assert_eq!(app.unnamed_controls(), [""; 0]);
    until("the first sound", || !n.get_waiting()).await;
    wait(900).await;
    assert!(n.get_level() > 0.5 && !n.get_silent());
    click(&app, "Stop recording the note");
    assert!(!n.get_recording() && n.get_voice_seconds() > 0.7);
    assert_eq!((a.get_error(), sounds()), ("".into(), 1));
    wait(20).await;
    click(&app, "Hear the voice of this note");
    assert!(n.get_listening());
    until("the end of it", || !n.get_listening()).await;
    click(&app, "The video freezes");
    click(&app, "Save note");
    let voice = notes(0)[1].voice.clone().expect("a voice");
    assert!((0.7..2.0).contains(&voice.seconds), "{}", voice.seconds);
    assert!(voice.sound.is_file());
    let before = played();
    let (at, still, to) = stands_still(&app, 35, 3200).await;
    assert_eq!(at, 40);
    assert!(
        (voice.seconds - 0.05..voice.seconds + 0.6).contains(&still),
        "{still} of {}",
        voice.seconds
    );
    assert!(to > 45 && played() > before, "{to}");
    // Paused in the middle, it goes on with the words that are left.
    app.c.seek_master(38);
    k.invoke_toggle_play();
    until("the voice", || app.c.state.borrow().compare.master == 40).await;
    wait(400).await;
    k.invoke_toggle_play();
    let began = Instant::now();
    k.invoke_toggle_play();
    until("the rest", || app.c.state.borrow().compare.master > 40).await;
    let rest = began.elapsed().as_secs_f64();
    assert!((0.2..voice.seconds).contains(&rest), "{rest}");
    k.invoke_toggle_play();

    // It can be changed afterwards: heard while the video goes on.
    let row = n.get_compared_notes().row_data(1).expect("row");
    assert!(row.about.starts_with("voice 0:0"), "{}", row.about);
    n.invoke_change(row);
    wait(20).await;
    click(&app, "The video keeps playing");
    click(&app, "Save note");
    let before = played();
    let (_, still, to) = stands_still(&app, 38, 1000).await;
    assert!(still < 0.5 && to > 50, "{still}, {to}");
    assert!(played() > before);
    // The last word is heard before the video ends.
    let move_note = |to: u64| {
        app.c.state.borrow_mut().project.clips[0].moment_notes[1].frame = to;
    };
    move_note(138);
    app.c.seek_master(125);
    k.invoke_toggle_play();
    until("the last frame", || {
        app.c.state.borrow().compare.master == 130
    })
    .await;
    wait(200).await;
    assert!(k.get_playing(), "somebody still speaks");
    until("the end", || !k.get_playing()).await;
    move_note(50);

    // What is recorded and not kept is gone, and nothing else is.
    app.c.seek_master(60);
    field().await;
    click(&app, "Record a voice for this note");
    until("sound", || !n.get_waiting()).await;
    wait(500).await;
    assert_eq!(sounds(), 2);
    app.key(Key::Escape);
    assert!(!n.get_recording() && n.get_writing() < 0);
    assert_eq!((sounds(), notes(0).len()), (1, 2));
    let row = n.get_compared_notes().row_data(1).expect("row");
    n.invoke_change(row);
    wait(20).await;
    app.type_text("Half");
    n.invoke_choose_run(1);
    app.key(Key::Escape);
    assert!(voice.sound.is_file(), "it is still the first run's");
    // The settings cover the field: what was said so far stays in it.
    let settings = app.ui.global::<SettingsBridge>();
    field().await;
    click(&app, "Record a voice for this note");
    until("sound", || !n.get_waiting()).await;
    wait(500).await;
    settings.set_open(true);
    until("the end of the recording", || !n.get_recording()).await;
    settings.set_open(false);
    wait(20).await;
    assert!(n.get_writing() == 1 && n.get_voice_seconds() > 0.3);
    app.key(Key::Escape);
    assert_eq!(sounds(), 1);
    // A microphone that does not work says so.
    fs::write(dir.join("broken"), "").expect("write");
    field().await;
    click(&app, "Record a voice for this note");
    until("the error", || !a.get_error().is_empty()).await;
    assert!(a.get_error().starts_with("Nothing was recorded"));
    assert!(!n.get_recording());
    a.invoke_dismiss_error();
    app.key(Key::Escape);
    fs::remove_file(dir.join("broken")).expect("remove");

    // The Clip Editor waits as well.
    app.show_tab(0);
    let e = app.ui.global::<EditorBridge>();
    e.invoke_select_clip(0);
    app.c.seek_editor(27);
    e.invoke_toggle_play();
    let frame = || app.c.state.borrow().editor.frame;
    until("the note", || frame() == 30).await;
    let began = Instant::now();
    wait(200).await;
    assert_eq!(n.get_clip_shown().row_count(), 1);
    until("going on", || frame() > 30).await;
    let still = began.elapsed().as_secs_f64();
    assert!((0.9..1.5).contains(&still), "{still}");
    e.invoke_toggle_play();
    // Without the overlays there is nothing to wait for.
    e.set_show_overlays(false);
    app.c.seek_editor(27);
    e.invoke_toggle_play();
    let began = Instant::now();
    until("going by", || frame() > 33).await;
    assert!(began.elapsed().as_secs_f64() < 0.9);
    e.invoke_toggle_play();
    e.set_show_overlays(true);

    // Saved, the sound is beside the project; undo knows it there.
    app.show_tab(1);
    fs::write(
        dir.join("answer"),
        dir.join("day.json").display().to_string(),
    )
    .expect("answer");
    a.invoke_save_project_as();
    until("save", || app.c.state.borrow().path.is_some()).await;
    let there = Project::load(&dir.join("day.json")).expect("load");
    let sound = |p: &Project| p.sounds().next().expect("one").clone();
    assert!(sound(&there).starts_with(dir.join("day voice-overs")));
    assert_eq!(sound(&there), sound(&app.project()));
    let row = n.get_compared_notes().row_data(1).expect("row");
    n.invoke_remove(row);
    assert_eq!(app.project().sounds().count(), 0);
    wait(1000).await;
    a.invoke_undo();
    assert!(sound(&app.project()).is_file());

    // The video has both: it is longer by the second it waits, and the voice
    // is in its sound.
    fs::write(
        dir.join("answer"),
        dir.join("out.mp4").display().to_string(),
    )
    .expect("answer");
    k.invoke_export_mp4();
    let out = dir.join("out.mp4");
    until("the video", || out.exists()).await;
    until("the end of the job", || a.get_jobs().row_count() == 0).await;
    assert_eq!(a.get_error(), "");
    let info = crate::video::probe(&out).expect("probe");
    assert_eq!(info.total_frames, 141 + 25);
    // The first note is at frame 30 of the video, the second ten frames after
    // the wait.
    let from = f64::from(50 + 25) / 25.0;
    let level = |from: f64| {
        let s = crate::export::audio::decode_range(&out, from, from + 0.4);
        let s = s.expect("read").expect("sound").left;
        (s.iter().map(|s| s * s).sum::<f32>() / s.len() as f32).sqrt()
    };
    assert!(level(from + 0.2) > 2.0 * level(0.4), "the voice");
    assert!(level(1.6) < 0.01, "silent while the video waits");
    app.c.state.borrow_mut().dirty = false;
    app.c.shutdown();
    app.ui.hide().expect("hide");
}

#[test]
fn slow_parts_and_notes_that_are_drawn_and_dragged() {
    run_apart("coaching", |dir| {
        let at = dir.display();
        program(
            &dir.join("bin/pw-cat"),
            &format!("exec cat > '{at}'/sound-$$.raw"),
        );
        program(&dir.join("bin/zenity"), &format!("cat '{at}/answer'"));
        video(&dir.join("a.mp4"), "320x180", 25, 8, 880)
            && video(&dir.join("b.mp4"), "320x180", 25, 8, 660)
    });
}

#[test]
#[ignore = "run by slow_parts_and_notes_that_are_drawn_and_dragged"]
fn coaching() {
    play(|dir| async move { coaching_script(&dir).await });
}

async fn coaching_script(dir: &Path) {
    let app = start();
    let a = app.ui.global::<AppBridge>();
    let k = app.ui.global::<CompareBridge>();
    let n = app.ui.global::<NotesBridge>();
    let s = app.ui.global::<crate::SpeedBridge>();
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    app.ui
        .window()
        .set_size(slint::LogicalSize::new(1400.0, 900.0));
    let videos = vec![dir.join("a.mp4"), dir.join("b.mp4")];
    app.c.spawn(move |c| c.import_paths(videos));
    until("import", || app.project().sources.len() == 2).await;
    app.cut(0, "Ann", [0, 0, 199]);
    app.cut(1, "Bea", [0, 0, 199]);
    app.show_tab(1);
    k.set_side_tab(3);
    k.invoke_add_layer(0);
    k.invoke_add_layer(1);
    until("the picture", || k.get_frame().size().width > 0).await;
    let master = || app.c.state.borrow().compare.master;
    let parts = |clip: usize| -> Vec<(u64, u64, f64)> {
        let parts = app.project().clips[clip].speed_parts.clone();
        parts.iter().map(|p| (p.from, p.to, p.speed)).collect()
    };
    let grips = || places_of(&app, "TimelineBar::grip");
    // Where a frame is on the timeline.
    let along = |frame: i64| {
        let [x, y, w, h] = places_of(&app, "ComparisonView::timeline")[0];
        (x + w * frame as f32 / 199.0, y + h.min(34.0) / 2.0)
    };

    // A slow part of two seconds from here on. Its end is dragged.
    app.c.seek_master(50);
    wait(20).await;
    press(&app, "Part at ½× from here on");
    assert_eq!(parts(0), [(50, 100, 0.5)]);
    assert!(parts(1).is_empty() && s.get_compared_here() == 2);
    assert_eq!(app.unnamed_controls(), [""; 0]);
    wait(20).await;
    assert_eq!(grips().len(), 2);
    drag(&app, middle(grips()[1]), (along(75).0, along(75).1)).await;
    let [(50, end, 0.5)] = parts(0)[..] else {
        panic!("{:?}", parts(0));
    };
    assert!((73..=77).contains(&end), "{end}");
    assert!((master() - end as i64).abs() <= 1, "it shows where that is");
    wait(1100).await;
    a.invoke_undo();
    assert_eq!(parts(0), [(50, 100, 0.5)]);
    a.invoke_redo();
    app.c.state.borrow_mut().project.clips[0].speed_parts[0].to = 75;

    // Both runs go through it at half the speed, and without a sound.
    let sounds = || {
        let all = fs::read_dir(dir).expect("dir").flatten();
        all.filter(|f| f.file_name().to_string_lossy().starts_with("sound-"))
            .count()
    };
    app.c.seek_master(51);
    k.invoke_toggle_play();
    let began = Instant::now();
    until("the end of the part", || master() >= 74).await;
    let slow = began.elapsed().as_secs_f64();
    assert!((1.7..3.0).contains(&slow), "{slow} s for 23 frames");
    assert_eq!(sounds(), 0);
    until("going on", || master() >= 90).await;
    let all = began.elapsed().as_secs_f64();
    assert!((0.4..1.2).contains(&(all - slow)), "{all} and {slow}");
    until("the sound", || sounds() == 1).await;
    k.invoke_toggle_play();
    // Switched off, everything goes on as it was filmed.
    s.set_on(false);
    s.invoke_toggled();
    app.c.seek_master(51);
    k.invoke_toggle_play();
    let began = Instant::now();
    until("going by", || master() >= 74).await;
    assert!(began.elapsed().as_secs_f64() < 1.5);
    k.invoke_toggle_play();
    s.set_on(true);
    s.invoke_toggled();

    // A note is drawn in: the pen goes on the run the note is about.
    let field = async || {
        app.key("a");
        wait(20).await;
        assert_eq!(n.get_writing(), 1);
    };
    let note = |i: usize| app.project().clips[0].moment_notes[i].clone();
    app.c.seek_master(20);
    field().await;
    let canvas = || {
        let [x, y, w, h] = places_of(&app, "ComparisonView::compare-canvas")[0];
        // The picture is 16:9 in the middle of it.
        let (pw, ph) = (w.min(h * 16.0 / 9.0), h.min(w * 9.0 / 16.0));
        move |px: f32, py: f32| (x + (w - pw) / 2.0 + px * pw, y + (h - ph) / 2.0 + py * ph)
    };
    app.type_text("Lo");
    click(&app, "Draw an arrow in the note");
    assert_eq!(k.get_active_tele_tool(), TeleTool::Arrow);
    wait(20).await;
    let spot = canvas();
    drag(&app, spot(0.2, 0.2), spot(0.6, 0.4)).await;
    assert_eq!(n.get_drawn(), 1);
    // The next letter is for the text again.
    app.type_text("w");
    assert_eq!(n.get_text(), "Low");
    drag(&app, spot(0.2, 0.6), spot(0.4, 0.7)).await;
    assert_eq!(n.get_drawn(), 2);
    a.invoke_undo();
    assert_eq!((n.get_drawn(), parts(0).len()), (1, 1));
    wait(20).await;
    click(&app, "Take back the last drawing of the note");
    assert_eq!(n.get_drawn(), 0);
    drag(&app, spot(0.2, 0.2), spot(0.6, 0.4)).await;
    assert_eq!(app.unnamed_controls(), [""; 0]);
    // Its text is moved up, and larger than that of the others.
    k.invoke_select_tele_tool(TeleTool::Arrow);
    assert_eq!(k.get_active_tele_tool(), TeleTool::None);
    wait(20).await;
    let boxes = || places_of(&app, "NoteBox::touch");
    let low = boxes()[0];
    drag(&app, middle(low), spot(0.5, 0.2)).await;
    assert!(n.get_placed());
    n.set_text_size(4);
    n.invoke_edited();
    wait(20).await;
    let high = boxes()[0];
    assert!(high[3] > 1.8 * low[3], "{high:?} and {low:?}");
    let (at, want) = (middle(high), spot(0.5, 0.2));
    assert!((at.0 - want.0).abs() < 6.0 && (at.1 - want.1).abs() < 6.0);
    click(&app, "The video freezes");
    n.set_seconds("2".into());
    click(&app, "Save note");
    assert_eq!(k.get_active_tele_tool(), TeleTool::None);
    let written = note(0);
    assert_eq!((written.frame, written.text.as_str()), (20, "Low"));
    assert_eq!(written.size, Some(crate::model::NoteSize::VeryLarge));
    let place = written.place.expect("a place");
    assert!((place.x - 0.5).abs() < 0.03 && (place.y - 0.2).abs() < 0.04);
    let [crate::model::TelestratorShape::Arrow { from, to, .. }] = written.drawings[..] else {
        panic!("{:?}", written.drawings);
    };
    assert!((from.x - 0.2).abs() < 0.02 && (from.y - 0.2).abs() < 0.02);
    assert!((to.x - 0.6).abs() < 0.02 && (to.y - 0.4).abs() < 0.02);
    assert!(app.project().annotations.is_empty(), "it is the note's");
    // Playing waits there while the arrow is drawn.
    let drawn = || {
        let rows = &app.c.compare_overlay.paths;
        rows.iter().map(|p| p.commands.len()).sum::<usize>()
    };
    app.c.seek_master(10);
    let without = drawn();
    k.invoke_toggle_play();
    until("the note", || master() == 20).await;
    let first = drawn();
    let commands = || {
        let rows = &app.c.compare_overlay.paths;
        rows.iter()
            .map(|p| p.commands.to_string())
            .collect::<Vec<_>>()
    };
    let early = commands();
    wait(1200).await;
    assert_eq!(master(), 20);
    assert!(
        commands() != early && drawn() > without,
        "{first} {without}"
    );
    until("going on", || master() > 21).await;
    k.invoke_toggle_play();
    assert_eq!(drawn(), without);

    // The note is dragged to another moment, and so is its text again.
    app.c.seek_master(20);
    wait(20).await;
    let spot = canvas();
    drag(&app, middle(boxes()[0]), spot(0.3, 0.8)).await;
    assert!((note(0).place.expect("a place").y - 0.8).abs() < 0.04);
    let grip = *grips().last().expect("the note");
    drag(&app, middle(grip), (along(120).0, middle(grip).1)).await;
    let there = note(0).frame;
    assert!((118..=122).contains(&there), "{there}");
    assert_eq!((note(0).text.as_str(), note(0).drawings.len()), ("Low", 1));
    assert_eq!(app.project().clips[0].moment_notes.len(), 1);
    // Clicked, it is gone to and stays where it is.
    app.c.seek_master(5);
    let at = middle(*grips().last().expect("the note"));
    drag(&app, at, at).await;
    assert_eq!((master(), note(0).frame), (there as i64, there));

    // The video has all of it: the part takes twice as long.
    app.ui.global::<SettingsBridge>().set_video_volume(0.0);
    app.ui.global::<SettingsBridge>().invoke_volume_chosen();
    assert_eq!(crate::sound::VIDEOS.get(), 0.0);
    assert_eq!(super::settings::load().video_volume, 0.0);
    fs::write(
        dir.join("answer"),
        dir.join("out.mp4").display().to_string(),
    )
    .expect("answer");
    k.invoke_export_mp4();
    let out = dir.join("out.mp4");
    until("the video", || out.exists()).await;
    until("the end of the job", || a.get_jobs().row_count() == 0).await;
    assert_eq!(a.get_error(), "");
    let info = crate::video::probe(&out).expect("probe");
    assert_eq!(info.total_frames, 200 + 25 + 50);
    let sound = crate::export::audio::decode_range(&out, 0.0, 1.0).expect("read");
    let loudest = sound.map_or(0.0, |s| s.left.iter().fold(0.0f32, |a, b| a.max(b.abs())));
    assert!(loudest < 0.01, "muted: {loudest}");

    // The Clip Editor has the same.
    app.show_tab(0);
    let e = app.ui.global::<EditorBridge>();
    e.invoke_select_clip(0);
    app.c.seek_editor(130);
    wait(20).await;
    assert_eq!(grips().len(), 3);
    press(&app, "Part at 4× from here on");
    assert_eq!(parts(0)[1], (130, 180, 4.0));
    app.c.seek_editor(170);
    s.invoke_edge(false);
    assert_eq!(parts(0)[1], (130, 170, 4.0));
    app.c.seek_editor(128);
    e.invoke_toggle_play();
    let frame = || app.c.state.borrow().editor.frame;
    until("the fast part", || frame() >= 130).await;
    let began = Instant::now();
    until("its end", || frame() >= 169).await;
    assert!(began.elapsed().as_secs_f64() < 0.9);
    e.invoke_toggle_play();
    s.invoke_remove(s.get_clip_parts().row_data(1).expect("a part"));
    assert_eq!(parts(0).len(), 1);
    app.c.seek_editor(150);
    app.key("a");
    wait(20).await;
    assert_eq!(n.get_writing(), 0);
    click(&app, "Draw a circle in the note");
    assert_eq!(n.get_pen(), TeleTool::Circle);
    wait(20).await;
    let [x, y, w, h] = places_of(&app, "ClipEditor::editor-canvas")[0];
    let centre = (x + w / 2.0, y + h / 2.0);
    drag(&app, centre, (centre.0 + 40.0, centre.1)).await;
    assert_eq!(n.get_drawn(), 1);
    assert_eq!(app.unnamed_controls(), [""; 0]);
    // Somewhere else, the first press goes back to the note.
    app.c.seek_editor(100);
    drag(&app, centre, (centre.0 + 40.0, centre.1)).await;
    assert_eq!((frame(), n.get_drawn()), (150, 1));
    app.save_note();
    wait(20).await;
    assert_eq!((n.get_writing(), n.get_pen()), (-1, TeleTool::None));
    let [_, circle] = &app.project().clips[0].moment_notes[..] else {
        panic!("two notes");
    };
    assert!(circle.text.is_empty() && circle.drawings.len() == 1);
    app.c.state.borrow_mut().dirty = false;
    app.c.shutdown();
    app.ui.hide().expect("hide");
}

#[test]
fn a_note_begun_while_playing_and_a_timeline_looked_at_closer() {
    run_apart("closer", |dir| {
        video(&dir.join("a.mp4"), "320x180", 25, 8, 880)
            && video(&dir.join("b.mp4"), "320x180", 25, 8, 660)
    });
}

#[test]
#[ignore = "run by a_note_begun_while_playing_and_a_timeline_looked_at_closer"]
fn closer() {
    play(|dir| async move { closer_script(&dir).await });
}

async fn closer_script(dir: &Path) {
    use crate::model::PenPace;
    let app = start();
    let a = app.ui.global::<AppBridge>();
    let k = app.ui.global::<CompareBridge>();
    let e = app.ui.global::<EditorBridge>();
    let n = app.ui.global::<NotesBridge>();
    a.set_sound_on(false);
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    app.ui
        .window()
        .set_size(slint::LogicalSize::new(1400.0, 900.0));
    let videos = vec![dir.join("a.mp4"), dir.join("b.mp4")];
    app.c.spawn(move |c| c.import_paths(videos));
    until("import", || app.project().sources.len() == 2).await;
    app.cut(0, "Ann", [0, 0, 199]);
    app.cut(1, "Bea", [0, 0, 199]);
    app.show_tab(1);
    k.invoke_add_layer(0);
    k.invoke_add_layer(1);
    until("the picture", || k.get_frame().size().width > 0).await;
    let master = || app.c.state.borrow().compare.master;
    let lines = || {
        let rows = &app.c.compare_overlay.paths;
        rows.iter().map(|p| p.commands.len()).sum::<usize>()
    };
    let texts = || {
        let areas = n.get_compared_shown();
        areas.iter().map(|a| a.notes.row_count()).sum::<usize>()
    };
    let send = |event| app.ui.window().dispatch_event(event);
    let button = PointerEventButton::Left;
    let spot = |id: &str, px: f32, py: f32| {
        let [x, y, w, h] = places_of(&app, id)[0];
        LogicalPosition::new(x + w * px, y + h * py)
    };

    // The video plays, and a note is begun where it is stopped, or while it
    // still plays: what is typed and drawn is seen at once.
    let canvas = "ComparisonView::compare-canvas";
    for (stopped, pace) in [(true, PenPace::ByHand), (false, PenPace::AtOnce)] {
        let from = master() + 20;
        k.invoke_toggle_play();
        until("playing", || master() >= from).await;
        if stopped {
            k.invoke_toggle_play();
        }
        let before = lines();
        app.key("a");
        wait(20).await;
        assert!(n.get_writing() == 1 && !k.get_playing());
        app.type_text("Lo");
        assert_eq!(texts(), 1, "{stopped}");
        click(&app, "Draw an arrow in the note");
        wait(20).await;
        let position = spot(canvas, 0.4, 0.4);
        send(WindowEvent::PointerMoved { position });
        send(WindowEvent::PointerPressed { position, button });
        let position = spot(canvas, 0.6, 0.6);
        send(WindowEvent::PointerMoved { position });
        wait(20).await;
        assert!(lines() > before, "while it is drawn, {stopped}");
        send(WindowEvent::PointerReleased { position, button });
        wait(20).await;
        assert!(n.get_drawn() == 1 && lines() > before, "{stopped}");
        // How it comes up again.
        n.set_pen_pace(pace.index());
        n.invoke_pen_pace_chosen();
        assert_eq!(n.get_drawing_seconds() > 0.0, pace == PenPace::ByHand);
        n.set_freeze(true);
        n.set_seconds("1".into());
        assert_eq!(app.unnamed_controls(), [""; 0]);
        click(&app, "Save note");
        wait(20).await;
        let notes = app.project().clips[0].moment_notes.clone();
        let note = notes.last().expect("a note").clone();
        assert_eq!((note.pen, note.drawings.len()), (pace, 1));
        let there = note.frame as i64;
        app.c.seek_master(there);
        let all = lines();
        app.c.seek_master(there - 5);
        k.invoke_toggle_play();
        until("the note", || master() == there).await;
        // What is seen first is all of it, or only its beginning.
        until("the first of it", || lines() > 0).await;
        assert_eq!(lines() == all, pace == PenPace::AtOnce, "{} {all}", lines());
        until("all of it", || lines() == all).await;
        until("going on", || master() > there).await;
        k.invoke_toggle_play();
    }
    // The next one begins with what was chosen last, and so does the app.
    app.c.seek_master(150);
    app.key("a");
    wait(20).await;
    assert_eq!(n.get_pen_pace(), 0);
    app.key(slint::platform::Key::Escape);
    assert_eq!(super::settings::load().note_pen, 0);
    assert_eq!(app.project().clips[0].moment_notes.len(), 2);

    // The timeline is looked at closer, about the playhead.
    let grips = || places_of(&app, "TimelineBar::grip");
    let head = || places_of(&app, "TimelineBar::playhead")[0][0];
    let [x, y, w, _] = places_of(&app, "ComparisonView::timeline")[0];
    wait(20).await;
    let (whole, apart) = (head(), grips()[1][0] - grips()[0][0]);
    assert!((whole - (x + w * 150.0 / 199.0)).abs() < 2.0);
    click(&app, "Zoom the timeline in");
    wait(20).await;
    assert!((head() - whole).abs() < 1.5, "it stays where it is");
    // The wheel does the same where the mouse is.
    let position = LogicalPosition::new(x + w * 0.2, y + 25.0);
    let wheel = |delta_y| WindowEvent::PointerScrolled {
        position,
        delta_x: 0.0,
        delta_y,
    };
    send(wheel(-60.0));
    send(wheel(-60.0));
    wait(20).await;
    let now = grips()[1][0] - grips()[0][0];
    assert!((now - apart).abs() < 1.5, "all of it again: {now}, {apart}");
    for _ in 0..4 {
        send(wheel(60.0));
    }
    wait(20).await;
    let zoom = 1.3f32.powi(4);
    // The frame that was under the mouse still is.
    app.c.seek_master(40);
    wait(20).await;
    let want = x + w * (0.2 + (40.0 / 199.0 - 0.2) * zoom);
    assert!((head() - want).abs() < 2.0, "{} {want}", head());
    // A click goes to what is seen there.
    let position = LogicalPosition::new(x + w * 0.5, y + 25.0);
    send(WindowEvent::PointerMoved { position });
    send(WindowEvent::PointerPressed { position, button });
    send(WindowEvent::PointerReleased { position, button });
    let there = 199.0 * (0.2 + 0.3 / zoom);
    assert!(
        (master() as f32 - there).abs() < 1.1,
        "{} {there}",
        master()
    );
    // The playhead is followed.
    app.c.seek_master(190);
    wait(20).await;
    assert!((x..x + w).contains(&head()), "{}", head());
    // A note is dragged exactly there, also from a part of the timeline.
    let second = app.project().clips[0].moment_notes[1].frame as i64;
    app.c.seek_master(second);
    wait(20).await;
    let frame = w * zoom / 199.0;
    let grip = grips()
        .into_iter()
        .find(|g| (middle(*g).0 - head()).abs() < 3.0);
    let from = middle(grip.expect("its handle"));
    drag(&app, from, (from.0 + 6.0 * frame, from.1)).await;
    let moved = app.project().clips[0].moment_notes[1].frame as i64;
    assert!((moved - second - 6).abs() <= 1, "{second} to {moved}");
    click(&app, "Show the whole timeline");
    app.c.seek_master(150);
    wait(20).await;
    assert!((head() - whole).abs() < 1.5);
    assert_eq!(app.unnamed_controls(), [""; 0]);

    // The same in the Clip Editor.
    app.show_tab(0);
    e.invoke_select_clip(1);
    let frame = || app.c.state.borrow().editor.frame;
    let lines = || {
        let rows = &app.c.editor_overlay.paths;
        rows.iter().map(|p| p.commands.len()).sum::<usize>()
    };
    app.c.seek_editor(20);
    e.invoke_toggle_play();
    until("playing", || frame() >= 40).await;
    e.invoke_toggle_play();
    let before = lines();
    app.key("a");
    wait(20).await;
    app.type_text("Lo");
    let shown = n.get_clip_shown();
    assert_eq!(shown.iter().map(|a| a.notes.row_count()).sum::<usize>(), 1);
    click(&app, "Draw a line in the note");
    wait(20).await;
    let canvas = "ClipEditor::editor-canvas";
    let position = spot(canvas, 0.4, 0.4);
    send(WindowEvent::PointerMoved { position });
    send(WindowEvent::PointerPressed { position, button });
    let position = spot(canvas, 0.6, 0.6);
    send(WindowEvent::PointerMoved { position });
    wait(20).await;
    assert!(lines() > before, "while it is drawn");
    send(WindowEvent::PointerReleased { position, button });
    wait(20).await;
    assert!(n.get_drawn() == 1 && lines() > before);
    click(&app, "Save note");
    click(&app, "Zoom the timeline in");
    wait(20).await;
    assert_eq!(app.unnamed_controls(), [""; 0]);
    app.c.state.borrow_mut().dirty = false;
    app.c.shutdown();
    app.ui.hide().expect("hide");
}

async fn speaking_script(dir: &Path) {
    let app = start();
    let a = app.ui.global::<AppBridge>();
    let k = app.ui.global::<CompareBridge>();
    let v = app.ui.global::<VoiceBridge>();
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    let videos = vec![dir.join("a.mp4"), dir.join("b.mp4")];
    app.c.spawn(move |c| c.import_paths(videos));
    until("import", || app.project().sources.len() == 2).await;
    app.cut(0, "Ann", [0, 10, 140]);
    app.cut(1, "Bea", [0, 10, 140]);
    app.c.state.borrow_mut().project.clips[0].set_note(12, "Low");
    let noted = || {
        app.ui
            .global::<NotesBridge>()
            .get_compared_shown()
            .row_count()
            > 0
    };
    app.show_tab(1);
    k.set_side_tab(3);
    k.invoke_add_layer(0);
    k.invoke_add_layer(1);
    until("the picture", || k.get_frame().size().width > 0).await;
    let line = async |y: f32, ms: u64| {
        k.invoke_canvas_pressed(0.2, y);
        for step in 1..=4 {
            wait(ms / 4).await;
            k.invoke_canvas_dragged(0.2 + 0.1 * step as f32, y);
        }
        k.invoke_canvas_released(0.6, y);
    };
    k.invoke_select_tele_tool(TeleTool::Line);
    line(0.1, 0).await;
    let shown = || app.c.state.borrow().drawings().len();
    let sounds = || {
        fs::read_dir(dir)
            .expect("dir")
            .flatten()
            .filter(|f| f.file_name().to_string_lossy().starts_with("sound-"))
            .count()
    };

    // The coach speaks, plays, draws, wipes and changes the layout.
    press(&app, "Record a voice-over");
    assert!(v.get_recording() && v.get_waiting());
    until("the first sound", || !v.get_waiting()).await;
    assert_eq!(app.unnamed_controls(), [""; 0]);
    k.set_speed_index(2);
    k.invoke_toggle_play();
    wait(600).await;
    assert!(k.get_playing() && v.get_level() > 0.5 && !v.get_silent());
    k.invoke_toggle_play();
    let held = app.c.state.borrow().compare.master;
    line(0.3, 300).await;
    assert_eq!((shown(), app.project().annotations.len()), (2, 1));
    line(0.5, 100).await;
    a.invoke_undo();
    assert_eq!(shown(), 2, "undo wipes the last drawing");
    let stacked = k.get_frame().size();
    k.set_layout(1);
    k.invoke_toggles_changed();
    until("side by side", || k.get_frame().size() != stacked).await;
    let tiled = k.get_frame().size();
    // A crash now would lose nothing of it.
    let kept = || {
        let file = fs::read_to_string(dir.join("data/paddlecompare/recovery.json"));
        file.is_ok_and(|t| t.contains("Voice-over 1"))
    };
    assert!(app.c.autosave() && kept());
    wait(300).await;
    assert_eq!(sounds(), 0, "the microphone would hear the video");
    // The line in progress is nobody's: it is in neither afterwards.
    k.invoke_canvas_pressed(0.2, 0.7);
    k.invoke_canvas_dragged(0.4, 0.7);
    press(&app, "Stop the recording");
    k.invoke_canvas_dragged(0.6, 0.7);
    k.invoke_canvas_released(0.6, 0.7);
    assert!(!v.get_recording());
    assert_eq!(a.get_error(), "");
    let p = app.project();
    assert_eq!((p.voice_overs.len(), p.annotations.len()), (1, 1));
    let talk = &p.voice_overs[0];
    assert_eq!((talk.name.as_str(), talk.layers.len()), ("Voice-over 1", 2));
    assert!((1.2..4.0).contains(&talk.seconds), "{}", talk.seconds);
    assert!(talk.sound.starts_with(dir.join("data")) && talk.sound.is_file());
    let fps = p.master_fps();
    let ends = fps.seconds_to_frame(talk.picture_at(talk.seconds));
    assert_eq!(ends, held, "{:?}", talk.picture);
    // On a busy computer the picture falls behind, which is noted as well.
    let mut speeds: Vec<f64> = talk.picture.iter().map(|c| c.speed).collect();
    speeds.dedup();
    assert_eq!(speeds, [0.0, 0.5, 0.0], "{:?}", talk.picture);
    // The line there before, the one kept and the one wiped away.
    let drawings: Vec<_> = talk.drawings.iter().map(|d| d.until.is_some()).collect();
    assert_eq!(drawings, [false, false, true]);
    let took = talk.drawings[1].took;
    assert!((0.25..0.8).contains(&took), "{took}");
    assert_eq!((talk.view.layout, talk.changes.len()), (0, 1));
    assert_eq!(shown(), 1, "the drawings of the recording are gone");

    // Undo takes the recording out, and leaves its sound for redo.
    wait(1000).await;
    a.invoke_undo();
    assert!(app.project().voice_overs.is_empty() && talk.sound.is_file());
    assert_eq!(v.get_recordings().row_count(), 0);
    a.invoke_redo();
    assert_eq!(v.get_recordings().row_count(), 1);

    // Saved, the sound is beside the project; the copy has its own.
    let path = || app.c.state.borrow().path.clone();
    let answer = |name: &str| {
        fs::write(dir.join("answer"), dir.join(name).display().to_string()).expect("answer");
    };
    for name in ["day", "copy"] {
        let file = dir.join(format!("{name}.json"));
        answer(&format!("{name}.json"));
        a.invoke_save_project_as();
        until("save", || path().as_ref() == Some(&file)).await;
        let sound = app.project().voice_overs[0].sound.clone();
        assert!(sound.starts_with(dir.join(format!("{name} voice-overs"))));
        assert!(sound.is_file());
    }
    let day = Project::load(&dir.join("day.json")).expect("load");
    assert!(
        day.voice_overs[0]
            .sound
            .starts_with(dir.join("day voice-overs"))
    );
    // The new place of the sound is nothing to undo.
    wait(400).await;
    assert!(!app.c.state.borrow().dirty);

    // Everything is different by the time it is played.
    k.set_layout(0);
    k.invoke_toggles_changed();
    k.invoke_remove_layer(1);
    app.c.state.borrow_mut().project.clips[0].sync_frame = 30;
    app.c.seek_master(60);
    app.c.state.borrow_mut().dirty = false;
    let before = app.project();
    press(&app, "Play Voice-over 1");
    assert_eq!(app.c.state.borrow().shown().clips[0].sync_frame, 10);
    assert!(v.get_playing() >= 0 && k.get_playing());
    assert_eq!(app.unnamed_controls(), [""; 0]);
    until("the layers of the recording", || {
        k.get_layers().row_count() == 2
    })
    .await;
    until("its picture", || {
        app.c.state.borrow().compare.master == held
    })
    .await;
    assert!(noted(), "the note was just gone by");
    until("the drawing growing", || shown() == 2).await;
    until("the other layout", || k.get_frame().size() == tiled).await;
    assert_eq!(app.c.compare_opts().view().layout, 1);
    until("the end", || v.get_playing() < 0).await;
    until("the sound", || heard(dir)).await;
    assert_eq!(k.get_layers().row_count(), 1);
    assert_eq!(app.c.state.borrow().compare.master, 60);
    assert!(app.project() == before && !app.c.state.borrow().dirty);
    // Any use of the transport ends it too, and does nothing else.
    press(&app, "Play Voice-over 1");
    wait(200).await;
    k.invoke_toggle_play();
    assert!(v.get_playing() < 0 && !k.get_playing());
    assert_eq!(app.c.state.borrow().compare.master, 60);
    // A note being written is written first, not lost.
    app.c.seek_master(61);
    app.key("a");
    wait(20).await;
    app.type_text("Before");
    press(&app, "Play Voice-over 1");
    assert!(v.get_playing() >= 0);
    let written = |p: Project| {
        let mut notes = p.clips.into_iter().flat_map(|c| c.moment_notes);
        notes.any(|n| n.text == "Before")
    };
    assert!(written(app.project()));
    k.invoke_toggle_play();
    app.c.seek_master(60);
    // So does going to a note.
    press(&app, "Play Voice-over 1");
    wait(200).await;
    app.ui.global::<NotesBridge>().invoke_step(-1);
    assert!(v.get_playing() < 0 && !noted());
    assert_eq!(app.c.state.borrow().compare.master, 60);
    // And quality numbers, which are about the comparison as it is now.
    for vmaf in [false, true] {
        press(&app, "Play Voice-over 1");
        wait(50).await;
        if vmaf {
            k.invoke_run_vmaf();
        } else {
            k.invoke_compute_metrics();
        }
        assert!(v.get_playing() < 0);
    }
    assert_eq!(a.get_error(), "");

    // What goes on in the background does not end it: tracking, and videos
    // being added. Nor does a new name.
    let e = app.ui.global::<EditorBridge>();
    let keys = || -> Vec<usize> {
        let clips = app.project().clips;
        clips.iter().map(|c| c.hull_keys.len()).collect()
    };
    for clip in 0..2 {
        e.invoke_select_clip(clip);
        app.c.edit_draft(|ed| {
            let boat = HullKeyFrame::manual(10, Pt::new(0.45, 0.5), Pt::new(0.3, 0.5));
            ed.draft.hull_keys = vec![boat];
        });
    }
    e.invoke_track_all();
    let more = vec![dir.join("c.mp4")];
    fs::copy(dir.join("a.mp4"), &more[0]).expect("another video");
    app.c.spawn(move |c| c.import_paths(more));
    app.c.state.borrow_mut().dirty = false;
    let id = v.get_recordings().row_data(0).expect("one").id;
    let done = || app.project().sources.len() == 3 && keys().iter().all(|n| *n > 1);
    for round in 0.. {
        assert!(round < 10, "{:?}: {}", keys(), app.status());
        v.invoke_play(id);
        let began = Instant::now();
        wait(100).await;
        let name = ["Gate 3", "Voice-over 1"][round % 2];
        v.invoke_rename(id, name.into());
        until("the end", || v.get_playing() < 0).await;
        let went = began.elapsed().as_secs_f64();
        assert!(went > talk.seconds - 0.1, "{went} of {}", talk.seconds);
        assert!(app.c.state.borrow().dirty);
        assert_eq!(app.project().voice_overs[0].name, name);
        if round % 2 == 1 && done() {
            break;
        }
    }
    until("the end of tracking", || !e.get_tracking()).await;

    // As a video for phones.
    answer("talk.mp4");
    press(&app, "Export Voice-over 1 for phones");
    let out = dir.join("talk.mp4");
    until("the video", || out.exists()).await;
    until("the end of the job", || a.get_jobs().row_count() == 0).await;
    assert_eq!(a.get_error(), "");
    let info = crate::video::probe(&out).expect("probe");
    let seconds = info.total_frames as f64 / info.fps.as_f64();
    assert!((seconds - talk.seconds).abs() < 0.1, "{seconds}");
    let sound = crate::export::audio::decode_range(&out, 0.0, seconds)
        .expect("read")
        .expect("sound");
    let loud = sound.left.iter().filter(|s| s.abs() > 0.2).count();
    assert!(loud * 3 > sound.left.len(), "{loud}");

    // A microphone that does not work, one that is not there.
    fs::write(dir.join("broken"), "").expect("write");
    press(&app, "Record a voice-over");
    until("the error", || !a.get_error().is_empty()).await;
    let error = a.get_error();
    assert!(error.starts_with("Nothing was recorded"), "{error}");
    assert!(!v.get_recording());
    assert_eq!(app.project().voice_overs.len(), 1);
    fs::remove_file(dir.join("broken")).expect("remove");

    // Another workspace ends a recording, and so does closing the window.
    press(&app, "Record a voice-over");
    until("sound", || !v.get_waiting()).await;
    wait(500).await;
    app.show_tab(2);
    assert!(!v.get_recording());
    assert_eq!(app.project().voice_overs.len(), 2);
    app.show_tab(1);
    // The settings cover the comparison: the same, and for a replay.
    let settings = app.ui.global::<SettingsBridge>();
    press(&app, "Record a voice-over");
    until("sound", || !v.get_waiting()).await;
    wait(500).await;
    settings.set_open(true);
    until("the end of the recording", || !v.get_recording()).await;
    settings.set_open(false);
    wait(20).await;
    assert_eq!(app.project().voice_overs.len(), 3);
    press(&app, "Play Voice-over 3");
    settings.set_open(true);
    until("the end of the replay", || v.get_playing() < 0).await;
    settings.set_open(false);
    wait(20).await;
    press(&app, "Remove Voice-over 3");
    a.invoke_confirm_yes();
    assert_eq!(app.project().voice_overs.len(), 2);
    app.c.state.borrow_mut().dirty = false;
    press(&app, "Record a voice-over");
    until("sound", || !v.get_waiting()).await;
    wait(500).await;
    app.ui.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(!a.get_unsaved_prompt().is_empty());
    assert_eq!(app.project().voice_overs[2].name, "Voice-over 3");
    a.invoke_unsaved_cancel();

    // One is removed after a question.
    press(&app, "Remove Voice-over 3");
    assert_eq!(a.get_confirm_title(), "Remove \"Voice-over 3\"?");
    click(&app, "Cancel");
    assert!(a.get_confirm_text().is_empty(), "the button did nothing");
    assert_eq!(v.get_recordings().row_count(), 3);
    press(&app, "Remove Voice-over 3");
    click(&app, "Remove");
    assert_eq!(v.get_recordings().row_count(), 2);

    // The app "crashes" in the middle of one, some words after it was last
    // kept: all of it is there again.
    press(&app, "Record a voice-over");
    until("sound", || !v.get_waiting()).await;
    wait(500).await;
    assert!(app.c.autosave());
    let kept = || {
        let file = fs::read_to_string(dir.join("data/paddlecompare/recovery.json")).expect("file");
        let file: serde_json::Value = serde_json::from_str(&file).expect("json");
        file["project"]["voice_overs"][2]["seconds"].as_f64()
    };
    let kept = kept().expect("the recording");
    // It goes to the disk second by second.
    wait(2000).await;
    app.ui.hide().expect("hide");
    drop(app);
    let app = start();
    let a = app.ui.global::<AppBridge>();
    let v = app.ui.global::<VoiceBridge>();
    assert!(a.get_recovery_available() && !v.get_recording());
    press(&app, "Restore");
    until("restore", || !a.get_recovery_available()).await;
    let p = app.project();
    assert_eq!(
        (p.voice_overs.len(), v.get_recordings().row_count()),
        (3, 3)
    );
    let talk = &p.voice_overs[2];
    assert!(talk.seconds > kept + 0.5, "{} of {kept}", talk.seconds);
    app.show_tab(1);
    app.ui.global::<CompareBridge>().set_side_tab(3);
    wait(20).await;
    press(&app, &format!("Play {}", talk.name));
    assert!(v.get_playing() >= 0);
    wait(300).await;
    assert_eq!(a.get_error(), "");
    app.c.state.borrow_mut().dirty = false;
    app.c.shutdown();
    app.ui.hide().expect("hide");
}

async fn sharing_script(dir: &Path) {
    let app = start();
    let a = app.ui.global::<AppBridge>();
    let k = app.ui.global::<CompareBridge>();
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    a.invoke_share_project();
    assert!(!a.get_share_open(), "there is nothing yet");

    // The example is there from the first start on, each time as it was.
    press(&app, "Try it with the example project");
    until("the example", || app.project().clips.len() == 3).await;
    assert_eq!(app.title(), "Untitled");
    assert!(app.c.state.borrow().path.is_none() && !app.c.state.borrow().dirty);
    app.show_tab(1);
    until("its comparison", || k.get_layers().row_count() == 2).await;
    until("its picture", || k.get_frame().size().width == 1280).await;
    let l = app.ui.global::<LeaderboardBridge>();
    app.show_tab(2);
    assert_eq!(l.get_perfect_rows().row_count(), 1, "Ann's two runs");
    app.show_tab(0);
    app.ui.global::<EditorBridge>().invoke_delete_clip(0);
    a.invoke_open_example();
    assert_ne!(a.get_unsaved_prompt(), "", "a clip was deleted");
    a.invoke_unsaved_discard();
    until("the example again", || app.project().clips.len() == 3).await;
    a.invoke_new_project();
    until("a new project", || app.project().sources.is_empty()).await;

    let videos = vec![dir.join("a.mp4"), dir.join("b.mp4")];
    app.c.spawn(move |c| c.import_paths(videos));
    until("import", || app.project().sources.len() == 2).await;
    app.cut(0, "One", [100, 110, 150]);
    app.cut(1, "Two", [0, 10, 90]);
    app.show_tab(1);
    k.invoke_add_layer(0);
    app.c.state.borrow_mut().project.clips[0].set_note(120, "Late");

    // Only the run that is compared, as "run.paddlecompare".
    let mail = dir.join("mail");
    fs::write(dir.join("answer"), mail.join("run").display().to_string()).expect("answer");
    a.invoke_share_project();
    assert!(a.get_share_open() && a.get_share_can_cut() && !a.get_share_whole());
    assert_eq!(
        a.get_share_compared_label(),
        "Only the 1 run in Overlay & Compare"
    );
    a.set_share_only_compared(true);
    a.invoke_share_start();
    let file = mail.join("run.paddlecompare");
    until("the shared file", || file.exists()).await;
    until("the end of the job", || a.get_jobs().row_count() == 0).await;
    assert!(app.status().contains("Ready to send"), "{}", app.status());
    assert_eq!(app.project().clips.len(), 2, "the project stays as it is");

    // Opened, it is an ordinary project in a folder of its own.
    app.c.state.borrow_mut().dirty = false;
    app.c.open_path(file.clone());
    until("the shared project", || app.title() == "run").await;
    assert!(app.status().starts_with("Unpacked"), "{}", app.status());
    let p = app.project();
    assert_eq!((p.clips.len(), p.sources.len()), (1, 1));
    let c = &p.clips[0];
    assert_eq!((c.name.as_str(), c.out_frame - c.in_frame), ("One", 50));
    // Its note is still ten frames after the sync point.
    let notes = &c.moment_notes;
    assert_eq!((notes.len(), notes[0].text.as_str()), (1, "Late"));
    assert_eq!(notes[0].frame - c.sync_frame, 10);
    assert_eq!(p.sources[0].file_path, mail.join("run/videos/01 a.mp4"));
    assert_eq!(a.get_error(), "");

    // The same file again opens the same copy.
    app.c.open_path(file.clone());
    until("the copy", || app.status().starts_with("Opened your copy")).await;

    // One that did not arrive complete says so, and changes nothing.
    let bytes = fs::read(&file).expect("read");
    let half = mail.join("half.paddlecompare");
    fs::write(&half, &bytes[..bytes.len() / 2]).expect("write");
    app.c.open_path(half);
    until("the error", || a.get_error().contains("half")).await;
    assert_eq!(app.title(), "run");
    assert!(!mail.join("half").exists());

    // A report has the error, without the name of the file or its folder.
    a.invoke_report_problem();
    let report = String::from(a.get_problem_text());
    assert!(a.get_problem_open());
    assert!(
        report.contains(env!("CARGO_PKG_VERSION")) && report.contains("Could not open"),
        "{report}"
    );
    let folder = dir.file_name().expect("name").to_string_lossy();
    for name in [&*folder, "One", "a.mp4", "run."] {
        assert!(!report.contains(name), "{name} is in: {report}");
    }
    a.set_problem_open(false);

    // Stopped, it leaves nothing behind.
    a.invoke_dismiss_error();
    fs::write(
        dir.join("answer"),
        mail.join("no.paddlecompare").display().to_string(),
    )
    .expect("answer");
    a.invoke_share_project();
    a.invoke_share_start();
    until("the job", || a.get_jobs().row_count() == 1).await;
    app.c.cancel_share();
    until("the end of the job", || a.get_jobs().row_count() == 0).await;
    let left: Vec<_> = fs::read_dir(&mail)
        .expect("dir")
        .map(|e| e.expect("entry").file_name())
        .filter(|n| n.to_string_lossy().contains("no."))
        .collect();
    // It may have been done before it heard.
    assert!(
        left.is_empty() || app.status().contains("Ready"),
        "{left:?}, {}",
        app.status()
    );
    app.c.state.borrow_mut().dirty = false;
    app.c.shutdown();
    app.ui.hide().expect("hide");
}

async fn slow_playback_script(dir: &Path) {
    use crate::engine::LARGE_PICTURE_TAKES;
    let app = start();
    let a = app.ui.global::<AppBridge>();
    let (e, k) = (
        app.ui.global::<EditorBridge>(),
        app.ui.global::<CompareBridge>(),
    );
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    let choose = |size| {
        a.set_proxy_index(size);
        a.invoke_set_proxy(size);
    };
    choose(2);
    let videos = vec![dir.join("a.mp4"), dir.join("b.mp4")];
    app.c.spawn(move |c| c.import_paths(videos));
    until("import", || app.project().sources.len() == 2).await;
    app.cut(0, "One", [0, 10, 149]);
    app.cut(1, "Two", [0, 10, 149]);
    app.show_tab(1);
    k.invoke_add_layer(0);
    k.invoke_add_layer(1);
    k.set_loop_enabled(true);
    let width = || k.get_frame().size().width;
    until("the comparison", || width() == 1920).await;

    // Falling behind without small copies changes nothing.
    LARGE_PICTURE_TAKES.store(120, std::sync::atomic::Ordering::Relaxed);
    k.invoke_toggle_play();
    wait(3500).await;
    assert!(k.get_playing() && !a.get_eased());

    // Once they are there, playback goes over to them and says so. What the
    // user chose stays chosen.
    a.invoke_build_proxies();
    until("the change", || {
        a.get_eased() && app.status().contains("small copies")
    })
    .await;
    until("both small copies", || a.get_jobs().row_count() == 0).await;
    until("a small picture", || width() == 1280).await;
    assert!(k.get_playing());
    assert_eq!(a.get_proxy_index(), 2);
    wait(3000).await;
    assert!(a.get_eased(), "it does not go back and forth");

    // Whoever goes back to the larger picture keeps it.
    choose(2);
    assert!(!a.get_eased());
    until("the large picture", || width() == 1920).await;
    wait(3500).await;
    assert!(k.get_playing() && !a.get_eased());
    k.invoke_toggle_play();

    // Turned off and on again in the menu it starts afresh, in the Clip
    // Editor too; turned off it never happens, nor at full resolution.
    app.show_tab(0);
    e.set_loop_enabled(true);
    let turn = |on| {
        a.set_ease_playback(on);
        a.invoke_set_ease_playback();
    };
    turn(false);
    e.invoke_toggle_play();
    wait(3500).await;
    assert!(e.get_playing() && !a.get_eased());
    turn(true);
    until("the change in the editor", || a.get_eased()).await;
    turn(false);
    assert!(!a.get_eased());
    turn(true);
    choose(3);
    wait(3500).await;
    assert!(e.get_playing() && !a.get_eased());
    e.invoke_toggle_play();
}

async fn saving_script(dir: &Path) {
    let app = start();
    let (e, a) = (
        app.ui.global::<EditorBridge>(),
        app.ui.global::<AppBridge>(),
    );
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    // The save dialog is open once the stand-in has asked.
    let asked = async || until("the dialog", || dir.join("asked").exists()).await;
    let answer = |name: &str| {
        fs::write(dir.join("part"), dir.join(name).display().to_string()).expect("answer");
        fs::rename(dir.join("part"), dir.join("answer")).expect("answer");
    };
    let (first, second) = (dir.join("first.json"), dir.join("second.json"));
    Project::new().save(&second).expect("save");
    let path = || app.c.state.borrow().path.clone();

    let run = vec![dir.join("run.mp4")];
    app.c.spawn(move |c| c.import_paths(run));
    until("import", || app.project().sources.len() == 1).await;
    app.cut(0, "Run", [0, 10, 90]);
    assert_eq!(app.title(), "Untitled •");
    a.invoke_save_project();
    asked().await;
    answer("first.json");
    until("save", || path().as_ref() == Some(&first)).await;
    assert_eq!(app.title(), "first");

    // Looking at a clip changes nothing; a penalty does, and the title says so.
    e.invoke_select_clip(0);
    e.invoke_open_copy();
    assert_eq!(app.title(), "first");
    e.invoke_add_gate_penalty(3, 2);
    assert!(app.c.state.borrow().dirty);
    assert_eq!(app.title(), "first •");

    // An error about saving goes once a save works, or another project opens.
    let gone = dir.join("no such folder/first.json");
    let failed_save = async || {
        app.c.state.borrow_mut().path = Some(gone.clone());
        a.invoke_save_project();
        until("failed save", || a.get_error().contains("Could not save")).await;
        app.c.state.borrow_mut().path = Some(first.clone());
    };
    failed_save().await;
    a.invoke_save_project();
    until("save again", || app.title() == "first").await;
    assert_eq!(a.get_error(), "");
    failed_save().await;
    app.c.open_path(second.clone());
    until("open", || app.title() == "second").await;
    assert_eq!(a.get_error(), "");
    // One about something else stays.
    app.c.set_error("The video could not be exported");
    app.c.open_path(first.clone());
    until("open the first", || app.title() == "first").await;
    a.invoke_save_project();
    until("save the first", || app.status().contains("Saved")).await;
    assert!(a.get_error().contains("exported"));
    a.invoke_dismiss_error();

    // An export shows what there was when it was asked for, whatever is done
    // while its file dialog is still on screen.
    let k = app.ui.global::<CompareBridge>();
    app.show_tab(1);
    k.invoke_add_layer(0);
    app.c.seek_master(20);
    k.invoke_export_mark_in();
    app.c.seek_master(29);
    k.invoke_export_mark_out();
    app.ui.global::<crate::SpeedBridge>().invoke_whole(2);
    let out = dir.join("part.mp4");
    k.invoke_export_mp4();
    asked().await;
    k.invoke_export_clear_range();
    k.invoke_remove_layer(0);
    answer("part.mp4");
    until("the video", || out.exists()).await;
    until("the end of the job", || a.get_jobs().row_count() == 0).await;
    assert_eq!(a.get_error(), "");
    let frames = crate::video::probe(&out).expect("probe").total_frames;
    assert_eq!(frames, 20, "ten frames at half speed");
    app.show_tab(0);
    app.c.state.borrow_mut().dirty = false;

    // Another project is opened while the save dialog is still on screen: the
    // name chosen there was not meant for it.
    a.invoke_save_project_as();
    asked().await;
    app.c.open_path(second.clone());
    until("open meanwhile", || app.title() == "second").await;
    answer("copy of first.json");
    until("an answer", || !a.get_error().is_empty()).await;
    assert!(
        a.get_error().contains("copy of first.json"),
        "{}",
        a.get_error()
    );
    assert!(!dir.join("copy of first.json").exists());
    assert_eq!((app.title().as_str(), path()), ("second", Some(second)));

    // A shorter video took the place of the one the clip was cut from.
    fs::rename(dir.join("shorter.mp4"), dir.join("run.mp4")).expect("replace");
    app.c.open_path(first);
    until("open with a shorter video", || {
        app.title().starts_with("first")
    })
    .await;
    let p = app.project();
    assert_eq!((p.sources[0].total_frames, p.clips[0].out_frame), (50, 49));
    assert!(
        a.get_notice().contains("1 clip is shorter") && a.get_notice_can_save(),
        "{}",
        a.get_notice()
    );
    assert_eq!(app.title(), "first •");
    app.c.state.borrow_mut().dirty = false;
    app.c.shutdown();
    app.ui.hide().expect("hide");
}

async fn lists_script() {
    use slint::platform::Key;
    let app = start();
    let (e, k) = (
        app.ui.global::<EditorBridge>(),
        app.ui.global::<CompareBridge>(),
    );
    let window = app.ui.window();
    window.dispatch_event(WindowEvent::WindowActiveChanged(true));
    let find = |label: &str| {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app.ui, label)
            .next()
            .unwrap_or_else(|| panic!("no control called {label}"))
    };

    // The arrow keys go through an open list, and Esc closes it.
    let shown = |label: &str| find(label).accessible_expanded() == Some(true);
    let speed = k.get_speed_index();
    for (tab, page, list) in [
        (1, 0, "Playback speed"),
        (1, 0, "Clip group"),
        (1, 2, "Metric on the timeline"),
        (0, 1, "Save new marks to"),
    ] {
        app.show_tab(tab);
        k.set_side_tab(page);
        e.set_side_tab(page);
        wait(20).await;
        find(list).invoke_accessible_expand_action();
        wait(20).await;
        assert!(shown(list), "{list}");
        for _ in 0..2 {
            app.key(Key::UpArrow);
            wait(20).await;
            assert!(shown(list), "{list} lost the keyboard");
        }
        app.key(Key::Escape);
        wait(20).await;
        assert!(!shown(list), "{list} stays open");
    }
    assert_eq!(k.get_speed_index(), speed - 2);
    // The keys of the view still work afterwards.
    app.show_tab(1);
    wait(20).await;
    find("Playback speed").invoke_accessible_expand_action();
    wait(20).await;
    app.key(Key::Escape);
    wait(20).await;
    app.key("b");
    assert!(k.get_loop_enabled());
    app.key("b");
    app.ui.hide().expect("hide");
}

async fn small_window_script() {
    let app = start();
    let e = app.ui.global::<EditorBridge>();
    // 1200 px is the narrowest the window goes.
    let window = app.ui.window();
    window.set_size(slint::LogicalSize::new(1200.0, 700.0));
    // Shown beside the buttons under the video, which take the most room.
    e.set_shuttle_label("◀ 16×".into());
    for page in 0..4 {
        e.set_side_tab(page);
        wait(20).await;
        // The last tab ends where the panel does, 8 px before the window's edge.
        let tab = i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app.ui, "Zoom")
            .find(|t| t.accessible_role() == Some(AccessibleRole::Tab))
            .expect("tab");
        let end = tab.absolute_position().x + tab.size().width;
        assert!((end - 1192.0).abs() < 1.0, "page {page} ends at {end}");
    }
    app.ui.hide().expect("hide");
}

async fn updating_script(dir: &Path) {
    let app = start();
    let a = app.ui.global::<AppBridge>();
    let told = || fs::read_to_string(dir.join("told")).ok();

    // A copy from a package only points to the page.
    app.c.offer_update(Update::from_package("9.0.0"));
    assert_eq!(a.get_update_stage(), 3);
    a.invoke_update_later();
    assert_eq!(a.get_update_stage(), 0);

    // A download that gets stuck can be cancelled, and tried again later.
    app.c.offer_update(crate::updates::tests::stuck(dir));
    a.invoke_update_download();
    let job = a.get_jobs().row_data(0).expect("job");
    assert!(job.can_cancel && a.get_update_stage() == 0);
    wait(300).await;
    assert_eq!(a.get_jobs().row_count(), 1);
    a.invoke_cancel_job(job.id);
    until("the banner again", || a.get_update_stage() == 1).await;
    assert_eq!(a.get_jobs().row_count(), 0);
    assert!(a.get_error().is_empty() && app.status() == "Download cancelled");

    app.c
        .offer_update(crate::updates::tests::offered(dir, "0.2.0"));
    assert_eq!(a.get_update_stage(), 1);
    a.invoke_update_download();
    until("download", || a.get_update_stage() == 2).await;

    // Unsaved work: asks, and nothing happens on Cancel.
    assert!(super::may_quit());
    app.c.mark_dirty();
    assert!(!super::may_quit());
    assert!(a.get_unsaved_prompt().contains("before closing"));
    a.invoke_unsaved_cancel();
    a.invoke_update_install();
    assert!(a.get_unsaved_prompt().contains("installing the update"));
    a.invoke_unsaved_cancel();
    wait(300).await;
    assert!(told().is_none() && app.c.state.borrow().dirty);

    // Another copy is open, whose work nobody would ask about.
    let folder = crate::dirs::data().expect("folder");
    let other = RecoverySlot::claim(&folder).expect("slot");
    a.invoke_update_install();
    assert!(a.get_error().contains("second time"), "{}", a.get_error());
    assert!(a.get_unsaved_prompt().is_empty());
    // It is opened while the question is on screen.
    other.end();
    a.invoke_dismiss_error();
    a.invoke_update_install();
    assert!(!a.get_unsaved_prompt().is_empty());
    let other = RecoverySlot::claim(&folder).expect("slot");
    a.invoke_unsaved_discard();
    assert!(a.get_error().contains("second time"));
    wait(300).await;
    assert!(told().is_none());
    assert!(
        app.c.has_unsaved_work(),
        "given up although it did not close"
    );
    app.c.state.borrow_mut().dirty = false;
    other.end();

    // Saved and alone: closes, and the project opens again afterwards.
    let project = dir.join("my project.json");
    app.c.state.borrow().project.save(&project).expect("save");
    app.c.state.borrow_mut().path = Some(project.clone());
    a.invoke_update_install();
    let start = Instant::now();
    while told().is_none() && start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let told = told().expect("the installer was started");
    assert!(told.lines().any(|l| l == "apply"), "{told}");
    assert!(told.contains("0.2.0"), "{told}");
    assert!(
        told.lines().any(|l| Path::new(l) == project),
        "the project comes back: {told}"
    );
}

#[test]
#[ignore = "run by closing_the_window_ends_the_app_with_the_viewer_open"]
fn closing() {
    if env::var_os(DIR).is_none() {
        return;
    }
    i_slint_backend_testing::init_integration_test_with_system_time();
    slint::spawn_local(async {
        let app = start();
        app.ui.global::<AppBridge>().invoke_pop_out_viewer();
        assert!(app.c.viewer.borrow().is_some());
        app.ui.window().dispatch_event(WindowEvent::CloseRequested);
        wait(3000).await;
        eprintln!("still running with only the viewer");
        std::process::exit(1);
    })
    .expect("event loop");
    slint::run_event_loop_until_quit().expect("event loop");
    println!("SESSION COMPLETE");
}

#[test]
fn a_gopro_video_is_straightened_with_its_marks() {
    run_apart("straightening", |dir| {
        let (wide, plain) = (dir.join("wide.mp4"), dir.join("plain.mp4"));
        let made = video(&wide, "640x360", 25, 2, 440) && video(&plain, "640x360", 25, 2, 440);
        if made {
            crate::video::gopro::tests::claim(&wide, b'W', 123.2);
        }
        made
    });
}

#[test]
#[ignore = "run by a_gopro_video_is_straightened_with_its_marks"]
fn straightening() {
    play(|dir| async move { straightening_script(&dir).await });
}

async fn straightening_script(dir: &Path) {
    let app = start();
    let a = app.ui.global::<AppBridge>();
    let e = app.ui.global::<EditorBridge>();
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    let videos = ["plain", "wide"].map(|v| dir.join(format!("{v}.mp4")));
    app.c.spawn(move |c| c.import_paths(videos.to_vec()));
    until("the offer", || a.get_notice_can_straighten()).await;
    let told = a.get_notice();
    assert!(
        told.contains("“wide.mp4” was") && told.contains("HERO8 Black"),
        "{told}"
    );

    // Marked before, in a clip that is not saved yet.
    e.invoke_select_source(1);
    until("the video", || e.get_lens_note().contains("123°")).await;
    assert!(!e.get_lens_on());
    let spot = Pt::new(0.2, 0.3);
    let key = HullKeyFrame::manual(0, spot, Pt::new(0.5, 0.5));
    (app.c.state.borrow_mut().editor.draft).upsert_hull_key(key);
    until("the picture", || e.get_frame().size().width > 0).await;
    let picture = || e.get_frame().to_rgba8().expect("picture");
    wait(200).await;
    let filmed = picture();

    a.invoke_straighten_found();
    assert!(a.get_notice().is_empty() && app.status().starts_with("Straightened 1 video"));
    assert!(e.get_lens_on() && (e.get_lens_degrees() - 123.0).abs() < 0.1);
    assert_eq!(app.project().sources[0].lens, None);
    let bow = |app: &App| app.c.state.borrow().editor.draft.hull_keys[0].bow;
    let moved = bow(&app);
    // 0.6 of the way out at 61.5°: 1.14 times as far from the middle.
    let off = (moved.x - 0.158).abs() + (moved.y - 0.272).abs();
    assert!(off < 0.002, "{moved:?}");
    assert!(app.project().clips.is_empty(), "nothing was added");
    let changed = || picture().as_bytes() != filmed.as_bytes();
    until("the straight picture", changed).await;

    // What was under the mark is under it now.
    let colour = |p: &slint::SharedPixelBuffer<slint::Rgba8Pixel>, at: Pt| {
        let (w, h) = (p.width() as f32, p.height() as f32);
        let i = (at.y * h) as usize * p.width() as usize + (at.x * w) as usize;
        let c = p.as_slice()[i];
        [c.r, c.g, c.b].map(i32::from)
    };
    let (was, now) = (colour(&filmed, spot), colour(&picture(), moved));
    let off: i32 = was.iter().zip(now).map(|(a, b)| (a - b).abs()).sum();
    assert!(off < 60, "{was:?} became {now:?}");

    // By hand, for a video that says nothing about its lens.
    e.invoke_select_source(0);
    assert!(e.get_lens_note().is_empty() && !e.get_lens_on());
    e.invoke_set_straightened(true);
    assert!(e.get_lens_on() && app.status().contains("slider"));
    e.set_lens_degrees(90.0);
    e.invoke_lens_edited();
    let degrees = |app: &App| {
        app.project().sources[0]
            .lens
            .map(crate::model::Lens::degrees)
    };
    assert_eq!(degrees(&app), Some(90));
    app.c.end_undo_step();
    e.invoke_set_straightened(false);
    assert_eq!(degrees(&app), None);
    a.invoke_undo();
    assert_eq!(degrees(&app), Some(90));
    until("the panel", || e.get_lens_on()).await;
}

#[test]
fn backgrounds_are_matched_by_the_app_or_by_clicked_points() {
    run_apart("matching", |dir| {
        use crate::camera::tests::film;
        film(&dir.join("a.mp4"), 0.0, false);
        film(&dir.join("b.mp4"), 12.0, false);
        film(&dir.join("c.mp4"), 0.0, true);
        true
    });
}

#[test]
#[ignore = "run by backgrounds_are_matched_by_the_app_or_by_clicked_points"]
fn matching() {
    play(|dir| async move { matching_script(&dir).await });
}

async fn matching_script(dir: &Path) {
    use crate::camera::tests::{apart, truly_laid};
    let app = start();
    let a = app.ui.global::<AppBridge>();
    let k = app.ui.global::<CompareBridge>();
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    let videos = ["a", "b", "c"].map(|v| dir.join(format!("{v}.mp4")));
    app.c.spawn(move |c| c.import_paths(videos.to_vec()));
    until("import", || app.project().sources.len() == 3).await;
    for (n, name) in ["Ann", "Bea", "Cid"].into_iter().enumerate() {
        app.cut(n as i32, name, [0, 20, 59]);
    }
    // Bea's boat, moving with the picture.
    for (frame, x) in [(10, 0.4), (30, 0.5)] {
        let key = HullKeyFrame::manual(frame, Pt::new(x, 0.6), Pt::new(x - 0.1, 0.6));
        app.c.state.borrow_mut().project.clips[1].upsert_hull_key(key);
    }
    app.show_tab(1);
    k.invoke_add_layer(0);
    k.invoke_add_layer(1);
    app.c.seek_master(10);
    let built = || {
        let st = app.c.state.borrow();
        super::compare::build_compare_frame(&st.project, st.compare.master, &app.c.compare_opts())
    };
    let warps = || {
        built()
            .spec
            .layers
            .iter()
            .filter_map(|l| l.warp)
            .collect::<Vec<_>>()
    };

    // Found by itself: the upper run is redrawn as the lower camera saw it.
    assert!(warps().is_empty());
    click(&app, "Match backgrounds");
    assert!(k.get_match_banks());
    assert_eq!(a.get_jobs().row_count(), 1, "shows in the status bar");
    until("the backgrounds", || {
        warps().len() == 1 && a.get_jobs().row_count() == 0
    })
    .await;
    assert_eq!(k.get_banks_note(), "");
    let truly = truly_laid(30, 12.0, 30);
    let off = apart(&warps()[0], &truly);
    assert!(off < 0.015, "{off}");
    // The boat's line goes with its picture.
    let bow = truly
        .inverse()
        .and_then(|w| w.at(0.5, 0.6))
        .expect("in view");
    let near = |p: &Pt| (f64::from(p.x) - bow.0).hypot(f64::from(p.y) - bow.1) < 0.02;
    let scene = built().scene;
    assert!(scene.paths.iter().flat_map(|p| &p.points).any(near));
    // Side by side there is nothing to match, and it says so.
    k.set_layout(1);
    k.invoke_toggles_changed();
    assert!(warps().is_empty() && k.get_banks_note() != "");
    k.set_layout(0);
    k.invoke_toggles_changed();
    assert_eq!((warps().len(), k.get_banks_note().as_str()), (1, ""));

    // Another place: the app finds nothing, and points are clicked.
    k.invoke_remove_layer(1);
    k.invoke_add_layer(2);
    until("the other place", || k.get_banks_note().contains("Cid")).await;
    assert!(warps().is_empty() && a.get_jobs().row_count() == 0);
    wait(20).await;
    click(&app, "Click points…");
    assert!(k.get_marking() && !k.get_marking_enough());
    let left = |x: f32, y: f32| k.invoke_canvas_pressed(x / 2.0, y);
    let right = |x: f32, y: f32| k.invoke_canvas_pressed(0.5 + x / 2.0, y);
    right(0.5, 0.5);
    assert!(app.status().contains("first picture"));
    let things = [(0.2, 0.2), (0.8, 0.3), (0.5, 0.8)];
    for (n, (x, y)) in things.into_iter().enumerate() {
        // The first click of a pair can be put right by another.
        left(x + 0.1, y);
        left(x, y);
        assert!(k.get_marking_hint().contains("other picture"));
        right(x + 0.1, y);
        assert_eq!(k.get_marking_enough(), n == 2);
    }
    wait(20).await;
    assert_eq!(app.unnamed_controls(), [""; 0]);
    click(&app, "Undo click");
    assert!(!k.get_marking_enough());
    right(0.6, 0.8);
    assert!(app.project().clicked_banks.is_empty());
    click(&app, "Use points");
    assert!(!k.get_marking() && k.get_marks_here());
    let clicked = app.project().clicked_banks;
    assert_eq!(
        (clicked.len(), clicked[0].frame_a, clicked[0].frame_b),
        (1, 30, 30)
    );
    let (x, y) = warps()[0].at(0.5, 0.5).expect("in view");
    assert!((x - 0.6).hypot(y - 0.5) < 0.01, "{x} {y}");
    assert_eq!(k.get_banks_note(), "");
    // They are part of the project: undone, done again, and forgotten.
    a.invoke_undo();
    assert!(app.project().clicked_banks.is_empty() && warps().is_empty());
    assert_eq!(app.project().comparison.len(), 2);
    a.invoke_redo();
    assert_eq!(app.project().clicked_banks, clicked);
    wait(20).await;
    // Every row of the panel fits in it.
    let end = |label: &str| {
        let [x, _, w, _] = app.place(label);
        x + w
    };
    let panel = end("Export");
    for label in ["Click points…", "Forget points", "Even opacity", "Rename"] {
        assert!(end(label) <= panel, "{label}: {} of {panel}", end(label));
    }
    click(&app, "Forget points");
    assert!(app.project().clicked_banks.is_empty() && !k.get_marks_here());
    // Going back leaves everything as it was; so does switching off.
    wait(20).await;
    click(&app, "Click points…");
    left(0.5, 0.5);
    wait(20).await;
    click(&app, "Cancel");
    assert!(!k.get_marking() && app.project().clicked_banks.is_empty());
    click(&app, "Match backgrounds");
    assert!(!k.get_match_banks() && warps().is_empty() && k.get_banks_note() == "");
}

async fn jobs_script(dir: &Path) {
    let (long, short) = (dir.join("long.mp4"), dir.join("short.mp4"));
    let app = start();
    let (e, k, a) = (
        app.ui.global::<EditorBridge>(),
        app.ui.global::<CompareBridge>(),
        app.ui.global::<AppBridge>(),
    );
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    let import = async |path: &Path| {
        let (n, paths) = (app.project().sources.len() + 1, vec![path.to_path_buf()]);
        app.c.spawn(move |c| c.import_paths(paths));
        until("import", || app.project().sources.len() == n).await;
    };
    import(&long).await;
    app.cut(0, "First", [0, 5, 280]);
    app.cut(0, "Second", [0, 5, 280]);
    let row = |name: &str| {
        app.project()
            .clips
            .iter()
            .position(|c| c.name == name)
            .expect("clip") as i32
    };
    let keys = |name: &str| {
        app.project()
            .clips
            .iter()
            .find(|c| c.name == name)
            .expect("clip")
            .hull_keys
            .iter()
            .map(|k| k.frame)
            .collect::<Vec<_>>()
    };
    let mark = || {
        e.invoke_select_clip(row("First"));
        app.c.edit_draft(|ed| {
            ed.draft.hull_keys = vec![HullKeyFrame::manual(
                0,
                Pt::new(0.45, 0.5),
                Pt::new(0.3, 0.5),
            )]
        });
        e.invoke_jump_to(0);
    };

    // Tracking goes on in its own clip while another one is looked at.
    mark();
    e.invoke_auto_track();
    e.invoke_select_clip(row("Second"));
    until("tracking", || !e.get_tracking()).await;
    let alone = keys("First");
    assert!(alone.len() > 1, "{alone:?}");
    assert_eq!(
        keys("Second"),
        [0u64; 0],
        "points landed in the clip being looked at"
    );

    // Stopped and started again at once, it runs to the same end.
    mark();
    e.invoke_auto_track();
    wait(100).await;
    e.invoke_stop_track();
    mark();
    e.invoke_auto_track();
    wait(300).await;
    until("tracking again", || !e.get_tracking()).await;
    assert_eq!(keys("First"), alone, "{}", app.status());

    // "Track all" ends when the user turns to something else: tracking a video
    // with no saved clip afterwards stays there, and a clip being cut stays.
    let first_key = vec![HullKeyFrame::manual(
        0,
        Pt::new(0.45, 0.5),
        Pt::new(0.3, 0.5),
    )];
    let track_both = || {
        for name in ["Second", "First"] {
            e.invoke_select_clip(row(name));
            app.c
                .edit_draft(|ed| ed.draft.hull_keys = first_key.clone());
        }
        e.invoke_track_all();
        assert!(e.get_tracking() && app.c.track_queue.borrow().len() == 1);
    };
    track_both();
    e.invoke_select_source(0);
    assert!(!e.get_tracking() && app.c.track_queue.borrow().is_empty());
    app.c
        .edit_draft(|ed| ed.draft.hull_keys = first_key.clone());
    e.invoke_auto_track();
    until("tracking alone", || !e.get_tracking()).await;
    let cutting = || {
        (
            app.c.state.borrow().editor.editing,
            app.c.state.borrow().editor.draft.hull_keys.len(),
        )
    };
    assert!(cutting().0.is_none() && cutting().1 > 1, "{:?}", cutting());
    // It waits with the next clip for a note being written.
    let shown = || app.c.state.borrow().editor.draft.name.clone();
    app.ui
        .window()
        .dispatch_event(WindowEvent::WindowActiveChanged(true));
    track_both();
    let first = shown();
    app.key("a");
    wait(20).await;
    app.type_text("Is");
    until("the first clip", || !e.get_tracking()).await;
    wait(200).await;
    app.type_text(" it");
    assert_eq!((shown(), a.get_jobs().row_count()), (first.clone(), 1));
    app.save_note();
    let notes = |name: &str| app.project().clips[row(name) as usize].moment_notes.clone();
    assert_eq!(notes(&first)[0].text, "Is it");
    until("the other clip", || e.get_tracking()).await;
    assert!(shown() != first && notes(&shown()).is_empty());
    until("tracking both", || !e.get_tracking()).await;
    assert_eq!(a.get_jobs().row_count(), 0);

    track_both();
    e.invoke_new_clip();
    e.invoke_set_in();
    until("the clip being tracked", || !e.get_tracking()).await;
    assert!(
        app.c.state.borrow().editor.has_unsaved_clip() && app.c.track_queue.borrow().is_empty()
    );
    assert!(app.status().contains("save the clip"), "{}", app.status());
    e.invoke_select_clip(row("Second"));
    app.c.edit_draft(|ed| ed.draft.hull_keys.clear());

    // A track that loses the boat stops, its points are marked to check, and
    // "Track all" leaves the clip alone until they are put right.
    import(&dir.join("rock.mp4")).await;
    app.cut(1, "Rock", [0, 0, 149]);
    let on_boat = HullKeyFrame::manual(0, Pt::new(0.25, 0.5), Pt::new(0.0625, 0.5));
    app.c.edit_draft(|ed| ed.draft.hull_keys = vec![on_boat]);
    e.invoke_auto_track();
    until("the rock", || !e.get_tracking()).await;
    assert!(app.status().contains("lost the boat"), "{}", app.status());
    let rock = || {
        let p = app.project();
        let clip = p.clips.iter().find(|c| c.name == "Rock").expect("clip");
        clip.hull_keys.clone()
    };
    let lost = rock();
    for k in lost.iter().filter(|k| !k.is_doubtful()) {
        let bow = 160.0 + 2.4 * k.frame as f32;
        assert!(
            (k.bow.x * 640.0 - bow).abs() < 15.0,
            "{k:?} is not at {bow}"
        );
    }
    let wrong = lost.iter().filter(|k| k.is_poor()).count();
    assert!(
        wrong > 1 && lost.len() - wrong > 3,
        "{wrong} of {}",
        lost.len()
    );
    assert_eq!(e.get_doubtful_count(), wrong as i32);
    e.invoke_select_clip(row("First"));
    app.c.edit_draft(|ed| ed.draft.hull_keys.clear());
    e.invoke_track_all();
    assert!(
        !e.get_tracking() && app.status().contains("Rock was left out"),
        "{}",
        app.status()
    );
    assert_eq!(rock(), lost);
    // Nothing can be measured from a boat that is only a dot.
    e.invoke_select_clip(row("Rock"));
    let there = app.c.state.borrow().editor.frame;
    app.c.edit_draft(|ed| {
        ed.draft.hull_keys = vec![HullKeyFrame::manual(there, on_boat.bow, on_boat.bow)]
    });
    e.invoke_open_calib_wizard();
    e.invoke_calib_from_boat(false);
    assert!(app.status().contains("same spot"), "{}", app.status());
    app.c.edit_draft(|ed| ed.draft.hull_keys.clear());
    e.invoke_select_clip(row("Second"));

    // The page follows the calibration, set and taken away.
    mark();
    assert!(e.get_calib_status().contains("Not calibrated"));
    e.invoke_open_calib_wizard();
    e.invoke_calib_from_boat(false);
    assert!(
        e.get_calib_status().contains("3.50 m"),
        "{}",
        e.get_calib_status()
    );
    e.invoke_open_calib_wizard();
    e.invoke_calib_from_boat(true);
    assert!(
        e.get_calib_status().contains("every frame"),
        "{}",
        e.get_calib_status()
    );
    e.invoke_clear_calibration();
    assert!(e.get_calib_status().contains("Not calibrated"));

    // Deleting the clip ends its tracking.
    mark();
    e.invoke_auto_track();
    e.invoke_delete_clip(row("First"));
    until("tracking a deleted clip", || {
        !e.get_tracking() && a.get_jobs().row_count() == 0
    })
    .await;
    assert_eq!(keys("Second"), [0u64; 0]);

    // Closing the window during an export asks; the answer can be no.
    app.cut(0, "Third", [0, 5, 280]);
    app.show_tab(1);
    k.invoke_add_layer(0);
    k.invoke_add_layer(1);
    let out = dir.join("export.png");
    let spec = super::compare::build_compare_frame(&app.project(), 0, &app.c.compare_opts()).spec;
    let slow_export = ExportJob {
        kind: ExportKind::Png(out.clone()),
        output: Default::default(),
        sources: app.project().source_paths(),
        count: 1,
        fps: crate::model::FrameRate::new(25, 1),
        ghost_reach: 0,
        volumes: Default::default(),
        frame: Box::new(move |_| {
            std::thread::sleep(Duration::from_millis(700));
            ExportFrame {
                spec: spec.clone(),
                scene: crate::overlay::Scene::default(),
                heard: None,
                real: false,
            }
        }),
        voice: None,
        said: Vec::new(),
    };
    let (told, events) = std::sync::mpsc::channel();
    let sink = move |event| {
        let _ = told.send(event);
    };
    *app.c.export.borrow_mut() = Some(crate::export::spawn(slow_export, sink).expect("export"));
    app.c.state.borrow_mut().dirty = false;
    app.ui.window().dispatch_event(WindowEvent::CloseRequested);
    assert_eq!(a.get_confirm_title(), "Stop the export?");
    wait(20).await;
    let esc = slint::SharedString::from(slint::platform::Key::Escape);
    app.ui
        .window()
        .dispatch_event(WindowEvent::WindowActiveChanged(true));
    app.ui
        .window()
        .dispatch_event(WindowEvent::KeyPressed { text: esc.clone() });
    app.ui
        .window()
        .dispatch_event(WindowEvent::KeyReleased { text: esc });
    assert!(a.get_confirm_text().is_empty());
    assert!(app.ui.window().is_visible() && app.c.exporting());
    until("export", || !app.c.exporting()).await;
    if let Some(ExportEvent::Failed(why)) = events.iter().last() {
        panic!("{why}");
    }
    assert!(out.is_file());

    // Work begun for one project never reaches the next, and the ffmpeg
    // program measuring VMAF ends with its project, or with the app.
    let measuring = || {
        fs::read_to_string(dir.join("measuring"))
            .unwrap_or_default()
            .lines()
            .map(|p| PathBuf::from("/proc").join(p))
            .collect::<Vec<_>>()
    };
    k.invoke_run_vmaf();
    until("VMAF", || measuring().len() == 1).await;
    assert!(measuring()[0].exists());
    e.invoke_select_source(0);
    e.invoke_auto_split();
    k.invoke_sync_by_sound();
    let more = vec![long.clone()];
    app.c.spawn(move |c| c.import_paths(more));
    wait(1).await;
    app.c.track_queue.borrow_mut().push(crate::model::ClipId(3));
    app.c.replace_project(Project::new(), None);
    assert!(!measuring()[0].exists(), "ffmpeg still runs");
    until("import to stop", || a.get_jobs().row_count() == 0).await;
    assert!(
        app.project().sources.is_empty(),
        "the import landed in the new project"
    );
    import(&short).await;
    app.c.state.borrow_mut().dirty = false;
    wait(1500).await;
    assert!(
        app.project().clips.is_empty(),
        "old runs were added to the new project"
    );
    assert!(!app.c.state.borrow().dirty && app.c.track_queue.borrow().is_empty());
    assert!(
        !e.get_splitting()
            && !k.get_sound_syncing()
            && k.get_sound_report().is_empty()
            && a.get_error().is_empty()
    );

    app.cut(0, "A", [0, 5, 40]);
    app.cut(0, "B", [0, 5, 40]);
    app.show_tab(1);
    k.invoke_add_layer(0);
    k.invoke_add_layer(1);
    k.invoke_run_vmaf();
    until("VMAF again", || measuring().len() == 2).await;
    app.c.shutdown();
    assert!(!measuring()[1].exists(), "ffmpeg outlives the app");
    app.ui.hide().expect("hide");
}

async fn script(dir: &Path) {
    let event = dir.join("event");
    let saved = event.join("day.vcproj.json");

    // ---- First session: import, cut, copy, play, save. GPU decoding is on,
    // without a card that can do it.
    crate::video::set_hardware_decoding(true);
    let app = start();
    let (e, k, a) = (
        app.ui.global::<EditorBridge>(),
        app.ui.global::<CompareBridge>(),
        app.ui.global::<AppBridge>(),
    );
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    let videos = vec![event.join("run1.mp4"), event.join("run2.mp4")];
    app.c.spawn(move |c| c.import_paths(videos));
    until("import", || app.project().sources.len() == 2).await;
    let first = app
        .project()
        .sources
        .iter()
        .position(|s| s.display_name.contains("run1"))
        .expect("run1") as i32;
    app.cut(1 - first, "Second", [20, 40, 160]);
    app.cut(first, "First", [5, 15, 30]);
    assert_eq!(app.project().clips.len(), 2);

    // One note about the graphics card, and it stays away.
    until("graphics card note", || a.get_notice() == super::gpu_note()).await;
    assert!(a.get_hw_failed() && a.get_hw_decode());
    a.invoke_dismiss_notice();

    // Stroke at 0.2 s after sync; paddler. Both go to the other clip.
    e.invoke_jump_to(20);
    e.invoke_toggle_stroke();
    e.set_paddler("Ann".into());
    e.invoke_run_edited();
    press(&app, "Copy to…");
    assert!(e.get_copy_open());
    assert_eq!(e.get_copy_targets().row_count(), 1);
    assert!(
        app.unnamed_controls().is_empty(),
        "{:?}",
        app.unnamed_controls()
    );
    e.set_copy_marks(true);
    e.invoke_apply_copy();
    assert!(e.get_copy_open(), "nothing is ticked yet");
    press(&app, "All");
    press(&app, "Copy");
    assert!(!e.get_copy_open());
    let second = app
        .project()
        .clips
        .iter()
        .find(|c| c.name == "Second")
        .cloned()
        .expect("clip");
    assert_eq!(
        (second.strokes.as_slice(), second.run.paddler_name.as_str()),
        ([50].as_slice(), "Ann")
    );

    // Looped playback stays between In and Out, and comes round again.
    e.set_loop_enabled(true);
    e.invoke_jump_to(26);
    e.invoke_toggle_play();
    let (mut seen, mut rounds, mut last) = (Vec::new(), 0, 26);
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_millis(2600) {
        let f = app.c.state.borrow().editor.frame;
        rounds += i32::from(f < last);
        last = f;
        seen.push(f);
        wait(8).await;
    }
    assert!(seen.iter().all(|f| (5..=30).contains(f)), "{seen:?}");
    assert!((2..=3).contains(&rounds), "{rounds} rounds");
    e.invoke_toggle_play();
    assert_eq!(app.c.state.borrow().editor.shuttle, 0);
    assert!(heard(dir), "no sound reached the player");

    // Overlay & Compare: two layers, a marked section, every page's controls.
    app.show_tab(1);
    k.invoke_add_layer(0);
    k.invoke_add_layer(1);
    until("comparison", || k.get_layers().row_count() == 2).await;
    k.invoke_go_zero();
    k.invoke_step(2);
    k.invoke_loop_mark(true);
    k.invoke_step(10);
    k.invoke_loop_mark(false);
    let section = app.c.loop_section().expect("section");
    assert_eq!(section.1 - section.0, 10);
    assert!(k.get_loop_start() >= 0.0 && k.get_loop_end() > k.get_loop_start());
    k.invoke_toggle_play();
    let mut rounds = 0;
    let mut last = app.c.state.borrow().compare.master;
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_millis(1500) {
        let m = app.c.state.borrow().compare.master;
        assert!(
            (section.0..=section.1).contains(&m),
            "{m} outside {section:?}"
        );
        rounds += i32::from(m < last);
        last = m;
        wait(8).await;
    }
    assert!(rounds >= 2, "{rounds} rounds");
    k.invoke_toggle_play();
    k.invoke_loop_clear();
    k.set_loop_enabled(false);
    k.invoke_loop_toggled();
    assert!(app.c.loop_section().is_none());
    // Without a loop playback stops at the end.
    k.invoke_step(100_000);
    k.invoke_step(-5);
    k.invoke_toggle_play();
    until("the end", || !k.get_playing()).await;

    // Solid boats: each clip's river is learned, then the picture is built
    // with it; the wipe pauses it and says so.
    let solid = || {
        let st = app.c.state.borrow();
        let bundle = super::compare::build_compare_frame(&st.project, 0, &app.c.compare_opts());
        bundle
            .spec
            .layers
            .iter()
            .filter(|l| l.boat.is_some())
            .count()
    };
    k.set_solid_boats(true);
    k.invoke_toggles_changed();
    assert_eq!(
        a.get_jobs().row_count(),
        1,
        "learning shows in the status bar"
    );
    until("both rivers", || {
        solid() == 2 && a.get_jobs().row_count() == 0
    })
    .await;
    k.set_wipe_enabled(true);
    k.invoke_toggles_changed();
    assert!(solid() == 0 && k.get_solid_note().contains("wipe"));
    k.set_wipe_enabled(false);
    k.invoke_toggles_changed();
    assert!(solid() == 2 && k.get_solid_note().is_empty());

    // A third layer takes an even share by itself; a chosen opacity stays
    // until Even opacity is pressed. In pairs the boats stay solid.
    let opacities = || {
        app.project()
            .comparison
            .iter()
            .map(|l| (l.opacity * 100.0).round() as i32)
            .collect::<Vec<_>>()
    };
    k.invoke_add_layer(1);
    assert_eq!(
        (opacities(), k.get_opacity_even()),
        (vec![100, 50, 33], true)
    );
    k.invoke_set_opacity(1, 0.8);
    assert_eq!(
        (opacities(), k.get_opacity_even()),
        (vec![100, 80, 33], false)
    );
    wait(20).await;
    press(&app, "Even opacity");
    assert_eq!(
        (opacities(), k.get_opacity_even()),
        (vec![100, 50, 33], true)
    );
    k.set_layout(4);
    k.invoke_toggles_changed();
    assert_eq!(solid(), 3);
    k.set_layout(0);
    k.invoke_toggles_changed();
    k.invoke_remove_layer(2);
    assert_eq!(opacities(), [100, 50]);
    let mut unnamed = Vec::new();
    for tab in 0..3 {
        app.show_tab(tab);
        for page in 0..4 {
            e.set_side_tab(page);
            k.set_side_tab(page);
            k.set_tool_group(page);
            wait(20).await;
            unnamed.extend(
                app.unnamed_controls()
                    .iter()
                    .map(|c| format!("tab {tab}, page {page}: {c}")),
            );
        }
    }
    app.ui.global::<SettingsBridge>().set_open(true);
    wait(20).await;
    unnamed.extend(
        app.unnamed_controls()
            .iter()
            .map(|c| format!("settings: {c}")),
    );
    assert!(unnamed.is_empty(), "{unnamed:#?}");
    app.ui.global::<SettingsBridge>().set_open(false);
    assert_eq!(
        app.ui.global::<LeaderboardBridge>().get_rows().row_count(),
        2
    );

    assert_eq!(a.get_notice(), "");
    // Turned off, nothing is wrong; turned on, the card is tried again.
    a.invoke_set_hw_decode(false);
    assert!(!a.get_hw_failed() && !crate::video::hardware_failed());
    a.invoke_set_hw_decode(true);
    assert!(a.get_hw_failed());
    assert_eq!(
        (app.status().as_str(), a.get_notice().as_str()),
        (super::gpu_note(), "")
    );

    // Undo and redo.
    app.show_tab(0);
    wait(1200).await;
    e.set_paddler("Bea".into());
    e.invoke_run_edited();
    wait(1200).await;
    a.invoke_undo();
    let paddlers = |p: &Project| {
        p.clips
            .iter()
            .map(|c| c.run.paddler_name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(paddlers(&app.project()), ["Ann", "Ann"]);
    a.invoke_redo();
    assert!(paddlers(&app.project()).contains(&"Bea".to_owned()));
    a.invoke_undo();

    app.c.state.borrow_mut().path = Some(saved.clone());
    assert!(
        Rc::clone(&app.c).save_project(false).await,
        "{}",
        app.status()
    );
    assert!(!app.c.state.borrow().dirty);
    let at_save = app.project();
    assert_eq!(
        paddlers(&Project::load(&saved).expect("saved file")),
        ["Ann", "Ann"]
    );

    // An unsaved edit reaches the recovery file, then the app "crashes".
    e.set_paddler("Cleo".into());
    e.invoke_run_edited();
    app.c.mark_dirty();
    assert!(app.c.autosave());
    let crashed = app.project();
    app.ui.hide().expect("hide");
    drop(app);

    // ---- Second session: the banner waits while other work goes on.
    let app = start();
    let a = app.ui.global::<AppBridge>();
    assert!(a.get_recovery_available() && a.get_recovery_label().contains("day.vcproj.json"));
    app.c.mark_dirty();
    assert!(app.c.autosave());
    app.c.state.borrow_mut().dirty = false;
    app.c.shutdown();
    app.ui.hide().expect("hide");
    drop(app);

    // ---- Third session: still offered; Restore brings the edit back.
    let app = start();
    let a = app.ui.global::<AppBridge>();
    assert!(a.get_recovery_available(), "ignored recovery was lost");
    press(&app, "Restore");
    until("restore", || !a.get_recovery_available()).await;
    assert_eq!(paddlers(&app.project()), paddlers(&crashed));
    assert!(app.c.state.borrow().dirty);
    assert_eq!(app.c.state.borrow().path.as_deref(), Some(saved.as_path()));

    // Opening the saved file over it asks first, then shows what was saved.
    super::open_files(vec![saved.clone()]);
    until("question", || !a.get_unsaved_prompt().is_empty()).await;
    press(&app, "Don't save");
    until("open", || paddlers(&app.project()) == ["Ann", "Ann"]).await;
    let opened = app.project();
    assert_eq!(opened.clips, at_save.clips);
    assert_eq!(opened.comparison, at_save.comparison);
    assert!(a.get_error().is_empty(), "{}", a.get_error());
    app.c.shutdown();
    app.ui.hide().expect("hide");
    drop(app);

    // ---- Fourth session: nothing to recover; the folder has been moved.
    let moved = dir.join("moved");
    fs::rename(&event, &moved).expect("move");
    let app = start();
    let a = app.ui.global::<AppBridge>();
    assert!(!a.get_recovery_available());
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    app.c.open_path(moved.join("day.vcproj.json"));
    until("open after moving", || app.project().sources.len() == 2).await;
    assert!(
        app.project()
            .sources
            .iter()
            .all(|s| s.file_path.starts_with(&moved) && s.file_path.is_file())
    );
    assert!(!a.get_notice_can_locate());

    // One video that cannot be read, or is not there, does not keep the
    // others from getting their preview.
    let built = |v: &Path| crate::video::proxy_cache::lookup(v).is_some();
    let videos = app.project().source_paths();
    fs::rename(&videos[0], dir.join("away.mp4")).expect("move");
    fs::write(&videos[0], "not a video").expect("write");
    a.invoke_build_proxies();
    until("previews", || a.get_jobs().row_count() == 0).await;
    let name = app.project().sources[0].display_name.clone();
    assert!(
        built(&videos[1]) && a.get_error().contains(&name),
        "{}",
        a.get_error()
    );
    crate::video::proxy_cache::clear();
    fs::remove_file(&videos[0]).expect("remove");
    a.set_error("".into());
    a.invoke_build_proxies();
    until("previews again", || a.get_jobs().row_count() == 0).await;
    assert!(
        built(&videos[1]) && a.get_error().is_empty(),
        "{}",
        a.get_error()
    );
    a.invoke_build_proxies();
    assert!(
        app.status().contains("1 video not found"),
        "{}",
        app.status()
    );
    app.c.shutdown();
    app.ui.hide().expect("hide");

    // Uninstalling on Windows takes the previews along, and nothing else.
    let previews = crate::dirs::cache().expect("folder");
    assert!(previews.join("proxies").read_dir().expect("dir").count() > 0);
    crate::video::proxy_cache::remove_all();
    assert!(!previews.exists());
    assert!(crate::dirs::data().expect("folder").exists());
}

/// Whether the stand-in player was given sound that is not silence.
fn heard(dir: &Path) -> bool {
    fs::read_dir(dir)
        .expect("dir")
        .flatten()
        .filter(|f| f.file_name().to_string_lossy().starts_with("sound-"))
        .filter_map(|f| fs::read(f.path()).ok())
        .any(|b| {
            b.as_chunks::<4>()
                .0
                .iter()
                .any(|s| f32::from_ne_bytes(*s).abs() > 0.01)
        })
}
