use serde::{Deserialize, Serialize};

/// A point in normalised frame coordinates (`0.0..=1.0`, origin top-left).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
}

impl Pt {
    pub fn new(x: f32, y: f32) -> Self {
        Self {
            x: x.clamp(0.0, 1.0),
            y: y.clamp(0.0, 1.0),
        }
    }

    pub fn lerp(self, other: Pt, t: f32) -> Pt {
        Pt {
            x: self.x + (other.x - self.x) * t,
            y: self.y + (other.y - self.y) * t,
        }
    }

    pub fn midpoint(self, other: Pt) -> Pt {
        self.lerp(other, 0.5)
    }

    /// Converts to pixel units of a `w × h` frame (aspect-correct geometry).
    pub fn to_px(self, w: f64, h: f64) -> [f64; 2] {
        [f64::from(self.x) * w, f64::from(self.y) * h]
    }

    /// Where this point lands when the picture is turned clockwise by
    /// `degrees` (a multiple of 90).
    pub fn turned(self, degrees: u16) -> Pt {
        match degrees % 360 {
            90 => Pt {
                x: 1.0 - self.y,
                y: self.x,
            },
            180 => Pt {
                x: 1.0 - self.x,
                y: 1.0 - self.y,
            },
            270 => Pt {
                x: self.y,
                y: 1.0 - self.x,
            },
            _ => self,
        }
    }

    pub fn from_px(p: [f64; 2], w: f64, h: f64) -> Pt {
        Pt {
            x: (p[0] / w) as f32,
            y: (p[1] / h) as f32,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct LineSeg {
    pub a: Pt,
    pub b: Pt,
}

impl LineSeg {
    pub fn new(a: Pt, b: Pt) -> Self {
        Self { a, b }
    }

    pub fn turned(self, degrees: u16) -> Self {
        Self {
            a: self.a.turned(degrees),
            b: self.b.turned(degrees),
        }
    }

    /// Signed angle of the segment in degrees, y-up, in pixel space.
    pub fn angle_deg(self, w: f64, h: f64) -> f64 {
        let [ax, ay] = self.a.to_px(w, h);
        let [bx, by] = self.b.to_px(w, h);
        (-(by - ay)).atan2(bx - ax).to_degrees()
    }
}

/// Axis-aligned rectangle in normalised coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct NormRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl NormRect {
    pub fn from_corners(a: Pt, b: Pt) -> Self {
        Self {
            x: a.x.min(b.x),
            y: a.y.min(b.y),
            w: (a.x - b.x).abs(),
            h: (a.y - b.y).abs(),
        }
    }

    pub fn turned(self, degrees: u16) -> Self {
        let far = Pt {
            x: self.x + self.w,
            y: self.y + self.h,
        };
        Self::from_corners(
            Pt {
                x: self.x,
                y: self.y,
            }
            .turned(degrees),
            far.turned(degrees),
        )
    }
}

/// Parameter `t ∈ [0, 1]` along `p0 → p1` where it crosses segment `gate`, if it does.
/// Computed in pixel space so the result is independent of frame aspect ratio.
pub fn segment_crossing(p0: Pt, p1: Pt, gate: LineSeg, w: f64, h: f64) -> Option<f64> {
    let [x1, y1] = p0.to_px(w, h);
    let [x2, y2] = p1.to_px(w, h);
    let [x3, y3] = gate.a.to_px(w, h);
    let [x4, y4] = gate.b.to_px(w, h);
    let denom = (x1 - x2) * (y3 - y4) - (y1 - y2) * (x3 - x4);
    if denom.abs() < 1e-12 {
        return None;
    }
    let t = ((x1 - x3) * (y3 - y4) - (y1 - y3) * (x3 - x4)) / denom;
    let u = -((x1 - x2) * (y1 - y3) - (y1 - y2) * (x1 - x3)) / denom;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some(t)
}

/// Unsigned angle at `vertex` between rays to `a` and `b`, in degrees (pixel space).
pub fn angle_at(a: Pt, vertex: Pt, b: Pt, w: f64, h: f64) -> f64 {
    let [vx, vy] = vertex.to_px(w, h);
    let [ax, ay] = a.to_px(w, h);
    let [bx, by] = b.to_px(w, h);
    let (ux, uy, wx, wy) = (ax - vx, ay - vy, bx - vx, by - vy);
    let cross = ux * wy - uy * wx;
    let dot = ux * wx + uy * wy;
    cross.abs().atan2(dot).to_degrees()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_and_angle() {
        let gate = LineSeg::new(Pt::new(0.5, 0.0), Pt::new(0.5, 1.0));
        let t = segment_crossing(Pt::new(0.25, 0.5), Pt::new(0.75, 0.5), gate, 100.0, 100.0);
        assert!((t.expect("crosses") - 0.5).abs() < 1e-9);
        assert!(
            segment_crossing(Pt::new(0.1, 0.5), Pt::new(0.4, 0.5), gate, 100.0, 100.0).is_none()
        );
        let deg = angle_at(
            Pt::new(1.0, 0.5),
            Pt::new(0.5, 0.5),
            Pt::new(0.5, 0.0),
            100.0,
            100.0,
        );
        assert!((deg - 90.0).abs() < 1e-9);
    }
}
