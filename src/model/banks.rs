//! Fixed things the user clicked in two videos, to lay one over the other.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use super::{Project, Pt, SourceId};

/// The same rocks, trees or gate poles in one frame of each of two videos.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClickedBanks {
    pub a: SourceId,
    pub b: SourceId,
    pub frame_a: u64,
    pub frame_b: u64,
    /// Where each thing is in the first and in the second.
    pub points: Vec<(Pt, Pt)>,
}

impl ClickedBanks {
    /// So many things are needed at least: two would fit whatever was clicked.
    pub const FEWEST: usize = 3;

    fn turned_round(&self) -> Self {
        Self {
            a: self.b,
            b: self.a,
            frame_a: self.frame_b,
            frame_b: self.frame_a,
            points: self.points.iter().map(|&(p, q)| (q, p)).collect(),
        }
    }
}

/// A part of a video.
type Part = (SourceId, RangeInclusive<u64>);

impl Project {
    /// What was clicked in these parts of two videos, those of the first one
    /// first.
    pub fn clicked_banks(&self, a: Part, b: Part) -> Vec<ClickedBanks> {
        let is_in = |c: &ClickedBanks| {
            (c.a, c.b) == (a.0, b.0) && a.1.contains(&c.frame_a) && b.1.contains(&c.frame_b)
        };
        self.clicked_banks
            .iter()
            .flat_map(|c| [c.clone(), c.turned_round()])
            .filter(is_in)
            .collect()
    }

    /// Forgets what was clicked in these parts of two videos. Returns whether
    /// there was anything.
    pub fn forget_clicked_banks(&mut self, a: Part, b: Part) -> bool {
        let gone = self.clicked_banks(a, b);
        let before = self.clicked_banks.len();
        self.clicked_banks
            .retain(|c| !gone.contains(c) && !gone.contains(&c.turned_round()));
        self.clicked_banks.len() < before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicked_things_are_found_from_either_side_and_only_in_their_part() {
        let (a, b) = (SourceId(1), SourceId(2));
        let (p, q) = (Pt::new(0.1, 0.2), Pt::new(0.3, 0.4));
        let mut project = Project::new();
        project.clicked_banks.push(ClickedBanks {
            a,
            b,
            frame_a: 10,
            frame_b: 200,
            points: vec![(p, q)],
        });
        let there = project.clicked_banks((a, 0..=20), (b, 150..=250));
        assert_eq!(there, project.clicked_banks);
        let back = &project.clicked_banks((b, 150..=250), (a, 0..=20))[0];
        assert_eq!((back.a, back.frame_a, back.frame_b), (b, 200, 10));
        assert_eq!(back.points, [(q, p)]);
        assert!(
            project
                .clicked_banks((a, 11..=20), (b, 150..=250))
                .is_empty()
        );
        assert!(!project.forget_clicked_banks((a, 11..=20), (b, 150..=250)));
        assert!(project.forget_clicked_banks((b, 150..=250), (a, 0..=20)));
        assert!(project.clicked_banks.is_empty());
    }
}
