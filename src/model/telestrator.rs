//! Coaching annotations drawn on the comparison canvas.

use serde::{Deserialize, Serialize};

use super::{ClipId, Moved, Pt, angle_at};

/// A telestrator shape plus where it belongs. Coordinates are normalised to
/// one clip's frame, so the same drawing lands in the same spot of every tile
/// when the comparison switches to side by side, top / bottom or grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    #[serde(flatten)]
    pub shape: TelestratorShape,
    /// The clip whose tile it was drawn on, or `None` if it was drawn over the
    /// stacked overlay (and so belongs to every clip).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<ClipId>,
}

impl Annotation {
    /// Whether this drawing shows in the tile of `clip`. Shared drawings
    /// show everywhere; with `mirror` on, every drawing shows in every tile.
    pub fn shows_on(&self, clip: ClipId, mirror: bool) -> bool {
        mirror || self.clip.is_none_or(|c| c == clip)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TelestratorShape {
    /// Plain straight line (e.g. an ideal line or a paddle shaft).
    Line {
        from: Pt,
        to: Pt,
        color: [u8; 3],
    },
    /// Single dot marking a spot (catch point, gate pole, boil).
    Point {
        at: Pt,
        color: [u8; 3],
    },
    Arrow {
        from: Pt,
        to: Pt,
        color: [u8; 3],
    },
    Freehand {
        points: Vec<Pt>,
        color: [u8; 3],
    },
    Circle {
        center: Pt,
        edge: Pt,
        color: [u8; 3],
    },
    /// Three-point angle protractor; the measured angle is at `vertex`.
    #[serde(alias = "protractor")]
    AngleProtractor {
        a: Pt,
        vertex: Pt,
        b: Pt,
        color: [u8; 3],
    },
    /// A bent arrow, a part of a circle: from its start to its end, as far
    /// from the straight line between them as `via` is.
    Arc {
        from: Pt,
        to: Pt,
        via: Pt,
        color: [u8; 3],
        /// How much of it is drawn, `0..=1`.
        #[serde(skip, default = "all_of_it")]
        done: f32,
    },
    /// A typed note pinned to a spot.
    Text {
        at: Pt,
        text: String,
        color: [u8; 3],
    },
    /// Distance between two points, in metres when the camera spot has a
    /// speed calibration (worked out when drawn).
    Measure {
        from: Pt,
        to: Pt,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meters: Option<f64>,
        color: [u8; 3],
    },
}

fn all_of_it() -> f32 {
    1.0
}

impl TelestratorShape {
    pub fn color(&self) -> [u8; 3] {
        match self {
            Self::Line { color, .. }
            | Self::Point { color, .. }
            | Self::Arrow { color, .. }
            | Self::Freehand { color, .. }
            | Self::Circle { color, .. }
            | Self::AngleProtractor { color, .. }
            | Self::Arc { color, .. }
            | Self::Text { color, .. }
            | Self::Measure { color, .. } => *color,
        }
    }

    /// Goes on with it to `to`, where the pointer was dragged. `false` if it is
    /// not drawn that way.
    pub fn drag_to(&mut self, to: Pt) -> bool {
        match self {
            Self::Freehand { points, .. } => {
                // Decimate: skip points closer than ~0.3 % of the frame.
                let last = points.last();
                if last.is_none_or(|l| (l.x - to.x).abs() + (l.y - to.y).abs() > 0.003) {
                    points.push(to);
                }
            }
            Self::Line { to: end, .. }
            | Self::Arrow { to: end, .. }
            | Self::Measure { to: end, .. }
            | Self::Circle { edge: end, .. } => *end = to,
            Self::Point { .. }
            | Self::AngleProtractor { .. }
            | Self::Arc { .. }
            | Self::Text { .. } => return false,
        }
        true
    }

    /// Whether there is nothing to see of it: the pointer was not dragged.
    pub fn is_trivial(&self) -> bool {
        match self {
            Self::Freehand { points, .. } => points.len() < 2,
            Self::Line { from, to, .. }
            | Self::Arrow { from, to, .. }
            | Self::Arc { from, to, .. }
            | Self::Measure { from, to, .. } => from == to,
            Self::Circle { center, edge, .. } => center == edge,
            Self::Text { text, .. } => text.is_empty(),
            Self::Point { .. } | Self::AngleProtractor { .. } => false,
        }
    }

    /// How long a hand takes to draw it, in seconds.
    pub fn pen_seconds(&self) -> f64 {
        match self {
            Self::Point { .. } | Self::Text { .. } => 0.3,
            Self::AngleProtractor { .. } | Self::Arc { .. } => 1.0,
            Self::Freehand { points, .. } => {
                let steps = points.windows(2);
                let far = steps.map(|p| f64::from((p[1].x - p[0].x).hypot(p[1].y - p[0].y)));
                (far.sum::<f64>() * 2.0).clamp(0.5, 2.5)
            }
            _ => 0.7,
        }
    }

    /// Every point of it goes where `to` says; `None` if one has no place.
    pub fn mapped(&self, to: impl Fn(Pt) -> Option<Pt>) -> Option<Self> {
        let mut moved = self.clone();
        let mut lost = false;
        moved.each_point(|p| match to(*p) {
            Some(q) => *p = q,
            None => lost = true,
        });
        (!lost).then_some(moved)
    }

    /// The drawing while it is being drawn: `done` of the way from its first
    /// point (0) to all of it (1).
    pub fn part(&self, done: f64) -> Self {
        if done >= 1.0 {
            return self.clone();
        }
        let done = done.max(0.0) as f32;
        let along = |a: Pt, b: Pt, t: f32| Pt::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
        let mut part = self.clone();
        match &mut part {
            Self::Line { from, to, .. } | Self::Arrow { from, to, .. } => {
                *to = along(*from, *to, done);
            }
            // Its length is not known yet.
            Self::Measure {
                from, to, meters, ..
            } => (*to, *meters) = (along(*from, *to, done), None),
            Self::Circle { center, edge, .. } => *edge = along(*center, *edge, done),
            Self::Freehand { points, .. } => {
                let n = (points.len() as f32 * done).ceil() as usize;
                points.truncate(n.max(1));
            }
            // One arm, then the other.
            Self::AngleProtractor {
                a,
                vertex,
                b,
                color,
            } => {
                let points = if done < 0.5 {
                    vec![*a, along(*a, *vertex, done * 2.0)]
                } else {
                    vec![*a, *vertex, along(*vertex, *b, done * 2.0 - 1.0)]
                };
                return Self::Freehand {
                    points,
                    color: *color,
                };
            }
            Self::Arc { done: d, .. } => *d = done,
            Self::Point { .. } | Self::Text { .. } => {}
        }
        part
    }

    /// Moves the drawing with the picture it is on.
    pub fn move_with(&mut self, by: Moved) {
        self.each_point(|p| *p = by.of(*p));
    }

    fn each_point(&mut self, mut change: impl FnMut(&mut Pt)) {
        match self {
            Self::Line { from, to, .. }
            | Self::Arrow { from, to, .. }
            | Self::Measure { from, to, .. } => {
                change(from);
                change(to);
            }
            Self::Arc { from, to, via, .. } => {
                change(from);
                change(to);
                change(via);
            }
            Self::Point { at, .. } | Self::Text { at, .. } => change(at),
            Self::Freehand { points, .. } => points.iter_mut().for_each(change),
            Self::Circle { center, edge, .. } => {
                change(center);
                change(edge);
            }
            Self::AngleProtractor { a, vertex, b, .. } => {
                change(a);
                change(vertex);
                change(b);
            }
        }
    }

    pub fn angle_deg(&self, w: f64, h: f64) -> Option<f64> {
        match *self {
            Self::AngleProtractor { a, vertex, b, .. } => Some(angle_at(a, vertex, b, w, h)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_shapes_load_as_shared_annotations() {
        let json = r#"{"kind":"point","at":{"x":0.5,"y":0.5},"color":[1,2,3]}"#;
        let a: Annotation = serde_json::from_str(json).expect("annotation");
        assert_eq!(a.clip, None);
        let tied = Annotation {
            clip: Some(ClipId(4)),
            ..a
        };
        let back: Annotation =
            serde_json::from_str(&serde_json::to_string(&tied).expect("ser")).expect("de");
        assert_eq!(back, tied);
        assert!(
            tied.shows_on(ClipId(4), false)
                && !tied.shows_on(ClipId(5), false)
                && tied.shows_on(ClipId(5), true)
        );
    }

    #[test]
    fn drawings_grow_from_their_first_point() {
        let (a, b, c) = (Pt::new(0.2, 0.2), Pt::new(0.6, 0.4), Pt::new(0.6, 0.8));
        let color = [1, 2, 3];
        let line = TelestratorShape::Line {
            from: a,
            to: b,
            color,
        };
        let TelestratorShape::Line { from, to, .. } = line.part(0.5) else {
            panic!("a line")
        };
        assert!(from == a && (to.x - 0.4).abs() < 1e-6 && (to.y - 0.3).abs() < 1e-6);
        assert_eq!(line.part(1.0), line);
        let pen = TelestratorShape::Freehand {
            points: vec![a, b, c, a],
            color,
        };
        for (done, n) in [(0.0, 1), (0.3, 2), (0.75, 3), (1.0, 4)] {
            let TelestratorShape::Freehand { points, .. } = pen.part(done) else {
                panic!("a pen stroke")
            };
            assert_eq!(points.len(), n, "{done}");
        }
        let angle = TelestratorShape::AngleProtractor {
            a,
            vertex: b,
            b: c,
            color,
        };
        assert!(matches!(
            angle.part(0.75),
            TelestratorShape::Freehand { points, .. } if points[..2] == [a, b] && points.len() == 3
        ));
    }

    #[test]
    fn an_arc_is_kept_whole() {
        let arc = TelestratorShape::Arc {
            from: Pt::new(0.2, 0.5),
            to: Pt::new(0.8, 0.5),
            via: Pt::new(0.5, 0.2),
            color: [1, 2, 3],
            done: 1.0,
        };
        let half = arc.part(0.5);
        assert!(matches!(half, TelestratorShape::Arc { done: 0.5, .. }));
        assert_eq!(arc.part(1.0), arc);
        let text = serde_json::to_string(&half).expect("write");
        assert!(text.contains(r#""kind":"arc""#) && !text.contains("done"));
        assert_eq!(
            serde_json::from_str::<TelestratorShape>(&text).expect("read"),
            arc
        );
        assert!(!arc.is_trivial() && !arc.clone().drag_to(Pt::new(0.1, 0.1)));
    }

    #[test]
    fn v2_protractor_still_loads() {
        let json = r#"{"kind":"protractor","a":{"x":0.1,"y":0.5},"vertex":{"x":0.5,"y":0.5},"b":{"x":0.5,"y":0.1},"color":[1,2,3]}"#;
        let shape: TelestratorShape = serde_json::from_str(json).expect("alias");
        assert!(matches!(shape, TelestratorShape::AngleProtractor { .. }));
        let back = serde_json::to_string(&shape).expect("serialize");
        assert!(back.contains("\"angle_protractor\""));
    }
}
