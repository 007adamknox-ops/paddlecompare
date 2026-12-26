use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::Lens;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SourceId(pub u64);

/// Exact rational frame rate (e.g. 30000/1001). Kept rational so frame <-> PTS
/// conversion never accumulates floating-point drift on long recordings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameRate {
    pub num: u32,
    pub den: u32,
}

impl FrameRate {
    pub const fn new(num: u32, den: u32) -> Self {
        Self { num, den }
    }

    pub fn as_f64(self) -> f64 {
        if self.den == 0 {
            0.0
        } else {
            f64::from(self.num) / f64::from(self.den)
        }
    }

    pub fn frame_to_seconds(self, frame: i64) -> f64 {
        if self.num == 0 {
            0.0
        } else {
            frame as f64 * f64::from(self.den) / f64::from(self.num)
        }
    }

    /// [`frame_to_seconds`](Self::frame_to_seconds) for a moment between two frames.
    pub fn exact_seconds(self, frame: f64) -> f64 {
        if self.num == 0 {
            0.0
        } else {
            frame * f64::from(self.den) / f64::from(self.num)
        }
    }

    pub fn seconds_to_frame(self, seconds: f64) -> i64 {
        (seconds * self.as_f64()).round() as i64
    }

    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    /// Broadcast / camera rates that real footage uses.
    const STANDARD: [(u32, u32); 15] = [
        (24000, 1001),
        (24, 1),
        (25, 1),
        (30000, 1001),
        (30, 1),
        (48000, 1001),
        (48, 1),
        (50, 1),
        (60000, 1001),
        (60, 1),
        (100, 1),
        (120000, 1001),
        (120, 1),
        (240000, 1001),
        (240, 1),
    ];

    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    /// The nearest standard rate if within 0.2 %, otherwise the rate rounded
    /// to 1/1000 fps. Keeps encoders and players on sane clocks (a container
    /// "average" rate such as 196000000/6005999 makes a 196 MHz timescale).
    /// 30 and 29.97 fps are only 0.1 % apart: taking one for the other puts
    /// the frames of a long video one off, and its last ones out of reach.
    pub fn standardize(self) -> Self {
        let fps = self.as_f64();
        if fps <= 0.0 {
            return Self::default();
        }
        let off = |&(n, d): &(u32, u32)| (f64::from(n) / f64::from(d) / fps - 1.0).abs();
        let nearest = Self::STANDARD
            .iter()
            .min_by(|a, b| off(a).total_cmp(&off(b)));
        if let Some(&(num, den)) = nearest.filter(|r| off(r) < 0.002) {
            return Self::new(num, den);
        }
        if self.den <= 1001 {
            return self;
        }
        let num = (fps * 1000.0).round().max(1.0) as u32;
        let g = gcd(num, 1000);
        Self::new(num / g, 1000 / g)
    }

    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    /// Picks a stream's frame rate from FFmpeg's `avg_frame_rate` (frames /
    /// duration) and `r_frame_rate` (the timestamp cadence). Trimmed or
    /// re-muxed clips often under-report their duration, which skews the
    /// average (e.g. 32.6 fps for 29.97 fps footage), so the cadence wins
    /// whenever the two are reasonably close; truly variable-rate phone
    /// video keeps the average.
    pub fn pick(avg: Option<Self>, cadence: Option<Self>) -> Option<Self> {
        let valid = |r: &Self| r.num > 0 && r.den > 0 && r.as_f64() <= 1000.0;
        let (avg, cadence) = (avg.filter(valid), cadence.filter(valid));
        let chosen = match (avg, cadence) {
            (Some(a), Some(c)) if (a.as_f64() / c.as_f64() - 1.0).abs() <= 0.2 => c,
            (Some(a), _) => a,
            (None, c) => c?,
        };
        Some(chosen.standardize())
    }
}

#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.max(1)
}

impl Default for FrameRate {
    fn default() -> Self {
        Self::new(30, 1)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceVideo {
    pub id: SourceId,
    pub file_path: PathBuf,
    pub display_name: String,
    pub total_frames: u64,
    pub fps: FrameRate,
    /// Size of the picture as shown (after `rotation`).
    pub width: u32,
    pub height: u32,
    /// Clockwise degrees the stored picture is turned by when shown, as
    /// phones record it. 0 in projects from before the app did this.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rotation: u16,
    /// The wide-angle lens whose bend is taken out of the picture, if it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<Lens>,
    /// Where the video is relative to the project file: only filled in when
    /// saving, so a project folder can be moved with its videos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative_path: Option<PathBuf>,
}

fn is_zero(v: &u16) -> bool {
    *v == 0
}

impl SourceVideo {
    pub fn last_frame(&self) -> u64 {
        self.total_frames.saturating_sub(1)
    }

    pub fn summary(&self) -> String {
        format!(
            "{}×{} · {:.3} fps · {} frames",
            self.width,
            self.height,
            self.fps.as_f64(),
            self.total_frames
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trimmed_gopro_rate_resolves_to_2997() {
        let avg = FrameRate::new(196_000_000, 6_005_999);
        let cadence = FrameRate::new(30000, 1001);
        assert_eq!(
            FrameRate::pick(Some(avg), Some(cadence)),
            Some(FrameRate::new(30000, 1001))
        );
        // Variable-rate phone clip: cadence is a container tick, keep the average.
        assert_eq!(
            FrameRate::pick(
                Some(FrameRate::new(2997, 100)),
                Some(FrameRate::new(90000, 1))
            ),
            Some(FrameRate::new(30000, 1001))
        );
        assert_eq!(
            FrameRate::new(196_000_000, 6_005_999).standardize(),
            FrameRate::new(16317, 500)
        );
        assert_eq!(FrameRate::new(25, 1).standardize(), FrameRate::new(25, 1));
    }

    #[test]
    fn every_standard_rate_stays_itself() {
        for (num, den) in FrameRate::STANDARD {
            let rate = FrameRate::new(num, den);
            assert_eq!(FrameRate::pick(Some(rate), Some(rate)), Some(rate));
            // A little off, as an average over a trimmed file is.
            for share in [0.9997, 1.0003] {
                let near = FrameRate::new((rate.as_f64() * share * 1e6) as u32, 1_000_000);
                assert_eq!(near.standardize(), rate, "{} fps", near.as_f64());
            }
        }
    }
}
