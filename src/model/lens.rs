//! Wide-angle lenses, such as an action camera's, bend everything that is
//! straight. This is where each spot belongs in the picture without that.
//!
//! In a picture through such a lens the distance from the middle grows evenly
//! with the angle, r = f·a, but in one that keeps lines straight as r = f·tan a.
//! Measured on GoPro's own lenses the first is right to a few hundredths. The
//! middle keeps its size, so the straight picture shows less at its edges and
//! has no empty corners.

use serde::{Deserialize, Serialize};

use super::Pt;

/// How much a lens sees from one corner of the picture to the opposite one, in
/// degrees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Lens(u16);

impl Lens {
    pub const NARROWEST: u16 = 60;
    pub const WIDEST: u16 = 165;

    pub fn new(degrees: f64) -> Self {
        let whole = degrees.round() as u16;
        Self(whole.clamp(Self::NARROWEST, Self::WIDEST))
    }

    pub fn degrees(self) -> u16 {
        self.0.clamp(Self::NARROWEST, Self::WIDEST)
    }

    /// The angle from the middle of the picture to a corner.
    fn corner(self) -> f64 {
        f64::from(self.degrees()).to_radians() / 2.0
    }

    /// How much nearer to the middle a spot of the straight picture is in the
    /// bent one. `far` is its distance there, with 1 for the corners.
    pub fn inwards(self, far: f64) -> f64 {
        let r = far * self.corner();
        if r < 1e-6 { 1.0 } else { r.atan() / r }
    }

    /// Where a spot of the bent picture is in the straight one, for a picture
    /// `aspect` times as wide as high. Can be outside.
    pub fn straight(self, p: Pt, aspect: f64) -> Pt {
        // Nothing is seen at a right angle, wherever a mark may be.
        const MOST: f64 = 1.5;
        scaled(p, aspect, |far| {
            let a = (far * self.corner()).min(MOST);
            if a < 1e-6 { 1.0 } else { a.tan() / a }
        })
    }

    /// The other way round.
    pub fn bent(self, p: Pt, aspect: f64) -> Pt {
        scaled(p, aspect, |far| self.inwards(far))
    }
}

/// `p` moved away from the middle by what `by` says for its distance.
fn scaled(p: Pt, aspect: f64, by: impl Fn(f64) -> f64) -> Pt {
    let (x, y) = (f64::from(p.x) - 0.5, f64::from(p.y) - 0.5);
    let by = by((x * aspect).hypot(y) / (0.5 * aspect.hypot(1.0)));
    Pt {
        x: (0.5 + x * by) as f32,
        y: (0.5 + y * by) as f32,
    }
}

/// What became of a video's pictures, for everything marked on them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Moved {
    /// Turned clockwise by so many degrees.
    Turned(u16),
    /// Straightened differently.
    Lens {
        from: Option<Lens>,
        to: Option<Lens>,
        aspect: f64,
    },
}

impl Moved {
    pub fn of(self, p: Pt) -> Pt {
        match self {
            Self::Turned(degrees) => p.turned(degrees),
            Self::Lens { from, to, aspect } => {
                let bent = from.map_or(p, |l| l.bent(p, aspect));
                to.map_or(bent, |l| l.straight(bent, aspect))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: f64 = 16.0 / 9.0;

    #[test]
    fn a_line_in_the_world_is_straight_again() {
        // Three spots on a wall in front of the camera, and how a lens that
        // sees 120 degrees across the corners shows them.
        let lens = Lens::new(120.0);
        let seen = |x: f64, y: f64| {
            let r = x.hypot(y);
            let by = r.atan() / r / 60f64.to_radians() * 0.5 * WIDE.hypot(1.0);
            Pt {
                x: (0.5 + x * by / WIDE) as f32,
                y: (0.5 + y * by) as f32,
            }
        };
        let spots = [-0.9, 0.0, 0.9].map(|x| seen(x, 0.5));
        let bend = |[a, b, c]: [Pt; 3]| b.y - (a.y + c.y) / 2.0;
        assert!(bend(spots) > 0.02, "{spots:?}");
        let straight = spots.map(|p| lens.straight(p, WIDE));
        assert!(bend(straight).abs() < 1e-5, "{straight:?}");
        // The middle stays as big as it was.
        let near = lens.straight(Pt { x: 0.51, y: 0.5 }, WIDE);
        assert!((near.x - 0.51).abs() < 1e-5);
    }

    #[test]
    fn marks_come_back_to_where_they_were() {
        for degrees in [60.0, 123.0, 165.0] {
            let to = Some(Lens::new(degrees));
            let there = Moved::Lens {
                from: None,
                to,
                aspect: WIDE,
            };
            let back = Moved::Lens {
                from: to,
                to: None,
                aspect: WIDE,
            };
            for p in [(0.0, 0.0), (0.5, 0.5), (0.9, 0.2), (0.02, 0.97)] {
                let p = Pt { x: p.0, y: p.1 };
                let q = back.of(there.of(p));
                assert!((p.x - q.x).abs() + (p.y - q.y).abs() < 1e-4, "{p:?} {q:?}");
            }
        }
    }

    #[test]
    fn the_angle_is_kept_within_reason() {
        assert_eq!(Lens::new(5.0).degrees(), 60);
        assert_eq!(Lens::new(400.0).degrees(), 165);
        assert_eq!(Lens(9_000).degrees(), 165, "a changed project file");
    }
}
