//! "Sync by sound" in Overlay & Compare: lines every layer up with layer 1
//! on a shared sound (start beep, clap) by setting each layer's frame offset.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use slint::ComponentHandle;

use super::convert::counted;
use super::jobs::Job;
use super::{Controller, with_controller};
use crate::audiosync::{self, SoundJob, SoundResult};
use crate::model::ClipId;
use crate::{AppWindow, CompareBridge};

/// Longest stretch of the reference listened to, and how far past the other
/// clip's ends to search.
const LISTEN_S: f64 = 90.0;
const SEARCH_MARGIN_S: f64 = 15.0;

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    on!(ctrl, ui.global::<CompareBridge>(), on_sync_by_sound, |c| c
        .sync_by_sound());
    on!(
        ctrl,
        ui.global::<CompareBridge>(),
        on_undo_sound_sync,
        |c| c.undo_sound_sync()
    );
}

/// How sure a match is, in words, from the best-to-next-best ratio.
fn sureness(confidence: f32) -> &'static str {
    if confidence >= 1.6 {
        "clear match"
    } else if confidence >= 1.3 {
        "likely match: check it"
    } else {
        "weak match: check it"
    }
}

impl Controller {
    fn sync_by_sound(&self) {
        let (jobs, pairs) = {
            let st = self.state.borrow();
            let p = &st.project;
            let Some((ref_layer, ref_clip)) = p
                .comparison
                .first()
                .and_then(|l| Some((l, p.clip(l.clip_id)?)))
            else {
                self.set_status("Add at least two layers to sync by sound");
                return;
            };
            let Some(ref_src) = p.clip_source(ref_clip) else {
                return;
            };
            let secs = |fps: crate::model::FrameRate, f: u64| fps.frame_to_seconds(f as i64);
            let a0 = secs(ref_src.fps, ref_clip.in_frame);
            let a1 = secs(ref_src.fps, ref_clip.out_frame).min(a0 + LISTEN_S);
            let mut jobs = Vec::new();
            let mut pairs = Vec::new();
            for layer in p.comparison.iter().skip(1) {
                let Some(clip) = p.clip(layer.clip_id) else {
                    continue;
                };
                let Some(src) = p.clip_source(clip) else {
                    continue;
                };
                let b0 = (secs(src.fps, clip.in_frame) - SEARCH_MARGIN_S).max(0.0);
                let b1 = secs(src.fps, clip.out_frame) + SEARCH_MARGIN_S;
                jobs.push(SoundJob {
                    reference: ref_src.file_path.clone(),
                    reference_window: (a0, a1),
                    other: src.file_path.clone(),
                    other_window: (
                        b0,
                        b1.min(b0 + LISTEN_S + 2.0 * SEARCH_MARGIN_S + (a1 - a0)),
                    ),
                });
                pairs.push((ref_layer.clip_id, layer.clip_id));
            }
            (jobs, pairs)
        };
        if jobs.is_empty() {
            self.set_status("Add at least two layers to sync by sound");
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *self.sound_cancel.borrow_mut() = Some(Arc::clone(&cancel));
        self.job_running(
            Job::Sound,
            format!(
                "Listening for a shared sound in {}",
                counted(jobs.len(), "layer")
            ),
            None,
        );
        self.with_ui(|ui| ui.global::<CompareBridge>().set_sound_syncing(true));
        let this = Arc::clone(&cancel);
        audiosync::spawn(jobs, cancel, move |results| {
            let _ = slint::invoke_from_event_loop(move || {
                with_controller(|c| c.on_sound_synced(&this, &pairs, results))
            });
        });
    }

    /// Stops listening, if it is.
    pub(super) fn stop_sound_sync(&self) {
        if let Some(flag) = self.sound_cancel.borrow_mut().take() {
            flag.store(true, Ordering::Relaxed);
            self.sound_sync_ended();
        }
    }

    pub(super) fn cancel_sound_sync(&self) {
        self.stop_sound_sync();
        self.set_status("Sync by sound cancelled: offsets left as they were");
    }

    fn sound_sync_ended(&self) {
        self.job_ended(Job::Sound);
        self.with_ui(|ui| ui.global::<CompareBridge>().set_sound_syncing(false));
    }

    pub(super) fn on_sound_synced(
        &self,
        run: &Arc<AtomicBool>,
        pairs: &[(ClipId, ClipId)],
        results: Vec<SoundResult>,
    ) {
        // A cancel can cross a result already on its way.
        if self
            .sound_cancel
            .borrow_mut()
            .take_if(|c| Arc::ptr_eq(c, run))
            .is_none()
        {
            return;
        }
        self.sound_sync_ended();
        let mut report = Vec::new();
        {
            let mut st = self.state.borrow_mut();
            // Offsets before the change, for "Undo".
            let before: Vec<(ClipId, i64)> = st
                .project
                .comparison
                .iter()
                .map(|l| (l.clip_id, l.frame_offset))
                .collect();
            st.compare.sound_undo = Some(before);
            let p = &mut st.project;
            for (&(ref_id, other_id), result) in pairs.iter().zip(results) {
                let name = p
                    .clip(other_id)
                    .map_or_else(String::new, |c| c.name.clone());
                let (offset, confidence) = match result {
                    Ok(r) => r,
                    Err(e) => {
                        report.push(format!("{name}: {e}"));
                        continue;
                    }
                };
                if confidence < 1.15 {
                    report.push(format!("{name}: no clear shared sound (left as it was)"));
                    continue;
                }
                // Same moment on both clocks: other_time = reference_time + offset.
                let (Some(ra), Some(rb)) = (p.clip(ref_id), p.clip(other_id)) else {
                    continue;
                };
                let (Some(fa), Some(fb)) = (
                    p.clip_source(ra).map(|s| s.fps),
                    p.clip_source(rb).map(|s| s.fps),
                ) else {
                    continue;
                };
                let ref_offset_s = p
                    .comparison
                    .iter()
                    .find(|l| l.clip_id == ref_id)
                    .map_or(0.0, |l| fa.frame_to_seconds(l.frame_offset));
                let sync_a = fa.frame_to_seconds(ra.sync_frame as i64);
                let sync_b = fb.frame_to_seconds(rb.sync_frame as i64);
                let offset_s = sync_b - sync_a - offset + ref_offset_s;
                let frames = (offset_s * fb.as_f64()).round() as i64;
                if let Some(layer) = p.comparison.iter_mut().find(|l| l.clip_id == other_id) {
                    layer.frame_offset = frames;
                }
                report.push(format!(
                    "{name}: offset {frames:+} frames, {}",
                    sureness(confidence)
                ));
            }
        }
        self.mark_dirty();
        // The offsets count from sync 1.
        self.with_ui(|ui| ui.global::<CompareBridge>().set_sync_slot(0));
        self.refresh_compare_structure();
        self.refresh_compare_frame();
        let text = format!("Synced by sound to layer 1:\n{}", report.join("\n"));
        self.with_ui(|ui| ui.global::<CompareBridge>().set_sound_report(text.into()));
        self.set_status("Synced by sound: check the result under the button");
    }

    fn undo_sound_sync(&self) {
        let Some(before) = self.state.borrow_mut().compare.sound_undo.take() else {
            return;
        };
        {
            let mut st = self.state.borrow_mut();
            for (id, offset) in before {
                if let Some(layer) = st.project.comparison.iter_mut().find(|l| l.clip_id == id) {
                    layer.frame_offset = offset;
                }
            }
        }
        self.mark_dirty();
        self.refresh_compare_structure();
        self.refresh_compare_frame();
        self.with_ui(|ui| ui.global::<CompareBridge>().set_sound_report("".into()));
        self.set_status("Sound sync undone: offsets put back");
    }
}
