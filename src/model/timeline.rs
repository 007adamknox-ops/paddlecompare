//! Deterministic master-clock ↔ clip-time mapping with simulated slalom pauses.
//!
//! Times are seconds relative to the clip's sync frame. With pauses enabled,
//! every marked pause freezes the clip for [`PAUSE_SECONDS`] while the master
//! clock keeps running. Pauses after sync push later footage *later*; pauses
//! before sync push earlier footage *earlier*, so `t = 0` stays locked to sync.

pub const PAUSE_SECONDS: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipTime {
    /// Position inside the clip, seconds relative to sync.
    pub seconds: f64,
    /// `Some(remaining)` while frozen in a pause.
    pub paused_remaining: Option<f64>,
}

/// Maps master time to clip time. `pauses` are clip times (relative to sync), any order.
pub fn master_to_clip(master: f64, pauses: &[f64], enabled: bool) -> ClipTime {
    let running = |seconds| ClipTime {
        seconds,
        paused_remaining: None,
    };
    if !enabled || pauses.is_empty() {
        return running(master);
    }
    let mut sorted: Vec<f64> = pauses.to_vec();
    sorted.sort_by(f64::total_cmp);

    let mut shift = 0.0;
    if master >= 0.0 {
        for &p in sorted.iter().filter(|&&p| p >= 0.0) {
            let start = p + shift;
            if master < start {
                break;
            }
            if master < start + PAUSE_SECONDS {
                return ClipTime {
                    seconds: p,
                    paused_remaining: Some(start + PAUSE_SECONDS - master),
                };
            }
            shift += PAUSE_SECONDS;
        }
        running(master - shift)
    } else {
        for &p in sorted.iter().rev().filter(|&&p| p < 0.0) {
            let end = p - shift;
            if master > end {
                break;
            }
            if master > end - PAUSE_SECONDS {
                return ClipTime {
                    seconds: p,
                    paused_remaining: Some(master - (end - PAUSE_SECONDS)),
                };
            }
            shift += PAUSE_SECONDS;
        }
        running(master + shift)
    }
}

/// Inverse of [`master_to_clip`]: the master time at which clip time `clip`
/// is first shown (for a pause frame, the start of its freeze when moving away from sync).
pub fn clip_to_master(clip: f64, pauses: &[f64], enabled: bool) -> f64 {
    if !enabled {
        return clip;
    }
    if clip >= 0.0 {
        let n = pauses.iter().filter(|&&p| (0.0..clip).contains(&p)).count();
        clip + n as f64 * PAUSE_SECONDS
    } else {
        let n = pauses.iter().filter(|&&p| p > clip && p < 0.0).count();
        clip - n as f64 * PAUSE_SECONDS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forward_pause_freezes_then_resumes() {
        let pauses = [1.0];
        assert_eq!(master_to_clip(0.5, &pauses, true).seconds, 0.5);
        let frozen = master_to_clip(2.0, &pauses, true);
        assert_eq!(frozen.seconds, 1.0);
        assert!((frozen.paused_remaining.expect("paused") - 1.0).abs() < 1e-9);
        assert_eq!(master_to_clip(3.5, &pauses, true).seconds, 1.5);
        assert_eq!(master_to_clip(3.5, &pauses, false).seconds, 3.5);
    }

    #[test]
    fn backward_pause_and_inverse() {
        let pauses = [-1.0, 2.0, 4.0];
        assert_eq!(master_to_clip(-2.5, &pauses, true).seconds, -1.0);
        assert_eq!(master_to_clip(-3.5, &pauses, true).seconds, -1.5);
        for clip in [-3.0, -0.5, 0.0, 1.0, 3.0, 5.0] {
            let m = clip_to_master(clip, &pauses, true);
            let back = master_to_clip(m, &pauses, true);
            assert!(
                (back.seconds - clip).abs() < 1e-9,
                "clip {clip} -> {m} -> {back:?}"
            );
        }
    }
}
