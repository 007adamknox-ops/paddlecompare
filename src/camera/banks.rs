//! Two clips of the same place laid over each other by what stands still in
//! both, whatever each camera did.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::link::Tie;
use super::{Link, Path, learn};
use crate::model::{Pt, Warp};
use crate::solid::Stretch;

/// Pairs of clips kept in memory.
const KEEP: usize = 12;

/// Two clips: how the second lies over the first is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    pub under: Stretch,
    pub over: Stretch,
}

/// What is known of a pair.
pub struct Banks {
    pub under: Arc<Path>,
    pub over: Arc<Path>,
    /// `None` when nothing was found that is in both.
    link: Option<Link>,
}

/// The same fixed things, clicked by the user in one frame of each clip.
#[derive(Debug, Clone, Copy)]
pub struct Clicked<'a> {
    pub under: u64,
    pub over: u64,
    pub points: &'a [(Pt, Pt)],
}

/// Where things in a frame of the lower clip are in one of the upper.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Laid {
    pub warp: Warp,
    /// Whether that is more than a guess.
    pub sure: bool,
}

type Outcome = Result<Arc<Banks>, String>;

static MATCHED: Mutex<Vec<(Pair, Outcome)>> = Mutex::new(Vec::new());

/// What came of [`match_banks`], if this pair was matched already.
pub fn matched(pair: &Pair) -> Option<Outcome> {
    let mut all = MATCHED.lock().unwrap_or_else(PoisonError::into_inner);
    let i = all.iter().position(|(k, _)| k == pair)?;
    // The latest used are kept.
    let known = all.remove(i);
    let outcome = known.1.clone();
    all.push(known);
    Some(outcome)
}

/// Finds out how the two clips lie over each other, now if need be. `progress`
/// is told how much of it is done, up to 1.
pub fn match_banks(pair: &Pair, cancel: &AtomicBool, progress: impl Fn(f32)) -> Outcome {
    if let Some(known) = matched(pair) {
        return known;
    }
    let outcome = look(pair, cancel, progress).map(Arc::new);
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    let mut all = MATCHED.lock().unwrap_or_else(PoisonError::into_inner);
    all.retain(|(k, _)| k != pair);
    if all.len() >= KEEP {
        drop(all.remove(0));
    }
    all.push((pair.clone(), outcome.clone()));
    outcome
}

fn look(pair: &Pair, cancel: &AtomicBool, progress: impl Fn(f32)) -> Result<Banks, String> {
    /// How much of the work the cameras are, the rest is comparing them.
    const CAMERAS: f32 = 0.9;
    let part = |clip: f32, done: f32| progress((clip + done) / 2.0 * CAMERAS);
    let under = learn(&pair.under, cancel, |done| part(0.0, done))?;
    let over = learn(&pair.over, cancel, |done| part(1.0, done))?;
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    let link = Link::find(&under, &over);
    progress(1.0);
    Ok(Banks { under, over, link })
}

/// Tries again, when asked for the next time, what could not be read.
pub fn forget_failures() {
    let mut all = MATCHED.lock().unwrap_or_else(PoisonError::into_inner);
    all.retain(|(_, outcome)| outcome.is_ok());
}

impl Banks {
    /// How frame `over` lies over frame `under`. `None` when nothing is known.
    pub fn laid(&self, under: u64, over: u64, clicked: &[Clicked<'_>]) -> Option<Laid> {
        /// Of [`Link::sureness`], which is 1 where it is good.
        const SURE: f64 = 0.3;
        let by_hand = clicked.iter().filter_map(|c| self.tie(c)).collect();
        let found = self.link.clone();
        let link = found.unwrap_or_default().with(by_hand)?;
        Some(Laid {
            warp: link.warp(&self.under, &self.over, under, over),
            sure: link.sureness(&self.under, &self.over, under, over) >= SURE,
        })
    }

    fn tie(&self, clicked: &Clicked<'_>) -> Option<Tie> {
        Tie::by_hand(&self.under, &self.over, clicked).map(|(tie, _)| tie)
    }

    /// How far, in picture widths, the worst of the clicked points is from
    /// where the others put it. `None` when they do not fit at all.
    pub fn misfit(&self, clicked: &Clicked<'_>) -> Option<f64> {
        Tie::by_hand(&self.under, &self.over, clicked).map(|(_, off)| off)
    }
}
