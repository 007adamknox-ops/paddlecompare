//! The "perfect run": a paddler's best time on every part of the course, from
//! whichever run it was in, added up. How far it is ahead of the best real run
//! is the time there is to gain without paddling anything faster than before.

/// One part of the course and the run that was fastest there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Leg {
    /// Gate it starts at, `None` = the start.
    pub from: Option<usize>,
    pub to: usize,
    /// Index of the run.
    pub run: usize,
    pub seconds: f64,
    /// How much longer the best real run took here, if it has both times.
    pub gain: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PerfectRun {
    pub seconds: f64,
    /// The fastest real run, and its time.
    pub best: (usize, f64),
    pub legs: Vec<Leg>,
}

impl PerfectRun {
    pub fn to_gain(&self) -> f64 {
        (self.best.1 - self.seconds).max(0.0)
    }
}

/// Each run is its times since the start at every gate after it, in course
/// order, with the finish last. A run without a time at a gate counts for the
/// whole way past it. `None` without a finished run.
pub fn perfect_run(runs: &[Vec<Option<f64>>]) -> Option<PerfectRun> {
    let finish = runs.iter().map(Vec::len).max()?.checked_sub(1)?;
    let time = |run: usize, gate: Option<usize>| match gate {
        None => Some(0.0),
        Some(g) => runs[run].get(g).copied().flatten(),
    };
    let best = (0..runs.len())
        .filter_map(|r| Some((r, time(r, Some(finish)).filter(|t| *t > 0.0)?)))
        .min_by(|a, b| a.1.total_cmp(&b.1))?;

    // The quickest way to every gate, gate by gate: on from an earlier one
    // with some run that has a time at both and none in between.
    let mut to_gate: Vec<Option<(f64, Leg)>> = vec![None; finish + 1];
    for to in 0..=finish {
        for run in 0..runs.len() {
            let Some(there) = time(run, Some(to)) else {
                continue;
            };
            let from = (0..to).rev().find(|&g| time(run, Some(g)).is_some());
            let before = match from {
                None => Some(0.0),
                Some(g) => to_gate[g].map(|(t, _)| t),
            };
            let (Some(before), Some(since)) = (before, time(run, from)) else {
                continue;
            };
            let seconds = there - since;
            // Gates crossed in the wrong order are a slip of the marks.
            if seconds <= 0.0 {
                continue;
            }
            let total = before + seconds;
            let better = to_gate[to].is_none_or(|(t, leg)| {
                // Between equals the best real run, so that no gain is shown.
                total < t - 1e-9 || (total < t + 1e-9 && run == best.0 && leg.run != run)
            });
            if better {
                let gain = time(best.0, Some(to))
                    .zip(time(best.0, from))
                    .map(|(b, a)| b - a - seconds);
                let leg = Leg {
                    from,
                    to,
                    run,
                    seconds,
                    gain,
                };
                to_gate[to] = Some((total, leg));
            }
        }
    }
    let seconds = to_gate[finish]?.0;
    let mut legs = Vec::new();
    let mut at = Some(finish);
    while let Some(leg) = at.and_then(|g| to_gate[g]).map(|(_, leg)| leg) {
        legs.push(leg);
        at = leg.from;
    }
    legs.reverse();
    Some(PerfectRun {
        seconds,
        best,
        legs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(t: &[f64]) -> Vec<Option<f64>> {
        t.iter().map(|&t| (t > 0.0).then_some(t)).collect()
    }

    fn from(p: &PerfectRun) -> Vec<usize> {
        p.legs.iter().map(|l| l.run).collect()
    }

    #[test]
    fn takes_the_best_of_every_part() {
        // Parts: 10+12+10 = 32, 11+10+12 = 33, 12+11+11 = 34.
        let runs = [
            times(&[10.0, 22.0, 32.0]),
            times(&[11.0, 21.0, 33.0]),
            times(&[12.0, 23.0, 34.0]),
        ];
        let p = perfect_run(&runs).expect("perfect");
        assert!((p.seconds - 30.0).abs() < 1e-9);
        assert_eq!(p.best, (0, 32.0));
        assert!((p.to_gain() - 2.0).abs() < 1e-9);
        assert_eq!(from(&p), [0, 1, 0]);
        assert!((p.legs[1].gain.expect("gain") - 2.0).abs() < 1e-9);
        assert_eq!((p.legs[1].from, p.legs[1].to), (Some(0), 1));
    }

    #[test]
    fn a_single_run_is_its_own_perfect_run() {
        let p = perfect_run(&[times(&[5.0, 9.0])]).expect("perfect");
        assert_eq!((p.seconds, p.to_gain()), (9.0, 0.0));
        // Equal parts come from the best run too, not from another one.
        let runs = [times(&[5.0, 9.5]), times(&[5.0, 9.0])];
        assert_eq!(from(&perfect_run(&runs).expect("perfect")), [1, 1]);
    }

    #[test]
    fn a_gate_without_a_time_is_passed_over() {
        // The second run has no time at the first gate, but is the fastest.
        let runs = [times(&[10.0, 20.0, 31.0]), times(&[0.0, 18.0, 30.0])];
        let p = perfect_run(&runs).expect("perfect");
        assert!((p.seconds - 29.0).abs() < 1e-9, "{p:?}");
        assert_eq!(from(&p), [1, 0]);
        assert_eq!((p.legs[0].from, p.legs[0].to), (None, 1));
        assert!((p.legs[1].gain.expect("gain") - 1.0).abs() < 1e-9);
    }

    #[test]
    fn never_slower_than_the_best_run_and_never_from_marks_in_the_wrong_order() {
        // Gate 2 marked before gate 1: that part would take less than no time.
        let runs = [times(&[10.0, 8.0, 30.0]), times(&[11.0, 20.0, 31.0])];
        let p = perfect_run(&runs).expect("perfect");
        assert!(p.legs.iter().all(|l| l.seconds > 0.0));
        assert!((p.seconds - 30.0).abs() < 1e-9, "{p:?}");
        assert!(p.to_gain() >= 0.0);
    }

    #[test]
    fn needs_a_finished_run() {
        assert_eq!(perfect_run(&[]), None);
        assert_eq!(perfect_run(&[Vec::new()]), None);
        assert_eq!(perfect_run(&[times(&[10.0, 0.0])]), None);
    }
}
