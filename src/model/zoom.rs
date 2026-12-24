//! Zoom-follow: a moving crop that keeps one paddler framed, worked out from
//! the clip's bow & stern track. Only the settings are stored; the crop for
//! any frame is computed on demand, so re-tracking updates it automatically.

use serde::{Deserialize, Serialize};

use super::kinematics::hull_at;
use super::{ClipCut, NormRect, Pt};

/// Tightest zoom allowed (crop = 1/8 of the frame).
pub const MAX_ZOOM: f64 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ZoomMode {
    /// The crop grows and shrinks so the boat always spans `fill` of the
    /// view's width, whether the paddler is near the camera or far away.
    BoatSize { fill: f32 },
    /// A steady magnification, e.g. `2.0` = twice as close.
    Fixed { factor: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ZoomPath {
    pub mode: ZoomMode,
    /// Seconds of the track averaged either side of each frame, so the
    /// virtual camera glides instead of shaking with every stroke.
    pub smoothing_s: f32,
}

impl Default for ZoomPath {
    fn default() -> Self {
        Self {
            mode: ZoomMode::BoatSize { fill: 0.45 },
            smoothing_s: 0.5,
        }
    }
}

impl NormRect {
    /// A point in full-frame coordinates as seen inside this crop.
    pub fn frame_to_view(self, p: Pt) -> Pt {
        Pt {
            x: (p.x - self.x) / self.w.max(1e-6),
            y: (p.y - self.y) / self.h.max(1e-6),
        }
    }

    /// A point inside this crop back in full-frame coordinates.
    pub fn view_to_frame(self, p: Pt) -> Pt {
        Pt {
            x: self.x + p.x * self.w,
            y: self.y + p.y * self.h,
        }
    }
}

/// The crop (normalised, same aspect ratio as the frame) for `frame` of a
/// `w × h` video at `fps`, or `None` if the clip has no bow & stern track.
/// Outside the tracked span the crop holds the nearest tracked position.
pub fn zoom_rect(
    clip: &ClipCut,
    zoom: &ZoomPath,
    frame: u64,
    fps: f64,
    w: f64,
    h: f64,
) -> Option<NormRect> {
    let (first, last) = (
        clip.hull_keys.first()?.frame as f64,
        clip.hull_keys.last()?.frame as f64,
    );
    let at = (frame as f64).clamp(first, last);
    let half = (f64::from(zoom.smoothing_s.max(0.0)) * fps)
        .round()
        .clamp(0.0, 240.0) as i64;

    // Triangle-weighted average of the boat's centre and length.
    let (mut sx, mut sy, mut sl, mut sw) = (0.0, 0.0, 0.0, 0.0);
    for k in -half..=half {
        let f = (at + k as f64).clamp(first, last);
        let Some((bow, stern)) = hull_at(&clip.hull_keys, f) else {
            continue;
        };
        let weight = (half + 1 - k.abs()) as f64;
        let [bx, by] = bow.to_px(w, h);
        let [tx, ty] = stern.to_px(w, h);
        sx += weight * (bx + tx) / 2.0;
        sy += weight * (by + ty) / 2.0;
        sl += weight * (bx - tx).hypot(by - ty);
        sw += weight;
    }
    if sw <= 0.0 {
        return None;
    }
    let (cx, cy, len) = (sx / sw / w, sy / sw / h, sl / sw);

    let size = match zoom.mode {
        ZoomMode::BoatSize { fill } => len / (f64::from(fill.clamp(0.05, 1.0)) * w),
        ZoomMode::Fixed { factor } => 1.0 / f64::from(factor.max(1.0)),
    }
    .clamp(1.0 / MAX_ZOOM, 1.0);
    let x = (cx - size / 2.0).clamp(0.0, 1.0 - size);
    let y = (cy - size / 2.0).clamp(0.0, 1.0 - size);
    Some(NormRect {
        x: x as f32,
        y: y as f32,
        w: size as f32,
        h: size as f32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ClipId, HullKeyFrame, SourceId};

    fn tracked() -> ClipCut {
        let mut c = ClipCut::new(ClipId(1), SourceId(1));
        c.out_frame = 100;
        // Boat 0.1 of the width long, moving left to right.
        for f in [0u64, 50, 100] {
            let x = 0.2 + 0.006 * f as f32;
            c.upsert_hull_key(HullKeyFrame {
                frame: f,
                bow: Pt::new(x + 0.05, 0.5),
                stern: Pt::new(x - 0.05, 0.5),
                score: None,
            });
        }
        c
    }

    #[test]
    fn boat_size_mode_frames_the_boat() {
        let c = tracked();
        let z = ZoomPath {
            mode: ZoomMode::BoatSize { fill: 0.5 },
            smoothing_s: 0.0,
        };
        let r = zoom_rect(&c, &z, 50, 25.0, 1920.0, 1080.0).expect("rect");
        // Boat spans half the view: crop is 0.2 of the frame, centred on it.
        assert!((r.w - 0.2).abs() < 1e-4 && (r.h - 0.2).abs() < 1e-4);
        let centre = r.view_to_frame(Pt { x: 0.5, y: 0.5 });
        assert!((centre.x - 0.5).abs() < 1e-4 && (centre.y - 0.5).abs() < 1e-4);
        assert!((r.frame_to_view(centre).x - 0.5).abs() < 1e-5);
    }

    #[test]
    fn crop_stays_inside_the_frame_and_holds_past_the_track() {
        let c = tracked();
        let z = ZoomPath {
            mode: ZoomMode::Fixed { factor: 2.0 },
            smoothing_s: 1.0,
        };
        for f in [0, 30, 100, 400] {
            let r = zoom_rect(&c, &z, f, 25.0, 1920.0, 1080.0).expect("rect");
            assert!((r.w - 0.5).abs() < 1e-6);
            assert!(r.x >= 0.0 && r.x + r.w <= 1.0 + 1e-6 && r.y >= 0.0 && r.y + r.h <= 1.0 + 1e-6);
        }
        assert_eq!(
            zoom_rect(&c, &z, 100, 25.0, 1920.0, 1080.0),
            zoom_rect(&c, &z, 400, 25.0, 1920.0, 1080.0)
        );
        assert!(
            zoom_rect(
                &ClipCut::new(ClipId(2), SourceId(1)),
                &z,
                0,
                25.0,
                1920.0,
                1080.0
            )
            .is_none()
        );
    }

    #[test]
    fn smoothing_damps_a_jerk() {
        let mut c = tracked();
        // One bad key that jumps sideways.
        c.upsert_hull_key(HullKeyFrame {
            frame: 51,
            bow: Pt::new(0.9, 0.5),
            stern: Pt::new(0.8, 0.5),
            score: None,
        });
        let raw = ZoomPath {
            mode: ZoomMode::Fixed { factor: 4.0 },
            smoothing_s: 0.0,
        };
        let smooth = ZoomPath {
            smoothing_s: 1.0,
            ..raw
        };
        let jump = |z: &ZoomPath| {
            let a = zoom_rect(&c, z, 50, 25.0, 1920.0, 1080.0).expect("a").x;
            let b = zoom_rect(&c, z, 51, 25.0, 1920.0, 1080.0).expect("b").x;
            (b - a).abs()
        };
        assert!(jump(&smooth) < jump(&raw) / 10.0);
    }
}
