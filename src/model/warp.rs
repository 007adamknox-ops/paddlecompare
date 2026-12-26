//! How one picture lies over another when the camera stood in one place but
//! turned, tilted or zoomed in between.

use super::Pt;

/// Takes points of one picture to where the same thing is in another, both in
/// normalised coordinates. (A plane homography, row by row.)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Warp([f64; 9]);

impl Default for Warp {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Warp {
    pub const IDENTITY: Self = Self([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);

    pub fn new(m: [f64; 9]) -> Self {
        // Kept near 1, so that long chains neither vanish nor overflow.
        let size = m.iter().map(|v| v * v).sum::<f64>().sqrt();
        let size = if size > 0.0 && size.is_finite() {
            size / 3f64.sqrt()
        } else {
            1.0
        };
        Self(m.map(|v| v / size))
    }

    /// Where `(x, y)` is in the other picture; `None` if the other camera
    /// looked the other way.
    pub fn at(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let m = &self.0;
        let w = m[6] * x + m[7] * y + m[8];
        (w > 1e-6).then(|| {
            (
                (m[0] * x + m[1] * y + m[2]) / w,
                (m[3] * x + m[4] * y + m[5]) / w,
            )
        })
    }

    pub fn pt(&self, p: Pt) -> Option<Pt> {
        let (x, y) = self.at(p.x.into(), p.y.into())?;
        Some(Pt {
            x: x as f32,
            y: y as f32,
        })
    }

    /// This one first, `next` after it.
    pub fn then(&self, next: &Self) -> Self {
        let (a, b) = (&next.0, &self.0);
        Self::new(std::array::from_fn(|i| {
            (0..3).map(|k| a[i / 3 * 3 + k] * b[k * 3 + i % 3]).sum()
        }))
    }

    /// The way back.
    pub fn inverse(&self) -> Option<Self> {
        let m = &self.0;
        let minor = |r: usize, c: usize| {
            let (r0, r1) = ((r + 1) % 3 * 3, (r + 2) % 3 * 3);
            let (c0, c1) = ((c + 1) % 3, (c + 2) % 3);
            m[r0 + c0] * m[r1 + c1] - m[r0 + c1] * m[r1 + c0]
        };
        let det = (0..3).map(|c| m[c] * minor(0, c)).sum::<f64>();
        // The sign is kept: points in front of one camera stay in front.
        (det.abs() > 1e-12).then(|| Self::new(std::array::from_fn(|i| minor(i % 3, i / 3) / det)))
    }

    /// From coordinates in picture widths, both ways, to normalised ones.
    pub fn normalised(&self, tall: (f64, f64)) -> Self {
        let mut m = self.0;
        for r in 0..3 {
            m[r * 3 + 1] *= tall.0;
        }
        for v in &mut m[3..6] {
            *v /= tall.1;
        }
        Self::new(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Option<(f64, f64)>, b: (f64, f64)) {
        let a = a.expect("in front");
        assert!((a.0 - b.0).hypot(a.1 - b.1) < 1e-6, "{a:?} {b:?}");
    }

    fn turned() -> Warp {
        Warp::new([1.2, 0.05, -0.1, -0.03, 1.15, 0.04, 0.12, -0.06, 1.0])
    }

    #[test]
    fn there_and_back_is_where_it_was() {
        let w = turned();
        let back = w.inverse().expect("inverse");
        let (x, y) = w.at(0.3, 0.8).expect("in front");
        close(back.at(x, y), (0.3, 0.8));
        close(w.then(&back).at(0.7, 0.1), (0.7, 0.1));
    }

    #[test]
    fn one_after_the_other_is_the_same_as_both() {
        let (a, b) = (
            turned(),
            Warp::new([0.9, 0.0, 0.2, 0.1, 1.0, 0.0, 0.0, 0.1, 1.0]),
        );
        let (x, y) = a.at(0.4, 0.6).expect("in front");
        close(a.then(&b).at(0.4, 0.6), b.at(x, y).expect("in front"));
    }

    #[test]
    fn what_is_behind_the_camera_is_nowhere() {
        let w = Warp::new([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, -2.0, 0.0, 1.0]);
        assert!(w.at(0.2, 0.5).is_some());
        assert_eq!(w.at(0.9, 0.5), None);
    }
}
