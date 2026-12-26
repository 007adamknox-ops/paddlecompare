//! Per-camera spatial setup: everything drawn in image coordinates that stays
//! valid as long as the tripod doesn't move.

use serde::{Deserialize, Serialize};

use super::{Calibration, LineSeg, Moved, NormRect, Pt, Ruler};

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
    /// The boat's length, if the boat itself is the ruler for its speed in every
    /// frame. Distances still come from `calibration`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boat_ruler_m: Option<f64>,
    /// Reference waterline for hull pitch; horizontal if `None`.
    pub horizon: Option<LineSeg>,
    pub water_features: Vec<WaterFeatureOverlay>,
    /// Stationary bank feature used to cancel tripod shake.
    pub stabilize_roi: Option<NormRect>,
}

impl CameraSetup {
    /// What speeds are measured with, for a `w × h` picture.
    pub fn ruler(&self, w: f64, h: f64) -> Option<Ruler> {
        match self.boat_ruler_m {
            Some(length_m) if length_m > 0.0 => Some(Ruler::Boat { length_m, w, h }),
            _ => self.calibration?.mapper(w, h).map(Ruler::Places),
        }
    }

    /// Measures with `calibration` from now on, and not with the boat in every
    /// frame. `None`: with nothing.
    pub fn calibrate(&mut self, calibration: Option<Calibration>) {
        self.calibration = calibration;
        self.boat_ruler_m = None;
    }

    /// The name for a new gate or marker: that of number `n`, or of the next
    /// number that is not taken, as after one before it was deleted.
    pub fn free_name(&self, n: usize, name: impl Fn(usize) -> String) -> String {
        let taken = |name: &String| {
            let mut names = (self.markers.iter().map(TriggerMarker::name))
                .chain(self.gates.iter().map(|g| g.name.as_str()));
            names.any(|n| n == name)
        };
        (n..).map(name).find(|n| !taken(n)).unwrap_or_default()
    }

    /// The name of gate `index`, told from others before it that are called
    /// the same.
    pub fn gate_label(&self, index: usize) -> String {
        let name = &self.gates[index].name;
        let before = self.gates[..index].iter().filter(|g| g.name == *name);
        match before.count() {
            0 => name.clone(),
            n => format!("{name} ({})", n + 1),
        }
    }

    /// Start first, finish last; splits keep their drawing order.
    pub fn sort_gates(&mut self) {
        self.gates.sort_by_key(|g| g.kind.order());
    }

    /// The same setup after what became of the pictures it is on.
    pub fn moved(mut self, by: Moved) -> Self {
        for m in &mut self.markers {
            match m {
                TriggerMarker::Point { at, .. } => *at = by.of(*at),
                TriggerMarker::Line { line, .. } => *line = line.moved(by),
            }
        }
        for g in &mut self.gates {
            g.line = g.line.moved(by);
        }
        self.calibration = self.calibration.map(|c| match c {
            Calibration::TwoPoint { a, b, meters } => Calibration::TwoPoint {
                a: by.of(a),
                b: by.of(b),
                meters,
            },
            Calibration::Plane {
                quad,
                width_m,
                length_m,
            } => Calibration::Plane {
                quad: quad.map(|p| by.of(p)),
                width_m,
                length_m,
            },
        });
        self.horizon = self.horizon.map(|l| l.moved(by));
        for p in self.water_features.iter_mut().flat_map(|f| &mut f.points) {
            *p = by.of(*p);
        }
        self.stabilize_roi = self.stabilize_roi.map(|r| r.moved(by));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_boat_as_ruler_is_saved_only_when_it_is_used() {
        let scale = Calibration::TwoPoint {
            a: Pt::new(0.1, 0.5),
            b: Pt::new(0.2, 0.5),
            meters: 3.5,
        };
        let mut setup = CameraSetup::default();
        setup.calibrate(Some(scale));
        let json = serde_json::to_string(&setup).expect("json");
        assert!(!json.contains("boat_ruler_m"));
        assert!(matches!(setup.ruler(100.0, 100.0), Some(Ruler::Places(_))));

        // Versions that do not know it still find the scale of one frame.
        setup.boat_ruler_m = Some(3.5);
        let json = serde_json::to_string(&setup).expect("json");
        assert!(json.contains("\"calibration\":{\"kind\":\"two_point\""));
        let back: CameraSetup = serde_json::from_str(&json).expect("setup");
        assert_eq!(back, setup);
        assert!(matches!(back.ruler(100.0, 100.0), Some(Ruler::Boat { .. })));

        // Any other calibration takes its place.
        setup.calibrate(Some(scale));
        assert_eq!(setup.boat_ruler_m, None);
        setup.boat_ruler_m = Some(3.5);
        setup.calibrate(None);
        assert!(setup.ruler(100.0, 100.0).is_none());
    }
}
