//! "Build proxies" button: writes saved proxy files for every source on a
//! background thread; live views switch to them as each one finishes.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use slint::ComponentHandle;

use super::convert::counted;
use super::jobs::Job;
use super::{Controller, with_controller};
use crate::video::proxy_cache;
use crate::{AppBridge, AppWindow};

enum ProxyEvent {
    Progress {
        name: String,
        index: usize,
        total: usize,
        fraction: f32,
    },
    Built,
    Done {
        built: usize,
        failed: Vec<String>,
    },
}

pub(super) struct ProxyJob {
    cancel: Arc<AtomicBool>,
}

impl Drop for ProxyJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    on!(ctrl, ui.global::<AppBridge>(), on_build_proxies, |c| c
        .toggle_proxy_build());
    let s = ui.global::<crate::SettingsBridge>();
    on!(ctrl, s, on_proxy_limit_changed, |c| {
        c.with_ui(super::settings::save);
        c.tidy_proxies();
    });
    on!(ctrl, s, on_measure_proxies, |c| c
        .show_proxy_usage(proxy_cache::usage()));
    on!(ctrl, s, on_clear_proxies, |c| {
        let text = "The small preview files are deleted. Your videos are not touched. Scrubbing is slower until the previews are built again (Preview ▾ → Build proxies).";
        c.ask("Clear proxy files?", text, "Clear", |c| c.clear_proxies());
    });
}

impl Controller {
    pub(super) fn toggle_proxy_build(&self) {
        if self.proxy_job.borrow_mut().take().is_some() {
            self.proxies_ended();
            self.set_status("Proxy build cancelled");
            return;
        }
        self.start_proxy_build(false);
    }

    /// After an import, when the setting is on: builds proxies for new
    /// sources in the background unless a build is already running.
    pub(super) fn auto_build_proxies(&self) {
        let on = self
            .ui
            .upgrade()
            .is_some_and(|ui| ui.global::<crate::SettingsBridge>().get_auto_proxies());
        if on && self.proxy_job.borrow().is_none() && cfg!(feature = "ffmpeg") {
            self.start_proxy_build(true);
        }
    }

    fn show_proxy_usage(&self, bytes: u64) {
        let text = if bytes == 0 {
            "none".to_owned()
        } else {
            size_text(bytes)
        };
        self.with_ui(|ui| {
            ui.global::<crate::SettingsBridge>()
                .set_proxy_usage(text.into())
        });
    }

    /// Keeps the proxy folder within the size set in Settings, on a
    /// background thread. The open project's proxies always stay.
    pub(super) fn tidy_proxies(&self) {
        let gb = super::settings::current(self).proxy_limit_gb;
        let limit = (gb > 0).then(|| u64::from(gb.unsigned_abs()) * 1_000_000_000);
        let in_use: Vec<PathBuf> = self
            .state
            .borrow()
            .project
            .sources
            .iter()
            .map(|s| s.file_path.clone())
            .collect();
        let _ = std::thread::Builder::new()
            .name("proxy-tidy".into())
            .spawn(move || {
                crate::sys::run_in_background();
                proxy_cache::tidy(&in_use, limit);
                let bytes = proxy_cache::usage();
                let _ = slint::invoke_from_event_loop(move || {
                    with_controller(|c| c.show_proxy_usage(bytes))
                });
            });
    }

    fn clear_proxies(&self) {
        if self.proxy_job.borrow_mut().take().is_some() {
            self.proxies_ended();
        }
        let freed = proxy_cache::clear();
        self.use_current_proxies();
        self.show_proxy_usage(proxy_cache::usage());
        self.set_status(format!("Proxy files cleared: {} freed", size_text(freed)));
    }

    /// Reopens the videos on the proxies there are now.
    fn use_current_proxies(&self) {
        let index = self.ui.upgrade().map_or_else(super::default_proxy, |ui| {
            ui.global::<AppBridge>().get_proxy_index()
        });
        self.engine.set_options(super::proxy_options(index));
        self.rerender();
    }

    fn start_proxy_build(&self, quiet: bool) {
        // Videos that are not there have a notice of their own.
        let (sources, missing) = {
            let st = self.state.borrow();
            let (there, missing): (Vec<_>, Vec<_>) = st
                .project
                .sources
                .iter()
                .partition(|s| s.file_path.is_file());
            let without = there
                .into_iter()
                .filter(|s| proxy_cache::lookup(&s.file_path).is_none());
            (
                without
                    .map(|s| (s.display_name.clone(), s.file_path.clone()))
                    .collect::<Vec<_>>(),
                missing.len(),
            )
        };
        if sources.is_empty() {
            if !quiet {
                self.set_status(match missing {
                    0 => "Every source already has a proxy file".to_owned(),
                    n => format!("Nothing to build: {} not found", counted(n, "video")),
                });
            }
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let send = |e: ProxyEvent| {
            let _ = slint::invoke_from_event_loop(move || with_controller(|c| c.on_proxy_event(e)));
        };
        let _ = std::thread::Builder::new()
            .name("proxies".into())
            .spawn(move || {
                // Never slows down playback or editing.
                crate::sys::run_in_background();
                let total = sources.len();
                let (mut built, mut failed) = (0, Vec::new());
                for (index, (name, path)) in sources.into_iter().enumerate() {
                    let progress = |fraction: f32| {
                        send(ProxyEvent::Progress {
                            name: name.clone(),
                            index,
                            total,
                            fraction,
                        })
                    };
                    match proxy_cache::build(&path, &flag, &progress) {
                        Ok(true) => {
                            built += 1;
                            send(ProxyEvent::Built);
                        }
                        Ok(false) => return,
                        Err(e) => failed.push(format!("{name}: {e:#}")),
                    }
                }
                send(ProxyEvent::Done { built, failed });
            });
        *self.proxy_job.borrow_mut() = Some(ProxyJob { cancel });
        self.with_ui(|ui| ui.global::<AppBridge>().set_building_proxies(true));
        self.job_running(Job::Proxies, "Building proxy files", Some(0.0));
    }

    fn proxies_ended(&self) {
        self.with_ui(|ui| ui.global::<AppBridge>().set_building_proxies(false));
        self.job_ended(Job::Proxies);
    }

    fn on_proxy_event(&self, event: ProxyEvent) {
        if self.proxy_job.borrow().is_none() {
            return;
        }
        match event {
            ProxyEvent::Progress {
                name,
                index,
                total,
                fraction,
            } => {
                let label = format!("Building proxy {} of {total}: {name}", index + 1);
                self.job_running(
                    Job::Proxies,
                    label,
                    Some((index as f32 + fraction) / total.max(1) as f32),
                );
            }
            // New epoch: decoders reopen on the proxy file.
            ProxyEvent::Built => self.use_current_proxies(),
            ProxyEvent::Done { built, failed } => {
                self.proxy_job.borrow_mut().take();
                self.proxies_ended();
                self.tidy_proxies();
                if failed.is_empty() {
                    self.set_status(format!(
                        "Built {}: used at proxy sizes up to 1280 px",
                        counted(built, "proxy file")
                    ));
                } else {
                    self.set_error(format!("Proxy build failed: {}", failed.join("\n")));
                }
            }
        }
    }
}

/// A file size as people write it.
fn size_text(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else {
        format!("{:.0} MB", (b / 1e6).max(1.0))
    }
}
