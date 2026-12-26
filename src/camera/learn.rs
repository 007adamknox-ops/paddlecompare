//! The camera paths of clips, each measured once.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::{Path, Watch, step_for};
use crate::solid::Stretch;
use crate::video::{DecodeOptions, open_decoder, straighten};

/// Paths kept in memory (up to about 15 megabytes each).
const KEEP: usize = 12;
/// Frames read before their corners are looked for, all at once.
const AT_ONCE: usize = 32;

type Outcome = Result<Arc<Path>, String>;

static LEARNED: Mutex<Vec<(Stretch, Outcome)>> = Mutex::new(Vec::new());

/// How the camera moved in this clip, if that was measured already.
pub fn learned(key: &Stretch) -> Option<Outcome> {
    let mut all = LEARNED.lock().unwrap_or_else(PoisonError::into_inner);
    let i = all.iter().position(|(k, _)| k == key)?;
    // The latest used are kept.
    let known = all.remove(i);
    let outcome = known.1.clone();
    all.push(known);
    Some(outcome)
}

/// How the camera moved in this clip, measured now if need be. `progress` is
/// told how much of it is done, up to 1.
pub fn learn(key: &Stretch, cancel: &AtomicBool, progress: impl Fn(f32)) -> Outcome {
    if let Some(known) = learned(key) {
        return known;
    }
    let path = look(key, cancel, progress).map(Arc::new);
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    let mut all = LEARNED.lock().unwrap_or_else(PoisonError::into_inner);
    all.retain(|(k, _)| k != key);
    if all.len() >= KEEP {
        drop(all.remove(0));
    }
    all.push((key.clone(), path.clone()));
    path
}

fn look(key: &Stretch, cancel: &AtomicBool, progress: impl Fn(f32)) -> Result<Path, String> {
    let options = DecodeOptions {
        max_width: Some(super::LONG_SIDE),
        cache_radius: 1,
        cache_budget_bytes: 16 << 20,
        hardware: false,
        proxy_epoch: 0,
    };
    let mut decoder = open_decoder(&key.path, options).map_err(|e| e.to_string())?;
    let step = step_for(decoder.info().fps.as_f64());
    let mut watch = Watch::default();
    let frames: Vec<u64> = (key.first..=key.last).step_by(step as usize).collect();
    for (done, some) in frames.chunks(AT_ONCE).enumerate() {
        let mut pictures = Vec::with_capacity(some.len());
        for &f in some {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            let picture = decoder.frame(f).map_err(|e| e.to_string())?;
            pictures.push(straighten(picture, key.lens));
        }
        watch.add(&pictures);
        progress((done * AT_ONCE + some.len()) as f32 / frames.len() as f32);
    }
    let path = watch.finish(key.first, step);
    path.ok_or_else(|| "the clip is too short".into())
}
