//! GoPro telemetry in the app: a background scan of each source for GPS
//! speed and accelerometer data, GPS speed as the speed source for runs with
//! no calibration, and "Find strokes" in the Clip Editor.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::thread;

use slint::ComponentHandle;

use super::{Controller, with_controller};
use crate::model::kinematics::{SpeedSample, hull_at, speed_series};
use crate::model::{ClipCut, Project, strokes};
use crate::video::gpmf::{self, Telemetry};
use crate::{AppWindow, EditorBridge};

thread_local! {
    /// Telemetry per video file (`None` = file has none). UI thread only.
    static FOUND: RefCell<HashMap<PathBuf, Option<Rc<Telemetry>>>> = RefCell::default();
    static SCANNING: RefCell<HashSet<PathBuf>> = RefCell::default();
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    on!(ctrl, ui.global::<EditorBridge>(), on_find_strokes, |c| c
        .find_strokes());
}

/// Telemetry for `path` once scanned.
pub fn for_file(path: &Path) -> Option<Rc<Telemetry>> {
    FOUND.with(|f| f.borrow().get(path).cloned().flatten())
}

/// GPS ground speed over the clip, timed like [`speed_series`].
fn gps_speeds(p: &Project, clip: &ClipCut) -> Vec<SpeedSample> {
    let Some(src) = p.clip_source(clip) else {
        return Vec::new();
    };
    let Some(t) = for_file(&src.file_path) else {
        return Vec::new();
    };
    let fps = src.fps;
    let (lo, hi) = (
        fps.frame_to_seconds(clip.in_frame as i64),
        fps.frame_to_seconds(clip.out_frame as i64),
    );
    let sync = fps.frame_to_seconds(clip.sync_frame as i64);
    t.gps_speed
        .iter()
        .filter(|(s, _)| (lo..=hi).contains(s))
        .map(|&(s, mps)| SpeedSample { t: s - sync, mps })
        .collect()
}

/// Boat speed for a run: from the calibrated track, otherwise from the
/// camera's GPS (when the camera rode in the boat). Second value says which.
pub fn run_speeds(p: &Project, clip: &ClipCut) -> (Vec<SpeedSample>, bool) {
    if let Some(src) = p.clip_source(clip)
        && let Some(ruler) = p
            .setup_for(clip)
            .ruler(f64::from(src.width), f64::from(src.height))
    {
        let s = speed_series(clip, src.fps, &ruler);
        if !s.is_empty() {
            return (s, false);
        }
    }
    let gps = gps_speeds(p, clip);
    let from_gps = !gps.is_empty();
    (gps, from_gps)
}

impl Controller {
    /// Starts a background scan of any source not scanned yet.
    pub(super) fn scan_telemetry(&self) {
        let paths: Vec<PathBuf> = {
            let st = self.state.borrow();
            st.project
                .sources
                .iter()
                .map(|s| s.file_path.clone())
                .filter(|p| {
                    !FOUND.with(|f| f.borrow().contains_key(p))
                        && !SCANNING.with(|s| s.borrow().contains(p))
                })
                .collect()
        };
        if paths.is_empty() {
            return;
        }
        SCANNING.with(|s| s.borrow_mut().extend(paths.iter().cloned()));
        let _ = thread::Builder::new().name("telemetry".into()).spawn(move || {
            crate::sys::run_in_background();
            for path in paths {
                if !path.exists() {
                    // Looked at again if the drive or file comes back.
                    let _ = slint::invoke_from_event_loop(move || {
                        SCANNING.with(|s| s.borrow_mut().remove(&path));
                    });
                    continue;
                }
                super::lens_ui::look_at(&path);
                let found = gpmf::read(&path).ok().flatten().filter(|t| !t.is_empty());
                let _ = slint::invoke_from_event_loop(move || {
                    SCANNING.with(|s| s.borrow_mut().remove(&path));
                    let any = found.is_some();
                    FOUND.with(|f| f.borrow_mut().insert(path, found.map(Rc::new)));
                    if any {
                        with_controller(|c| {
                            c.set_status("GoPro GPS / motion data found: speed works without calibration");
                            c.refresh_compare_structure();
                            c.refresh_compare_frame();
                            c.refresh_leaderboard();
                        });
                    }
                });
            }
        });
    }

    /// Replaces the stroke marks between In and Out with detected ones.
    fn find_strokes(&self) {
        let (signal, from, fps, lo, hi) = {
            let st = self.state.borrow();
            let ed = &st.editor;
            if ed.active.is_none() {
                return;
            }
            let p = &st.project;
            let Some(src) = p.source(ed.draft.source_video_id) else {
                return;
            };
            let fps = src.fps;
            let (lo, hi) = (
                ed.mark_in.unwrap_or(ed.draft.in_frame),
                ed.mark_out.unwrap_or(ed.draft.out_frame),
            );
            if hi <= lo {
                drop(st);
                self.set_status("Set In and Out first: strokes are found between them");
                return;
            }
            let (t_lo, t_hi) = (
                fps.frame_to_seconds(lo as i64),
                fps.frame_to_seconds(hi as i64),
            );
            let accel: Vec<(f64, [f32; 3])> = for_file(&src.file_path)
                .map(|t| {
                    t.accel
                        .iter()
                        .filter(|(s, _)| (t_lo..=t_hi).contains(s))
                        .copied()
                        .collect()
                })
                .unwrap_or_default();
            if accel.len() > 50 {
                (
                    strokes::busiest_axis(&accel),
                    "the GoPro motion sensor",
                    fps,
                    lo,
                    hi,
                )
            } else {
                // Surge of the tracked hull centre, in picture units.
                let keys = &ed.draft.hull_keys;
                let aspect = f64::from(src.width) / f64::from(src.height.max(1));
                let centre = |f: u64| {
                    hull_at(keys, f as f64)
                        .map(|(b, s)| b.midpoint(s))
                        .map(|m| (f64::from(m.x) * aspect, f64::from(m.y)))
                };
                let signal: Vec<(f64, f64)> = (lo.max(keys.first().map_or(0, |k| k.frame))
                    ..hi.min(keys.last().map_or(0, |k| k.frame)))
                    .filter_map(|f| {
                        let (a, b) = (centre(f)?, centre(f + 1)?);
                        Some((fps.frame_to_seconds(f as i64), (b.0 - a.0).hypot(b.1 - a.1)))
                    })
                    .collect();
                (signal, "the boat's track", fps, lo, hi)
            }
        };
        if signal.len() < 8 {
            self.set_status("No motion to find strokes in: track the boat first (or use original GoPro files with sensor data)");
            return;
        }
        let found: Vec<u64> = strokes::detect(&signal)
            .into_iter()
            .map(|t| (t * fps.as_f64()).round().max(0.0) as u64)
            .filter(|f| (lo..=hi).contains(f))
            .collect();
        let n = found.len();
        self.edit_draft(|ed| {
            ed.draft.strokes.retain(|f| !(lo..=hi).contains(f));
            ed.draft.strokes.extend(found);
            ed.draft.strokes.sort_unstable();
            ed.draft.strokes.dedup();
        });
        self.set_status(format!(
            "Found {n} strokes from {from}: step through to check them (S adds or removes one)"
        ));
    }
}
