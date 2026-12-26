//! "Report a problem": a text about the app and the computer that the user can
//! read, change, copy or take to GitHub. The app itself sends nothing. Names
//! of people, videos and folders are taken out before it is shown.

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use std::{fs, panic, thread};

use slint::{ComponentHandle, Model};

use super::Controller;
use super::convert::counted;
use crate::model::Project;
use crate::{AppBridge, AppWindow, SettingsBridge, dirs, sys, updates};

/// How many of the last error messages are kept.
const ERRORS: usize = 8;
/// A crash is only of interest for so long.
const CRASH_AGE: Duration = Duration::from_secs(14 * 24 * 3600);
/// More does not fit into a web address, in characters as GitHub gets them.
const ADDRESS_LIMIT: usize = 7000;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Notes the next panic for the report, besides what already happens then.
/// Call once, first thing.
pub fn watch_for_crashes() {
    let before = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        before(info);
        let Some(file) = crash_file() else { return };
        let what = info.payload_as_str().unwrap_or("no message");
        let place = info.location().map(ToString::to_string).unwrap_or_default();
        let part = thread::current().name().unwrap_or("unnamed").to_owned();
        let _ = file.parent().map(fs::create_dir_all);
        let _ = fs::write(
            file,
            format!("PaddleCompare {VERSION}, in “{part}” at {place}:\n{what}\n"),
        );
    }));
}

fn crash_file() -> Option<PathBuf> {
    Some(dirs::data()?.join("last-crash.txt"))
}

/// What the app noted when it last crashed, with how long ago that was.
fn last_crash(file: &Path) -> Option<String> {
    let age = fs::metadata(file).ok()?.modified().ok()?.elapsed();
    // A clock put back since: it is recent.
    let age = age.unwrap_or_default();
    if age > CRASH_AGE {
        return None;
    }
    let when = match age.as_secs() / (24 * 3600) {
        0 => "less than a day ago".to_owned(),
        1 => "a day ago".to_owned(),
        n => format!("{n} days ago"),
    };
    let text = fs::read_to_string(file).ok()?;
    Some(format!("{when}, {}", text.trim()))
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let app = ui.global::<AppBridge>();
    on!(ctrl, app, on_report_problem, |c| c.report_problem());
    app.on_problem_address(|text| address(&text).into());
}

impl Controller {
    /// Keeps an error message for the report.
    pub(super) fn remember_error(&self, message: &str) {
        let mut errors = self.recent_errors.borrow_mut();
        if message.is_empty() || errors.back().is_some_and(|e| e == message) {
            return;
        }
        if errors.len() == ERRORS {
            errors.pop_front();
        }
        errors.push_back(message.to_owned());
    }

    fn report_problem(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let a = ui.global::<AppBridge>();
        a.set_problem_text(self.problem_text(&ui).into());
        a.set_problem_open(true);
    }

    fn problem_text(&self, ui: &AppWindow) -> String {
        let s = ui.global::<SettingsBridge>();
        let a = ui.global::<AppBridge>();
        let st = self.state.borrow();
        let p = &st.project;
        let mut t = String::from("What I did and what went wrong:\n\n\n");
        let mut line = |name: &str, value: String| {
            let _ = writeln!(t, "{name}: {value}");
        };
        line(
            "PaddleCompare",
            format!("{VERSION}, {}", updates::how_installed()),
        );
        line(
            "System",
            format!("{}, {}", sys::name(), std::env::consts::ARCH),
        );
        let threads = thread::available_parallelism().map_or(0, |n| n.get());
        let memory = sys::memory().total.unwrap_or(0) as f64 / f64::from(1 << 30);
        line(
            "Computer",
            format!("{threads} threads, {memory:.0} GB memory"),
        );
        let graphics = sys::graphics();
        line(
            "Graphics",
            if graphics.is_empty() {
                "none found".to_owned()
            } else {
                graphics.join("; ")
            },
        );
        let on_off = |on: bool| if on { "on" } else { "off" };
        line(
            "Settings",
            format!(
                "preview {}, GPU decode {}, small copies by themselves {}, window drawn by the {}",
                usize::try_from(a.get_proxy_index())
                    .ok()
                    .and_then(|i| a.get_proxy_options().row_data(i))
                    .unwrap_or_default(),
                on_off(a.get_hw_decode()),
                on_off(s.get_auto_proxies()),
                if s.get_drawing_on_cpu() {
                    "processor"
                } else {
                    "graphics card"
                },
            ),
        );
        let videos: Vec<_> = p
            .sources
            .iter()
            .take(6)
            .map(|v| format!("{}×{} at {:.2}", v.width, v.height, v.fps.as_f64()))
            .collect();
        line(
            "Project",
            format!(
                "{} ({}), {}, {} compared",
                counted(p.sources.len(), "video"),
                videos.join(", "),
                counted(p.clips.len(), "clip"),
                p.comparison.len()
            ),
        );
        let names = names_in(p, st.path.as_deref());
        let errors = self.recent_errors.borrow();
        if !errors.is_empty() {
            t += "Last messages:\n";
            for e in errors.iter() {
                let _ = writeln!(t, "- {}", without_names(e, &names));
            }
        }
        if let Some(crash) = crash_file().as_deref().and_then(last_crash) {
            let _ = writeln!(t, "Last crash: {}", without_names(&crash, &names));
        }
        t
    }
}

/// What must not go into a report, and what stands there instead. The longest
/// come first, as one can be part of another.
fn names_in(p: &Project, path: Option<&Path>) -> Vec<(String, String)> {
    let mut names = Vec::new();
    let mut add = |name: &str, instead: String| {
        let name = name.trim();
        if name.chars().count() > 1 {
            names.push((name.to_owned(), instead));
        }
    };
    let mut add_file = |path: &Path, instead: &str| {
        for part in [path.file_name(), path.file_stem()].into_iter().flatten() {
            let part = part.to_string_lossy();
            add(&part, format!("({instead})"));
            add(part.trim_end_matches(".vcproj"), format!("({instead})"));
        }
    };
    if let Some(path) = path {
        add_file(path, "the project");
    }
    for (n, s) in p.sources.iter().enumerate() {
        add_file(&s.file_path, &format!("video {}", n + 1));
        add_file(Path::new(&s.display_name), &format!("video {}", n + 1));
    }
    for (n, c) in p.clips.iter().enumerate() {
        add(&c.name, format!("(clip {})", n + 1));
        add(&c.run.paddler_name, format!("(paddler of clip {})", n + 1));
    }
    if let Some(user) = home().as_deref().and_then(Path::file_name) {
        add(&user.to_string_lossy(), "(user)".into());
    }
    names.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    names
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// `text` without folders and without these `names`.
fn without_names(text: &str, names: &[(String, String)]) -> String {
    // Folders first, while they can still be told by their shape.
    let mut text = without_folders(text);
    for (name, instead) in names {
        text = replace_words(&text, name, instead);
    }
    text
}

/// Puts `instead` where `name` stands as a word of its own.
fn replace_words(text: &str, name: &str, instead: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (at, _) in text.match_indices(name) {
        let end = at + name.len();
        let before = text[..at].chars().next_back();
        let after = text[end..].chars().next();
        let inside = |c: Option<char>, edge: Option<char>| {
            c.is_some_and(char::is_alphanumeric) && edge.is_some_and(char::is_alphanumeric)
        };
        if inside(before, name.chars().next()) || inside(after, name.chars().next_back()) {
            continue;
        }
        out += &text[from..at];
        out += instead;
        from = end;
    }
    out + &text[from..]
}

/// Writes "(a file.mp4)" for every full path. A path can have spaces in it, so
/// it goes on to the next sign that cannot well be part of one.
fn without_folders(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = start_of_path(rest) {
        out += &rest[..at];
        let path = &rest[at..];
        let end = [
            ": ", ", ", "; ", " (", "\n", "\"", "”", "’", "'", ")", " → ",
        ]
        .iter()
        .filter_map(|stop| path.find(stop))
        .min()
        .unwrap_or(path.len());
        out += &shown(path[..end].trim_end_matches(['.', ':']));
        rest = &path[path[..end].trim_end_matches(['.', ':']).len()..];
    }
    out + rest
}

/// Where the first `/home/…`, `C:\…` or `\\server\…` in `text` begins.
fn start_of_path(text: &str) -> Option<usize> {
    let mut before = None;
    for (at, c) in text.char_indices() {
        let word_begins =
            !before.is_some_and(|b: char| b.is_alphanumeric() || "./\\:_-".contains(b));
        let rest = &text[at..];
        let next = |n: usize| rest.chars().nth(n);
        let found = match c {
            '/' => next(1).is_some_and(|n| n.is_alphanumeric() || n == '.'),
            '\\' => next(1) == Some('\\'),
            c if c.is_ascii_alphabetic() => {
                next(1) == Some(':') && matches!(next(2), Some('\\' | '/'))
                    // Not the one in "https://".
                    && !(next(2) == Some('/') && next(3) == Some('/'))
            }
            _ => false,
        };
        if word_begins && found {
            return Some(at);
        }
        before = Some(c);
    }
    None
}

/// What of `path` may be told: its kind, or the place in a library's code.
fn shown(path: &str) -> String {
    let path = path.replace('\\', "/");
    if let Some((_, code)) = path.split_once("/registry/src/")
        && let Some((_, code)) = code.split_once('/')
    {
        return code.to_owned();
    }
    let name = path.rsplit('/').next().unwrap_or_default();
    match name.rsplit_once('.') {
        Some((_, end))
            if (1..=5).contains(&end.len()) && end.chars().all(char::is_alphanumeric) =>
        {
            format!("(a file.{end})")
        }
        _ => "(a file or folder)".to_owned(),
    }
}

/// The page on GitHub for a new report, with `text` in it.
fn address(text: &str) -> String {
    let mut body = String::new();
    for c in text.chars() {
        let mut bytes = [0; 4];
        let mut coded = String::new();
        for b in c.encode_utf8(&mut bytes).bytes() {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                coded.push(b as char);
            } else {
                let _ = write!(coded, "%{b:02X}");
            }
        }
        if body.len() + coded.len() > ADDRESS_LIMIT {
            break;
        }
        body += &coded;
    }
    format!("{}/issues/new?body={body}", env!("CARGO_PKG_REPOSITORY"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ClipCut, FrameRate, SourceId, SourceVideo};

    fn project() -> Project {
        let mut p = Project::new();
        let source = p.add_source(SourceVideo {
            id: SourceId(0),
            file_path: "/home/kim/Club videos/Heat, final.mp4".into(),
            display_name: "Heat, final.mp4".into(),
            total_frames: 100,
            fps: FrameRate::new(50, 1),
            width: 1920,
            height: 1080,
            rotation: 0,
            lens: None,
            relative_path: None,
        });
        let mut c = ClipCut::new(p.new_clip_id(), source);
        c.name = "Robin 2".into();
        c.run.paddler_name = "Robin".into();
        p.upsert_clip(c);
        p
    }

    #[test]
    fn nobody_is_named_in_a_report() {
        let p = project();
        let names = names_in(&p, Some(Path::new("/home/kim/Sunday test.vcproj.json")));
        for (text, told) in [
            (
                "Could not save /home/kim/My runs/x.vcproj.json: Permission denied (os error 13)",
                "Could not save (a file.json): Permission denied (os error 13)",
            ),
            (
                r"Could not open C:\Users\Kim Doe\a b.MP4: gone",
                "Could not open (a file.MP4): gone",
            ),
            (r"In \\server\club\runs.", "In (a file or folder)."),
            ("Heat, final.mp4 was not found", "(video 1) was not found"),
            (
                "Heat, final: not enough of the bank",
                "(video 1): not enough of the bank",
            ),
            (
                "“Robin 2” has no finish, Robin; Robinson stays",
                "“(clip 1)” has no finish, (paddler of clip 1); Robinson stays",
            ),
            ("Sunday test was changed", "(the project) was changed"),
            (
                "at src/app/mod.rs:12:5: and/or 25/50 at https://example.org/x",
                "at src/app/mod.rs:12:5: and/or 25/50 at https://example.org/x",
            ),
            (
                "at /home/runner/.cargo/registry/src/index.crates.io-1949/slint-1.19.1/api.rs:3:1:\nno",
                "at slint-1.19.1/api.rs:3:1:\nno",
            ),
        ] {
            assert_eq!(without_names(text, &names), told);
        }
    }

    #[test]
    fn the_web_address_holds_any_text_and_is_never_too_long() {
        let a = address("a b&c=é\n");
        assert!(a.ends_with("/issues/new?body=a%20b%26c%3D%C3%A9%0A"), "{a}");
        let long = address(&"é".repeat(10_000));
        assert!(long.len() < ADDRESS_LIMIT + 100);
        assert!(long.ends_with("%C3%A9"));
    }

    #[test]
    fn only_a_recent_crash_is_told() {
        let file = std::env::temp_dir().join(format!("rvc-crash-{}", std::process::id()));
        assert_eq!(last_crash(&file), None);
        fs::write(&file, "PaddleCompare 9, in “main” at x:\nwhy\n").expect("write");
        let told = last_crash(&file).expect("a crash");
        assert_eq!(
            told,
            "less than a day ago, PaddleCompare 9, in “main” at x:\nwhy"
        );
        let long_ago = std::time::SystemTime::now() - CRASH_AGE - Duration::from_secs(60);
        let open = fs::File::options().write(true).open(&file).expect("open");
        open.set_modified(long_ago).expect("time");
        assert_eq!(last_crash(&file), None);
        let _ = fs::remove_file(&file);
    }
}
