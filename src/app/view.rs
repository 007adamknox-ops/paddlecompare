//! View modes: theatre (video fills the window), full screen, and the pop-out
//! comparison viewer for a second monitor or TV.

use std::rc::Rc;

use slint::{ComponentHandle, Image};

use super::Controller;
use crate::{AppBridge, AppWindow, CompareBridge, ViewerWindow};

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let app = ui.global::<AppBridge>();
    on!(ctrl, app, on_toggle_theatre, |c| c.set_theatre(
        !c.ui
            .upgrade()
            .is_some_and(|ui| ui.global::<AppBridge>().get_theatre())
    ));
    on!(ctrl, app, on_exit_theatre, |c| {
        c.set_theatre(false);
        c.set_fullscreen(false);
    });
    on!(ctrl, app, on_toggle_fullscreen, |c| {
        let on = c.ui.upgrade().is_some_and(|ui| ui.window().is_fullscreen());
        c.set_fullscreen(!on);
    });
    on!(ctrl, app, on_pop_out_viewer, |c| c.open_viewer());
}

impl Controller {
    fn set_theatre(&self, on: bool) {
        self.with_ui(|ui| ui.global::<AppBridge>().set_theatre(on));
        if on {
            self.set_status("Theatre mode: F or Esc to leave, F11 for full screen");
        }
    }

    fn set_fullscreen(&self, on: bool) {
        self.with_ui(|ui| {
            ui.window().set_fullscreen(on);
            ui.global::<AppBridge>().set_fullscreen(on);
        });
    }

    fn open_viewer(self: &Rc<Self>) {
        if let Some(v) = self.viewer.borrow().as_ref() {
            let _ = v.show();
            return;
        }
        let viewer = match ViewerWindow::new() {
            Ok(v) => v,
            Err(e) => {
                self.set_error(format!("Could not open the viewer: {e}"));
                return;
            }
        };
        on!(self, viewer, on_toggle_play, |c| c.compare_toggle_play());
        on!(self, viewer, on_step, |c, d: i32| c.compare_step(d));
        on!(self, viewer, on_shuttle, |c, k: i32| c
            .compare_shuttle_key(k));
        on!(self, viewer, on_scrub, |c, p: f32| c.compare_scrub(p));
        // Every window has a bridge of its own.
        let notes = viewer.global::<crate::NotesBridge>();
        on!(self, notes, on_step, |c, d: i32| c.step_compared_note(d));
        on!(self, viewer, on_toggle_fullscreen, |c| {
            if let Some(v) = c.viewer.borrow().as_ref() {
                let on = !v.window().is_fullscreen();
                v.window().set_fullscreen(on);
                v.set_fullscreen(on);
            }
        });
        let weak = Rc::downgrade(self);
        viewer.window().on_close_requested(move || {
            if let Some(c) = weak.upgrade() {
                // Drop the window after this callback returns.
                let c2 = Rc::clone(&c);
                slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                    c2.viewer.borrow_mut().take();
                });
                c.with_ui(|ui| ui.global::<AppBridge>().set_viewer_open(false));
            }
            slint::CloseRequestResponse::HideWindow
        });
        if let Err(e) = viewer.show() {
            self.set_error(format!("Could not open the viewer: {e}"));
            return;
        }
        *self.viewer.borrow_mut() = Some(viewer);
        self.with_ui(|ui| ui.global::<AppBridge>().set_viewer_open(true));
        self.refresh_compare_structure();
        self.refresh_compare_frame();
        self.set_status("Viewer opened: drag it to another screen and press F for full screen");
    }

    /// Mirrors the comparison canvas state into the pop-out viewer.
    pub(super) fn sync_viewer(&self) {
        let viewer = self.viewer.borrow();
        let (Some(v), Some(ui)) = (viewer.as_ref(), self.ui.upgrade()) else {
            return;
        };
        let b = ui.global::<CompareBridge>();
        v.set_frame(b.get_frame());
        v.set_overlay_paths(b.get_overlay_paths());
        v.set_overlay_labels(b.get_overlay_labels());
        v.set_overlay_notes(ui.global::<crate::NotesBridge>().get_compared_shown());
        v.set_hud_lines(b.get_hud_lines());
        v.set_show_hud(true);
        let replay = self.state.borrow().compare.replay.is_some();
        let wipe = b.get_wipe_enabled() && b.get_layout() == 0 && !replay;
        v.set_wipe_enabled(wipe);
        v.set_wipe_vertical(b.get_wipe_vertical());
        v.set_wipe_pos(b.get_wipe_pos());
        v.set_position(b.get_position());
        v.set_ticks(b.get_ticks());
        v.set_range_start(b.get_loop_start());
        v.set_range_end(b.get_loop_end());
        v.set_timecode(b.get_timecode());
        v.set_playing(b.get_playing());
        v.set_text_scale(ui.global::<crate::SettingsBridge>().get_viewer_scale());
    }

    pub(super) fn viewer_frame(&self, image: &Image) {
        if let Some(v) = self.viewer.borrow().as_ref() {
            v.set_frame(image.clone());
        }
    }
}
