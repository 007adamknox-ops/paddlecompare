//! 2D translational stabilisation by template matching.
//!
//! A luma template is cut from the ROI (a stationary bank feature or gate pole)
//! on a reference frame. For each later frame the template is matched by
//! sum-of-absolute-differences over a ±`radius` px search window: every
//! integer offset is scored on a sparse (every other row/column) template
//! sample, then the best few candidates are re-scored at full density. This
//! stays exact on low-correlation texture (spray, chop) where a coarse offset
//! grid would skip the true position.

use rayon::prelude::*;

use crate::model::NormRect;
use crate::video::RgbaFrame;

pub const DEFAULT_RADIUS: i32 = 32;

#[derive(Debug, Clone)]
pub struct Template {
    gray: Vec<u8>,
    w: usize,
    h: usize,
    /// Top-left of the template in the reference frame.
    x: i32,
    y: i32,
    frame_size: (u32, u32),
}

fn luma(p: &[u8]) -> u8 {
    // Rec. 709 in fixed point (weights sum to 256).
    ((54 * u32::from(p[0]) + 183 * u32::from(p[1]) + 19 * u32::from(p[2])) >> 8) as u8
}

impl Template {
    pub fn capture(frame: &RgbaFrame, roi: NormRect) -> Option<Self> {
        let (fw, fh) = (frame.width as f32, frame.height as f32);
        let x = (roi.x * fw).round() as i32;
        let y = (roi.y * fh).round() as i32;
        let w = (roi.w * fw).round() as usize;
        let h = (roi.h * fh).round() as usize;
        if w < 8
            || h < 8
            || x < 0
            || y < 0
            || x as usize + w > frame.width as usize
            || y as usize + h > frame.height as usize
        {
            return None;
        }
        let stride = frame.width as usize * 4;
        let px = frame.pixels();
        let gray = (0..h)
            .flat_map(|r| {
                let o = (y as usize + r) * stride + x as usize * 4;
                px[o..o + w * 4]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| luma(p))
                    .collect::<Vec<_>>()
            })
            .collect();
        Some(Self {
            gray,
            w,
            h,
            x,
            y,
            frame_size: (frame.width, frame.height),
        })
    }

    /// Displacement of the ROI content in `frame` relative to the reference, in frame pixels.
    pub fn estimate_shift(&self, frame: &RgbaFrame, radius: i32) -> (i32, i32) {
        if (frame.width, frame.height) != self.frame_size {
            return (0, 0);
        }
        // Luma of the search area only.
        let (fw, fh) = (frame.width as i32, frame.height as i32);
        let x0 = (self.x - radius).max(0);
        let y0 = (self.y - radius).max(0);
        let x1 = (self.x + self.w as i32 + radius).min(fw);
        let y1 = (self.y + self.h as i32 + radius).min(fh);
        let (aw, ah) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let stride = frame.width as usize * 4;
        let px = frame.pixels();
        let mut area = vec![0u8; aw * ah];
        area.par_chunks_exact_mut(aw)
            .enumerate()
            .for_each(|(r, row)| {
                let o = (y0 as usize + r) * stride + x0 as usize * 4;
                for (dst, p) in row.iter_mut().zip(px[o..o + aw * 4].as_chunks::<4>().0) {
                    *dst = luma(p);
                }
            });

        // Top-left of the template at an offset, if it stays inside the area.
        let place = |dx: i32, dy: i32| {
            let (ox, oy) = (self.x + dx - x0, self.y + dy - y0);
            let fits =
                ox >= 0 && oy >= 0 && ox as usize + self.w <= aw && oy as usize + self.h <= ah;
            fits.then_some((ox as usize, oy as usize))
        };
        let row_sad = |a: &[u8], t: &[u8]| {
            a.iter()
                .zip(t)
                .map(|(&p, &q)| u32::from(p.abs_diff(q)))
                .sum::<u32>()
        };
        let full = |dx: i32, dy: i32| -> Option<u64> {
            let (ox, oy) = place(dx, dy)?;
            Some(
                (0..self.h)
                    .map(|r| {
                        u64::from(row_sad(
                            &area[(oy + r) * aw + ox..][..self.w],
                            &self.gray[r * self.w..][..self.w],
                        ))
                    })
                    .sum(),
            )
        };
        // Every other pixel of every other row. The area's even and odd
        // columns are packed side by side first, so the sums run over
        // neighbouring bytes (SIMD) whichever column the template starts on.
        let half = aw.div_ceil(2);
        let mut packed = [vec![0u8; half * ah], vec![0u8; half * ah]];
        for (parity, plane) in packed.iter_mut().enumerate() {
            for (dst, src) in plane.chunks_exact_mut(half).zip(area.chunks_exact(aw)) {
                for (d, &s) in dst.iter_mut().zip(src.iter().skip(parity).step_by(2)) {
                    *d = s;
                }
            }
        }
        let tw = self.w.div_ceil(2);
        let sampled: Vec<u8> = self
            .gray
            .chunks_exact(self.w)
            .step_by(2)
            .flat_map(|r| r.iter().step_by(2).copied())
            .collect();
        let sparse_sad = |dx: i32, dy: i32| -> Option<u64> {
            let (ox, oy) = place(dx, dy)?;
            let plane = &packed[ox % 2];
            Some(
                sampled
                    .chunks_exact(tw)
                    .enumerate()
                    .map(|(k, t)| {
                        u64::from(row_sad(&plane[(oy + 2 * k) * half + ox / 2..][..tw], t))
                    })
                    .sum(),
            )
        };

        let offsets: Vec<(i32, i32)> = (-radius..=radius)
            .flat_map(|dy| (-radius..=radius).map(move |dx| (dx, dy)))
            .collect();
        let mut sparse: Vec<(u64, i32, i32)> = offsets
            .par_iter()
            .filter_map(|&(dx, dy)| sparse_sad(dx, dy).map(|s| (s, dx, dy)))
            .collect();
        const CANDIDATES: usize = 8;
        if sparse.len() > CANDIDATES {
            sparse.select_nth_unstable(CANDIDATES - 1);
            sparse.truncate(CANDIDATES);
        }
        sparse
            .iter()
            .filter_map(|&(_, dx, dy)| full(dx, dy).map(|s| (s, dx, dy)))
            .min()
            .map_or((0, 0), |(_, dx, dy)| (dx, dy))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic textured frame, optionally shifted by `(sx, sy)`.
    fn textured(w: u32, h: u32, sx: i32, sy: i32) -> RgbaFrame {
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let (u, v) = (x - sx, y - sy);
                let g = ((u.wrapping_mul(37) ^ v.wrapping_mul(91))
                    .wrapping_mul(2654435761u32 as i32)
                    >> 24) as u8;
                data.extend_from_slice(&[g, g, g, 255]);
            }
        }
        RgbaFrame::new(w, h, data)
    }

    #[test]
    fn recovers_known_shift() {
        let reference = textured(200, 120, 0, 0);
        let roi = NormRect {
            x: 0.4,
            y: 0.4,
            w: 0.2,
            h: 0.25,
        };
        let t = Template::capture(&reference, roi).expect("template");
        let shaken = textured(200, 120, 5, -3);
        assert_eq!(t.estimate_shift(&shaken, DEFAULT_RADIUS), (5, -3));
    }
}
