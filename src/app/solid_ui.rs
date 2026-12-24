//! "Solid boats" in Overlay & Compare: learns each layer's river in the
//! background, one clip at a time, and shows the boats as each one is ready.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::jobs::Job;
use super::{Controller, with_controller};
use crate::CompareBridge;
use crate::solid::{self, RiverKey};
use slint::ComponentHandle;

/// Background learning of rivers.
#[derive(Default)]
pub(super) struct Learning {
    running: Option<(RiverKey, Arc<AtomicBool>)>,
    /// Clips it did not work for, each reported once; not tried again until
    /// switched off and on.
    failed: Vec<RiverKey>,
}

impl Controller {
    /// Learns the next of the rivers the comparison is waiting for.
    pub(super) fn learn_rivers(&self, missing: Vec<(RiverKey, String)>) {
        let mut l = self.learning.borrow_mut();
        // The clip being learned may have been removed or cut differently.
        if let Some((key, cancel)) = &l.running {
            if missing.iter().any(|(k, _)| k == key) {
                return;
            }
            cancel.store(true, Ordering::Relaxed);
            l.running = None;
            self.job_ended(Job::River);
        }
        let Some((key, name)) = missing.into_iter().find(|(k, _)| !l.failed.contains(k)) else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let (job, flag) = (key.clone(), Arc::clone(&cancel));
        let started = std::thread::Builder::new()
            .name("river".into())
            .spawn(move || {
                crate::sys::run_in_background();
                let error = solid::learn(&job, &flag).err();
                if !flag.load(Ordering::Relaxed) {
                    let _ = slint::invoke_from_event_loop(move || {
                        with_controller(|c| c.on_river_learned(&job, &name, error))
                    });
                }
            });
        if started.is_ok() {
            l.running = Some((key, cancel));
            self.job_running(Job::River, "Solid boats: learning the river", None);
        }
    }

    fn on_river_learned(&self, key: &RiverKey, name: &str, error: Option<String>) {
        {
            let mut l = self.learning.borrow_mut();
            // Switched off, or changed to another clip, in the meantime.
            if l.running.as_ref().is_none_or(|(k, _)| k != key) {
                return;
            }
            l.running = None;
            if error.is_some() {
                l.failed.push(key.clone());
            }
        }
        self.job_ended(Job::River);
        if let Some(e) = error {
            self.set_status(format!("Solid boats: {name} stays see-through ({e})"));
        }
        // Shows this boat, and starts on the next clip if there is one.
        self.refresh_compare_frame();
    }

    /// Stops learning; switching on again starts afresh.
    pub(super) fn stop_learning_rivers(&self) {
        let Learning { running, failed } = std::mem::take(&mut *self.learning.borrow_mut());
        if !failed.is_empty() {
            solid::forget_failures();
        }
        if let Some((_, cancel)) = running {
            cancel.store(true, Ordering::Relaxed);
            self.job_ended(Job::River);
        }
    }

    /// Cancel in the status bar: back to plain blending.
    pub(super) fn cancel_solid_boats(&self) {
        self.with_ui(|ui| ui.global::<CompareBridge>().set_solid_boats(false));
        self.stop_learning_rivers();
        self.refresh_compare_frame();
        self.set_status("Solid boats switched off");
    }
}
