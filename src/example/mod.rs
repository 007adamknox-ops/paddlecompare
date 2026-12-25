//! The example project that comes with the app: three runs down a drawn river,
//! with everything marked that the app can use.

#[cfg(all(test, feature = "ffmpeg"))]
mod draw;

use std::io::Cursor;
use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result};

use crate::model::Project;
use crate::{dirs, share};

/// A shared project, made by the test `draw::make_the_example`.
const FILE: &[u8] = include_bytes!("example.paddlecompare");

/// Puts the video into the app's own folder, once, and gives the project.
pub fn project() -> Result<Project> {
    let folder = dirs::data().context("no folder for the app's data")?;
    std::fs::create_dir_all(&folder).with_context(|| format!("creating {}", folder.display()))?;
    let go = AtomicBool::new(false);
    let unpacked = share::unpack_from(Cursor::new(FILE), &folder, "example", &go, &|_| {})?
        .context("stopped")?;
    Project::load(&unpacked.project)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the example is there to show is in it.
    #[test]
    fn the_example_shows_everything() {
        let go = AtomicBool::new(false);
        let folder = std::env::temp_dir().join(format!("rvc-example-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("folder");
        let file = Cursor::new(FILE);
        let unpacked = share::unpack_from(file, &folder, "example", &go, &|_| {})
            .expect("unpack")
            .expect("not stopped");
        let mut p = Project::load(&unpacked.project).expect("load");
        assert_eq!(p.repair(), 0);
        assert_eq!((p.sources.len(), p.clips.len()), (1, 3));
        #[cfg(feature = "ffmpeg")]
        {
            crate::video::init_backend().expect("video");
            let info = crate::video::probe(&p.sources[0].file_path).expect("probe");
            assert_eq!(info.total_frames, p.sources[0].total_frames);
        }
        for c in &p.clips {
            assert!(c.is_valid());
            assert_eq!(c.gate_frames.len(), 4, "{}", c.name);
            assert!(c.strokes.len() > 8 && c.hull_keys.len() > 50);
        }
        assert_eq!(p.comparison.len(), 2);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
