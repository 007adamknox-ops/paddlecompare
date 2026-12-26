//! Straight pictures from wide-angle cameras: what a GoPro wrote about its lens,
//! the offer after such videos are imported, and the switch on the Zoom page.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::ComponentHandle;

use super::convert::counted;
use super::{Controller, with_controller};
use crate::model::{ClipCut, Lens, SourceId};
use crate::video::gopro::{self, Filmed};
use crate::{AppBridge, AppWindow, EditorBridge};

/// What the switch starts with if nobody knows the lens: about what action
/// cameras see.
const USUAL: f64 = 120.0;

thread_local! {
    /// What the camera wrote into each video, if it did. UI thread only.
    static FILMED: RefCell<HashMap<PathBuf, Option<Filmed>>> = RefCell::default();
    /// Videos just imported, which may be offered to be straightened.
    static NEW: RefCell<HashSet<PathBuf>> = RefCell::default();
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let b = ui.global::<EditorBridge>();
    on!(ctrl, b, on_set_straightened, |c, on: bool| c
        .set_straightened(on));
    on!(ctrl, b, on_lens_edited, |c| c.lens_edited());
    on!(ctrl, b, on_lens_released, |c| c.refresh_all());
    on!(ctrl, ui.global::<AppBridge>(), on_straighten_found, |c| c
        .straighten_found());
}

/// Reads what the camera wrote into `path`. For the thread that looks through
/// new videos.
pub(super) fn look_at(path: &Path) {
    let (path, filmed) = (path.to_path_buf(), gopro::filmed(path));
    let _ = slint::invoke_from_event_loop(move || {
        FILMED.with(|f| f.borrow_mut().insert(path, filmed));
        with_controller(|c| {
            c.show_lens();
            c.offer_straightening();
        });
    });
}

/// Another project was opened.
pub(super) fn forget_offers() {
    NEW.with(|n| n.borrow_mut().clear());
}

fn filmed(path: &Path) -> Option<Filmed> {
    FILMED.with(|f| f.borrow().get(path).cloned().flatten())
}

/// What the Zoom page says about the camera.
fn note(filmed: &Filmed) -> String {
    let Filmed { camera, lens, .. } = filmed;
    if filmed.straight {
        format!("Filmed with a {camera} that already made it straight.")
    } else if filmed.stretched {
        format!(
            "Filmed with a {camera}: {}°. It also stretched the sides (SuperView), so lines near them stay a little bent.",
            lens.degrees()
        )
    } else {
        format!("Filmed with a {camera}: {}°.", lens.degrees())
    }
}

impl Controller {
    /// These videos were just imported.
    pub(super) fn filmed_ones_are_new(&self, added: &[SourceId]) {
        let st = self.state.borrow();
        let paths = added.iter().filter_map(|id| st.project.source(*id));
        NEW.with(|n| n.borrow_mut().extend(paths.map(|s| s.file_path.clone())));
        drop(st);
        self.offer_straightening();
    }

    /// New videos whose camera says that it bent the picture, and by how much.
    fn bent_ones(&self) -> Vec<(SourceId, Filmed)> {
        let st = self.state.borrow();
        (st.project.sources.iter())
            .filter(|s| s.lens.is_none() && NEW.with(|n| n.borrow().contains(&s.file_path)))
            .filter_map(|s| Some((s.id, filmed(&s.file_path)?)))
            .filter(|(_, f)| !f.straight && !f.stretched)
            .collect()
    }

    /// Says that there are such videos, unless the banner says something else.
    fn offer_straightening(&self) {
        let found = self.bent_ones();
        let Some((id, first)) = found.first() else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else { return };
        let a = ui.global::<AppBridge>();
        if !a.get_notice().is_empty() && !a.get_notice_can_straighten() {
            return;
        }
        let what = if found.len() == 1 {
            let st = self.state.borrow();
            let name = st.project.source(*id).map(|s| s.display_name.clone());
            format!("“{}” was", name.unwrap_or_default())
        } else {
            format!("{} were", counted(found.len(), "video"))
        };
        self.show_notice(
            &format!(
                "{what} filmed with the wide lens of a {}, which bends straight lines.",
                first.camera
            ),
            false,
        );
        a.set_notice_can_straighten(true);
    }

    /// *Dismiss* on the banner.
    pub(super) fn dismiss_notice(&self) {
        let offered = (self.ui.upgrade())
            .is_some_and(|ui| ui.global::<AppBridge>().get_notice_can_straighten());
        self.show_notice("", false);
        if offered {
            forget_offers();
        } else {
            // It had to wait for the other message.
            self.offer_straightening();
        }
    }

    /// *Straighten* on the banner.
    fn straighten_found(&self) {
        let found: Vec<_> = (self.bent_ones().iter())
            .map(|(id, f)| (*id, Some(f.lens)))
            .collect();
        if !self.change_lenses(&found) {
            return;
        }
        self.show_notice("", false);
        forget_offers();
        self.refresh_all();
        self.set_status(format!(
            "Straightened {}. The Zoom page has the switch",
            counted(found.len(), "video")
        ));
    }

    /// The switch on the Zoom page, for the video shown there.
    fn set_straightened(&self, on: bool) {
        let source = {
            let st = self.state.borrow();
            let source = st.editor.active.and_then(|id| st.project.source(id));
            source.map(|s| (s.id, s.file_path.clone()))
        };
        let Some((id, path)) = source else { return };
        let lens = filmed(&path).filter(|f| !f.straight).map(|f| f.lens);
        let to = on.then(|| lens.unwrap_or(Lens::new(USUAL)));
        if !self.change_lenses(&[(id, to)]) {
            return;
        }
        if self.bent_ones().is_empty() {
            // Nothing is left to offer.
            let ui = self.ui.upgrade();
            if ui.is_some_and(|ui| ui.global::<AppBridge>().get_notice_can_straighten()) {
                self.show_notice("", false);
            }
        }
        self.refresh_all();
        self.set_status(match (on, lens) {
            (false, _) => "The video is shown as it was filmed",
            (true, Some(_)) => "Straightened by what the camera wrote into the video",
            (true, None) => "Straightened. Move the slider until straight things look straight",
        });
    }

    /// The slider was moved: only what is on screen follows until it is let go.
    fn lens_edited(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let to = Lens::new(f64::from(ui.global::<EditorBridge>().get_lens_degrees()));
        let id = {
            let st = self.state.borrow();
            let source = st.editor.active.and_then(|id| st.project.source(id));
            source.filter(|s| s.lens.is_some()).map(|s| s.id)
        };
        if let Some(id) = id
            && !self.change_lenses(&[(id, Some(to))])
        {
            self.show_lens();
        }
    }

    /// Straightens these videos with these lenses, moving all marks along.
    /// `false`, and a reason in the status bar, if that is not possible now.
    fn change_lenses(&self, lenses: &[(SourceId, Option<Lens>)]) -> bool {
        if self.tracker.borrow().is_some() || !self.track_queue.borrow().is_empty() {
            self.set_status("Wait until the boat is tracked, or stop it, then straighten");
            return false;
        }
        self.commit_draft();
        let changed = {
            let mut guard = self.state.borrow_mut();
            let st = &mut *guard;
            let ed = &mut st.editor;
            // The clip being cut may not be in the project yet: it goes along
            // as one of its clips.
            let open = ed.active.map(|source_video_id| ClipCut {
                source_video_id,
                ..ed.draft.clone()
            });
            let cut = open.is_some();
            st.project.clips.extend(open);
            let changed = st.project.set_lenses(lenses) > 0;
            if let Some(open) = cut.then(|| st.project.clips.pop()).flatten() {
                (ed.draft.hull_keys, ed.draft.setup_override) =
                    (open.hull_keys, open.setup_override);
            }
            // Clicked half way on the other picture.
            if changed {
                ed.points.clear();
                ed.drag = None;
            }
            changed
        };
        if changed {
            self.mark_dirty();
            self.refresh_editor();
            self.refresh_compare_structure();
            self.rerender();
        }
        true
    }

    /// Brings the Zoom page up to date.
    pub(super) fn show_lens(&self) {
        let (lens, note) = {
            let st = self.state.borrow();
            let source = st.editor.active.and_then(|id| st.project.source(id));
            let filmed = source.and_then(|s| filmed(&s.file_path));
            (
                source.and_then(|s| s.lens),
                filmed.as_ref().map(note).unwrap_or_default(),
            )
        };
        self.with_ui(|ui| {
            let b = ui.global::<EditorBridge>();
            b.set_lens_on(lens.is_some());
            if let Some(lens) = lens {
                b.set_lens_degrees(f32::from(lens.degrees()));
            }
            b.set_lens_note(note.into());
        });
    }
}
