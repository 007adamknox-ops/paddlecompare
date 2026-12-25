//! Changing the layer stack, and what the layers are aligned on.

use super::*;

/// Opacity that gives a layer with `below` visible layers under it the same
/// share of the picture as each of those: 100, 50, 33, 25 %…
fn even_opacity(below: usize) -> f32 {
    1.0 / (below + 1) as f32
}

/// Whether every visible layer has the same share of the stacked picture. The
/// lowest is always drawn at 100 %, whatever its own opacity.
pub(super) fn is_even(layers: &[ComparisonLayer]) -> bool {
    layers
        .iter()
        .filter(|l| l.visible)
        .enumerate()
        .skip(1)
        .all(|(k, l)| (l.opacity - even_opacity(k)).abs() < 0.01)
}

pub(super) fn make_even(layers: &mut [ComparisonLayer]) {
    for (k, l) in layers.iter_mut().filter(|l| l.visible).enumerate().skip(1) {
        l.opacity = even_opacity(k);
    }
}

/// Whether every opacity, of hidden layers too, can come from sharing evenly.
/// Any other value was chosen, even if it does not matter at the moment.
pub(super) fn none_chosen(layers: &[ComparisonLayer]) -> bool {
    layers.iter().enumerate().all(|(i, l)| {
        let share = (1.0 / l.opacity.max(0.01)).round();
        (l.opacity - 1.0 / share).abs() < 0.01 && (share > 1.0 || i == 0 || !l.visible)
    })
}

/// Changes the stack; layers that shared the picture evenly still do after.
/// Opacities the user chose are left alone.
pub(super) fn keep_even(
    layers: &mut Vec<ComparisonLayer>,
    f: impl FnOnce(&mut Vec<ComparisonLayer>),
) {
    let even =
        layers.iter().filter(|l| l.visible).count() > 1 && is_even(layers) && none_chosen(layers);
    f(layers);
    if even {
        make_even(layers);
    }
}

impl Controller {
    pub(super) fn add_layer(&self, clip_index: i32) {
        self.end_replay();
        let new_opacity = crate::app::settings::current(self).layer_opacity;
        {
            let mut st = self.state.borrow_mut();
            let Some(id) = row(clip_index)
                .and_then(|i| st.compare.picker.get(i))
                .copied()
            else {
                return;
            };
            let opacity = if st.project.comparison.is_empty() {
                1.0
            } else {
                new_opacity
            };
            if st.project.comparison.is_empty() {
                st.compare.master = 0;
            }
            keep_even(&mut st.project.comparison, |layers| {
                layers.push(ComparisonLayer::new(id, opacity))
            });
        }
        self.mark_dirty();
        self.refresh_compare_structure();
        self.refresh_compare_frame();
    }

    // A row of the layer list during a replay is one of the recording's: a
    // change of it only ends the replay.
    pub(super) fn edit_layers(&self, f: impl FnOnce(&mut Vec<ComparisonLayer>)) {
        if self.end_replay() {
            return;
        }
        keep_even(&mut self.state.borrow_mut().project.comparison, f);
        self.mark_dirty();
        self.refresh_compare_structure();
        self.refresh_compare_frame();
    }

    pub(super) fn edit_layer(&self, index: i32, f: impl FnOnce(&mut ComparisonLayer)) {
        self.edit_layers(|layers| {
            if let Some(layer) = row(index).and_then(|i| layers.get_mut(i)) {
                f(layer);
            }
        });
    }

    /// Changes only how a layer looks: nothing on the timeline moves.
    pub(super) fn restyle_layer(&self, index: i32, f: impl FnOnce(&mut ComparisonLayer)) {
        if self.end_replay() {
            return;
        }
        {
            let mut st = self.state.borrow_mut();
            let Some(layer) = row(index).and_then(|i| st.project.comparison.get_mut(i)) else {
                return;
            };
            f(layer);
        }
        self.mark_dirty();
        self.refresh_compare_frame();
    }

    pub(super) fn show_layer(&self, index: i32, visible: bool) {
        if self.end_replay() {
            return;
        }
        keep_even(&mut self.state.borrow_mut().project.comparison, |layers| {
            if let Some(layer) = row(index).and_then(|i| layers.get_mut(i)) {
                layer.visible = visible;
            }
        });
        self.mark_dirty();
        self.refresh_compare_frame();
    }

    /// The "Even opacity" button.
    pub(super) fn even_layers(&self) {
        self.end_replay();
        make_even(&mut self.state.borrow_mut().project.comparison);
        self.mark_dirty();
        self.refresh_compare_frame();
    }

    /// Lines the layers up on sync point `slot` and returns to `t = 0`.
    pub(super) fn set_sync_slot(&self, slot: i32) {
        self.end_replay();
        let ok = row(slot).is_some_and(|k| self.state.borrow().project.sync_available(k));
        let Some(ui) = self.ui.upgrade() else { return };
        if !ok {
            self.set_status(
                "Every layer needs that sync point set (Clip Editor) before aligning on it",
            );
            return;
        }
        ui.global::<CompareBridge>().set_sync_slot(slot);
        self.state.borrow_mut().compare.master = 0;
        self.refresh_compare_structure();
        self.refresh_compare_frame();
        self.set_status(format!("Layers aligned on sync {}", slot + 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(opacities: &[f32]) -> Vec<ComparisonLayer> {
        opacities
            .iter()
            .enumerate()
            .map(|(i, &o)| ComparisonLayer::new(ClipId(i as u64), o))
            .collect()
    }

    fn percents(layers: &[ComparisonLayer]) -> Vec<i32> {
        layers
            .iter()
            .map(|l| (l.opacity * 100.0).round() as i32)
            .collect()
    }

    #[test]
    fn an_even_stack_stays_even() {
        let mut l = stack(&[1.0, 0.5]);
        keep_even(&mut l, |l| l.push(ComparisonLayer::new(ClipId(7), 0.5)));
        assert_eq!(percents(&l), [100, 50, 33]);
        // Hiding the lowest layer and showing it again.
        keep_even(&mut l, |l| l[0].visible = false);
        assert_eq!(percents(&l), [100, 50, 50]);
        keep_even(&mut l, |l| l[0].visible = true);
        assert_eq!(percents(&l), [100, 50, 33]);
        // Down to one layer and back up.
        for (i, v) in [(2, false), (0, false), (0, true), (2, true)] {
            keep_even(&mut l, |l| l[i].visible = v);
        }
        assert_eq!(percents(&l), [100, 50, 33]);
        // Moving the top layer to the bottom, then removing one.
        keep_even(&mut l, |l| l.rotate_right(1));
        assert!(is_even(&l));
        keep_even(&mut l, |l| l.truncate(2));
        assert!(is_even(&l));
    }

    #[test]
    fn chosen_opacities_are_left_alone() {
        let mut l = stack(&[1.0, 0.7]);
        keep_even(&mut l, |l| l.push(ComparisonLayer::new(ClipId(7), 0.5)));
        keep_even(&mut l, |l| l[0].visible = false);
        keep_even(&mut l, |l| l[0].visible = true);
        assert_eq!(percents(&l), [100, 70, 50]);
        // A layer at 100 % for flicking between two encodes.
        let mut l = stack(&[1.0, 1.0, 0.5]);
        for v in [false, true] {
            keep_even(&mut l, |l| l[0].visible = v);
        }
        assert_eq!(percents(&l), [100, 100, 50]);
        make_even(&mut l);
        assert_eq!(percents(&l), [100, 50, 33]);
    }
}
