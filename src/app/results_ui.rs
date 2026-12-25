//! Official times: reading a results list and pairing it with the runs. The
//! list is let go of when its window closes.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::thread;

use rfd::AsyncFileDialog;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::convert::{counted, model, strings, sync_model};
use super::{Controller, row, to_i32};
use crate::model::kinematics::summarize_with;
use crate::model::{
    BoatClass, ClipCut, ClipId, Discipline, OfficialResult, OfficialStatus, Project,
};
use crate::results::{self, Doubt, Entry, Kept, List, Mine, Run, words};
use crate::{AppWindow, ResultClip, ResultRow, ResultRun, ResultsBridge};

/// What is in the open window.
#[derive(Default)]
pub(super) struct Session {
    clips: Vec<Clip>,
    rows: Rc<VecModel<ResultClip>>,
    list: List,
    /// The words of every boat's names and clubs, to search in.
    plain: Vec<String>,
    /// The boats that are shown, by their place in the list, each with the
    /// buttons for its runs.
    shown: Vec<(usize, Rc<VecModel<ResultRun>>)>,
    /// Counts the files read, so that only the last one is shown.
    ticket: u64,
}

struct Clip {
    id: ClipId,
    name: String,
    paddler: String,
    class: BoatClass,
    slalom: bool,
    /// Start to finish in the video.
    measured: Option<f64>,
    had: Option<OfficialResult>,
    now: Option<OfficialResult>,
    /// Whose time it is, as long as the list is there.
    whose: String,
    /// The run in the list.
    from: Option<(usize, usize)>,
    /// Why the app was not sure of it, until the user chooses.
    doubt: Option<Doubt>,
    /// The list has this time for somebody else.
    not_theirs: bool,
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let b = ui.global::<ResultsBridge>();
    on!(ctrl, b, on_start, |c| {
        c.start_results();
    });
    on!(ctrl, b, on_choose_file, |c| c
        .spawn(Controller::choose_results));
    on!(ctrl, b, on_filter, |c| c.show_list());
    on!(ctrl, b, on_clip_chosen, |c| c.show_choices());
    on!(ctrl, b, on_take, |c, boat: i32, run: i32| c
        .take_result(boat, run));
    on!(ctrl, b, on_clear, |c, clip: i32| c.clear_result(clip));
    on!(ctrl, b, on_use, |c| c.use_results());
    on!(ctrl, b, on_cancel, |c| c.close_results());
}

/// "DNF" and the like; `None` for a run with a time that counts.
fn status_text(status: OfficialStatus) -> Option<&'static str> {
    match status {
        OfficialStatus::Finished => None,
        OfficialStatus::DidNotFinish => Some("DNF"),
        OfficialStatus::DidNotStart => Some("DNS"),
        OfficialStatus::Disqualified => Some("DSQ"),
    }
}

/// An official time as shown: "59.22", "92.30 +4 s" with penalties, or "DNF".
fn time_text(status: OfficialStatus, seconds: Option<f64>, penalty: Option<f64>) -> String {
    match (status_text(status), seconds) {
        (Some(text), _) => text.to_owned(),
        (None, None) => "—".to_owned(),
        (None, Some(s)) => match penalty.filter(|p| *p > 0.0) {
            Some(p) => format!("{s:.2} +{p} s"),
            None => format!("{s:.2}"),
        },
    }
}

/// The time that can be compared with a measured one, without penalties.
pub(super) fn official_seconds(r: &OfficialResult) -> Option<f64> {
    r.seconds.filter(|_| r.status == OfficialStatus::Finished)
}

/// "59.22 (+0.12)": the official time, and how much longer it is than the one
/// `measured` from start to finish.
pub(super) fn official_text(r: &OfficialResult, measured: Option<f64>) -> String {
    let time = time_text(r.status, r.seconds, r.penalty_seconds);
    match official_seconds(r).zip(measured) {
        Some((official, measured)) => format!("{time} ({:+.2})", official - measured),
        None => time,
    }
}

/// What to look at in a time that was only proposed.
fn check_text(doubt: Doubt) -> &'static str {
    match doubt {
        Doubt::Name => "Check the name: in the list it is not quite the same",
        Doubt::Class => "Check the class: the list does not make it clear",
        Doubt::Run => "Check which run this is",
        Doubt::Penalties => "Check the penalties: the list has none for this run",
    }
}

/// What a result is from: "MK1, run 2, place 3 of 14".
fn origin(r: &OfficialResult) -> String {
    let mut parts = Vec::new();
    if !r.class.is_empty() {
        parts.push(r.class.clone());
    }
    parts.push(format!("run {}", r.run));
    if let Some(place) = r.place {
        let of = r.field.map(|n| format!(" of {n}")).unwrap_or_default();
        parts.push(format!("place {place}{of}"));
    }
    parts.join(", ")
}

fn measured(p: &Project, clip: &ClipCut) -> Option<f64> {
    let source = p.clip_source(clip)?;
    summarize_with(clip, p.setup_for(clip), source.fps, &[]).run_time
}

impl Clip {
    fn new(p: &Project, c: &ClipCut) -> Self {
        Self {
            id: c.id,
            name: c.name.clone(),
            paddler: c.run.paddler_name.trim().to_owned(),
            class: c.run.boat_class,
            slalom: c.run.discipline == Discipline::Slalom,
            measured: measured(p, c),
            had: c.run.official.clone(),
            now: c.run.official.clone(),
            whose: String::new(),
            from: None,
            doubt: None,
            not_theirs: false,
        }
    }

    fn row(&self) -> ResultClip {
        let class = self.class.label();
        let source = self.now.as_ref().map_or_else(String::new, |r| {
            let whose = if self.whose.is_empty() {
                &r.event
            } else {
                &self.whose
            };
            [whose.as_str(), &origin(r)]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ")
        });
        ResultClip {
            name: self.name.as_str().into(),
            who: if self.paddler.is_empty() {
                class.into()
            } else {
                format!("{} · {class}", self.paddler).into()
            },
            measured: match self.measured {
                Some(t) => format!("measured {t:.2}").into(),
                None => "not measured".into(),
            },
            official: match &self.now {
                Some(r) => official_text(r, self.measured).into(),
                None => SharedString::default(),
            },
            source: source.into(),
            check: if self.not_theirs {
                format!("Check: this list has no such time for {}", self.paddler).into()
            } else {
                self.doubt.map_or("", check_text).into()
            },
        }
    }
}

impl Session {
    /// Takes over a list that was read and proposes its runs. Clips that have
    /// an official time already keep it.
    fn propose(&mut self, list: List) {
        for clip in &mut self.clips {
            let kept = clip.now.as_ref().map(|r| list.find(r, &clip.paddler));
            clip.from = match kept {
                Some(Kept::Here(run)) => Some(run),
                _ => None,
            };
            clip.not_theirs = kept == Some(Kept::NotTheirs);
        }
        let mine: Vec<Mine> = self
            .clips
            .iter()
            .map(|c| Mine {
                name: match (&c.now, c.from) {
                    // One from another list is not to be found in this one.
                    (Some(_), None) => "",
                    _ if c.paddler.is_empty() => &c.name,
                    _ => &c.paddler,
                },
                class: c.class,
                seconds: c.measured,
                slalom: c.slalom,
                has: c.from,
            })
            .collect();
        let found = results::propose(&list, &mine);
        self.plain = list
            .entries
            .iter()
            .map(|e| words(&format!("{} {}", e.crew(), e.clubs.join(" "))).join(" "))
            .collect();
        self.list = list;
        for (i, found) in found.into_iter().enumerate() {
            if let Some(offer) = found.filter(|_| self.clips[i].now.is_none()) {
                self.give(i, offer.run);
                self.clips[i].doubt = offer.doubt;
            }
        }
    }

    fn give(&mut self, clip: usize, (boat, run): (usize, usize)) {
        if let Some(clip) = self.clips.get_mut(clip)
            && let Some(result) = self.list.result(boat, run)
        {
            clip.now = Some(result);
            clip.whose = self.list.entries[boat].crew();
            clip.from = Some((boat, run));
            (clip.doubt, clip.not_theirs) = (None, false);
        }
    }

    /// The buttons for the runs of a boat; `marked` is the clip they are for.
    fn buttons(&self, boat: usize, marked: usize) -> Vec<ResultRun> {
        let e = &self.list.entries[boat];
        let run = |(i, r): (usize, &Run)| {
            let this = Some((boat, i));
            let time = time_text(r.status, r.seconds, r.penalty);
            ResultRun {
                text: format!("{}:  {time}", r.number).into(),
                label: format!("{}, run {}, {time}", e.crew(), r.number).into(),
                here: self.clips.get(marked).is_some_and(|c| c.from == this),
                used: self.clips.iter().any(|c| c.from == this),
            }
        };
        e.runs.iter().enumerate().map(run).collect()
    }

    /// The classes in the order of the list.
    fn classes(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let classes = self.list.entries.iter().map(|e| &e.class);
        classes
            .filter(|c| !c.is_empty() && seen.insert(*c))
            .cloned()
            .collect()
    }
}

fn boat_row(e: &Entry, runs: &Rc<VecModel<ResultRun>>) -> ResultRow {
    let mut clubs = e.clubs.clone();
    clubs.dedup();
    ResultRow {
        place: e
            .place
            .map_or_else(SharedString::default, |p| slint::format!("{p}")),
        class: e.class.as_str().into(),
        crew: e.crew().into(),
        club: clubs.join(" / ").into(),
        runs: ModelRc::from(Rc::clone(runs)),
    }
}

impl Controller {
    /// Opens the window; `false` if there is no run to give a time to.
    fn start_results(&self) -> bool {
        self.commit_draft();
        let clips: Vec<Clip> = {
            let st = self.state.borrow();
            let p = &st.project;
            p.clips.iter().map(|c| Clip::new(p, c)).collect()
        };
        if clips.is_empty() {
            self.set_status(
                "Cut your runs into clips first: the official times are kept with them",
            );
            return false;
        }
        let without = clips.iter().position(|c| c.now.is_none());
        let session = Session {
            clips,
            ..Session::default()
        };
        let rows = ModelRc::from(Rc::clone(&session.rows));
        *self.results.borrow_mut() = Some(session);
        self.with_ui(|ui| {
            let b = ui.global::<ResultsBridge>();
            b.set_clips(rows);
            b.set_clip_index(to_i32(without.unwrap_or(0)));
            b.set_open(true);
        });
        self.show_choices();
        true
    }

    /// Lets go of the list and everything in the window.
    pub(super) fn close_results(&self) {
        *self.results.borrow_mut() = None;
        self.with_ui(|ui| {
            let b = ui.global::<ResultsBridge>();
            b.set_open(false);
            b.set_reading(false);
            b.set_title("".into());
            b.set_problem("".into());
            b.set_search("".into());
            b.set_class_index(0);
            b.set_classes(ModelRc::default());
            b.set_rows(ModelRc::default());
            b.set_clips(ModelRc::default());
        });
    }

    async fn choose_results(self: Rc<Self>) {
        let Some(file) = AsyncFileDialog::new()
            .set_title("Official times")
            .add_filter("Results list (PDF, CSV)", results::EXTENSIONS)
            .add_filter("All files", &["*"])
            .pick_file()
            .await
        else {
            return;
        };
        if self.results.borrow().is_some() {
            self.read_results(file.path().to_path_buf());
        }
    }

    /// A results list dropped on the window.
    pub(super) fn open_results(self: &Rc<Self>, path: PathBuf) {
        if self.results.borrow().is_some() || self.start_results() {
            self.read_results(path);
        }
    }

    fn read_results(self: &Rc<Self>, path: PathBuf) {
        let ticket = match self.results.borrow_mut().as_mut() {
            Some(session) => {
                session.ticket += 1;
                session.ticket
            }
            None => return,
        };
        self.with_ui(|ui| {
            let b = ui.global::<ResultsBridge>();
            b.set_reading(true);
            b.set_problem("".into());
        });
        let project_no = self.project_no.get();
        self.spawn(move |c| async move {
            let (tx, rx) = futures_channel::oneshot::channel();
            let file = path.clone();
            thread::spawn(move || {
                let _ = tx.send(results::read(&file));
            });
            let read = rx.await;
            let waiting = c.results.borrow().as_ref().map(|s| s.ticket);
            if waiting != Some(ticket) || c.project_no.get() != project_no {
                return; // closed, or another file was chosen
            }
            c.with_ui(|ui| ui.global::<ResultsBridge>().set_reading(false));
            match read {
                Ok(Ok(list)) => c.show_results(list),
                Ok(Err(e)) => c.results_problem(&path, &format!("{e:#}")),
                Err(_) => c.results_problem(&path, "The app could not read this file."),
            }
        });
    }

    fn results_problem(&self, path: &Path, problem: &str) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.with_ui(|ui| {
            let text = format!("{name}: {problem}");
            ui.global::<ResultsBridge>().set_problem(text.into());
        });
    }

    fn show_results(&self, list: List) {
        let (title, classes, first) = {
            let mut session = self.results.borrow_mut();
            let Some(s) = session.as_mut() else { return };
            s.propose(list);
            let classes = s.classes();
            let mut title = format!(
                "{} · {}",
                s.list.event,
                counted(s.list.entries.len(), "boat")
            );
            if !classes.is_empty() {
                let what = if classes.len() == 1 {
                    "class"
                } else {
                    "classes"
                };
                title += &format!(" in {} {what}", classes.len());
            }
            let first = s.clips.iter().position(|c| c.now.is_none());
            (title, classes, first)
        };
        self.with_ui(|ui| {
            let b = ui.global::<ResultsBridge>();
            b.set_title(title.into());
            b.set_search("".into());
            b.set_classes(strings(
                std::iter::once("All classes".to_owned()).chain(classes),
            ));
            b.set_class_index(0);
            // The first one that still needs a time.
            b.set_clip_index(to_i32(first.unwrap_or(0)));
        });
        self.show_list();
        self.show_choices();
    }

    /// The boats that fit the search.
    fn show_list(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let b = ui.global::<ResultsBridge>();
        let mut session = self.results.borrow_mut();
        let Some(s) = session.as_mut() else { return };
        let search = words(&b.get_search());
        let class = row(b.get_class_index() - 1).and_then(|i| s.classes().get(i).cloned());
        let marked = row(b.get_clip_index()).unwrap_or(usize::MAX);
        let fits = |i: usize| {
            class.as_ref().is_none_or(|c| *c == s.list.entries[i].class)
                && search.iter().all(|w| s.plain[i].contains(w.as_str()))
        };
        let shown: Vec<_> = (0..s.list.entries.len())
            .filter(|i| fits(*i))
            .map(|i| (i, Rc::new(VecModel::from(s.buttons(i, marked)))))
            .collect();
        let rows = shown
            .iter()
            .map(|(i, runs)| boat_row(&s.list.entries[*i], runs))
            .collect();
        s.shown = shown;
        drop(session);
        b.set_rows(model(rows));
    }

    /// Which run each clip has now. The rows stay, so that the keyboard does.
    fn show_choices(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let marked = ui.global::<ResultsBridge>().get_clip_index();
        let marked = row(marked).unwrap_or(usize::MAX);
        let session = self.results.borrow();
        let Some(s) = session.as_ref() else { return };
        sync_model(&s.rows, s.clips.iter().map(Clip::row).collect());
        for (boat, runs) in &s.shown {
            sync_model(runs, s.buttons(*boat, marked));
        }
    }

    fn take_result(&self, boat: i32, run: i32) {
        let Some(ui) = self.ui.upgrade() else { return };
        let marked = row(ui.global::<ResultsBridge>().get_clip_index());
        if let Some(s) = self.results.borrow_mut().as_mut()
            && let (Some(clip), Some(boat), Some(run)) = (marked, row(boat), row(run))
            && let Some(boat) = s.shown.get(boat).map(|(i, _)| *i)
        {
            s.give(clip, (boat, run));
        }
        self.show_choices();
    }

    fn clear_result(&self, clip: i32) {
        if let Some(s) = self.results.borrow_mut().as_mut()
            && let Some(clip) = row(clip).and_then(|i| s.clips.get_mut(i))
        {
            (clip.now, clip.from) = (None, None);
            (clip.doubt, clip.not_theirs) = (None, false);
        }
        self.show_choices();
    }

    /// Keeps the chosen times with the clips.
    fn use_results(&self) {
        let Some(session) = self.results.borrow_mut().take() else {
            return;
        };
        self.close_results();
        let changed: Vec<Clip> = session
            .clips
            .into_iter()
            .filter(|c| c.now != c.had)
            .collect();
        if changed.is_empty() {
            self.set_status("The official times stay as they were");
            return;
        }
        let gone = changed.iter().filter(|c| c.now.is_none()).count();
        let given = changed.len() - gone;
        {
            let mut st = self.state.borrow_mut();
            let st = &mut *st;
            for clip in changed {
                // The clip in the editor is written over the project's.
                if st.editor.editing == Some(clip.id) {
                    st.editor.draft.run.official.clone_from(&clip.now);
                }
                if let Some(c) = st.project.clip_mut(clip.id) {
                    c.run.official = clip.now;
                }
            }
        }
        self.mark_dirty();
        self.refresh_leaderboard();
        let undo = crate::sys::ctrl!("Z");
        self.set_status(if given > 0 {
            format!(
                "{} an official time: see Leaderboard / Summary ({undo} takes it back)",
                counted(given, "run") + if given == 1 { " has" } else { " have" }
            )
        } else {
            format!(
                "Official time taken away from {} ({undo} brings it back)",
                counted(gone, "run")
            )
        });
    }
}
