//! Automatic bow/stern tracking. Starting from one hull keyframe, follows the
//! whole boat as a single shape: every frame it finds the position, length
//! and angle at which a grid of colour samples laid along the boat fits best.
//!
//! Moving water is the difficulty: most of the grid lies on it, and its waves
//! run on without the boat. So the tracker first learns which colours are the
//! boat's and which the water's. Only boat counts for the colour of a sample;
//! the rest of the grid only has to stay water. The keyframe's own look keeps
//! the match from sliding along the boat, and a second, running one follows the
//! boat as it turns and grows. Samples outside the picture are skipped, so a
//! bow that has left the frame keeps its place relative to the rest of the boat.
//!
//! Keys are emitted every `step` frames, scored by how well the boat fits and
//! how much of it still has the boat's colours. Too little ends the track, and
//! the keys since it last fitted well are to be checked. So does a boat that
//! shrinks to a dot. Runs on its own thread with its own decoder; cancellable.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use rayon::prelude::*;

use crate::camera;
use crate::model::{HullKeyFrame, Lens, NormRect, Pt, Warp};
use crate::solid::{self, Mask, River, Stretch};
use crate::video::{DecodeOptions, RgbaFrame, open_decoder, straighten};

/// When a match is good, and when the boat counts as lost.
struct Limits {
    /// Up to this misfit (see [`Template::score`]) a match is as good as any …
    good_misfit: f64,
    /// … and from this one it is not the boat any more.
    lost_misfit: f64,
    /// The same for the share of the boat that is still there. The paddler
    /// moves, so it may drop far before that means anything.
    good_there: f64,
    lost_there: f64,
    /// So many such frames in a row, and the boat is lost.
    patience: usize,
}

/// With only colours to go by, what is not the boat may look like it. So the
/// track ends at once.
const BY_COLOURS: Limits = Limits {
    good_misfit: 0.42,
    lost_misfit: 0.62,
    good_there: 0.5,
    lost_there: 0.2,
    patience: 1,
};
/// Measured on real white water, where splashes hide much of the boat for a
/// moment and the paddler never looks the same twice.
const BY_MOVEMENT: Limits = Limits {
    good_misfit: 0.55,
    lost_misfit: 0.8,
    good_there: 0.45,
    lost_there: 0.1,
    patience: 5,
};
/// What moved tells the boat from the river only if at least this much of the
/// hull placed by hand did, and at most that share of it round the boat.
const HULL_MOVED: f64 = 0.35;
const ROUND_MOVED: f64 = 0.4;
/// Past a camera whose movement is known, a boat that cannot be seen goes on at
/// its speed for a while. It is often back after a wave, a rock or a blur.
const FOLLOWED: Limits = Limits {
    patience: 15,
    ..BY_MOVEMENT
};
/// How much its colour counts for whether something is boat, once it is known
/// what moved.
const BY_COLOUR: f32 = 0.5;
/// Higher up than this, in boat lengths, is paddler.
const ABOVE_HULL: f64 = -0.09;
/// Nothing is learned from a frame that shows less of the boat than this.
const LEARN_THERE: f64 = 0.4;
/// Nor from one as doubtful as this, where it is known what moved.
const LEARN_DOUBT: f64 = 0.5;
/// After one match as doubtful as this the tracker may have gone on with
/// something else, such as the paddler or a splash, that fits well from then on.
const SHAKEN_DOUBT: f64 = 0.65;
/// A colour this far off (0–255) is as wrong as any other.
const COLOUR_DIFF: f64 = 60.0;
/// How far the grid reaches from the middle of the boat, in boat lengths.
const PAST_END: f64 = 0.75;
const COLUMNS: usize = 52;
const ROWS: usize = 14;
/// What the keyframe's own template counts for while the boat still looks like
/// it; the running template gets the rest.
const ANCHOR: f64 = 0.8;
/// The same where it is known what moved: the match cannot slide off the boat
/// then, and the boat may change its looks quickly.
const ANCHOR_MOVED: f64 = 0.3;
/// The same once the boat has turned or changed beyond recognition.
const ANCHOR_CHANGED: f64 = 0.3;
/// How fast the running template follows the boat's changing looks.
const REFRESH: f64 = 0.15;
/// Misfit added for a length that is not the one expected: a boat seldom
/// changes its length from one frame to the next, but foam hides its ends.
const LENGTH_PULL: f64 = 0.25;
/// The same once part of the boat is out of the picture, with less to go by.
const HIDDEN_PULL: f64 = 4.0;
/// Misfit added for a place that is not where the boat was heading, per boat
/// length: it is too heavy to hop aside, but its spray and its paddler do.
const HOP_PULL: f64 = 0.5;
/// The same where the camera's own movement is known, and so the boat's speed.
const FOLLOWED_PULL: f64 = 2.0;
/// So wide the boat is in the pictures in which what moved is looked for, about.
const BOAT_WIDTH: f64 = 80.0;
/// The boat's speed to begin with is found from so many frames together.
const SPEED_FRAMES: u64 = 8;
/// No boat goes faster than this, in boat lengths per frame.
const MOST_SPEED: f64 = 0.12;
/// The bit at either end of the hull, in boat lengths, that must show some boat …
const END: f64 = 0.14;
/// … at least this much, or that end is not where the track says.
const END_BOAT: f64 = 0.05;
/// It is moved in by so many boat lengths per frame then.
const TRIM: f64 = 0.01;
/// Fewer visible sample weight than this share of the template = lost.
const MIN_VISIBLE: f64 = 0.35;
/// A boat turning towards the camera looks about a fifth as long as side-on.
/// Under this share of the longest it was, and under [`DOT_PX`], it is a dot.
const DOT_SHARE: f64 = 0.1;
/// In pixels of the decoded frame (at most 960 wide).
const DOT_PX: f64 = 12.0;
/// Shorter than this is a dot however small the boat was to begin with.
const MIN_PX: f64 = 4.0;

#[derive(Debug, Clone)]
pub struct TrackJob {
    pub path: PathBuf,
    /// Whose bend is taken out of the pictures.
    pub lens: Option<Lens>,
    pub start: HullKeyFrame,
    /// Last source frame to track to (inclusive). Below `start` when tracking backwards.
    pub end: u64,
    pub step: u64,
    /// Also emit a key on `end` itself (off when re-tracking up to an existing key).
    pub key_at_end: bool,
    /// First and last frame of the clip: what the river looks like without the
    /// boat is learned from these.
    pub clip: (u64, u64),
}

impl TrackJob {
    fn backward(&self) -> bool {
        self.end < self.start.frame
    }
}

pub enum TrackEvent {
    /// The camera's movement is being measured, up to 1.
    Preparing {
        progress: f32,
    },
    Keys {
        keys: Vec<HullKeyFrame>,
        progress: f32,
    },
    /// The track went wrong after `after`: the keys already sent from there
    /// up to and including `last` (which is before it when going backwards)
    /// are not to be trusted.
    Doubtful {
        after: u64,
        last: u64,
    },
    Finished {
        message: String,
    },
}

pub struct TrackHandle {
    cancel: Arc<AtomicBool>,
}

impl TrackHandle {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for TrackHandle {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub fn spawn(job: TrackJob, sink: impl Fn(TrackEvent) + Send + 'static) -> TrackHandle {
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let _ = thread::Builder::new()
        .name("tracker".into())
        .spawn(move || {
            let message = run(&job, &flag, &sink);
            sink(TrackEvent::Finished { message });
        });
    TrackHandle { cancel }
}

/// Luma plane of a frame.
pub struct Gray {
    pub px: Vec<u8>,
}

impl Gray {
    pub fn from_frame(f: &RgbaFrame) -> Self {
        let px = f
            .pixels()
            .par_chunks_exact(4)
            .map(|p| {
                ((54 * u32::from(p[0]) + 183 * u32::from(p[1]) + 19 * u32::from(p[2])) >> 8) as u8
            })
            .collect();
        Self { px }
    }
}

/// Where the boat is in one frame, in pixels: centre, length and heading.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub cx: f64,
    pub cy: f64,
    pub len: f64,
    /// Its length if it were side-on: a boat that turns looks shorter, but its
    /// paddler and hull stay as high.
    pub size: f64,
    pub angle: f64,
}

impl Pose {
    pub fn from_ends(bow: (f64, f64), stern: (f64, f64)) -> Self {
        let (dx, dy) = (bow.0 - stern.0, bow.1 - stern.1);
        let len = dx.hypot(dy).max(4.0);
        Self {
            cx: (bow.0 + stern.0) / 2.0,
            cy: (bow.1 + stern.1) / 2.0,
            len,
            size: len,
            angle: dy.atan2(dx),
        }
    }

    /// Image position of boat-frame point `(u, v)`: `u` along the boat
    /// (−½ stern … +½ bow) in boat lengths, `v` across it (negative = up in
    /// the picture) in side-on boat lengths.
    pub fn at(&self, u: f64, v: f64) -> (f64, f64) {
        self.places()(u, v)
    }

    /// [`Self::at`] for many points.
    fn places(&self) -> impl Fn(f64, f64) -> (f64, f64) + use<> {
        let (c, s) = (self.angle.cos(), self.angle.sin());
        // Across-axis unit vector that points down the picture.
        let (px, py) = if c >= 0.0 { (-s, c) } else { (s, -c) };
        let Self {
            cx, cy, len, size, ..
        } = *self;
        move |u, v| {
            (
                cx + len * u * c + size * v * px,
                cy + len * u * s + size * v * py,
            )
        }
    }

    pub fn bow(&self) -> (f64, f64) {
        self.at(0.5, 0.0)
    }

    pub fn stern(&self) -> (f64, f64) {
        self.at(-0.5, 0.0)
    }

    /// The same boat, shorter by `share` at the stern (`side` -1) or the bow (1).
    fn trimmed(&self, side: f64, share: f64) -> Self {
        let (cx, cy) = self.at(-0.5 * side * share, 0.0);
        Self {
            cx,
            cy,
            len: self.len * (1.0 - share),
            ..*self
        }
    }
}

/// An RGBA frame that can be sampled at fractional pixel positions.
pub struct Image<'a> {
    w: usize,
    h: usize,
    px: &'a [u8],
    /// Where the picture differs from the river without the boat, if known.
    moved: Option<&'a Mask>,
    /// See [`Spot::unsure`].
    unsure: bool,
}

/// What there is to see at one point of a picture.
#[derive(Debug, Clone, Copy, Default)]
struct Spot {
    rgb: [f32; 3],
    /// How surely this is not just the river or its bank: 0 … 1.
    moved: Option<f32>,
    /// Whether that may miss some of the boat.
    unsure: bool,
}

impl<'a> Image<'a> {
    pub fn new(f: &'a RgbaFrame) -> Self {
        Self {
            w: f.width as usize,
            h: f.height as usize,
            px: f.pixels(),
            moved: None,
            unsure: false,
        }
    }

    fn with_moved(f: &'a RgbaFrame, moved: Option<&'a Mask>, unsure: bool) -> Self {
        Self {
            moved,
            unsure,
            ..Self::new(f)
        }
    }

    /// What is at `(x, y)`, or `None` outside the picture.
    fn spot(&self, x: f64, y: f64) -> Option<Spot> {
        let rgb = self.rgb(x, y)?;
        let (u, v) = ((x + 0.5) / self.w as f64, (y + 0.5) / self.h as f64);
        let moved = self.moved.filter(|m| m.knows(u, v)).map(|m| m.at(u, v));
        Some(Spot {
            rgb,
            moved,
            unsure: self.unsure,
        })
    }

    /// Bilinear RGB at `(x, y)`, or `None` outside the picture.
    fn rgb(&self, x: f64, y: f64) -> Option<[f32; 3]> {
        if x < 0.0 || y < 0.0 || x > (self.w - 1) as f64 || y > (self.h - 1) as f64 {
            return None;
        }
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (tx, ty) = ((x - x0 as f64) as f32, (y - y0 as f64) as f32);
        let p = |xx: usize, yy: usize, c: usize| f32::from(self.px[(yy * self.w + xx) * 4 + c]);
        let mut out = [0.0; 3];
        for (c, o) in out.iter_mut().enumerate() {
            let top = p(x0, y0, c) * (1.0 - tx) + p(x1, y0, c) * tx;
            let bottom = p(x0, y1, c) * (1.0 - tx) + p(x1, y1, c) * tx;
            *o = top * (1.0 - ty) + bottom * ty;
        }
        Some(out)
    }
}

/// Sample points over the boat and paddler, in boat lengths. They reach past
/// the bow and the stern: boat out there means that the pose is too short.
/// Every row starts a little further along, to place both ends precisely.
fn grid() -> Vec<(f64, f64)> {
    let mut points = Vec::new();
    for i in 0..COLUMNS {
        for j in 0..ROWS {
            let row = (j as f64 + 0.5) / ROWS as f64;
            let along = (i as f64 + (5 * j % ROWS) as f64 / ROWS as f64) / COLUMNS as f64;
            points.push(((2.0 * along - 1.0) * PAST_END, -0.32 + 0.42 * row));
        }
    }
    points
}

/// Tells the boat's colours from those of the water round it.
struct Colours {
    /// How common each colour is on the boat, and beside it. Both add up to 1.
    boat: Vec<f32>,
    water: Vec<f32>,
    /// How much each colour speaks for the boat: 0 (as common beside it) … 1.
    boatlike: Vec<f32>,
}

impl Colours {
    /// Steps per colour channel.
    const STEPS: usize = 16;

    fn learn(img: &Image<'_>, pose: &Pose) -> Self {
        let boat = Self::shares(img, pose, |u, v| {
            let hull = u.abs() < 0.48 && (-0.07..0.03).contains(&v);
            hull || (u.abs() < 0.12 && (-0.25..0.0).contains(&v))
        });
        let water = Self::shares(img, pose, beside);
        let mut colours = Self {
            boat,
            water,
            boatlike: Vec::new(),
        };
        colours.weigh();
        colours
    }

    /// Follows the water as it changes along the course.
    fn keep_up(&mut self, img: &Image<'_>, pose: &Pose) {
        let now = Self::shares(img, pose, beside);
        for (w, n) in self.water.iter_mut().zip(now) {
            *w = 0.9 * *w + 0.1 * n;
        }
        self.weigh();
    }

    fn weigh(&mut self) {
        self.boatlike = (self.boat.iter().zip(&self.water))
            .map(|(b, w)| ((b - w) / (b + w).max(1e-9)).max(0.0))
            .collect();
    }

    /// The share of every colour among the points `wanted` picks, a little
    /// blurred so that a slightly different shade still counts.
    fn shares(img: &Image<'_>, pose: &Pose, wanted: impl Fn(f64, f64) -> bool) -> Vec<f32> {
        const N: usize = Colours::STEPS;
        let mut count = vec![0.0f32; N * N * N];
        for i in 0..200 {
            for j in 0..100 {
                let (u, v) = (-1.0 + 0.01 * f64::from(i), -0.7 + 0.012 * f64::from(j));
                if wanted(u, v) {
                    let (x, y) = pose.at(u, v);
                    if let Some(c) = img.rgb(x, y) {
                        count[Self::index(c)] += 1.0;
                    }
                }
            }
        }
        for stride in [1, N, N * N] {
            let from = count.clone();
            for (k, to) in count.iter_mut().enumerate() {
                let at = k / stride % N;
                let below = if at > 0 { from[k - stride] } else { from[k] };
                let above = if at + 1 < N {
                    from[k + stride]
                } else {
                    from[k]
                };
                *to = 0.5 * from[k] + 0.25 * (below + above);
            }
        }
        let all = count.iter().sum::<f32>().max(1e-9);
        count.iter_mut().for_each(|c| *c /= all);
        count
    }

    fn index(c: [f32; 3]) -> usize {
        let step = |v: f32| (v as usize * Self::STEPS / 256).min(Self::STEPS - 1);
        (step(c[0]) * Self::STEPS + step(c[1])) * Self::STEPS + step(c[2])
    }

    /// How surely this is boat: 0 … 1. The bank behind the boat may have the
    /// boat's colours, but it stands still; foam moves, but has the water's.
    fn boatlike(&self, spot: Spot) -> f32 {
        let colour = self.boatlike[Self::index(spot.rgb)];
        match spot.moved {
            None => colour,
            // Past a camera that moves, the river is known less well.
            Some(moved) if spot.unsure => 0.5 * (moved + colour),
            Some(moved) => moved * (1.0 - BY_COLOUR + BY_COLOUR * colour),
        }
    }
}

/// Round the boat, clear of it and its paddler.
fn beside(u: f64, v: f64) -> bool {
    u.abs() > 0.6 || !(-0.4..0.14).contains(&v)
}

/// A point's colour and how surely it is boat, or `None` outside the picture.
type Look = Option<([f32; 3], f32)>;

/// The boat's appearance: the colour at each grid point, and how much each
/// point is boat (1) or water (0).
pub struct Template {
    grid: Vec<(f64, f64)>,
    spots: Vec<Spot>,
    boat: Vec<f32>,
    /// `false` for points that were outside the picture so far.
    known: Vec<bool>,
}

impl Template {
    fn capture(img: &Image<'_>, pose: &Pose, colours: &Colours) -> Self {
        let grid = grid();
        let seen = |&(u, v): &(f64, f64)| {
            let (x, y) = pose.at(u, v);
            img.spot(x, y)
        };
        let seen: Vec<_> = grid.iter().map(seen).collect();
        Self {
            spots: seen.iter().map(|c| c.unwrap_or_default()).collect(),
            boat: seen
                .iter()
                .map(|c| c.map_or(0.0, |c| colours.boatlike(c)))
                .collect(),
            known: seen.iter().map(Option::is_some).collect(),
            grid,
        }
    }

    /// Decides again which points are boat, once the water has changed.
    fn weigh(&mut self, colours: &Colours) {
        for k in 0..self.grid.len() {
            if self.known[k] {
                self.boat[k] = colours.boatlike(self.spots[k]);
            }
        }
    }

    /// How much of the boat there is to see.
    fn total(&self) -> f64 {
        self.boat.iter().map(|&w| f64::from(w)).sum()
    }

    /// Every `stride`th point of the grid at `pose`: its colour and how surely
    /// it is boat. `None` outside the picture.
    fn look(&self, img: &Image<'_>, colours: &Colours, pose: &Pose, stride: usize) -> Vec<Look> {
        let place = pose.places();
        let at = |&(u, v): &(f64, f64)| {
            let (x, y) = place(u, v);
            let spot = img.spot(x, y)?;
            Some((spot.rgb, colours.boatlike(spot)))
        };
        self.grid.iter().step_by(stride).map(at).collect()
    }

    /// How badly the boat fits what [`Self::look`] saw, and the share of it that
    /// was inside the picture. Half of it is colour: the boat's points against
    /// the template. The other half is shape: every point against being boat or
    /// water, so water where the boat should be counts, and so does boat where
    /// the water should be. 0 is a perfect fit.
    fn score(&self, looks: &[Look], stride: usize) -> (f64, f64) {
        let (mut colour, mut shape, mut seen, mut all) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        for (k, now) in (0..self.grid.len()).step_by(stride).zip(looks) {
            if !self.known[k] {
                continue;
            }
            let boat = f64::from(self.boat[k]);
            all += boat;
            let Some((c, boatlike)) = now else { continue };
            seen += boat;
            let t = self.spots[k].rgb;
            let d = (c[0] - t[0]).abs() + (c[1] - t[1]).abs() + (c[2] - t[2]).abs();
            colour += boat * (f64::from(d) / 3.0 / COLOUR_DIFF).min(1.0);
            shape += (f64::from(*boatlike) - boat).abs();
        }
        if seen <= 0.0 {
            (f64::MAX, 0.0)
        } else {
            (0.5 * (colour + shape) / seen, seen / all.max(1e-9))
        }
    }

    /// How much of the visible boat has the boat's colours at `pose`: 1 as on
    /// the keyframe, 0 only water. Hull and paddler are asked one by one, and
    /// the worse counts: half a hull behind a rock looks like a shorter hull.
    fn there(&self, img: &Image<'_>, colours: &Colours, pose: &Pose) -> f64 {
        // Now and at the keyframe, for the hull and for the paddler.
        let mut parts = [(0.0f64, 0.0f64); 2];
        for (&(u, v), &boat) in self.grid.iter().zip(&self.boat) {
            let (x, y) = pose.at(u, v);
            if let Some(c) = img.spot(x, y) {
                let part = &mut parts[usize::from(v < ABOVE_HULL)];
                part.0 += f64::from(boat * colours.boatlike(c));
                part.1 += f64::from(boat * boat);
            }
        }
        let all = parts[0].1 + parts[1].1;
        // A part that hardly stood out from the start says nothing.
        let asked = parts.iter().filter(|p| p.1 > 0.1 * all);
        asked.map(|p| p.0 / p.1).fold(1.0, f64::min)
    }

    /// Blends in the appearance at `pose` so the template keeps up with the
    /// boat turning and growing, without jumping on one bad frame.
    fn refresh(&mut self, img: &Image<'_>, colours: &Colours, pose: &Pose) {
        let fresh = Template::capture(img, pose, colours);
        for k in 0..self.grid.len() {
            if !fresh.known[k] {
                continue;
            }
            if self.known[k] {
                let mix = |old: f32, new: f32| old + REFRESH as f32 * (new - old);
                let (old, new) = (&mut self.spots[k], fresh.spots[k]);
                for (o, n) in old.rgb.iter_mut().zip(new.rgb) {
                    *o = mix(*o, n);
                }
                old.moved = old.moved.zip(new.moved).map(|(o, n)| mix(o, n));
                self.boat[k] = mix(self.boat[k], fresh.boat[k]);
            } else {
                // A part of the boat that has just come into view.
                self.spots[k] = fresh.spots[k];
                self.boat[k] = fresh.boat[k];
                self.known[k] = true;
            }
        }
    }
}

/// What the boat and the water round it look like.
struct Looks {
    colours: Colours,
    /// Keeps up with the boat turning and changing.
    running: Template,
    /// The boat at the keyframe, which stops the match from slowly sliding
    /// along the boat or off it.
    anchor: Template,
    /// How badly the keyframe's boat fitted lately.
    changed: f64,
}

impl Looks {
    fn learn(img: &Image<'_>, pose: &Pose) -> Self {
        let colours = Colours::learn(img, pose);
        Self {
            running: Template::capture(img, pose, &colours),
            anchor: Template::capture(img, pose, &colours),
            colours,
            changed: 0.0,
        }
    }

    fn keep_up(&mut self, img: &Image<'_>, pose: &Pose) {
        let (a, _) = (self.anchor).score(&self.anchor.look(img, &self.colours, pose, 1), 1);
        self.changed = 0.8 * self.changed + 0.2 * a.min(1.0);
        self.colours.keep_up(img, pose);
        self.anchor.weigh(&self.colours);
        self.running.refresh(img, &self.colours, pose);
    }

    /// How much of the boat's last bit is boat, at the stern (`-1.0`) or the bow
    /// (`1.0`): that of its best row, 0 … 1. Spray and wake beyond the end are
    /// not. `None` outside the picture.
    fn end(&self, img: &Image<'_>, pose: &Pose, side: f64) -> Option<f64> {
        let row = |v: f64| {
            let along = (0..15).map(|i| side * (0.5 - END * f64::from(i) / 14.0));
            let seen: Vec<_> = along
                .map(|u| pose.at(u, v))
                .filter_map(|(x, y)| img.spot(x, y))
                .map(|spot| f64::from(self.colours.boatlike(spot)))
                .collect();
            (seen.len() == 15).then(|| seen.iter().sum::<f64>() / 15.0)
        };
        let rows = (0..8).filter_map(|r| row(-0.06 + 0.01 * f64::from(r)));
        rows.reduce(f64::max)
    }

    /// How badly the boat fits at `pose` (see [`Template::score`]), and the
    /// share of it inside the picture.
    fn misfit(&self, img: &Image<'_>, pose: &Pose, stride: usize) -> (f64, f64) {
        // Both have the same grid.
        let looks = self.running.look(img, &self.colours, pose, stride);
        let (d, seen) = self.running.score(&looks, stride);
        let (a, _) = self.anchor.score(&looks, stride);
        if a == f64::MAX {
            (d, seen)
        } else {
            let changed = ((self.changed - 0.5) / 0.3).clamp(0.0, 1.0);
            let anchor = if img.moved.is_some() {
                ANCHOR_MOVED
            } else {
                ANCHOR
            };
            let share = anchor + changed * (ANCHOR_CHANGED - anchor);
            (share * a + (1.0 - share) * d, seen)
        }
    }

    /// Finds the pose in `img` where the boat fits best, near `guess`, which
    /// carries on the motion up to `last`. Returns the pose, its misfit and the
    /// visible share of the boat.
    fn find(
        &self,
        img: &Image<'_>,
        last: &Pose,
        guess: &Pose,
        reach: f64,
        hop_pull: f64,
    ) -> (Pose, f64, f64) {
        let step = (reach / 8.0).max(1.0);
        let n = (reach / step).ceil() as i32;
        // A boat on its way out of the picture must be free to hide.
        let guessed = self.misfit(img, guess, 1).1;
        let min_visible = MIN_VISIBLE.min(0.8 * guessed);
        let pull = if guessed < 0.95 {
            HIDDEN_PULL
        } else {
            LENGTH_PULL
        };
        // No change is as likely as more of the same, and so is all between.
        let odd = |new: f64, last: f64, guess: f64| {
            let (least, most) = (last.min(guess), last.max(guess));
            (new / new.clamp(least, most)).ln().abs()
        };
        let best = |poses: &[Pose], stride: usize| {
            poses
                .par_iter()
                .map(|p| {
                    let (d, seen) = self.misfit(img, p, stride);
                    let odd = odd(p.len, last.len, guess.len) + odd(p.size, last.size, guess.size);
                    let hop = (p.cx - guess.cx).hypot(p.cy - guess.cy) / guess.len;
                    // Mostly-hidden poses must not win just by hiding their mismatch.
                    let hidden = seen < min_visible;
                    let pulled = d + pull * odd + hop_pull * hop;
                    (p, if hidden { f64::MAX } else { pulled })
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(p, _)| *p)
                .unwrap_or(*guess)
        };
        // The boat gets longer or shorter by coming nearer or going away, which
        // makes it higher or lower too, or by turning, which does not.
        let around = |from: &Pose, n: i32, step: f64, sizes: &[(f64, f64)], turns: &[f64]| {
            let mut poses = Vec::new();
            for &(longer, higher) in sizes {
                for &turn in turns {
                    for dy in -n..=n {
                        for dx in -n..=n {
                            poses.push(Pose {
                                cx: from.cx + f64::from(dx) * step,
                                cy: from.cy + f64::from(dy) * step,
                                len: from.len * longer,
                                size: from.size * higher,
                                angle: from.angle + turn,
                            });
                        }
                    }
                }
            }
            poses
        };
        // The same sizes, but grown from the middle, the bow or the stern.
        let along = |from: &Pose, sizes: &[(f64, f64)]| {
            let mut poses = Vec::new();
            for held in [-0.5, 0.0, 0.5] {
                let (x, y) = from.at(held, 0.0);
                for pose in around(from, 0, 0.0, sizes, &[0.0]) {
                    let (to_x, to_y) = pose.at(held, 0.0);
                    poses.push(Pose {
                        cx: pose.cx + x - to_x,
                        cy: pose.cy + y - to_y,
                        ..pose
                    });
                }
            }
            poses
        };
        // First where it is, on every third sample. Then its place and angle
        // and its size by turns, ever finer.
        let sizes = [
            (0.96, 0.96),
            (0.96, 1.0),
            (1.0, 1.0),
            (1.04, 1.0),
            (1.04, 1.04),
        ];
        let mut pose = best(&around(guess, n, step, &sizes, &[0.0]), 3);
        let mut fine_step = step / 2.0;
        for finer in [2.0, 1.0, 0.7, 0.5, 0.3] {
            let (size, turn) = (0.015 * finer, 0.012 * finer);
            pose = best(
                &around(&pose, 1, fine_step, &[(1.0, 1.0)], &[-turn, 0.0, turn]),
                1,
            );
            let sizes = [1.0 - size, 1.0, 1.0 + size];
            let sizes: Vec<_> = (sizes.iter())
                .flat_map(|&longer| sizes.map(|higher| (longer, higher)))
                .collect();
            // Longer at one end only: the other end may already fit.
            pose = best(&along(&pose, &sizes), 1);
            fine_step = (fine_step / 2.0).max(0.25);
        }
        let (d, seen) = self.misfit(img, &pose, 1);
        (pose, d, seen)
    }
}

/// Whether what moved shows the hull at `pose`, and little of the river and the
/// bank round it.
fn stands_out(img: &Image<'_>, pose: &Pose) -> bool {
    // The mean over a part of the picture, given in boat lengths along the boat
    // and up from it.
    let moved = |along: (f64, f64), up: (f64, f64)| {
        let at = |(from, to): (f64, f64), i: usize| from + (to - from) * i as f64 / 20.0;
        let seen: Vec<_> = (0..21 * 21)
            .map(|i| pose.at(at(along, i % 21), at(up, i / 21)))
            .filter_map(|(x, y)| img.spot(x, y)?.moved.map(f64::from))
            .collect();
        (
            seen.iter().sum::<f64>() / seen.len().max(1) as f64,
            seen.len(),
        )
    };
    let (hull, known) = moved((-0.48, 0.48), (-0.04, 0.0));
    let ends = [(-1.0, -0.6), (0.6, 1.0)].map(|along| moved(along, (-0.3, 0.0)));
    let round = 0.5 * (ends[0].0 + ends[1].0);
    known >= 21 * 21 / 2 && hull >= HULL_MOVED && round <= ROUND_MOVED * hull
}

impl Limits {
    /// How unsure a match is: 0 (sure) … 1 (this is not the boat any more).
    fn doubt(&self, misfit: f64, there: f64) -> f64 {
        let poor = (misfit - self.good_misfit) / (self.lost_misfit - self.good_misfit);
        let gone = (self.good_there - there) / (self.good_there - self.lost_there);
        poor.max(gone).clamp(0.0, 1.0)
    }
}

/// A frame's number, its misfit and how much of the boat was there.
type Fit = (u64, f64, f64);

/// The last frame where the boat fitted about as well as it usually did.
fn last_good(fits: &[Fit]) -> Option<u64> {
    let usual = |value: fn(&Fit) -> f64| {
        let mut all: Vec<f64> = fits.iter().map(value).collect();
        all.sort_by(f64::total_cmp);
        all.get(all.len() / 2).copied()
    };
    let (misfit, there) = (usual(|f| f.1)?, usual(|f| f.2)?);
    let good = |f: &&Fit| f.1 <= 1.15 * misfit && f.2 >= 0.95 * there;
    fits.iter().rev().find(good).map(|f| f.0)
}

/// The boat's length in every frame so far, to notice when it shrinks to a dot.
struct Lengths {
    seen: Vec<(u64, f64)>,
    longest: f64,
}

impl Lengths {
    fn new(frame: u64, len: f64) -> Self {
        Self {
            seen: vec![(frame, len)],
            longest: len,
        }
    }

    /// Adds a frame. Once the boat is only a dot, returns [`Self::whole`].
    fn shrunk_since(&mut self, frame: u64, len: f64) -> Option<u64> {
        self.seen.push((frame, len));
        self.longest = self.longest.max(len);
        let dot = len < DOT_PX && len < DOT_SHARE * self.longest;
        if !dot && len >= MIN_PX {
            return None;
        }
        self.whole()
    }

    /// The last frame before the boat began to shrink to what it is now; the
    /// latest one if it did not.
    fn whole(&self) -> Option<u64> {
        // Back to where the boat was last at its full length. A step the other
        // way means it had been shorter before that, for instance in a turn.
        let mut peak = 0.0f64;
        let falling = self.seen.iter().rev().take_while(|(_, l)| {
            let same = *l >= peak - 0.1 * self.longest;
            peak = peak.max(*l);
            same
        });
        let falling: Vec<_> = falling.collect();
        let whole = falling.iter().find(|(_, l)| *l >= 0.95 * peak);
        whole.map(|(f, _)| *f)
    }
}

fn run(job: &TrackJob, cancel: &AtomicBool, sink: &impl Fn(TrackEvent)) -> String {
    let options = DecodeOptions {
        max_width: Some(960),
        cache_radius: SPEED_FRAMES + 2,
        cache_budget_bytes: 128 << 20,
        hardware: false,
        proxy_epoch: 0,
    };
    // Going backwards each step would seek to the previous keyframe and decode
    // forwards again; a deep cache keeps those frames.
    let options = if job.backward() {
        DecodeOptions {
            cache_radius: 72,
            cache_budget_bytes: 384 << 20,
            ..options
        }
    } else {
        options
    };
    // The camera may not have stood still, or the clip may be too short.
    let key = Stretch {
        path: job.path.clone(),
        lens: job.lens,
        first: job.clip.0,
        last: job.clip.1,
    };
    let river = solid::learn(&key, cancel).ok().filter(|r| r.is_steady());
    let mut decoder = match open_decoder(&job.path, options) {
        Ok(d) => d,
        Err(e) => return format!("Tracking failed: {e}"),
    };
    let shown = |frame| straighten(frame, job.lens);
    let frame_at = |n: u64| decoder.frame(n).ok().map(shown);
    if let Some(river) = river {
        let still = StillCamera(&river);
        return follow(job, cancel, sink, still, frame_at);
    }
    let path = camera::learn(&key, cancel, |done| {
        sink(TrackEvent::Preparing { progress: done });
    });
    // A boat that fills the picture needs less detail.
    let across = f64::from((job.start.bow.x - job.start.stern.x).abs());
    let width = (BOAT_WIDTH / across.max(0.01))
        .clamp(0.25 * f64::from(solid::WIDTH), f64::from(solid::WIDTH));
    let small = open_decoder(
        &job.path,
        DecodeOptions {
            max_width: Some(width as u32),
            ..options
        },
    );
    match (path, small) {
        (Ok(path), Ok(mut small)) => {
            let moving = MovingCamera::new(&path, job.clip, |n| small.frame(n).ok().map(shown));
            follow(job, cancel, sink, moving, frame_at)
        }
        _ => follow(job, cancel, sink, UnknownCamera, frame_at),
    }
}

/// What is known of the camera and of the river it filmed.
trait Surroundings {
    /// Whether the camera's own movement is known where it moves, so that the
    /// boat's can be told from it.
    const FOLLOWED: bool = false;
    /// Where the things in one frame are in another.
    fn warp(&self, _from: u64, _to: u64) -> Warp {
        Warp::IDENTITY
    }
    /// What is not just the river or its bank in this frame. The boat is about
    /// at `boat` and goes on by `speed` each frame, past the bank.
    fn moved(
        &mut self,
        _n: u64,
        _frame: &RgbaFrame,
        _boat: &Pose,
        _speed: (f64, f64),
    ) -> Option<Mask> {
        None
    }
}

/// Nothing at all.
struct UnknownCamera;

impl Surroundings for UnknownCamera {}

/// A camera on a tripod: the river is the same in all frames.
struct StillCamera<'a>(&'a River);

impl Surroundings for StillCamera<'_> {
    fn moved(
        &mut self,
        _n: u64,
        frame: &RgbaFrame,
        _boat: &Pose,
        _speed: (f64, f64),
    ) -> Option<Mask> {
        Some(self.0.boat_in(frame, 0.5))
    }
}

/// A camera that turns and zooms: the river is what the frames before and after
/// show of it, laid over the one in question.
struct MovingCamera<'a, F> {
    path: &'a camera::Path,
    clip: (u64, u64),
    /// Small pictures of the clip.
    small: F,
    seen: Vec<(u64, RgbaFrame)>,
}

impl<'a, F: FnMut(u64) -> Option<RgbaFrame>> MovingCamera<'a, F> {
    /// So many of the camera's pictures on either side may be looked at, two
    /// seconds …
    const REACH: u64 = 60;
    /// … but only so many of those, spread evenly.
    const MOST: usize = 40;

    fn new(path: &'a camera::Path, clip: (u64, u64), small: F) -> Self {
        Self {
            path,
            clip,
            small,
            seen: Vec::new(),
        }
    }

    /// The frames that show some of what is at these places in frame `n`.
    fn showing(&self, n: u64, places: &[(f64, f64)]) -> Vec<u64> {
        let every = self.path.step();
        let middle = n / every;
        let shows = |f: &u64| {
            let inside = |t: f64| (0.0..=1.0).contains(&t);
            let warp = self.path.warp(n, *f);
            (self.clip.0..=self.clip.1).contains(f)
                && self.path.is_followed(*f, n)
                && (places.iter().filter_map(|p| warp.at(p.0, p.1)))
                    .any(|(x, y)| inside(x) && inside(y))
        };
        let all: Vec<u64> = (middle.saturating_sub(Self::REACH)..=middle + Self::REACH)
            .map(|i| i * every)
            .filter(shows)
            .collect();
        let count = all.len().min(Self::MOST);
        (0..count)
            .map(|i| all[i * (all.len() - 1) / (count - 1).max(1)])
            .collect()
    }
}

impl<F: FnMut(u64) -> Option<RgbaFrame>> Surroundings for MovingCamera<'_, F> {
    const FOLLOWED: bool = true;

    fn warp(&self, from: u64, to: u64) -> Warp {
        self.path.warp(from, to)
    }

    fn moved(&mut self, n: u64, frame: &RgbaFrame, boat: &Pose, speed: (f64, f64)) -> Option<Mask> {
        let (w, h) = (f64::from(frame.width), f64::from(frame.height));
        let places = [boat.bow(), (boat.cx, boat.cy), boat.stern()].map(|(x, y)| (x / w, y / h));
        let wanted = self.showing(n, &places);
        let near = (Self::REACH + 2) * self.path.step();
        self.seen.retain(|(f, _)| f.abs_diff(n) <= near);
        let mut over = Vec::with_capacity(wanted.len());
        for &f in &wanted {
            let known = self.seen.iter().find(|(s, _)| *s == f);
            let picture = match known {
                Some((_, picture)) => picture.clone(),
                None => {
                    let picture = (self.small)(f)?;
                    self.seen.push((f, picture.clone()));
                    picture
                }
            };
            over.push((picture, self.path.warp(n, f)));
        }
        // Where the boat was then, there is no river to see.
        let (c, s) = (boat.angle.cos(), boat.angle.sin());
        let hidden = |k: usize, x: f64, y: f64| {
            let on = wanted[k] as f64 - n as f64;
            let dx = x * w - boat.cx - speed.0 * on;
            let dy = y * h - boat.cy - speed.1 * on;
            let (along, down) = (dx * c + dy * s, (dy * c - dx * s) * c.signum());
            along.abs() < 0.56 * boat.len && (-0.42 * boat.size..0.1 * boat.size).contains(&down)
        };
        // Beyond this nothing is asked.
        let (across, up) = (0.9 * boat.len, 0.25 * boat.len + 0.45 * boat.size);
        let part = NormRect {
            x: ((boat.cx - across) / w) as f32,
            y: ((boat.cy - up) / h) as f32,
            w: (2.0 * across / w) as f32,
            h: (2.0 * up / h) as f32,
        };
        Some(River::from_moving(&over, part, hidden)?.boat_in(frame, 0.5))
    }
}

/// The pose with everything in the picture moved by the camera.
fn carried(pose: &Pose, warp: &Warp, (w, h): (f64, f64)) -> Pose {
    let end = |(x, y): (f64, f64)| warp.at(x / w, y / h).map(|(x, y)| (x * w, y * h));
    let (Some(bow), Some(stern)) = (end(pose.bow()), end(pose.stern())) else {
        return *pose;
    };
    let there = Pose::from_ends(bow, stern);
    Pose {
        size: pose.size * there.len / pose.len.max(4.0),
        ..there
    }
}

/// How far the boat goes from frame to frame past the bank, just after the
/// keyframe: the speed at which most of what is there goes on together, better
/// than it would stay where it is. `None` if nothing does.
fn first_speed(
    job: &TrackJob,
    around: &impl Surroundings,
    first: &RgbaFrame,
    start: &Pose,
    frame_at: &mut impl FnMut(u64) -> Option<RgbaFrame>,
) -> Option<(f64, f64)> {
    /// So much nearer to the first colour, of 255, for a grid point on average.
    const LEAST_GAIN: f64 = 2.0;
    const ALONG: i32 = 60;
    const UP: i32 = 4;
    let count = SPEED_FRAMES.min(job.end.abs_diff(job.start.frame));
    if count < 3 {
        return None;
    }
    let mut seen = Vec::new();
    let (mut pose, mut last) = (*start, job.start.frame);
    for k in 1..=count {
        let n = if job.backward() {
            job.start.frame - k
        } else {
            job.start.frame + k
        };
        let img = frame_at(n)?;
        let size = (f64::from(img.width), f64::from(img.height));
        pose = carried(&pose, &around.warp(last, n), size);
        last = n;
        seen.push((k as f64, img, pose));
    }
    let first = Image::new(first);
    let grid: Vec<_> = (grid().into_iter())
        .filter(|(u, v)| u.abs() < 0.5 && *v < 0.05)
        .filter_map(|(u, v)| {
            let (x, y) = start.at(u, v);
            Some(((u, v), first.rgb(x, y)?))
        })
        .collect();
    // How far every point is from its first colour at this speed.
    let away = |x: f64, y: f64| -> Vec<f64> {
        let mut sums = vec![(0.0, 0.0); grid.len()];
        for (k, img, pose) in &seen {
            let img = Image::new(img);
            let there = Pose {
                cx: pose.cx + x * k * pose.len,
                cy: pose.cy + y * k * pose.len,
                ..*pose
            };
            let place = there.places();
            for (sum, ((u, v), was)) in sums.iter_mut().zip(&grid) {
                let (x, y) = place(*u, *v);
                if let Some(is) = img.rgb(x, y) {
                    let d: f32 = (0..3).map(|c| (is[c] - was[c]).abs()).sum();
                    sum.0 += (f64::from(d) / 3.0).min(COLOUR_DIFF);
                    sum.1 += 1.0;
                }
            }
        }
        // Seldom in the picture is no better than a poor match.
        let least = 0.5 * seen.len() as f64;
        let mean = |(d, n): (f64, f64)| if n < least { COLOUR_DIFF } else { d / n };
        sums.into_iter().map(mean).collect()
    };
    let still = away(0.0, 0.0);
    let step = MOST_SPEED / f64::from(ALONG);
    let speeds: Vec<(f64, f64)> = (-UP..=UP)
        .flat_map(|y| (-ALONG..=ALONG).map(move |x| (f64::from(x) * step, f64::from(y) * step)))
        .collect();
    let gain = |&(x, y): &(f64, f64)| {
        let better = still.iter().zip(away(x, y)).map(|(s, d)| (s - d).max(0.0));
        better.sum::<f64>() / grid.len().max(1) as f64
    };
    let (best, gain) = (speeds.par_iter())
        .map(|s| (s, gain(s)))
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    (gain >= LEAST_GAIN).then_some((best.0 * start.len, best.1 * start.len))
}

/// Tracks the boat through the pictures `frame_at` gives. Returns how it ended.
fn follow<S: Surroundings>(
    job: &TrackJob,
    cancel: &AtomicBool,
    sink: &impl Fn(TrackEvent),
    mut around: S,
    mut frame_at: impl FnMut(u64) -> Option<RgbaFrame>,
) -> String {
    let step = job.step.max(1);
    let followed = S::FOLLOWED;
    let Some(first) = frame_at(job.start.frame) else {
        return "Tracking failed: could not decode the keyframe".into();
    };
    let (fw, fh) = (f64::from(first.width), f64::from(first.height));
    let to_px = |p: Pt| (f64::from(p.x) * fw, f64::from(p.y) * fh);
    let to_pt = |(x, y): (f64, f64)| Pt {
        x: (x / fw) as f32,
        y: (y / fh) as f32,
    };
    let mut pose = Pose::from_ends(to_px(job.start.bow), to_px(job.start.stern));
    // Against the bank, a boat keeps its speed.
    let back = job.backward();
    // By frame number, not in the order they are looked at.
    let ahead = |(x, y): (f64, f64)| if back { (-x, -y) } else { (x, y) };
    let speed = if followed {
        first_speed(job, &around, &first, &pose, &mut frame_at)
    } else {
        None
    };
    // What stands still cannot be the boat.
    let first_moved = around.moved(
        job.start.frame,
        &first,
        &pose,
        ahead(speed.unwrap_or_default()),
    );
    let image = Image::with_moved(&first, first_moved.as_ref(), followed);
    let clear = stands_out(&image, &pose);
    let limits = if followed {
        FOLLOWED
    } else if clear {
        BY_MOVEMENT
    } else {
        BY_COLOURS
    };
    let image = if clear || followed {
        image
    } else {
        Image::new(&first)
    };
    let mut looks = Looks::learn(&image, &pose);
    if !looks.anchor.known.contains(&true) {
        return "Tracking failed: the keyframe's boat is outside the picture".into();
    }
    if looks.anchor.total() < 1.0 {
        return "Tracking failed: the keyframe's boat has the same colours as the water".into();
    }
    // Per-frame motion, growth and turn, for predicting the next pose.
    let known_speed = speed.is_some();
    let ((mut vx, mut vy), mut turn) = (speed.unwrap_or_default(), 0.0f64);
    let (mut longer, mut bigger) = (1.0f64, 1.0f64);

    let mut lengths = Lengths::new(job.start.frame, pose.len);
    let mut fits = Vec::new();
    let mut lost = None;
    // Frames in a row without the boat.
    let mut missing = 0;

    let total = job.end.abs_diff(job.start.frame).max(1);
    let mut batch = Vec::new();
    let mut frame = job.start.frame;
    let mut emitted = 0usize;
    // The most doubtful match since the last emitted key, for that key's score.
    let mut worst = 0.0f64;
    // The frame from which on every point is to check, however well it fits.
    let mut shaken = None;
    let reason = loop {
        if cancel.load(Ordering::Relaxed) {
            break "stopped".to_owned();
        }
        if frame == job.end {
            break if back {
                "reached the clip's in point".to_owned()
            } else {
                "reached the end of the range".to_owned()
            };
        }
        let next = if back { frame - 1 } else { frame + 1 };
        let Some(img) = frame_at(next) else {
            break "decode error".to_owned();
        };
        // Where it would be if only the camera had moved; its own motion comes
        // on top.
        let before = carried(&pose, &around.warp(frame, next), (fw, fh));
        let guess = Pose {
            cx: before.cx + vx,
            cy: before.cy + vy,
            len: before.len * longer,
            size: before.size * bigger,
            angle: before.angle + turn,
        };
        let moved = if clear || followed {
            around.moved(next, &img, &guess, ahead((vx, vy)))
        } else {
            None
        };
        let image = Image::with_moved(&img, moved.as_ref(), followed);
        // Search far enough for fast boats, scaled with how big the boat looks.
        // How fast it goes is not known yet in the first frames.
        let new = if known_speed {
            0.0
        } else {
            1.0 - (frame.abs_diff(job.start.frame) as f64 / 3.0).min(1.0)
        };
        let least = if clear { 2.0 } else { 6.0 };
        let reach = vx.hypot(vy) * 0.8 + guess.len * (0.06 + 0.06 * new);
        let hop_pull = if followed {
            FOLLOWED_PULL
        } else if clear {
            HOP_PULL
        } else {
            0.0
        };
        let hop_pull = hop_pull * (1.0 - new);
        let (found, misfit, seen) =
            looks.find(&image, &before, &guess, reach.clamp(least, 60.0), hop_pull);
        if seen < MIN_VISIBLE {
            break format!("the boat left the picture at frame {next}");
        }
        let there = looks.anchor.there(&image, &looks.colours, &found);
        // Spray and wake beyond an end make the boat look longer than it is.
        let mut found = found;
        let mut past_end = false;
        if clear {
            for side in [-1.0, 1.0] {
                let empty = |p: &Pose| looks.end(&image, p, side).is_some_and(|e| e < END_BOAT);
                if empty(&found) {
                    found = found.trimmed(side, TRIM);
                    past_end |= empty(&found);
                }
            }
        }
        let doubt = limits.doubt(misfit, there);
        if followed && doubt >= 1.0 {
            found = Pose {
                len: before.len,
                size: before.size,
                angle: before.angle,
                ..guess
            };
        }
        missing = if doubt >= 1.0 { missing + 1 } else { 0 };
        let since = if missing >= limits.patience {
            // Hidden bit by bit, it seems to shrink before it fits badly. Where
            // it is known what moved, it fits badly at once, and one that
            // shrinks only paddles away.
            let whole = lengths.whole().filter(|_| !clear);
            let good = last_good(&fits).into_iter().chain(whole);
            let earliest = good.min_by_key(|f| f.abs_diff(job.start.frame));
            Some(earliest.unwrap_or(job.start.frame))
        } else {
            lengths.shrunk_since(next, found.len)
        };
        if let Some(since) = since {
            lost = Some((since, frame));
            break format!(
                "lost the boat at frame {since}, the points after it are marked to check: add a keyframe there and track again"
            );
        }
        fits.push((next, misfit, there));
        // Smooth the motion model so one noisy match does not throw the next guess.
        vx = 0.6 * vx + 0.4 * (found.cx - before.cx);
        vy = 0.6 * vy + 0.4 * (found.cy - before.cy);
        longer = 0.7 * longer + 0.3 * (found.len / before.len);
        bigger = 0.7 * bigger + 0.3 * (found.size / before.size);
        turn = 0.7 * turn + 0.3 * (found.angle - before.angle);
        pose = found;
        if there >= LEARN_THERE && (doubt < LEARN_DOUBT || !clear) {
            looks.keep_up(&image, &pose);
        }
        frame = next;
        if clear && doubt >= SHAKEN_DOUBT {
            shaken.get_or_insert(frame);
        }
        worst = worst.max(doubt);
        if shaken.is_some() || past_end {
            worst = worst.max(SHAKEN_DOUBT);
        }
        let on_step = frame.abs_diff(job.start.frame).is_multiple_of(step);
        if (on_step && (frame != job.end || job.key_at_end)) || (frame == job.end && job.key_at_end)
        {
            emitted += 1;
            batch.push(HullKeyFrame {
                frame,
                bow: to_pt(pose.bow()),
                stern: to_pt(pose.stern()),
                score: Some(1.0 - worst as f32),
            });
            worst = 0.0;
        }
        if batch.len() >= 5 {
            let progress = frame.abs_diff(job.start.frame) as f32 / total as f32;
            sink(TrackEvent::Keys {
                keys: std::mem::take(&mut batch),
                progress,
            });
        }
    };
    if !batch.is_empty() {
        sink(TrackEvent::Keys {
            keys: batch,
            progress: 1.0,
        });
    }
    if let Some((after, last)) = lost {
        sink(TrackEvent::Doubtful { after, last });
    }
    let check = match shaken {
        Some(frame) if lost.is_none() => {
            format!("; the boat was hard to see at frame {frame}, check the points after it")
        }
        _ => String::new(),
    };
    format!("Auto-track: {emitted} keyframes, {reason}{check}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Like [`scene`], with the boat turned so that only `share` of its length
    /// shows. It stays as high as before.
    fn turned(cx: f64, share: f64) -> RgbaFrame {
        let (w, h) = (480u32, 160u32);
        let side_on = scene(w, h, 240.0, 80.0, 100.0);
        let water = scene(w, h, -200.0, 80.0, 100.0);
        let mut px = water.pixels().to_vec();
        for y in 0..h as usize {
            for x in 0..w as usize {
                let from = 240.0 + (x as f64 - cx) / share;
                if (from - 240.0).abs() < 50.0 {
                    let (to, from) = (
                        (y * w as usize + x) * 4,
                        (y * w as usize + from as usize) * 4,
                    );
                    px[to..to + 4].copy_from_slice(&side_on.pixels()[from..from + 4]);
                }
            }
        }
        RgbaFrame::new(w, h, px)
    }

    /// Grey, noisy water with a red-and-blue boat of length `len` centred at
    /// `(cx, cy)`, optionally partly off the right edge.
    fn scene(w: u32, h: u32, cx: f64, cy: f64, len: f64) -> RgbaFrame {
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let n = ((x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)) >> 27) as u8;
                let (u, v) = ((f64::from(x) - cx) / len, (f64::from(y) - cy) / len);
                let c = if u.abs() < 0.5 && v.abs() < 0.06 {
                    if u < 0.0 {
                        [220, 40, 40]
                    } else {
                        [40, 70, 220]
                    }
                } else if u.abs() < 0.08 && (-0.3..0.0).contains(&v) {
                    [30, 30, 30] // paddler
                } else {
                    [90 + n, 95 + n, 100 + n]
                };
                px.extend([c[0], c[1], c[2], 255]);
            }
        }
        RgbaFrame::new(w, h, px)
    }

    /// Tracks a boat drawn 100 px long side-on, 2 px further right per frame,
    /// through `frames` pictures. Returns its keys, as the app would mark them,
    /// and how the track ended.
    fn track(frames: u64, picture: impl Fn(u64) -> RgbaFrame) -> (Vec<HullKeyFrame>, String) {
        let at = |x: f32| Pt {
            x: x / 480.0,
            y: 0.5,
        };
        track_from((at(110.0), at(10.0)), frames, None, picture)
    }

    /// The same twice: by colours only, and with what the app learns of the
    /// river from the whole clip. The water of a [`scene`] stands still.
    fn track_both_ways(
        frames: u64,
        picture: impl Fn(u64) -> RgbaFrame,
    ) -> [(&'static str, Vec<HullKeyFrame>, String); 2] {
        let pictures: Vec<_> = (0..=frames).map(picture).collect();
        let picture = |n: u64| pictures[n as usize].clone();
        let sample: Vec<_> = (0..25).map(|i| picture(i * frames / 24)).collect();
        let river = River::from_frames(&sample).expect("river");
        let at = |x: f32| Pt {
            x: x / 480.0,
            y: 0.5,
        };
        [
            ("by colours", None),
            ("by movement", Some(&river).filter(|r| r.is_steady())),
        ]
        .map(|(how, river)| {
            let (keys, end) = track_from((at(110.0), at(10.0)), frames, river, picture);
            (how, keys, end)
        })
    }

    /// The same for any boat with its bow and stern at `ends` in the first
    /// picture, and with what is known of the river.
    fn track_from(
        ends: (Pt, Pt),
        frames: u64,
        river: Option<&River>,
        picture: impl Fn(u64) -> RgbaFrame,
    ) -> (Vec<HullKeyFrame>, String) {
        match river {
            Some(r) => track_in(ends, frames, StillCamera(r), picture),
            None => track_in(ends, frames, UnknownCamera, picture),
        }
    }

    fn track_in(
        ends: (Pt, Pt),
        frames: u64,
        around: impl Surroundings,
        picture: impl Fn(u64) -> RgbaFrame,
    ) -> (Vec<HullKeyFrame>, String) {
        let job = TrackJob {
            path: PathBuf::new(),
            lens: None,
            start: HullKeyFrame::manual(0, ends.0, ends.1),
            end: frames,
            step: 5,
            key_at_end: true,
            clip: (0, frames),
        };
        let clip = std::cell::RefCell::new(crate::model::ClipCut::new(
            crate::model::ClipId(1),
            crate::model::SourceId(1),
        ));
        let sink = |e: TrackEvent| match e {
            TrackEvent::Keys { keys, .. } => clip.borrow_mut().hull_keys.extend(keys),
            TrackEvent::Doubtful { after, last } => clip.borrow_mut().doubt_hull(after, last),
            TrackEvent::Preparing { .. } | TrackEvent::Finished { .. } => {}
        };
        let stop = AtomicBool::new(false);
        let end = follow(&job, &stop, &sink, around, |n| Some(picture(n)));
        (clip.into_inner().hull_keys, end)
    }

    /// How many pixels the worse end of a key made by [`track`] is off.
    fn off(k: &HullKeyFrame) -> f32 {
        let bow = 110.0 + 2.0 * k.frame as f32;
        let ends = (k.bow.x * 480.0 - bow, k.stern.x * 480.0 - (bow - 100.0));
        ends.0.abs().max(ends.1.abs())
    }

    /// Smooth noise, 0 to 1.
    fn noise(x: f64, y: f64, seed: u32) -> f64 {
        let at = |i: f64, j: f64| {
            let h = (i as i32 as u32).wrapping_mul(0x9E37_79B1)
                ^ (j as i32 as u32).wrapping_mul(0x85EB_CA77)
                ^ seed.wrapping_mul(0xC2B2_AE3D);
            let h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
            f64::from((h ^ (h >> 13)) >> 16) / 65535.0
        };
        let (i, j) = (x.floor(), y.floor());
        let ease = |t: f64| t * t * (3.0 - 2.0 * t);
        let (s, t) = (ease(x - i), ease(y - j));
        let row = |j: f64| at(i, j) + s * (at(i + 1.0, j) - at(i, j));
        row(j) + t * (row(j + 1.0) - row(j))
    }

    /// Frame `n` of a river that flows to the left with streaks and white
    /// foam, and on it a boat 100 px long with its paddler, for [`track`].
    /// Foam washes along the hull. No boat: `None`.
    fn river(n: u64, boat: Option<f64>, hull: [u8; 3]) -> RgbaFrame {
        let (w, h, t) = (480u32, 160u32, n as f64);
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let (x, y) = (f64::from(x), f64::from(y));
                let streaks = noise((x + 5.0 * t) / 30.0, y / 5.0, 1);
                let chop = noise((x + 7.0 * t) / 9.0, y / 3.0, 2);
                let foam = noise((x + 6.0 * t) / 22.0, y / 4.0, 3);
                let grey = 40.0 + 55.0 * streaks + 35.0 * chop;
                let grey = if foam > 0.78 { 215.0 } else { grey } as u8;
                let mut c = [grey, grey + 6, grey + 2];
                if let Some(cx) = boat {
                    let (u, v) = ((x - cx) / 100.0, (y - 80.0) / 100.0);
                    let slim = 1.0 - (2.0 * u).abs().powi(3);
                    if u.abs() < 0.5 && (-0.07 * slim..0.05 * slim).contains(&v) {
                        c = hull;
                    }
                    let wash = noise((x - 1.5 * cx) / 5.0, y / 3.0 + 0.7 * t, 4);
                    if u.abs() < 0.52 && (0.02..0.07).contains(&v) && wash > 0.55 {
                        c = [225, 232, 230];
                    }
                    if (u - 0.03).abs() < 0.06 && (-0.21..-0.06).contains(&v) {
                        c = [245, 190, 40]; // buoyancy aid
                    }
                    if (u - 0.05).hypot(v + 0.25) < 0.045 {
                        c = [240, 240, 240]; // helmet
                    }
                }
                px.extend([c[0], c[1], c[2], 255]);
            }
        }
        RgbaFrame::new(w, h, px)
    }

    /// Middle and length of the boat of [`bank`]: it comes nearer.
    fn nearer(n: u64) -> (f64, f64) {
        let len = 60.0 * 1.013f64.powi(n as i32);
        (50.0 + 3.5 * (len - 60.0), len)
    }

    /// Where the bow and stern of that boat are.
    fn nearer_ends(n: u64) -> (Pt, Pt) {
        let (cx, len) = nearer(n);
        let at = |x: f64| Pt {
            x: (x / 480.0) as f32,
            y: (90.0 / 160.0) as f32,
        };
        (at(cx + len / 2.0), at(cx - len / 2.0))
    }

    /// How far the worse end of a key is off that boat's, in boat lengths.
    fn off_nearer(k: &HullKeyFrame) -> f64 {
        let ((bow, stern), (_, len)) = (nearer_ends(k.frame), nearer(k.frame));
        let off = |a: Pt, b: Pt| f64::from(a.x - b.x).abs() * 480.0;
        off(k.bow, bow).max(off(k.stern, stern)) / len
    }

    /// Frame `n` of a [`river`] with a far bank full of bushes behind it, some
    /// of them as blue as the boat that comes past. The camera has turned
    /// `pan` pixels. No boat: `boat` is false.
    fn bank(n: u64, boat: bool, pan: f64) -> RgbaFrame {
        let (w, h) = (480usize, 160usize);
        let mut px = river(n, None, [0; 3]).pixels().to_vec();
        let (cx, len) = nearer(n);
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f64, y as f64);
                let mut c = None;
                if y < 86 {
                    let leaf = noise((fx + pan) / 7.0, fy / 6.0, 6);
                    let bush = noise((fx + pan) / 25.0, fy / 20.0, 7);
                    c = Some(if bush > 0.6 {
                        [25, 70, (170.0 + 70.0 * leaf) as u8]
                    } else {
                        let l = 40.0 + 90.0 * leaf;
                        [l as u8, (l * 0.85) as u8, (l * 0.6) as u8]
                    });
                }
                if boat {
                    let (u, v) = ((fx - cx) / len, (fy - 90.0) / len);
                    let slim = 1.0 - (2.0 * u).abs().powi(3);
                    if (u - 0.05).hypot(v + 0.25) < 0.045 {
                        c = Some([235, 235, 235]); // helmet
                    } else if (u - 0.03).abs() < 0.06 && (-0.21..-0.06).contains(&v) {
                        c = Some([35, 35, 35]); // paddler
                    }
                    if u.abs() < 0.5 && (-0.08 * slim..0.05 * slim).contains(&v) {
                        c = Some([30, 75, 225]);
                    }
                }
                if let Some(c) = c {
                    px[(y * w + x) * 4..][..3].copy_from_slice(&c);
                }
            }
        }
        RgbaFrame::new(w as u32, h as u32, px)
    }

    /// What the app learns of the river from a clip of such frames, which goes
    /// on for a while after the boat has left the picture.
    fn learn_bank(pan: f64) -> River {
        let frame = |i: u64| bank(i * 8, true, pan * (i * 8) as f64);
        River::from_frames(&(0..25).map(frame).collect::<Vec<_>>()).expect("river")
    }

    #[test]
    fn follows_a_boat_past_a_bank_that_stands_still() {
        let river = learn_bank(0.0);
        let track = |river| track_from(nearer_ends(0), 85, river, |n| bank(n, true, 0.0));
        // By colours only, it sticks to the bushes.
        assert!(track(None).1.contains("lost the boat at frame"));
        let (keys, end) = track(Some(&river));
        assert!(!end.contains("lost"), "{end}");
        assert!(keys.len() >= 15, "{} keys, {end}", keys.len());
        for k in &keys {
            let off = off_nearer(k);
            assert!(off < 0.1, "frame {}: {off:.2} boat lengths off", k.frame);
            assert!(!k.is_doubtful(), "frame {}", k.frame);
        }
    }

    #[test]
    fn a_boat_hidden_for_a_moment_leaves_the_points_after_it_to_check() {
        // A wave hides all of it in frames 40 to 42.
        let river = learn_bank(0.0);
        let (keys, end) = track_from(nearer_ends(0), 85, Some(&river), |n| {
            bank(n, !(40..43).contains(&n), 0.0)
        });
        assert!(end.contains("hard to see at frame 4"), "{end}");
        for k in &keys {
            assert_eq!(k.is_doubtful(), k.frame >= 40, "frame {}", k.frame);
        }
        assert!(keys.iter().any(|k| k.frame > 60), "{end}");
    }

    #[test]
    fn a_boat_that_vanishes_is_lost_past_a_bank_too() {
        let river = learn_bank(0.0);
        let (keys, end) = track_from(nearer_ends(0), 85, Some(&river), |n| bank(n, n < 40, 0.0));
        assert!(end.contains("lost the boat"), "{end}");
        for k in &keys {
            assert_eq!(k.is_doubtful(), k.frame >= 40, "frame {}", k.frame);
        }
    }

    #[test]
    fn an_end_that_is_not_boat_is_noticed_and_moved_in() {
        let river = learn_bank(0.0);
        // No foam near the ends in this one.
        let img = bank(40, true, 0.0);
        let moved = river.boat_in(&img, 0.5);
        let img = Image::with_moved(&img, Some(&moved), false);
        let to_px = |p: Pt| (f64::from(p.x) * 480.0, f64::from(p.y) * 160.0);
        let (bow, stern) = nearer_ends(40);
        let boat = Pose::from_ends(to_px(bow), to_px(stern));
        let looks = Looks::learn(&img, &boat);
        for side in [-1.0, 1.0] {
            let end = |p: &Pose| looks.end(&img, p, side).expect("inside the picture");
            assert!(end(&boat) > 0.4, "{side}: {}", end(&boat));
            // A quarter longer than it is.
            let long = boat.trimmed(side, -0.25);
            assert!(end(&long) < END_BOAT, "{side}: {}", end(&long));
            // Only the end in question moves.
            let back = long.trimmed(side, 0.2);
            for (a, b) in [(back.bow(), boat.bow()), (back.stern(), boat.stern())] {
                assert!((a.0 - b.0).hypot(a.1 - b.1) < 1e-6, "{side}: {a:?} {b:?}");
            }
        }
        // Outside the picture there is nothing to tell.
        let gone = Pose { cx: 480.0, ..boat };
        assert_eq!(looks.end(&img, &gone, 1.0), None);
    }

    /// How a camera that turns by `pan` pixels a frame along [`bank`] moved.
    fn learn_path(pan: f64) -> camera::Path {
        let mut watch = camera::Watch::default();
        let frame = |n: u64| bank(n, true, pan * n as f64);
        watch.add(&(0..86).map(frame).collect::<Vec<_>>());
        watch.finish(0, 1).expect("a path")
    }

    #[test]
    fn follows_a_boat_that_the_camera_turns_with() {
        let path = learn_path(3.0);
        assert!(!path.is_still() && path.is_followed(0, 85));
        let picture = |n| bank(n, true, 3.0 * n as f64);
        let around = MovingCamera::new(&path, (0, 85), |n| Some(picture(n)));
        let (keys, end) = track_in(nearer_ends(0), 85, around, picture);
        assert!(!end.contains("lost"), "{end}");
        assert!(keys.len() >= 15, "{} keys, {end}", keys.len());
        for k in &keys {
            let off = off_nearer(k);
            // Its edges are less clear than past a river that was learned, so
            // the ends drift slowly.
            let most = if k.frame <= 30 { 0.1 } else { 0.2 };
            assert!(off < most, "frame {}: {off:.2} boat lengths off", k.frame);
        }
    }

    #[test]
    fn a_boat_that_vanishes_is_lost_with_a_turning_camera_too() {
        let path = learn_path(3.0);
        let picture = |n| bank(n, n < 40, 3.0 * n as f64);
        let around = MovingCamera::new(&path, (0, 85), |n| Some(picture(n)));
        let (keys, end) = track_in(nearer_ends(0), 85, around, picture);
        assert!(end.contains("lost the boat"), "{end}");
        for k in keys.iter().filter(|k| k.frame > 45) {
            assert!(k.is_doubtful(), "frame {}", k.frame);
        }
    }

    #[test]
    fn a_river_is_only_learned_when_the_camera_stands_still() {
        let still = learn_bank(0.0);
        assert!(still.is_steady());
        for n in [0, 30, 60] {
            let img = bank(n, true, 0.0);
            let moved = still.boat_in(&img, 0.5);
            let to_px = |p: Pt| (f64::from(p.x) * 480.0, f64::from(p.y) * 160.0);
            let (bow, stern) = nearer_ends(n);
            let pose = Pose::from_ends(to_px(bow), to_px(stern));
            let img = Image::with_moved(&img, Some(&moved), false);
            assert!(stands_out(&img, &pose), "frame {n}");
            // Where there is only bank and water, nothing does.
            let empty = Pose {
                cx: 480.0 - pose.cx,
                ..pose
            };
            assert!(n == 60 || !stands_out(&img, &empty), "frame {n}, no boat");
        }
        for pan in [0.25, 3.0] {
            assert!(!learn_bank(pan).is_steady(), "{pan} px per frame");
        }
    }

    #[test]
    fn stays_on_the_boat_on_moving_water() {
        for hull in [[205, 45, 40], [120, 60, 170], [235, 235, 230]] {
            let (keys, end) = track(150, |n| river(n, Some(60.0 + 2.0 * n as f64), hull));
            assert!(end.contains("reached the end"), "{hull:?}: {end}");
            assert_eq!(keys.len(), 30);
            for k in &keys {
                assert!(
                    off(k) < 10.0,
                    "{hull:?}: frame {} {} px off",
                    k.frame,
                    off(k)
                );
                assert!(!k.is_doubtful(), "{hull:?}: frame {}", k.frame);
            }
        }
    }

    #[test]
    fn a_boat_that_is_gone_is_not_called_sure() {
        // Behind a rock wider than the boat, and gone from one frame to the next.
        let rock = |n: u64| {
            let f = river(n, Some(60.0 + 2.0 * n as f64), [205, 45, 40]);
            let mut px = f.pixels().to_vec();
            for (y, row) in px.as_chunks_mut::<{ 480 * 4 }>().0.iter_mut().enumerate() {
                for (x, p) in row.as_chunks_mut::<4>().0[230..380].iter_mut().enumerate() {
                    let c = (80.0 + 60.0 * noise(x as f64 / 12.0, y as f64 / 9.0, 5)) as u8;
                    *p = [c, c, c - 8, 255];
                }
            }
            RgbaFrame::new(480, 160, px)
        };
        let vanished = |n: u64| {
            let boat = (n < 60).then_some(60.0 + 2.0 * n as f64);
            river(n, boat, [205, 45, 40])
        };
        for (what, (keys, end)) in [("rock", track(150, rock)), ("gone", track(150, vanished))] {
            assert!(end.contains("lost the boat"), "{what}: {end}");
            let sure: Vec<_> = keys.iter().filter(|k| !k.is_doubtful()).collect();
            assert!(sure.len() >= 10, "{what}: {} sure", sure.len());
            for k in sure {
                assert!(off(k) < 10.0, "{what}: frame {} {} px off", k.frame, off(k));
                assert!(k.frame <= 90, "{what}: sure of frame {}", k.frame);
            }
        }
    }

    #[test]
    fn a_post_in_front_of_the_boat_does_not_stop_it() {
        // White, and across the whole height of the boat.
        for (how, keys, end) in track_both_ways(150, |n| {
            let f = scene(480, 160, 60.0 + 2.0 * n as f64, 80.0, 100.0);
            let mut px = f.pixels().to_vec();
            for p in px.as_chunks_mut::<{ 480 * 4 }>().0 {
                p[190 * 4..197 * 4].fill(250);
            }
            RgbaFrame::new(480, 160, px)
        }) {
            assert!(end.contains("reached the end"), "{how}: {end}");
            for k in &keys {
                assert!(off(k) < 12.0, "{how}: frame {} {} px off", k.frame, off(k));
            }
        }
    }

    #[test]
    fn a_boat_that_shrinks_to_a_dot_is_lost_and_its_points_are_to_check() {
        // From frame 40 on it is a tenth shorter in every frame.
        let len = |n: u64| 100.0 * 0.9f64.powi(n.saturating_sub(40) as i32);
        for (how, keys, end) in track_both_ways(150, |n| {
            scene(480, 160, 60.0 + 2.0 * n as f64, 80.0, len(n).max(2.0))
        }) {
            assert!(end.contains("lost the boat"), "{how}: {end}");
            assert!(keys.iter().any(|k| k.is_doubtful()), "{how}");
            let sure: Vec<_> = keys.iter().filter(|k| !k.is_doubtful()).collect();
            assert!(sure.len() > 5, "{how}");
            let last = sure.iter().map(|k| k.frame).max();
            assert!(last <= Some(45), "{how}: sure of a shrunk boat at {last:?}");
        }
    }

    #[test]
    fn a_boat_that_turns_towards_the_camera_is_not_given_up() {
        // Side-on, almost bow-on, and side-on again.
        let share = |n: u64| (n as f64 * 0.025).cos().abs().max(0.2);
        let (keys, end) = track(125, |n| turned(60.0 + 2.0 * n as f64, share(n)));
        assert!(end.contains("reached the end"), "{end}");
        assert!(keys.iter().all(|k| !k.is_doubtful()));
        let len = |k: &HullKeyFrame| f64::from(k.bow.x - k.stern.x) * 480.0;
        let shortest = keys.iter().map(len).fold(f64::MAX, f64::min);
        assert!((15.0..35.0).contains(&shortest), "shortest {shortest}");
        assert!(len(keys.last().expect("key")) > 50.0);
    }

    #[test]
    fn the_shrinking_is_dated_past_small_bounces_but_not_past_a_turn() {
        // A turn that ends half side-on, steady until frame 56, then down to a
        // dot by way of a bounce.
        let mut l = Lengths::new(0, 100.0);
        let turn = (1..=26).map(|i| 100.0 - f64::from((15 - (i - 15i32).abs()) * 5));
        let steady = (0..30).map(|i| 80.0 + f64::from(i % 3));
        let down = [70.0, 50.0, 30.0, 14.0, 17.0, 13.0];
        let mut frame = 0;
        for len in turn.chain(steady).chain(down) {
            frame += 1;
            assert_eq!(l.shrunk_since(frame, len), None, "frame {frame}");
        }
        assert_eq!(l.shrunk_since(63, 9.0), Some(56));
        // A big one that paddles away is not a dot yet; a small one may get
        // shorter still, just not vanish.
        assert_eq!(Lengths::new(0, 300.0).shrunk_since(1, 25.0), None);
        let mut small = Lengths::new(0, 30.0);
        assert_eq!(small.shrunk_since(1, 8.0), None);
        assert_eq!(small.shrunk_since(2, 3.9), Some(0));
    }

    #[test]
    fn follows_a_boat_that_grows_and_leaves_the_picture() {
        let mut pose = Pose::from_ends((140.0, 120.0), (60.0, 120.0));
        let f0 = scene(400, 240, 100.0, 120.0, 80.0);
        let mut looks = Looks::learn(&Image::new(&f0), &pose);
        // Each frame: 9 px right and 5 % bigger, until the bow is off the edge.
        let (mut cx, mut len) = (100.0, 80.0);
        for _ in 0..22 {
            cx += 9.0;
            len *= 1.05;
            let f = scene(400, 240, cx, 120.0, len);
            let img = Image::new(&f);
            let guess = Pose {
                cx: pose.cx + 9.0,
                len: pose.len * 1.05,
                size: pose.size * 1.05,
                ..pose
            };
            let (found, misfit, seen) = looks.find(&img, &pose, &guess, 12.0, 0.0);
            assert!(misfit < BY_COLOURS.lost_misfit && seen > MIN_VISIBLE);
            pose = found;
            looks.keep_up(&img, &pose);
        }
        assert!((pose.cx - cx).abs() < 3.0, "centre {} vs {cx}", pose.cx);
        assert!(
            (pose.len / len - 1.0).abs() < 0.05,
            "length {} vs {len}",
            pose.len
        );
        // The bow is now off the right edge but still placed sensibly.
        assert!(pose.bow().0 > 400.0);
        assert!((pose.bow().0 - (cx + len / 2.0)).abs() < 8.0);
    }
}
