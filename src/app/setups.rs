//! Saved camera setups: a clip's gates, markers, calibration, horizon, river
//! features and stabilise area stored under a name in
//! `$XDG_DATA_HOME/paddlecompare/setups/`, so a filming spot used again
//! (same tripod position on the same course) needs no redrawing.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::session::free_file;
use super::{Controller, row};
use crate::model::{CameraSetup, TriggerMarker};
use crate::{AppWindow, EditorBridge};

#[derive(Serialize, Deserialize)]
struct SavedSetup {
    name: String,
    setup: CameraSetup,
}

fn setups_dir() -> Option<PathBuf> {
    crate::dirs::data().map(|d| d.join("setups"))
}

/// The start of a file name for a setup name: letters, digits, `-` and `_`
/// kept.
fn file_stem(name: &str) -> String {
    let stem: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    // Well within what file systems allow, whatever the alphabet.
    let stem: String = stem.trim_matches('_').chars().take(50).collect();
    if stem.is_empty() {
        "setup".to_owned()
    } else {
        stem
    }
}

/// Stores a setup in `dir`, over the one with exactly this name if there is
/// one. Names that only look alike as file names get files of their own.
fn store(dir: &Path, name: &str, setup: CameraSetup) -> std::io::Result<()> {
    let file = list(dir)
        .into_iter()
        .find(|(n, _)| n == name)
        .map_or_else(|| free_file(dir, &file_stem(name)), |(_, p)| p);
    let text = serde_json::to_string_pretty(&SavedSetup {
        name: name.to_owned(),
        setup,
    })
    .map_err(std::io::Error::other)?;
    std::fs::create_dir_all(dir)?;
    crate::sys::write_safely(&file, &file.with_extension("tmp"), &text)
}

fn saved() -> Vec<(String, PathBuf)> {
    setups_dir().map_or_else(Vec::new, |dir| list(&dir))
}

/// Setups saved in `dir`, sorted by name.
fn list(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<(String, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        // Not by extension: older versions could name a file just ".json".
        .filter(|p| p.to_string_lossy().ends_with(".json"))
        .filter_map(|p| {
            let saved: SavedSetup =
                serde_json::from_str(&std::fs::read_to_string(&p).ok()?).ok()?;
            Some((saved.name, p))
        })
        .collect();
    // Always the same order: a setup is chosen by its place in it.
    out.sort_by_key(|(n, file)| (n.to_lowercase(), file.clone()));
    out
}

fn load(path: &PathBuf) -> Option<CameraSetup> {
    let saved: SavedSetup = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    Some(saved.setup)
}

/// Gives every gate and marker of `setup` a fresh id from `alloc`, so a
/// template never clashes with triggers already in the project.
fn renumber(setup: &mut CameraSetup, mut alloc: impl FnMut() -> u64) {
    for g in &mut setup.gates {
        g.id = alloc();
    }
    for m in &mut setup.markers {
        match m {
            TriggerMarker::Point { id, .. } | TriggerMarker::Line { id, .. } => *id = alloc(),
        }
    }
}

pub(super) fn bind(ctrl: &Rc<Controller>, ui: &AppWindow) {
    let b = ui.global::<EditorBridge>();
    on!(ctrl, b, on_save_setup_template, |c| c.save_setup_template());
    on!(ctrl, b, on_apply_setup_template, |c| c
        .apply_setup_template());
    on!(ctrl, b, on_delete_setup_template, |c| c
        .delete_setup_template());
    ctrl.refresh_setup_templates();
}

impl Controller {
    pub(super) fn refresh_setup_templates(&self) {
        let names: Vec<SharedString> = saved().into_iter().map(|(n, _)| n.into()).collect();
        self.with_ui(|ui| {
            let b = ui.global::<EditorBridge>();
            let index = b
                .get_setup_template_index()
                .clamp(0, (names.len() as i32 - 1).max(0));
            b.set_setup_templates(ModelRc::new(VecModel::from(names)));
            b.set_setup_template_index(index);
        });
    }

    fn save_setup_template(&self) {
        let Some(name) = self.ui.upgrade().map(|ui| {
            ui.global::<EditorBridge>()
                .get_setup_template_name()
                .trim()
                .to_owned()
        }) else {
            return;
        };
        if name.is_empty() {
            self.set_status("Type a name for the setup first (e.g. the course and camera spot)");
            return;
        }
        let setup = {
            let st = self.state.borrow();
            st.editor
                .draft
                .setup_override
                .clone()
                .unwrap_or_else(|| st.project.setup.clone())
        };
        let Some(dir) = setups_dir() else { return };
        match store(&dir, &name, setup) {
            Ok(()) => {
                self.refresh_setup_templates();
                let index = saved().iter().position(|(n, _)| *n == name).unwrap_or(0) as i32;
                self.with_ui(|ui| ui.global::<EditorBridge>().set_setup_template_index(index));
                self.set_status(format!("Saved camera setup \"{name}\""));
            }
            Err(e) => self.set_error(format!("Could not save the setup: {e}")),
        }
    }

    fn apply_setup_template(&self) {
        let index = self.ui.upgrade().map_or(-1, |ui| {
            ui.global::<EditorBridge>().get_setup_template_index()
        });
        let Some((name, path)) = row(index).and_then(|i| saved().into_iter().nth(i)) else {
            self.set_status("No saved setup chosen");
            return;
        };
        let Some(mut setup) = load(&path) else {
            self.set_error(format!("Could not read the saved setup \"{name}\""));
            return;
        };
        {
            let mut st = self.state.borrow_mut();
            renumber(&mut setup, || st.project.alloc_id());
        }
        self.edit_setup(|s| *s = setup);
        self.refresh_editor();
        self.set_status(format!(
            "Applied camera setup \"{name}\": gates, markers, calibration and river features replaced. Record this clip's gate crossings again"
        ));
    }

    fn delete_setup_template(&self) {
        let index = self.ui.upgrade().map_or(-1, |ui| {
            ui.global::<EditorBridge>().get_setup_template_index()
        });
        let Some((name, path)) = row(index).and_then(|i| saved().into_iter().nth(i)) else {
            return;
        };
        match std::fs::remove_file(&path) {
            Ok(()) => self.set_status(format!("Deleted saved setup \"{name}\"")),
            Err(e) => self.set_error(format!("Could not delete \"{name}\": {e}")),
        }
        self.refresh_setup_templates();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{GateKind, LineSeg, Pt, TriggerGate};

    #[test]
    fn renumbering_gives_fresh_ids() {
        let mut setup = CameraSetup::default();
        setup.gates.push(TriggerGate {
            id: 3,
            name: "Start".into(),
            kind: GateKind::Start,
            line: LineSeg::new(Pt::new(0.1, 0.1), Pt::new(0.2, 0.2)),
            distance_m: None,
        });
        setup.markers.push(TriggerMarker::Point {
            id: 4,
            name: "Rock".into(),
            at: Pt::new(0.5, 0.5),
        });
        let mut next = 100;
        renumber(&mut setup, || {
            next += 1;
            next
        });
        assert_eq!(setup.gates[0].id, 101);
        assert_eq!(setup.markers[0].id(), 102);
    }

    #[test]
    fn every_name_is_kept_and_found_again() {
        let dir = std::env::temp_dir().join(format!("rvc-setups-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let long = "é".repeat(300);
        let names = [
            "???",
            "Cam A 1",
            "Cam A/1",
            "!!!",
            "Lee Valley / cam 2",
            long.as_str(),
        ];
        for name in names {
            store(&dir, name, CameraSetup::default()).expect("save");
        }
        let mut found: Vec<String> = list(&dir).into_iter().map(|(n, _)| n).collect();
        found.sort();
        let mut expected = names.map(str::to_owned);
        expected.sort();
        assert_eq!(found, expected);
        // The same name again replaces its own file only.
        let marked = CameraSetup {
            markers: vec![TriggerMarker::Point {
                id: 1,
                name: "Rock".into(),
                at: Pt::new(0.5, 0.5),
            }],
            ..CameraSetup::default()
        };
        store(&dir, "Cam A/1", marked).expect("save");
        assert_eq!(list(&dir).len(), names.len());
        let marks = |name: &str| {
            load(
                &list(&dir)
                    .into_iter()
                    .find(|(n, _)| n == name)
                    .expect("listed")
                    .1,
            )
            .expect("read")
            .markers
            .len()
        };
        assert_eq!((marks("Cam A/1"), marks("Cam A 1")), (1, 0));
        // Named only by symbols in an older version.
        std::fs::rename(dir.join("setup.json"), dir.join(".json")).expect("rename");
        assert_eq!(list(&dir).len(), names.len());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
