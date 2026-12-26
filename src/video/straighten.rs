//! Pictures without the bend of a wide-angle lens.

use rayon::prelude::*;

use super::RgbaFrame;
use crate::model::Lens;

/// Steps between the middle and the corners that are worked out exactly.
const STEPS: usize = 1024;

/// The picture `lens` would have taken if it kept straight lines straight, or
/// `frame` itself without a lens.
pub fn straighten(frame: RgbaFrame, lens: Option<Lens>) -> RgbaFrame {
    let (w, h) = (frame.width as usize, frame.height as usize);
    let Some(lens) = lens.filter(|_| w > 1 && h > 1) else {
        return frame;
    };
    // By the square of the distance, which needs no root for each spot.
    let table: Vec<f32> = (0..=STEPS + 1)
        .map(|i| lens.inwards((i as f64 / STEPS as f64).sqrt()) as f32)
        .collect();
    let (mx, my) = ((w - 1) as f32 / 2.0, (h - 1) as f32 / 2.0);
    let share = STEPS as f32 / ((w * w + h * h) as f32 / 4.0);
    let src = frame.pixels();
    let mut out = vec![0u8; w * h * 4];
    out.par_chunks_exact_mut(w * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let dy = y as f32 - my;
            for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let dx = x as f32 - mx;
                let at = (dx * dx + dy * dy) * share;
                let i = (at as usize).min(STEPS);
                let by = table[i] + (table[i + 1] - table[i]) * (at - i as f32);
                // Always inside: everything comes from nearer the middle.
                let (sx, sy) = ((mx + dx * by).max(0.0), (my + dy * by).max(0.0));
                let (x0, y0) = ((sx as usize).min(w - 2), (sy as usize).min(h - 2));
                let tx = ((sx - x0 as f32) * 256.0) as u32;
                let ty = ((sy - y0 as f32) * 256.0) as u32;
                let top = &src[(y0 * w + x0) * 4..][..8];
                let bottom = &src[((y0 + 1) * w + x0) * 4..][..8];
                for k in 0..4 {
                    let a = u32::from(top[k]) * (256 - tx) + u32::from(top[k + 4]) * tx;
                    let b = u32::from(bottom[k]) * (256 - tx) + u32::from(bottom[k + 4]) * tx;
                    px[k] = ((a * (256 - ty) + b * ty + (1 << 15)) >> 16) as u8;
                }
            }
        });
    RgbaFrame::new(frame.width, frame.height, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Pt;

    #[test]
    fn a_mark_stays_on_what_it_marks() {
        let (w, h) = (640u32, 360u32);
        let lens = Lens::new(123.0);
        let spot = Pt { x: 0.2, y: 0.25 };
        let (cx, cy) = (f64::from(spot.x) * 640.0, f64::from(spot.y) * 360.0);
        let px = (0..w * h)
            .flat_map(|i| {
                let (x, y) = (f64::from(i % w) + 0.5 - cx, f64::from(i / w) + 0.5 - cy);
                let v = if x.hypot(y) < 6.0 { 255 } else { 20 };
                [v, v, v, 255]
            })
            .collect();
        let made = straighten(RgbaFrame::new(w, h, px), Some(lens));
        // The middle of what is bright now.
        let (mut n, mut sx, mut sy) = (0.0, 0.0, 0.0);
        for (i, p) in made.pixels().as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(p[3], 255, "no empty corners");
            if p[0] > 128 {
                n += 1.0;
                sx += (i % 640) as f64 + 0.5;
                sy += (i / 640) as f64 + 0.5;
            }
        }
        let q = lens.straight(spot, 640.0 / 360.0);
        let off = (sx / n - f64::from(q.x) * 640.0).hypot(sy / n - f64::from(q.y) * 360.0);
        assert!(off < 1.0, "{off} pixels off, at {q:?}");
    }

    #[test]
    fn without_a_lens_nothing_is_touched() {
        let frame = RgbaFrame::new(2, 2, (0..16).collect());
        let same = straighten(frame.clone(), None);
        assert!(std::sync::Arc::ptr_eq(&frame.data, &same.data));
        // Too small to have a bend.
        let dot = RgbaFrame::new(1, 1, vec![9; 4]);
        assert_eq!(straighten(dot, Some(Lens::new(120.0))).pixels(), [9; 4]);
    }
}
