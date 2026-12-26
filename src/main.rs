//! PaddleCompare — multi-video motion comparison, kayak run analysis and
//! compression inspection.

// A window only: without this Windows opens a terminal beside it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
// Without FFmpeg there is no audio to analyse; the matching code is kept for tests.
#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
mod audiosync;
mod autosplit;
mod camera;
mod compositor;
mod dirs;
mod engine;
mod example;
mod export;
mod metrics;
mod model;
mod overlay;
mod render;
mod results;
mod share;
mod solid;
#[cfg(feature = "ffmpeg")]
mod sound;
mod sys;
mod tracking;
mod updates;
mod video;
mod voice;

use anyhow::Result;

use crate::engine::RenderEngine;

slint::include_modules!();

fn main() -> Result<()> {
    if let Some(text) = app::command_line_answer(std::env::args_os().skip(1)) {
        use std::io::Write;
        sys::use_terminal();
        // Whoever reads this may stop early (`| head -1`).
        let _ = std::io::stdout().write_all(text.as_bytes());
        return Ok(());
    }
    app::problem::watch_for_crashes();
    updates::at_start(|| app::session::others_running(None));
    sys::return_freed_frames();
    // Start the shared worker threads here, at normal priority: threads take
    // the priority of whoever starts them.
    let _ = rayon::ThreadPoolBuilder::new().build_global();
    dirs::adopt_old();
    video::init_backend()?;
    app::settings::apply_startup();
    app::add_symbols();
    let ui = AppWindow::new()?;
    // The desktop finds the name and icon through packaging/paddlecompare.desktop.
    slint::set_xdg_app_id("paddlecompare")?;

    let weak = ui.as_weak();
    let engine = RenderEngine::spawn(app::proxy_options(app::default_proxy()), move |event| {
        let weak = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                app::apply_render_event(&ui, event);
            }
        });
    })?;

    let controller = app::Controller::install(&ui, engine)?;
    controller.look_for_updates_soon();
    sys::answer_the_system(app::may_quit, app::open_files);
    let ended = ui.run();
    controller.shutdown();
    ended?;
    Ok(())
}
