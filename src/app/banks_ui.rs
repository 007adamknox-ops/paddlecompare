//! "Match backgrounds" in Overlay & Compare: finds out in the background how
//! each layer lies over the lowest one, and lets the user click fixed things in
//! both where that is not clear.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use slint::ComponentHandle;

use super::compare::CompareOpts;
use super::jobs::Job;
use super::{Controller, with_controller};
use crate::CompareBridge;
use crate::camera::{self, BankPair};
use crate::model::{ClickedBanks, ClipId, Lens, NormRect, Pt};
use crate::overlay::Scene;
use crate::render::Layout;

/// Clicked points this far off each other's camera view do not belong together,
/// in picture widths.
const MOST_OFF: f64 = 0.03;

/// Pairs being matched, and fixed things being clicked.
#[derive(Default)]
pub(super) struct Matching {
    running: Option<(BankPair, Arc<AtomicBool>)>,
    marking: Option<Marking>,
}

/// Fixed things clicked so far: each in the lowest layer first, then in the
/// other one.
struct Marking {
    /// Where the comparison was when it began; the clicks only count there.
    master: i64,
    lowest: ClipId,
    /// How the layers' pictures were straightened.
    lenses: Vec<Option<Lens>>,
    /// The other layer: the one clicked first.
    other: Option<ClipId>,
    points: Vec<(Pt, Option<Pt>)>,
}

/// A layer's picture on the canvas, as clicked on.
pub(super) struct ClickedTile {
    pub clip: ClipId,
    pub is_lowest: bool,
    /// The place in the clip's own frame.
    pub at: Pt,
}

impl Marking {
    fn done(&self) -> Vec<(Pt, Pt)> {
        (self.points.iter())
            .filter_map(|(a, b)| Some((*a, (*b)?)))
            .collect()
    }

    fn hint(&self) -> String {
        let n = self.done().len();
        let half = self.points.last().is_some_and(|p| p.1.is_none());
        let first = if half {
            "Now click the same thing in the other picture."
        } else {
            "Click something that stands still, such as a rock, a tree or a gate pole, in the first picture."
        };
        format!("{first} {n} of at least {} marked.", ClickedBanks::FEWEST)
    }
}

impl CompareOpts {
    /// While fixed things are clicked, the pictures are shown side by side as
    /// they are, and whole.
    pub(super) fn for_marking(self) -> Self {
        Self {
            shapes: crate::model::Shapes::Filmed,
            layout: Layout::SideBySide,
            banks: None,
            wipe: None,
            solid: None,
            ghosts: None,
            stabilize: false,
            ..self
        }
    }
}

impl Controller {
    /// Matches the next of the pairs the comparison is waiting for.
    pub(super) fn match_banks(&self, missing: Vec<(BankPair, String)>) {
        let mut m = self.matching.borrow_mut();
        // The pair being matched may not be compared any more.
        if let Some((pair, cancel)) = &m.running {
            if missing.iter().any(|(p, _)| p == pair) {
                return;
            }
            cancel.store(true, Ordering::Relaxed);
            m.running = None;
            self.job_ended(Job::Banks);
        }
        let Some((pair, name)) = missing.into_iter().next() else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let (job, flag) = (pair.clone(), Arc::clone(&cancel));
        let started = std::thread::Builder::new()
            .name("banks".into())
            .spawn(move || {
                crate::sys::run_in_background();
                let progress = |done: f32| {
                    let flag = Arc::clone(&flag);
                    let _ = slint::invoke_from_event_loop(move || {
                        if !flag.load(Ordering::Relaxed) {
                            with_controller(|c| c.job_progress(Job::Banks, done));
                        }
                    });
                };
                let error = camera::match_banks(&job, &flag, progress).err();
                if !flag.load(Ordering::Relaxed) {
                    let _ = slint::invoke_from_event_loop(move || {
                        with_controller(|c| c.on_banks_matched(&job, &name, error))
                    });
                }
            });
        if started.is_ok() {
            m.running = Some((pair, cancel));
            let label = "Match backgrounds: measuring how the cameras moved";
            self.job_running(Job::Banks, label, Some(0.0));
        }
    }

    fn on_banks_matched(&self, pair: &BankPair, name: &str, error: Option<String>) {
        {
            let mut m = self.matching.borrow_mut();
            // Switched off, or another clip, in the meantime.
            if m.running.as_ref().is_none_or(|(p, _)| p != pair) {
                return;
            }
            m.running = None;
        }
        self.job_ended(Job::Banks);
        if let Some(e) = error {
            self.set_status(format!("Match backgrounds: {name} stays as it is ({e})"));
        }
        // Shows this layer, and starts on the next one if there is one.
        self.refresh_compare_frame();
    }

    /// Stops measuring; switching on again starts afresh.
    pub(super) fn stop_matching(&self) {
        let running = self.matching.borrow_mut().running.take();
        camera::forget_failures();
        if let Some((_, cancel)) = running {
            cancel.store(true, Ordering::Relaxed);
            self.job_ended(Job::Banks);
        }
    }

    /// Cancel in the status bar: the runs are shown as they are.
    pub(super) fn cancel_matching(&self) {
        self.with_ui(|ui| ui.global::<CompareBridge>().set_match_banks(false));
        self.stop_matching();
        self.refresh_compare_frame();
        self.set_status("Match backgrounds switched off");
    }

    /// Whether the user is clicking fixed things now.
    pub(super) fn is_marking(&self) -> bool {
        self.matching.borrow().marking.is_some()
    }

    /// Shows the pictures side by side for clicking the same things in both.
    pub(super) fn start_marking(&self) {
        self.pause_compare();
        self.end_replay();
        let Some(lowest) = self.lowest_clip() else {
            self.set_status("Show two or more layers to match backgrounds");
            return;
        };
        self.matching.borrow_mut().marking = Some(Marking {
            master: self.state.borrow().compare.master,
            lowest,
            lenses: self.lenses_compared(),
            other: None,
            points: Vec::new(),
        });
        self.select_tele_tool(crate::TeleTool::None);
        self.refresh_compare_frame();
    }

    pub(super) fn cancel_marking(&self) {
        if self.matching.borrow_mut().marking.take().is_some() {
            self.refresh_compare_frame();
        }
    }

    /// Takes back the last click.
    pub(super) fn unmark(&self) {
        {
            let mut m = self.matching.borrow_mut();
            let Some(marking) = &mut m.marking else {
                return;
            };
            if let Some((a, Some(_))) = marking.points.pop() {
                marking.points.push((a, None));
            }
            if marking.done().is_empty() {
                marking.other = None;
            }
        }
        self.refresh_compare_frame();
    }

    /// A click on a picture while fixed things are marked.
    pub(super) fn mark_clicked(&self, tile: ClickedTile) {
        let wrong = {
            let mut m = self.matching.borrow_mut();
            let Some(marking) = &mut m.marking else {
                return;
            };
            let waiting = marking.points.last().is_some_and(|p| p.1.is_none());
            match (tile.is_lowest, waiting) {
                (true, true) => {
                    // The same thing again, better this time.
                    marking.points.pop();
                    marking.points.push((tile.at, None));
                    None
                }
                (true, false) => {
                    marking.points.push((tile.at, None));
                    None
                }
                (false, false) => Some("Click it in the first picture first"),
                (false, true) if marking.other.is_some_and(|o| o != tile.clip) => {
                    Some("Click in the same two pictures; the next pair can be done afterwards")
                }
                (false, true) => {
                    marking.other = Some(tile.clip);
                    if let Some(last) = marking.points.last_mut() {
                        last.1 = Some(tile.at);
                    }
                    None
                }
            }
        };
        if let Some(wrong) = wrong {
            self.set_status(wrong);
        }
        self.refresh_compare_frame();
    }

    /// With the playhead or the layers moved, what was clicked belongs to other
    /// pictures.
    pub(super) fn check_marking(&self) {
        let master = self.state.borrow().compare.master;
        let lowest = self.lowest_clip();
        let lenses = self.lenses_compared();
        let mut m = self.matching.borrow_mut();
        let Some(marking) = &mut m.marking else {
            return;
        };
        if (marking.master, Some(marking.lowest), &marking.lenses) == (master, lowest, &lenses) {
            return;
        }
        m.marking = lowest.map(|lowest| Marking {
            master,
            lowest,
            lenses,
            other: None,
            points: Vec::new(),
        });
    }

    /// What to do next, and whether enough was clicked.
    pub(super) fn marking_hint(&self) -> Option<(String, bool)> {
        let m = self.matching.borrow();
        let marking = m.marking.as_ref()?;
        Some((marking.hint(), marking.done().len() >= ClickedBanks::FEWEST))
    }

    /// Draws what was clicked, numbered, into the pictures at `tiles`.
    pub(super) fn draw_marks(
        &self,
        scene: &mut Scene,
        tiles: &[(ClipId, NormRect, Option<NormRect>)],
    ) {
        const COLOUR: [u8; 4] = [255, 222, 58, 255];
        let m = self.matching.borrow();
        let Some(marking) = &m.marking else { return };
        for (clip, tile, crop) in tiles {
            for (n, (a, b)) in marking.points.iter().enumerate() {
                let at = if *clip == marking.lowest {
                    Some(*a)
                } else {
                    b.filter(|_| marking.other == Some(*clip))
                };
                let Some(p) = at else { continue };
                let p = crop.map_or(p, |c| c.frame_to_view(p));
                let p = Pt::new(tile.x + p.x * tile.w, tile.y + p.y * tile.h);
                let (dx, dy) = (0.012 * tile.w, 0.02 * tile.h);
                scene.line(Pt::new(p.x - dx, p.y), Pt::new(p.x + dx, p.y), COLOUR, 2.0);
                scene.line(Pt::new(p.x, p.y - dy), Pt::new(p.x, p.y + dy), COLOUR, 2.0);
                let beside = Pt::new(p.x + dx, p.y - dy);
                scene.label(beside, (n + 1).to_string(), COLOUR);
            }
        }
    }

    /// Keeps what was clicked, and shows the backgrounds matched by it.
    pub(super) fn finish_marking(&self) {
        let Some((points, lowest, other)) = ({
            let m = self.matching.borrow();
            m.marking
                .as_ref()
                .and_then(|k| Some((k.done(), k.lowest, k.other?)))
        }) else {
            return;
        };
        if points.len() < ClickedBanks::FEWEST {
            return;
        }
        let Some(clicked) = self.clicked_here(lowest, other, points) else {
            self.cancel_marking();
            return;
        };
        self.end_undo_step();
        {
            let mut st = self.state.borrow_mut();
            let list = &mut st.project.clicked_banks;
            // Clicked again at the same moment: the new ones count.
            list.retain(|c| {
                (c.a, c.b, c.frame_a, c.frame_b)
                    != (clicked.a, clicked.b, clicked.frame_a, clicked.frame_b)
            });
            list.push(clicked);
        }
        self.mark_dirty();
        self.matching.borrow_mut().marking = None;
        self.with_ui(|ui| ui.global::<CompareBridge>().set_match_banks(true));
        self.refresh_compare_frame();
        self.say_how_marks_fit(lowest, other);
    }

    /// Clicks that do not go together are more likely slips than a camera.
    fn say_how_marks_fit(&self, lowest: ClipId, other: ClipId) {
        let fits = self.marks_misfit(lowest, other);
        self.set_status(match fits {
            Some(off) if off > MOST_OFF => {
                "The clicked points do not fit together well: check that each pair is the same thing, or undo and click others"
            }
            _ => "Backgrounds matched by the points you clicked",
        });
    }

    /// Forgets what was clicked in the clips that are compared now.
    pub(super) fn forget_marks(&self) {
        self.end_undo_step();
        if self.forget_clicked_here() {
            self.mark_dirty();
            self.set_status("The points you clicked are gone: the app matches by itself again");
        }
        self.refresh_compare_frame();
    }
}
