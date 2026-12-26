//! Pictures without the bend of a wide-angle lens.

use rayon::prelude::*;

use super::RgbaFrame;
use crate::model::Lens;

/// Steps between the middle and the corners that are worked out exactly.
const STEPS: usize = 1024;
/// Pixels next to each other of which only the first is worked out exactly.
const RUN: usize = 16;

/// The four bytes of a pixel with room between them, to work on all at once.
fn spread_out(px: &[u8]) -> u64 {
    let v = u64::from(u32::from_le_bytes([px[0], px[1], px[2], px[3]]));
    let v = (v | (v << 16)) & 0x0000_FFFF_0000_FFFF;
    (v | (v << 8)) & 0x00FF_00FF_00FF_00FF
}

/// From `a` (0) to `b` (256), for all four bytes.
fn between(a: u64, b: u64, t: u64) -> u64 {
    const HALF: u64 = 0x0080_0080_0080_0080;
    ((a * (256 - t) + b * t + HALF) >> 8) & 0x00FF_00FF_00FF_00FF
}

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
    // Where a pixel of the straight picture comes from, in 65536ths.
    let from = |x: usize, y: usize| {
        let (dx, dy) = (x as f32 - mx, y as f32 - my);
        let at = (dx * dx + dy * dy) * share;
        let i = (at as usize).min(STEPS);
        let by = table[i] + (table[i + 1] - table[i]) * (at - i as f32);
        ((mx + dx * by) * 65536.0, (my + dy * by) * 65536.0)
    };
    // Never outside, whatever the rounding does.
    let (right, bottom) = (((w - 1) << 16) as i64, ((h - 1) << 16) as i64);
    let src = frame.pixels();
    let mut out = vec![0u8; w * h * 4];
    out.par_chunks_exact_mut(w * 4)
        .enumerate()
        .for_each(|(y, row)| {
            // The bend is so gentle that a few pixels lie on a line.
            for (n, some) in row.chunks_mut(RUN * 4).enumerate() {
                let (a, b) = (from(n * RUN, y), from((n + 1) * RUN, y));
                let (mut sx, mut sy) = (a.0 as i64, a.1 as i64);
                let on = |a: f32, b: f32| ((b - a) / RUN as f32) as i64;
                let (step_x, step_y) = (on(a.0, b.0), on(a.1, b.1));
                for px in some.as_chunks_mut::<4>().0 {
                    let (px_x, px_y) = (sx.clamp(0, right), sy.clamp(0, bottom));
                    let x0 = ((px_x >> 16) as usize).min(w - 2);
                    let y0 = ((px_y >> 16) as usize).min(h - 2);
                    let tx = (px_x - ((x0 as i64) << 16)) as u64 >> 8;
                    let ty = (px_y - ((y0 as i64) << 16)) as u64 >> 8;
                    let top = &src[(y0 * w + x0) * 4..][..8];
                    let under = &src[((y0 + 1) * w + x0) * 4..][..8];
                    let across = |two: &[u8]| {
                        let (left, right) = two.split_at(4);
                        between(spread_out(left), spread_out(right), tx)
                    };
                    let v = between(across(top), across(under), ty);
                    // The four bytes next to each other again.
                    let v = (v | (v >> 8)) & 0x0000_FFFF_0000_FFFF;
                    *px = ((v | (v >> 16)) as u32).to_le_bytes();
                    sx += step_x;
                    sy += step_y;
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
