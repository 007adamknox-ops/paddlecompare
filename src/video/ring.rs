use std::collections::BTreeMap;

use super::RgbaFrame;

/// Bounded RAM cache of decoded frames around the playhead.
///
/// Keeps frames within `±radius` of the current centre, and additionally
/// evicts the frames farthest from the centre whenever `byte_budget` is
/// exceeded, so 4K sources get a narrower window instead of exhausting RAM.
pub struct FrameRing {
    radius: u64,
    byte_budget: usize,
    bytes: usize,
    center: u64,
    frames: BTreeMap<u64, RgbaFrame>,
}

impl FrameRing {
    pub fn new(radius: u64, byte_budget: usize) -> Self {
        Self {
            radius,
            byte_budget,
            bytes: 0,
            center: 0,
            frames: BTreeMap::new(),
        }
    }

    /// Changes how much memory the cache may use, dropping frames if needed.
    pub fn set_budget(&mut self, bytes: usize) {
        self.byte_budget = bytes;
        self.evict();
    }

    /// First frame of the window that is kept.
    pub fn window_start(&self) -> u64 {
        self.center.saturating_sub(self.radius)
    }

    pub fn get(&self, index: u64) -> Option<RgbaFrame> {
        self.frames.get(&index).cloned()
    }

    pub fn in_window(&self, index: u64) -> bool {
        index + self.radius >= self.center && index <= self.center + self.radius
    }

    pub fn insert(&mut self, index: u64, frame: RgbaFrame) {
        if !self.in_window(index) {
            return;
        }
        self.bytes += frame.data.len();
        if let Some(old) = self.frames.insert(index, frame) {
            self.bytes -= old.data.len();
        }
        self.evict();
    }

    /// Where the playhead is.
    pub fn center(&self) -> u64 {
        self.center
    }

    pub fn recenter(&mut self, center: u64) {
        self.center = center;
        self.evict();
    }

    fn remove(&mut self, index: u64) {
        if let Some(f) = self.frames.remove(&index) {
            self.bytes -= f.data.len();
        }
    }

    fn evict(&mut self) {
        let (lo, hi) = (
            self.center.saturating_sub(self.radius),
            self.center + self.radius,
        );
        let outside: Vec<u64> = self
            .frames
            .keys()
            .copied()
            .filter(|&i| i < lo || i > hi)
            .collect();
        for i in outside {
            self.remove(i);
        }
        while self.bytes > self.byte_budget {
            let (Some(&first), Some(&last)) =
                (self.frames.keys().next(), self.frames.keys().next_back())
            else {
                break;
            };
            let victim = if self.center.abs_diff(first) > self.center.abs_diff(last) {
                first
            } else {
                last
            };
            self.remove(victim);
        }
    }

    /// Nearest uncached frame in the given direction worth fetching: it fits
    /// the budget, or takes the place of a frame farther from the playhead.
    pub fn next_missing(&self, forward: bool, total_frames: u64) -> Option<u64> {
        // Empty means the budget does not even hold the frame on screen.
        let ((&first, frame), (&last, _)) = (
            self.frames.first_key_value()?,
            self.frames.last_key_value()?,
        );
        let end = total_frames.checked_sub(1)?;
        let missing = if forward {
            (self.center..=(self.center + self.radius).min(end))
                .find(|i| !self.frames.contains_key(i))
        } else {
            (self.window_start()..self.center)
                .rev()
                .find(|i| !self.frames.contains_key(i))
        }?;
        let farthest = self.center.abs_diff(first).max(self.center.abs_diff(last));
        let fits = self.bytes + frame.data.len() <= self.byte_budget;
        (fits || self.center.abs_diff(missing) < farthest).then_some(missing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f() -> RgbaFrame {
        RgbaFrame::new(1, 1, vec![0; 4])
    }

    #[test]
    fn window_and_budget_eviction() {
        let mut r = FrameRing::new(2, 1000);
        r.recenter(10);
        for i in 5..=15 {
            r.insert(i, f());
        }
        assert_eq!(
            r.frames.keys().copied().collect::<Vec<_>>(),
            vec![8, 9, 10, 11, 12]
        );
        assert_eq!(r.next_missing(true, 100), None);
        r.recenter(11);
        assert_eq!(r.next_missing(true, 100), Some(13));

        let mut tight = FrameRing::new(60, 12);
        for i in 0..5 {
            tight.insert(i, f());
        }
        // 3 frames fit; the farthest from centre 0 are evicted.
        assert_eq!(
            tight.frames.keys().copied().collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
    }

    #[test]
    fn prefetch_swaps_far_frames_for_near_ones_then_stops() {
        // Five frames fit and all are behind the playhead, as after a seek.
        let mut r = FrameRing::new(60, 20);
        r.recenter(100);
        for i in 96..=100 {
            r.insert(i, f());
        }
        let mut fetched = Vec::new();
        while let Some(i) = r.next_missing(true, 200) {
            fetched.push(i);
            assert!(fetched.len() < 10, "never settles: {fetched:?}");
            r.insert(i, f());
        }
        assert_eq!(fetched, vec![101, 102]);
        assert_eq!(
            r.frames.keys().copied().collect::<Vec<_>>(),
            vec![98, 99, 100, 101, 102]
        );
        // A budget too small for one frame never asks for more.
        r.set_budget(2);
        assert_eq!(r.next_missing(true, 200), None);
    }
}
