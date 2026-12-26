//! Picture shapes: a part of a video that is square, upright or of any other
//! shape, kept on the boat where there is a track to follow. Only the choice is
//! stored; the part for any frame is worked out on demand.

use serde::{Deserialize, Serialize};

use super::zoom::{MAX_ZOOM, ZoomMode, ZoomPath, boat_around};
use super::{ClipCut, NormRect, Pt};

/// Nothing narrower or wider than this, as width to height.
const NARROWEST: f64 = 0.25;
const WIDEST: f64 = 4.0;
/// Shapes that differ by less are one: 1088 lines are filmed as 1080.
const SAME: f64 = 0.012;
/// Seconds of the track averaged either side of a frame without a zoom path.
const SMOOTHING: f32 = 0.5;

/// The shape of a picture: width to height, such as 3:4.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub width: f32,
    pub height: f32,
}

impl Shape {
    /// Those to choose from, the widest first.
    pub const COMMON: [Self; 8] = [
        Self::of(21, 9),
        Self::of(2, 1),
        Self::of(16, 9),
        Self::of(4, 3),
        Self::of(1, 1),
        Self::of(4, 5),
        Self::of(3, 4),
        Self::of(9, 16),
    ];

    const fn of(width: u8, height: u8) -> Self {
        Self {
            width: width as f32,
            height: height as f32,
        }
    }

    /// `None` for what is no shape, or a mere strip.
    pub fn new(width: f64, height: f64) -> Option<Self> {
        let ratio = width / height;
        let fits = width > 0.0 && height > 0.0 && (NARROWEST..=WIDEST).contains(&ratio);
        fits.then_some(Self {
            width: width as f32,
            height: height as f32,
        })
    }

    /// Reads "3:4", "3x4", "3 / 4" and "1.85". People also write "3.4" for 3:4,
    /// so that is what it means where it can.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().replace(',', ".");
        let number = |s: &str| s.trim().parse::<f64>().ok().filter(|n| n.is_finite());
        let pair = |(a, b): (&str, &str)| Self::new(number(a)?, number(b)?);
        if let Some(parts) = text.split_once([':', 'x', 'X', '×', '/']) {
            return pair(parts);
        }
        let as_pair = text.split_once('.').and_then(pair);
        as_pair.or_else(|| Self::new(number(&text)?, 1.0))
    }

    /// That of a video of `w × h` pixels, by its usual name if it has one.
    pub fn of_video(w: f64, h: f64) -> Option<Self> {
        let own = Self::new((w / h.max(1.0) * 100.0).round() / 100.0, 1.0)?;
        let mut known = Self::COMMON.into_iter();
        Some(
            known
                .find(|s| same_shape(s.ratio(), w / h.max(1.0)))
                .unwrap_or(own),
        )
    }

    /// Width over height.
    pub fn ratio(self) -> f64 {
        f64::from(self.width) / f64::from(self.height).max(1e-6)
    }

    /// Whether it is a shape at all, and not from a damaged file.
    pub fn is_sound(self) -> bool {
        Self::new(self.width.into(), self.height.into()).is_some()
    }

    /// The largest part of this shape of a picture of `w × h` pixels, as parts
    /// of its width and height. In whole pixels, two by two.
    pub fn largest_in(self, w: f64, h: f64) -> (f64, f64) {
        largest(self.ratio(), w, h)
    }
}

impl std::fmt::Display for Shape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.width, self.height)
    }
}

/// Whether two pictures, width over height, have the same shape.
pub fn same_shape(a: f64, b: f64) -> bool {
    (a / b.max(1e-6) - 1.0).abs() < SAME
}

/// [`Shape::largest_in`] for a shape given as width over height.
pub fn largest(ratio: f64, w: f64, h: f64) -> (f64, f64) {
    let own = w / h.max(1.0);
    if same_shape(ratio, own) {
        return (1.0, 1.0);
    }
    let even = |n: f64, most: f64| (2.0 * (n / 2.0).round()).clamp(2.0_f64.min(most), most) / most;
    if ratio < own {
        (even(h * ratio, w), 1.0)
    } else {
        (1.0, even(w / ratio, h))
    }
}

/// The picture shape of a clip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Framing {
    pub shape: Shape,
    /// The middle of the part shown, where there is no track to follow.
    #[serde(default = "middle")]
    pub at: Pt,
    /// Where in the part shown the boat is kept.
    #[serde(default = "middle")]
    pub boat: Pt,
}

fn middle() -> Pt {
    Pt { x: 0.5, y: 0.5 }
}

impl Framing {
    pub fn new(shape: Shape) -> Self {
        Self {
            shape,
            at: middle(),
            boat: middle(),
        }
    }

    pub fn is_sound(&self) -> bool {
        let inside = |p: Pt| (0.0..=1.0).contains(&p.x) && (0.0..=1.0).contains(&p.y);
        self.shape.is_sound() && inside(self.at) && inside(self.boat)
    }
}

/// Which shape the runs of a comparison have.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shapes {
    /// Each its own.
    #[default]
    Own,
    /// All that of the lowest one that is shown.
    Lowest,
    /// Every video whole, whatever shape its clip has.
    Filmed,
    /// All this one.
    All(Shape),
}

impl Shapes {
    pub fn is_own(&self) -> bool {
        *self == Self::Own
    }
}

/// How the runs of a comparison are framed.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Framed {
    pub shapes: Shapes,
    /// They lie over each other, so all show the part the lowest one does.
    pub stacked: bool,
    /// Without zooming in on the boat.
    pub unzoomed: bool,
}

/// The part of a video that is shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    pub rect: NormRect,
    /// It moves with the boat, and does not stay where it is.
    pub follows: bool,
}

/// The part of a `w × h` video at `fps` that is shown of `clip` at `frame`, with
/// its shape and its zoom. `None` is the whole picture, also when a zoom has no
/// track to follow. Outside the tracked span it stays where the track ends.
pub fn part_shown(
    clip: &ClipCut,
    framing: Option<&Framing>,
    zoom: Option<&ZoomPath>,
    frame: u64,
    fps: f64,
    (w, h): (f64, f64),
) -> Option<Part> {
    let (most_w, most_h) = framing.map_or((1.0, 1.0), |f| f.shape.largest_in(w, h));
    let smoothing = zoom.map_or(SMOOTHING, |z| z.smoothing_s);
    // One key is no track yet, only the start of one.
    let tracked = zoom.is_some() || clip.hull_keys.len() >= 2;
    let boat = || boat_around(clip, smoothing, frame, fps, w, h);
    let whole = (most_w, most_h) == (1.0, 1.0);
    if whole && zoom.is_none() {
        return None;
    }
    let Some((middle, len)) = tracked.then(boat).flatten() else {
        // Still, so on whole pixels: nothing gets softer.
        let at = framing.filter(|_| !whole)?.at;
        let from = |at: f32, size: f64, n: f64| {
            let from = (f64::from(at) - size / 2.0).clamp(0.0, 1.0 - size);
            ((from * n).round() / n).clamp(0.0, 1.0 - size) as f32
        };
        let rect = NormRect {
            x: from(at.x, most_w, w),
            y: from(at.y, most_h, h),
            w: most_w as f32,
            h: most_h as f32,
        };
        return Some(Part {
            rect,
            follows: false,
        });
    };
    let closer = match zoom.map(|z| z.mode) {
        Some(ZoomMode::BoatSize { fill }) => len / (f64::from(fill.clamp(0.05, 1.0)) * w * most_w),
        Some(ZoomMode::Fixed { factor }) => 1.0 / f64::from(factor.max(1.0)),
        None => 1.0,
    }
    .clamp(1.0 / MAX_ZOOM, 1.0);
    let boat = framing.map_or(Pt { x: 0.5, y: 0.5 }, |f| f.boat);
    let (width, height) = (most_w * closer, most_h * closer);
    let from = |middle: f64, size: f64, kept: f32| {
        (middle - size * f64::from(kept)).clamp(0.0, 1.0 - size)
    };
    let rect = NormRect {
        x: from(middle.0, width, boat.x) as f32,
        y: from(middle.1, height, boat.y) as f32,
        w: width as f32,
        h: height as f32,
    };
    Some(Part {
        rect,
        follows: true,
    })
}

/// Where a picture goes in a `space` of another shape: as large as it fits, in
/// the middle. Both shapes are width over height.
pub fn fit_in(space: NormRect, own: f64, of_space: f64) -> NormRect {
    let k = (own / of_space.max(1e-6)) as f32;
    if same_shape(own, of_space) || !k.is_finite() || k <= 0.0 {
        return space;
    }
    let (w, h) = if k < 1.0 {
        (space.w * k, space.h)
    } else {
        (space.w, space.h / k)
    };
    NormRect {
        x: space.x + (space.w - w) / 2.0,
        y: space.y + (space.h - h) / 2.0,
        w,
        h,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{HullKeyFrame, SourceId, clip::ClipId};
    use super::*;

    const HD: (f64, f64) = (1920.0, 1080.0);

    fn shape(text: &str) -> Shape {
        Shape::parse(text).expect(text)
    }

    /// A boat 0.1 wide that goes from left to right in 100 frames.
    fn tracked() -> ClipCut {
        let mut clip = ClipCut::new(ClipId(1), SourceId(1));
        clip.out_frame = 100;
        let key = |frame, x: f32| {
            let at = |x: f32| Pt { x, y: 0.5 };
            HullKeyFrame::manual(frame, at(x + 0.05), at(x - 0.05))
        };
        clip.hull_keys = vec![key(0, 0.1), key(100, 0.9)];
        clip
    }

    #[test]
    fn shapes_are_read_as_people_write_them() {
        for (text, read) in [
            ("3:4", "3:4"),
            (" 9 : 16 ", "9:16"),
            ("5x7", "5:7"),
            ("4×5", "4:5"),
            ("3.4", "3:4"),
            ("9.16", "9:16"),
            ("4,3", "4:3"),
            ("1.85", "1.85:1"),
            ("2.39:1", "2.39:1"),
            ("1.5", "1.5:1"),
        ] {
            assert_eq!(shape(text).to_string(), read, "{text}");
        }
        for text in ["", "wide", "0:4", "-3:4", "1:9", "9:1", "nan", "3:"] {
            assert_eq!(Shape::parse(text), None, "{text}");
        }
        let mut before = f64::MAX;
        for s in Shape::COMMON {
            assert!(s.is_sound() && s.ratio() < before);
            before = s.ratio();
            assert_eq!(shape(&s.to_string()), s);
        }
    }

    #[test]
    fn a_shape_alone_is_as_large_as_it_fits() {
        let clip = ClipCut::new(ClipId(1), SourceId(1));
        let mut square = Framing::new(shape("1:1"));
        let part = |f: &Framing| {
            let p = part_shown(&clip, Some(f), None, 0, 25.0, HD).expect("part");
            assert!(!p.follows);
            p.rect
        };
        let r = part(&square);
        assert_eq!((r.w * 1920.0, r.h), (1080.0, 1.0));
        assert!((r.x + r.w / 2.0 - 0.5).abs() < 1e-3);
        // Dragged to the edge it stays in the picture.
        square.at.x = 1.0;
        let r = part(&square);
        assert!((r.x + r.w - 1.0).abs() < 1e-3);
        // Wider than the video: above and below are cut off.
        let r = part(&Framing::new(shape("21:9")));
        assert!(r.w == 1.0 && (r.h * 1080.0 - 822.0).abs() < 1.1);
        // The video's own shape is the whole picture, nearly the same one too.
        let own = Framing::new(shape("16:9"));
        assert_eq!(part_shown(&clip, Some(&own), None, 0, 25.0, HD), None);
        let taller = (1920.0, 1088.0);
        assert_eq!(part_shown(&clip, Some(&own), None, 0, 25.0, taller), None);
    }

    #[test]
    fn it_follows_the_boat_and_keeps_it_where_it_is_wanted() {
        let clip = tracked();
        let mut tall = Framing::new(shape("9:16"));
        let boat_in = |f: &Framing, zoom: Option<&ZoomPath>| {
            let p = part_shown(&clip, Some(f), zoom, 50, 25.0, HD).expect("part");
            assert!(p.follows);
            let r = p.rect;
            let ratio = f64::from(r.w) * HD.0 / (f64::from(r.h) * HD.1);
            assert!(same_shape(ratio, 9.0 / 16.0), "{ratio}");
            (r.frame_to_view(Pt { x: 0.5, y: 0.5 }), r)
        };
        let (at, r) = boat_in(&tall, None);
        assert!((at.x - 0.5).abs() < 0.01 && r.h == 1.0);
        tall.boat.x = 0.25;
        assert!((boat_in(&tall, None).0.x - 0.25).abs() < 0.01);
        // Closer in, with the boat over a part of the width.
        let zoom = ZoomPath {
            mode: ZoomMode::Fixed { factor: 2.0 },
            smoothing_s: 0.0,
        };
        assert!((boat_in(&tall, Some(&zoom)).1.h - 0.5).abs() < 1e-3);
        // At the edge of the video it stays inside.
        tall.boat.x = 0.9;
        let r = part_shown(&clip, Some(&tall), None, 0, 25.0, HD).expect("part");
        assert_eq!(r.rect.x, 0.0);
    }

    #[test]
    fn a_picture_is_centred_in_a_space_of_another_shape() {
        let space = NormRect {
            x: 0.5,
            y: 0.0,
            w: 0.5,
            h: 1.0,
        };
        let r = fit_in(space, 9.0 / 16.0, 1.0);
        assert!((r.w - 0.28125).abs() < 1e-5 && r.h == 1.0);
        assert!((r.x + r.w / 2.0 - 0.75).abs() < 1e-5);
        let r = fit_in(space, 2.0, 1.0);
        assert!(r.w == 0.5 && r.h == 0.5 && r.y == 0.25);
        assert_eq!(fit_in(space, 1.0, 1.001), space);
    }
}
