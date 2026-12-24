//! Speed calibration wizard: the boat as a ruler.

use super::*;

impl Controller {
    /// Opens the speed calibration wizard with this clip's boat length filled in.
    pub(super) fn open_calib_wizard(&self) {
        let meters = {
            let st = self.state.borrow();
            let run = &st.editor.draft.run;
            run.boat_class.nominal_length_m(run.discipline)
        };
        self.with_ui(|ui| {
            let b = ui.global::<EditorBridge>();
            b.set_calib_boat_m(format!("{meters:.2}").into());
            b.set_calib_wizard(1);
        });
    }

    /// Uses the tracked boat on this frame as the ruler: bow to stern is the
    /// boat's length. With `every_frame`, speeds are measured with the boat as
    /// it looks in each frame instead, so it may come nearer or go away.
    pub(super) fn calib_from_boat(&self, every_frame: bool) {
        let meters = self.ui.upgrade().and_then(|ui| {
            crate::app::tools::parse_opt_m(&ui.global::<EditorBridge>().get_calib_boat_m())
        });
        let Some(meters) = meters else {
            self.set_status("Enter the boat's length in metres");
            return;
        };
        let ends = {
            let st = self.state.borrow();
            hull_at(&st.editor.draft.hull_keys, st.editor.frame as f64)
        };
        let Some((bow, stern)) = ends else {
            self.set_status("Mark the bow & stern on this frame first (Bow & stern tool), then calibrate from the boat");
            return;
        };
        if !(0.0..=1.0).contains(&bow.x) || !(0.0..=1.0).contains(&stern.x) {
            self.set_status("Both ends of the boat must be inside the picture on this frame: pick a frame where the whole boat shows");
            return;
        }
        let calibration = Calibration::TwoPoint {
            a: stern,
            b: bow,
            meters,
        };
        let size = {
            let st = self.state.borrow();
            let source = st.editor.active.and_then(|id| st.project.source(id));
            source.map(|s| (f64::from(s.width), f64::from(s.height)))
        };
        if size.is_some_and(|(w, h)| calibration.mapper(w, h).is_none()) {
            self.set_status("The bow and stern are at the same spot on this frame: pick a frame where the boat is marked right, or click them again");
            return;
        }
        self.edit_setup(|s| {
            s.calibrate(Some(calibration));
            s.boat_ruler_m = every_frame.then_some(meters);
        });
        self.refresh_editor();
        self.with_ui(|ui| ui.global::<EditorBridge>().set_calib_wizard(0));
        self.set_status(if every_frame {
            format!(
                "Calibrated: the boat is {meters:.2} m long, and measures its own speed in every frame. Right for a boat that goes where it points, not for one that drifts sideways or spins"
            )
        } else {
            format!(
                "Calibrated: the boat here is {meters:.2} m long. Only right while the boat is as far away as here, and side-on to the camera"
            )
        });
    }
}
