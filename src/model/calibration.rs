//! Image → water-plane (metres) mapping used for real-world speed.

use serde::{Deserialize, Serialize};

use super::Pt;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Calibration {
    /// Two markers a known distance apart. Isotropic scale: only accurate when the
    /// water plane is roughly perpendicular to the camera axis.
    TwoPoint { a: Pt, b: Pt, meters: f64 },
    /// Four image points of a rectangle on the water — near-left, near-right,
    /// far-right, far-left — that is `width_m` across and `length_m` long.
    /// Corrects for perspective with a homography.
    Plane {
        quad: [Pt; 4],
        width_m: f64,
        length_m: f64,
    },
}

/// Precomputed mapping from frame pixels to metres.
#[derive(Debug, Clone, Copy)]
pub enum WorldMapper {
    Scale { meters_per_px: f64, w: f64, h: f64 },
    Homography { m: [f64; 9], w: f64, h: f64 },
}

impl WorldMapper {
    pub fn to_world(self, p: Pt) -> [f64; 2] {
        match self {
            Self::Scale {
                meters_per_px,
                w,
                h,
            } => {
                let [x, y] = p.to_px(w, h);
                [x * meters_per_px, y * meters_per_px]
            }
            Self::Homography { m, w, h } => {
                let [x, y] = p.to_px(w, h);
                // Projective transform: [X Y W]ᵀ = H·[x y 1]ᵀ, world = (X/W, Y/W).
                let wz = m[6] * x + m[7] * y + m[8];
                [
                    (m[0] * x + m[1] * y + m[2]) / wz,
                    (m[3] * x + m[4] * y + m[5]) / wz,
                ]
            }
        }
    }
}

impl Calibration {
    /// `w × h` is the source frame size in pixels.
    pub fn mapper(&self, w: f64, h: f64) -> Option<WorldMapper> {
        match *self {
            Self::TwoPoint { a, b, meters } => {
                let [ax, ay] = a.to_px(w, h);
                let [bx, by] = b.to_px(w, h);
                let px = (bx - ax).hypot(by - ay);
                (px > 1.0 && meters > 0.0).then_some(WorldMapper::Scale {
                    meters_per_px: meters / px,
                    w,
                    h,
                })
            }
            Self::Plane {
                quad,
                width_m,
                length_m,
            } => {
                if width_m <= 0.0 || length_m <= 0.0 {
                    return None;
                }
                let src = quad.map(|p| p.to_px(w, h));
                let dst = [
                    [0.0, 0.0],
                    [width_m, 0.0],
                    [width_m, length_m],
                    [0.0, length_m],
                ];
                homography(&src, &dst).map(|m| WorldMapper::Homography { m, w, h })
            }
        }
    }

    pub fn describe(&self, w: f64, h: f64) -> String {
        match (self, self.mapper(w, h)) {
            (Self::TwoPoint { meters, .. }, Some(WorldMapper::Scale { meters_per_px, .. })) => {
                format!("2-point: {meters:.2} m · {:.1} px/m", 1.0 / meters_per_px)
            }
            (
                Self::Plane {
                    width_m, length_m, ..
                },
                Some(_),
            ) => {
                format!("Water plane {width_m:.1} × {length_m:.1} m (perspective)")
            }
            _ => "Calibration invalid".into(),
        }
    }
}

/// What turns the track of a boat into its speed.
#[derive(Debug, Clone, Copy)]
pub enum Ruler {
    /// How far apart two places on the picture are.
    Places(WorldMapper),
    /// The boat itself, in every frame of a `w × h` picture.
    Boat { length_m: f64, w: f64, h: f64 },
}

impl Ruler {
    /// Speed in metres per second of a boat whose `(bow, stern)` went from one
    /// place to the other in `dt` seconds. `None` if the boat is only a dot.
    pub fn speed(&self, from: (Pt, Pt), to: (Pt, Pt), dt: f64) -> Option<f64> {
        let apart = |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]).hypot(b[1] - a[1]);
        match *self {
            Self::Places(mapper) => {
                let centre = |(bow, stern): (Pt, Pt)| mapper.to_world(bow.midpoint(stern));
                Some(apart(centre(from), centre(to)) / dt)
            }
            // The nearer end moves faster on the picture than the other one.
            // For a boat that goes where it points, the geometric mean of the
            // two over the length is right from any side, near or far: what
            // `dx₁·dx₂ / (x₁ − x₂)²` is does not depend on the perspective.
            Self::Boat { length_m, w, h } => {
                let px = |p: Pt| p.to_px(w, h);
                let length = |(bow, stern): (Pt, Pt)| apart(px(bow), px(stern));
                let mean = (length(from) * length(to)).sqrt();
                let bow = apart(px(from.0), px(to.0));
                let stern = apart(px(from.1), px(to.1));
                (mean > 2.0).then(|| length_m * (bow * stern).sqrt() / mean / dt)
            }
        }
    }
}

/// Solves the 3×3 homography (h₃₃ = 1) mapping four `src` points onto `dst`
/// by direct linear transform: two equations per correspondence, 8 unknowns.
fn homography(src: &[[f64; 2]; 4], dst: &[[f64; 2]; 4]) -> Option<[f64; 9]> {
    let mut a = [[0.0f64; 9]; 8];
    for i in 0..4 {
        let ([x, y], [u, v]) = (src[i], dst[i]);
        a[2 * i] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
        a[2 * i + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
    }
    // Gaussian elimination with partial pivoting on the augmented 8×9 matrix.
    for col in 0..8 {
        let pivot = (col..8).max_by(|&r1, &r2| a[r1][col].abs().total_cmp(&a[r2][col].abs()))?;
        if a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        for row in 0..8 {
            if row != col {
                let pivot_row = a[col];
                let f = a[row][col] / pivot_row[col];
                for (x, p) in a[row][col..].iter_mut().zip(&pivot_row[col..]) {
                    *x -= f * p;
                }
            }
        }
    }
    let mut m = [0.0; 9];
    for i in 0..8 {
        m[i] = a[i][8] / a[i][i];
    }
    m[8] = 1.0;
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plane_maps_corners() {
        // A trapezoid as seen in perspective: wide near edge, narrow far edge.
        let quad = [
            Pt::new(0.1, 0.9),
            Pt::new(0.9, 0.9),
            Pt::new(0.7, 0.3),
            Pt::new(0.3, 0.3),
        ];
        let cal = Calibration::Plane {
            quad,
            width_m: 10.0,
            length_m: 40.0,
        };
        let m = cal.mapper(1920.0, 1080.0).expect("valid");
        let far_right = m.to_world(quad[2]);
        assert!((far_right[0] - 10.0).abs() < 1e-6 && (far_right[1] - 40.0).abs() < 1e-6);
    }

    #[test]
    fn two_point_scale() {
        let cal = Calibration::TwoPoint {
            a: Pt::new(0.0, 0.5),
            b: Pt::new(0.5, 0.5),
            meters: 20.0,
        };
        let m = cal.mapper(1000.0, 500.0).expect("valid");
        let [x, _] = m.to_world(Pt::new(0.25, 0.5));
        assert!((x - 10.0).abs() < 1e-9);
    }
}
