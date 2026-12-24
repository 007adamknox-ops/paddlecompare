//! Per-camera spatial setup: everything drawn in image coordinates that stays
//! valid as long as the tripod doesn't move.

use serde::{Deserialize, Serialize};

use super::{Calibration, LineSeg, NormRect, Pt};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateKind {
    #[default]
    Start,
    Split,
    Finish,
}

impl GateKind {
    pub const ALL: [GateKind; 3] = [Self::Start, Self::Split, Self::Finish];

    fn order(self) -> u8 {
        match self {
            Self::Start => 0,
            Self::Split => 1,
            Self::Finish => 2,
        }
    }
}

/// One of the ordered split-timing gates (start → splits → finish). Crossing
/// frames are stored per clip, keyed by `id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggerGate {
    pub id: u64,
    pub name: String,
    pub kind: GateKind,
    pub line: LineSeg,
    /// Course distance from the previous gate in metres (ignored for the start
    /// gate). Lets split times be turned into segment speeds without a camera
    /// calibration.
    #[serde(default)]
    pub distance_m: Option<f64>,
}

/// A spatial alignment marker on the water, used to lock each boat's bow
/// crossing (and optionally the clip's sync frame) to the same physical spot.
/// Split-timing gates are the third kind of trigger and live, ordered, in
/// [`CameraSetup::gates`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TriggerMarker {
    /// A single reference point: a buoy tip, rock edge or gate pole base.
    Point { id: u64, name: String, at: Pt },
    /// A single straight start / reference line across the water.
    Line {
        id: u64,
        name: String,
        line: LineSeg,
    },
}

impl TriggerMarker {
    pub fn id(&self) -> u64 {
        match self {
            Self::Point { id, .. } | Self::Line { id, .. } => *id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Point { name, .. } | Self::Line { name, .. } => name,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaterFeatureKind {
    #[default]
    MainCurrentTongue,
    EddyBoilHole,
    WaveTrain,
    IdealApex,
}

impl WaterFeatureKind {
    pub const ALL: [WaterFeatureKind; 4] = [
        Self::MainCurrentTongue,
        Self::EddyBoilHole,
        Self::WaveTrain,
        Self::IdealApex,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::MainCurrentTongue => "Main current tongue",
            Self::EddyBoilHole => "Eddy / boil / hole",
            Self::WaveTrain => "Wave train",
            Self::IdealApex => "Ideal racing apex",
        }
    }

    pub fn from_index(i: i32) -> Self {
        usize::try_from(i)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WaterFeatureOverlay {
    pub kind: WaterFeatureKind,
    pub points: Vec<Pt>,
    /// Closed polygons are zones (eddies, holes); open polylines are lines (tongues, apexes).
    pub closed: bool,
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraSetup {
    /// Point and line alignment markers, in drawing order.
    pub markers: Vec<TriggerMarker>,
    /// Ordered start → splits → finish (see [`CameraSetup::sort_gates`]).
    pub gates: Vec<TriggerGate>,
    pub calibration: Option<Calibration>,
    /// Reference waterline for hull pitch; horizontal if `None`.
    pub horizon: Option<LineSeg>,
    pub water_features: Vec<WaterFeatureOverlay>,
    /// Stationary bank feature used to cancel tripod shake.
    pub stabilize_roi: Option<NormRect>,
}

impl CameraSetup {
    /// Start first, finish last; splits keep their drawing order.
    pub fn sort_gates(&mut self) {
        self.gates.sort_by_key(|g| g.kind.order());
    }

    /// The same setup on the picture turned clockwise by `degrees`.
    pub fn turned(mut self, degrees: u16) -> Self {
        for m in &mut self.markers {
            match m {
                TriggerMarker::Point { at, .. } => *at = at.turned(degrees),
                TriggerMarker::Line { line, .. } => *line = line.turned(degrees),
            }
        }
        for g in &mut self.gates {
            g.line = g.line.turned(degrees);
        }
        self.calibration = self.calibration.map(|c| match c {
            Calibration::TwoPoint { a, b, meters } => Calibration::TwoPoint {
                a: a.turned(degrees),
                b: b.turned(degrees),
                meters,
            },
            Calibration::Plane {
                quad,
                width_m,
                length_m,
            } => Calibration::Plane {
                quad: quad.map(|p| p.turned(degrees)),
                width_m,
                length_m,
            },
        });
        self.horizon = self.horizon.map(|l| l.turned(degrees));
        for p in self.water_features.iter_mut().flat_map(|f| &mut f.points) {
            *p = p.turned(degrees);
        }
        self.stabilize_roi = self.stabilize_roi.map(|r| r.turned(degrees));
        self
    }

    /// Ids of every trigger (markers and gates); crossing frames share one map per clip.
    pub fn trigger_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.markers
            .iter()
            .map(TriggerMarker::id)
            .chain(self.gates.iter().map(|g| g.id))
    }

    pub fn start_gate(&self) -> Option<&TriggerGate> {
        self.gates.iter().find(|g| g.kind == GateKind::Start)
    }

    pub fn finish_gate(&self) -> Option<&TriggerGate> {
        self.gates.iter().rev().find(|g| g.kind == GateKind::Finish)
    }

    pub fn horizon_deg(&self, w: f64, h: f64) -> f64 {
        self.horizon.map_or(0.0, |l| {
            let a = l.angle_deg(w, h);
            // Fold into (-90, 90] so drawing direction doesn't matter.
            if a > 90.0 {
                a - 180.0
            } else if a <= -90.0 {
                a + 180.0
            } else {
                a
            }
        })
    }
}
