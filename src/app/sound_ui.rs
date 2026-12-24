//! Sound while the Clip Editor or the comparison plays. Every playback step
//! says where the picture is; the sound starts, and starts again after a jump,
//! so that it is always the sound of what is on screen.

use std::rc::Rc;

use slint::ComponentHandle;

use super::Controller;
use crate::{AppBridge, AppWindow};

/// Which view the sound belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Owner {
    Editor,
    Compare,
}

#[cfg(feature = "ffmpeg")]
pub(super) struct Playing {
    owner: Owner,
    player: Option<crate::sound::Player>,
    /// After a jump: when to start again, unless the picture jumps on (a
    /// dragged playhead).
    retry: std::time::Instant,
}

#[cfg(not(feature = "ffmpeg"))]
pub(super) struct Playing;

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let app = ui.global::<AppBridge>();
    app.set_sound_available(cfg!(feature = "ffmpeg"));
    on!(ctrl, app, on_sound_toggled, |c| {
        c.with_ui(super::settings::save);
        let on =
            c.ui.upgrade()
                .is_some_and(|ui| ui.global::<AppBridge>().get_sound_on());
        if !on {
            c.sound.borrow_mut().take();
        }
        c.set_status(if on {
            "Sound on: played at normal and slow speeds"
        } else {
            "Sound off"
        });
    });
}

impl Controller {
    /// The view stopped playing (or plays at a speed without sound).
    pub(super) fn sound_stop(&self, owner: Owner) {
        #[cfg(feature = "ffmpeg")]
        if self
            .sound
            .borrow()
            .as_ref()
            .is_some_and(|s| s.owner == owner)
        {
            self.sound.borrow_mut().take();
        }
        #[cfg(not(feature = "ffmpeg"))]
        let _ = owner;
    }

    /// One playback step: the picture shows `source` seconds of the video at
    /// `path` (`None` = held). `plan` works out the sound from here on.
    #[cfg(feature = "ffmpeg")]
    pub(super) fn sound_step(
        &self,
        owner: Owner,
        path: &std::path::Path,
        source: Option<f64>,
        plan: impl FnOnce() -> crate::sound::Plan,
    ) {
        use std::time::{Duration, Instant};
        if !self
            .ui
            .upgrade()
            .is_some_and(|ui| ui.global::<AppBridge>().get_sound_on())
        {
            self.sound.borrow_mut().take();
            return;
        }
        let now = Instant::now();
        let mut slot = self.sound.borrow_mut();
        // With the pop-out viewer both views can play: the editor, which is
        // on the main screen, is the one heard.
        if owner == Owner::Compare && slot.as_ref().is_some_and(|s| s.owner == Owner::Editor) {
            return;
        }
        let playing = match slot.as_mut().filter(|s| s.owner == owner) {
            Some(p) => p,
            None => slot.insert(Playing {
                owner,
                player: None,
                retry: now,
            }),
        };
        if let Some(p) = &playing.player {
            if p.plan.path == path && p.fits(source) {
                return;
            }
            playing.player = None;
            playing.retry = now + Duration::from_millis(150);
        }
        if now >= playing.retry {
            playing.player = Some(crate::sound::Player::start(plan(), |why| {
                let _ = slint::invoke_from_event_loop(move || {
                    super::with_controller(|c| c.sound_failed(&why))
                });
            }));
        }
    }

    /// The sound cannot be played here: say so once and carry on without.
    #[cfg(feature = "ffmpeg")]
    fn sound_failed(&self, why: &str) {
        self.sound.borrow_mut().take();
        self.with_ui(|ui| ui.global::<AppBridge>().set_sound_on(false));
        self.set_error(why);
    }
}
