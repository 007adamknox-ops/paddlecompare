//! Coaching annotations drawn on the comparison canvas.

use serde::{Deserialize, Serialize};

use super::{ClipId, Pt, angle_at};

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

impl TelestratorShape {
    pub fn color(&self) -> [u8; 3] {
        match self {
            Self::Line { color, .. }
            | Self::Point { color, .. }
            | Self::Arrow { color, .. }
            | Self::Freehand { color, .. }
            | Self::Circle { color, .. }
            | Self::AngleProtractor { color, .. }
            | Self::Text { color, .. }
            | Self::Measure { color, .. } => *color,
        }
    }

    /// The drawing while it is being drawn: `done` of the way from its first
    /// point (0) to all of it (1).
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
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
            Self::Point { .. } | Self::Text { .. } => {}
        }
        part
    }

    /// Moves the drawing with a picture turned clockwise by `degrees`.
    pub fn turn(&mut self, degrees: u16) {
        let turn = |p: &mut Pt| *p = p.turned(degrees);
        match self {
            Self::Line { from, to, .. }
            | Self::Arrow { from, to, .. }
            | Self::Measure { from, to, .. } => {
                turn(from);
                turn(to);
            }
            Self::Point { at, .. } | Self::Text { at, .. } => turn(at),
            Self::Freehand { points, .. } => points.iter_mut().for_each(turn),
            Self::Circle { center, edge, .. } => {
                turn(center);
                turn(edge);
            }
            Self::AngleProtractor { a, vertex, b, .. } => {
                turn(a);
                turn(vertex);
                turn(b);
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
    fn v2_protractor_still_loads() {
        let json = r#"{"kind":"protractor","a":{"x":0.1,"y":0.5},"vertex":{"x":0.5,"y":0.5},"b":{"x":0.5,"y":0.1},"color":[1,2,3]}"#;
        let shape: TelestratorShape = serde_json::from_str(json).expect("alias");
        assert!(matches!(shape, TelestratorShape::AngleProtractor { .. }));
        let back = serde_json::to_string(&shape).expect("serialize");
        assert!(back.contains("\"angle_protractor\""));
    }
}
