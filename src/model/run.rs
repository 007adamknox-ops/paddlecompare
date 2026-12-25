//! Structured run metadata for slalom / wildwater analysis.

use serde::{Deserialize, Serialize};

use super::OfficialResult;

macro_rules! labelled_enum {
    ($name:ident { $($variant:ident => $label:expr),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            #[default]
            $($variant),+
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];
            pub fn label(self) -> &'static str {
                match self { $($name::$variant => $label),+ }
            }
            pub fn index(self) -> i32 {
                Self::ALL.iter().position(|v| *v == self).unwrap_or(0) as i32
            }
            pub fn from_index(i: i32) -> Self {
                usize::try_from(i).ok().and_then(|i| Self::ALL.get(i).copied()).unwrap_or_default()
            }
            pub fn labels() -> Vec<&'static str> {
                Self::ALL.iter().map(|v| v.label()).collect()
            }
        }
    };
}

labelled_enum!(Discipline {
    Slalom => "Slalom",
    WildwaterSprint => "Wildwater Sprint",
    WildwaterClassic => "Wildwater Classic",
});

labelled_enum!(BoatClass {
    K1 => "K1",
    C1 => "C1",
    KayakCross => "Kayak Cross",
    Other => "Other",
});

labelled_enum!(PenaltyStatus {
    Clean => "Clean",
    Touch => "+2s",
    Miss => "+50s",
});

impl BoatClass {
    /// Typical hull length in metres (ICF minimums for racing boats), used
    /// when the boat itself is the ruler for speed calibration.
    pub fn nominal_length_m(self, discipline: Discipline) -> f64 {
        match (discipline, self) {
            (Discipline::WildwaterSprint | Discipline::WildwaterClassic, Self::K1) => 4.5,
            (Discipline::WildwaterSprint | Discipline::WildwaterClassic, Self::C1) => 4.3,
            (_, Self::KayakCross) => 3.5,
            _ => 3.5,
        }
    }
}

impl PenaltyStatus {
    pub fn seconds(self) -> f64 {
        match self {
            Self::Clean => 0.0,
            Self::Touch => 2.0,
            Self::Miss => 50.0,
        }
    }
}

/// A judged slalom penalty on one numbered course gate: 2 s for a touch,
/// 50 s for a miss.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatePenalty {
    pub gate: u32,
    pub seconds: u32,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RunMetadata {
    pub paddler_name: String,
    pub discipline: Discipline,
    pub boat_class: BoatClass,
    /// Whole-run penalty, used only when no per-gate penalties are recorded
    /// (projects from before per-gate judging).
    pub penalty_status: PenaltyStatus,
    /// Per-gate penalties, sorted by gate number.
    pub gate_penalties: Vec<GatePenalty>,
    pub notes: String,
    /// The time the race gave this run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub official: Option<OfficialResult>,
}

impl RunMetadata {
    /// Total penalty seconds for the run.
    pub fn penalty_seconds(&self) -> f64 {
        if self.gate_penalties.is_empty() {
            self.penalty_status.seconds()
        } else {
            self.gate_penalties
                .iter()
                .map(|p| f64::from(p.seconds))
                .sum()
        }
    }

    /// Records a penalty on `gate`, replacing any earlier call on that gate.
    pub fn set_gate_penalty(&mut self, gate: u32, seconds: u32) {
        self.gate_penalties.retain(|p| p.gate != gate);
        self.gate_penalties.push(GatePenalty { gate, seconds });
        self.gate_penalties.sort_by_key(|p| p.gate);
    }

    /// Short summary such as "G3 +2 · G7 +50 = 52 s", or the legacy label.
    pub fn penalty_label(&self) -> String {
        if self.gate_penalties.is_empty() {
            return self.penalty_status.label().to_owned();
        }
        let list: Vec<String> = self
            .gate_penalties
            .iter()
            .map(|p| format!("G{} +{}", p.gate, p.seconds))
            .collect();
        format!("{} = {} s", list.join(" · "), self.penalty_seconds())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_penalties_override_legacy_status() {
        let mut run = RunMetadata {
            penalty_status: PenaltyStatus::Touch,
            ..Default::default()
        };
        assert_eq!(run.penalty_seconds(), 2.0);
        run.set_gate_penalty(7, 50);
        run.set_gate_penalty(3, 2);
        run.set_gate_penalty(7, 2);
        assert_eq!(run.penalty_seconds(), 4.0);
        assert_eq!(run.penalty_label(), "G3 +2 · G7 +2 = 4 s");
    }
}
