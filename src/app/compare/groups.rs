//! Clip groups: named sets of runs to load into the comparison together.

use super::*;

impl Controller {
    pub(super) fn selected_group(&self) -> Option<u64> {
        let st = self.state.borrow();
        st.compare
            .group
            .filter(|id| st.project.groups.iter().any(|g| g.id == *id))
    }

    pub(super) fn edit_group(&self, f: impl FnOnce(&mut ClipGroup)) {
        let Some(id) = self.selected_group() else {
            return;
        };
        if let Some(g) = self
            .state
            .borrow_mut()
            .project
            .groups
            .iter_mut()
            .find(|g| g.id == id)
        {
            f(g);
        }
        self.mark_dirty();
        self.refresh_compare_structure();
    }

    /// Picks a group (0 = all clips) to narrow the clip picker.
    pub(super) fn select_group(&self, index: i32) {
        {
            let mut st = self.state.borrow_mut();
            let id = row(index)
                .and_then(|i| i.checked_sub(1))
                .and_then(|i| st.project.groups.get(i))
                .map(|g| g.id);
            st.compare.group = id;
        }
        self.refresh_compare_structure();
    }

    /// A new group holding the clips currently in the comparison.
    pub(super) fn new_group(&self, name: &str) {
        let name = {
            let mut st = self.state.borrow_mut();
            let p = &mut st.project;
            let name = if name.is_empty() {
                format!("Group {}", p.groups.len() + 1)
            } else {
                name.to_owned()
            };
            let mut clips: Vec<ClipId> = Vec::new();
            for l in &p.comparison {
                if !clips.contains(&l.clip_id) {
                    clips.push(l.clip_id);
                }
            }
            let id = p.alloc_id();
            p.groups.push(ClipGroup {
                id,
                name: name.clone(),
                clips,
            });
            st.compare.group = Some(id);
            name
        };
        self.mark_dirty();
        self.refresh_compare_structure();
        self.set_status(format!("Created group “{name}” from the current layers"));
    }

    pub(super) fn rename_group(&self, name: &str) {
        if !name.is_empty() {
            self.edit_group(|g| g.name = name.to_owned());
        }
    }

    pub(super) fn delete_group(&self) {
        let Some(id) = self.selected_group() else {
            return;
        };
        {
            let mut st = self.state.borrow_mut();
            st.project.groups.retain(|g| g.id != id);
            st.compare.group = None;
        }
        self.mark_dirty();
        self.refresh_compare_structure();
        self.set_status("Group deleted (its clips are kept)");
    }

    pub(super) fn add_to_group(&self, candidate: i32) {
        let Some(clip) =
            row(candidate).and_then(|i| self.state.borrow().compare.candidates.get(i).copied())
        else {
            return;
        };
        self.edit_group(|g| g.clips.push(clip));
    }

    pub(super) fn remove_from_group(&self, picker_row: i32) {
        let Some(clip) =
            row(picker_row).and_then(|i| self.state.borrow().compare.picker.get(i).copied())
        else {
            return;
        };
        self.edit_group(|g| g.clips.retain(|c| *c != clip));
    }

    /// Swaps the comparison over to the selected group's clips. Clips that are
    /// already layers keep their opacity, offset and blend settings.
    pub(super) fn load_group(&self) {
        let Some(id) = self.selected_group() else {
            return;
        };
        let new_opacity = crate::app::settings::current(self).layer_opacity;
        // It would go on with the layers from before.
        self.stop_quality();
        let name = {
            let mut st = self.state.borrow_mut();
            let p = &mut st.project;
            let Some(g) = p.groups.iter().find(|g| g.id == id).cloned() else {
                return;
            };
            let old = std::mem::take(&mut p.comparison);
            // Unless the user has chosen opacities, share the picture evenly.
            let evenly = (new_opacity - 0.5).abs() < 0.01
                && super::layers::is_even(&old)
                && super::layers::none_chosen(&old);
            let clips: Vec<ClipId> = g
                .clips
                .iter()
                .copied()
                .filter(|c| p.clip(*c).is_some())
                .collect();
            for (i, clip) in clips.iter().enumerate() {
                let layer = old
                    .iter()
                    .find(|l| l.clip_id == *clip)
                    .cloned()
                    .unwrap_or_else(|| {
                        ComparisonLayer::new(*clip, if i == 0 { 1.0 } else { new_opacity })
                    });
                p.comparison.push(layer);
            }
            if evenly {
                super::layers::make_even(&mut p.comparison);
            }
            st.compare.master = 0;
            st.compare.metrics.clear();
            g.name
        };
        self.mark_dirty();
        self.refresh_compare_structure();
        self.refresh_compare_frame();
        self.set_status(format!("Loaded group “{name}”"));
    }
}
