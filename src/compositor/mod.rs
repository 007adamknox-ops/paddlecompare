//! N-layer RGBA compositor. Pure pixel math, no Slint or FFmpeg types, so it is
//! unit-testable and can run on any worker thread.

pub mod stabilize;

use rayon::prelude::*;

use crate::model::{BlendMode, NormRect, Warp};
use crate::solid::Mask;
use crate::video::RgbaFrame;

/// Part of the canvas a layer may draw into (used for the split-screen wipe).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Region {
    #[default]
    All,
    /// Columns `x >= at` (vertical divider).
    RightOf(usize),
    /// Rows `y >= at` (horizontal divider).
    Below(usize),
    /// The layer is scaled into this canvas rectangle only (side-by-side /
    /// grid tiles); everything outside it is left untouched.
    Tile {
        x: usize,
        y: usize,
        w: usize,
        h: usize,
    },
}

pub struct LayerInput<'a> {
    pub frame: &'a RgbaFrame,
    pub opacity: f32,
    pub blend: BlendMode,
    /// Translation in canvas pixels (stabilisation), applied before sampling.
    pub offset: (f32, f32),
    pub region: Region,
    /// Where this layer's boat is: drawn at full strength over the blend.
    pub boat: Option<Boat<'a>>,
}

/// A layer's boat, found in its whole picture.
#[derive(Clone, Copy)]
pub struct Boat<'a> {
    pub mask: &'a Mask,
    /// The part of the picture the layer shows (all of it unless zoomed).
    pub crop: NormRect,
}

/// Composites `layers` bottom-to-top onto an opaque black canvas of
/// `width × height`, writing tightly packed RGBA8 into `out`.
///
/// Layers whose resolution differs from the canvas are nearest-neighbour
/// resampled on the fly; the first layer normally defines the canvas size.
pub fn composite(layers: &[LayerInput<'_>], width: u32, height: u32, out: &mut [u8]) {
    let (w, h) = (width as usize, height as usize);
    let row_bytes = w * 4;
    assert_eq!(out.len(), row_bytes * h, "output buffer size mismatch");
    if w == 0 || h == 0 {
        return;
    }

    let plans: Vec<LayerPlan<'_>> = layers
        .iter()
        .filter(|l| l.opacity > 0.0 && l.frame.width > 0 && l.frame.height > 0)
        .map(|l| LayerPlan::new(l, w, h))
        .collect();

    out.par_chunks_exact_mut(row_bytes)
        .enumerate()
        .for_each_init(Scratch::default, |scratch, (y, row)| {
            let mut rest = plans.as_slice();
            // The backdrop normally covers the canvas: copying it is enough.
            if let Some((first, others)) = plans.split_first()
                && first.copy_full_row(y, row)
            {
                rest = others;
            } else {
                row.as_chunks_mut::<4>().0.fill([0, 0, 0, 255]);
            }
            for plan in rest {
                plan.blend_row(y, row, &mut scratch.pixels);
            }
            draw_boats(&plans, y, row, scratch);
        });
}

/// Working memory kept from row to row.
#[derive(Default)]
struct Scratch {
    pixels: Vec<u8>,
    weights: Vec<f32>,
    /// Per pixel: the boats' colours, each times its weight, and the weights.
    sums: Vec<[f32; 4]>,
    /// Per pixel: how much boat there is, over all layers.
    cover: Vec<f32>,
}

/// Draws every layer's boat solid over the blended row. Where boats cover each
/// other they share the pixel, the clearer one getting more of it.
fn draw_boats(plans: &[LayerPlan<'_>], y: usize, row: &mut [u8], s: &mut Scratch) {
    let mut any = false;
    for plan in plans {
        let Some(boat) = &plan.boat else { continue };
        if !boat.weights(y, plan.cols.clone(), &mut s.weights) {
            continue;
        }
        let Some((at, src)) = plan.row_pixels(y, &mut s.pixels) else {
            continue;
        };
        if !any {
            any = true;
            s.sums.clear();
            s.sums.resize(row.len() / 4, [0.0; 4]);
            s.cover.clear();
            s.cover.resize(row.len() / 4, 0.0);
        }
        let there = s.sums[at..].iter_mut().zip(&mut s.cover[at..]);
        for (((sum, cover), px), &m) in there.zip(src.as_chunks::<4>().0).zip(&s.weights) {
            let w = m * m;
            for c in 0..3 {
                sum[c] += w * f32::from(px[c]);
            }
            sum[3] += w;
            *cover += m;
        }
    }
    if !any {
        return;
    }
    for ((d, sum), &cover) in row
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(&s.sums)
        .zip(&s.cover)
    {
        if sum[3] > 0.0 {
            let k = cover.min(1.0);
            for c in 0..3 {
                d[c] = (f32::from(d[c]) * (1.0 - k) + sum[c] / sum[3] * k + 0.5) as u8;
            }
        }
    }
}

/// How a boat mask is read for each canvas pixel: the sample before it and the
/// weight of the next one.
struct BoatPlan<'a> {
    mask: &'a Mask,
    /// First canvas row of the area the layer fills.
    top: usize,
    x: Vec<(usize, f32)>,
    y: Vec<(usize, f32)>,
}

impl<'a> BoatPlan<'a> {
    fn new(boat: Boat<'a>, top: usize, (w, h): (usize, usize), offset: (f32, f32)) -> Self {
        let axis = |len: usize, offset: f32, from: f32, size: f32, samples: usize| {
            (0..len)
                .map(|i| {
                    let at = from + (i as f32 + 0.5 - offset) / len as f32 * size;
                    let s = (at * samples as f32 - 0.5).clamp(0.0, (samples - 1) as f32);
                    (s as usize, s.fract())
                })
                .collect()
        };
        let (c, m) = (boat.crop, boat.mask);
        Self {
            mask: m,
            top,
            x: axis(w, offset.0, c.x, c.w, m.width),
            y: axis(h, offset.1, c.y, c.h, m.height),
        }
    }

    /// Boat weights (0 to 1) of canvas row `y`; `false` when there is no boat.
    fn weights(&self, y: usize, cols: std::ops::Range<usize>, out: &mut Vec<f32>) -> bool {
        let Some(&(j, ty)) = y.checked_sub(self.top).and_then(|y| self.y.get(y)) else {
            return false;
        };
        let line = |j: usize| &self.mask.px[j * self.mask.width..(j + 1) * self.mask.width];
        let (top, bottom) = (line(j), line((j + 1).min(self.mask.height - 1)));
        if top.iter().chain(bottom).all(|&m| m == 0) {
            return false;
        }
        let at = |i: usize| f32::from(top[i]) * (1.0 - ty) + f32::from(bottom[i]) * ty;
        out.clear();
        out.extend(self.x[cols].iter().map(|&(i, tx)| {
            (at(i) * (1.0 - tx) + at((i + 1).min(self.mask.width - 1)) * tx) / 255.0
        }));
        true
    }
}

/// The picture somebody would see who looks at `crop` of another view, given
/// where the things in that view are in `frame`. See-through where `frame`
/// shows nothing of it, with a soft edge.
pub fn resample_through(
    frame: &RgbaFrame,
    crop: NormRect,
    warp: &Warp,
    out_w: u32,
    out_h: u32,
) -> RgbaFrame {
    /// How wide the soft edge is, of the picture.
    const SOFT: f64 = 0.012;
    let (sw, sh) = (frame.width as usize, frame.height as usize);
    let (ow, oh) = (out_w.max(1) as usize, out_h.max(1) as usize);
    let mut out = vec![0u8; ow * oh * 4];
    let src = frame.pixels();
    if sw == 0 || sh == 0 {
        return RgbaFrame::new(ow as u32, oh as u32, out);
    }
    let along = |t: f64, n: usize| {
        let t = (t * n as f64 - 0.5).clamp(0.0, (n - 1) as f64);
        let i = t as usize;
        (i, (i + 1).min(n - 1), ((t - i as f64) * 256.0) as u32)
    };
    out.par_chunks_exact_mut(ow * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let v = f64::from(crop.y) + (y as f64 + 0.5) / oh as f64 * f64::from(crop.h);
            for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let u = f64::from(crop.x) + (x as f64 + 0.5) / ow as f64 * f64::from(crop.w);
                let Some((u, v)) = warp.at(u, v) else {
                    continue;
                };
                let inside = u.min(1.0 - u).min(v).min(1.0 - v);
                if inside <= 0.0 {
                    continue;
                }
                let ((x0, x1, tx), (y0, y1, ty)) = (along(u, sw), along(v, sh));
                let at = |x: usize, y: usize| &src[(y * sw + x) * 4..][..4];
                let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
                for k in 0..4 {
                    let top = u32::from(a[k]) * (256 - tx) + u32::from(b[k]) * tx;
                    let bottom = u32::from(c[k]) * (256 - tx) + u32::from(d[k]) * tx;
                    px[k] = ((top * (256 - ty) + bottom * ty + (1 << 15)) >> 16) as u8;
                }
                let edge = (inside / SOFT).min(1.0);
                px[3] = (f64::from(px[3]) * edge) as u8;
            }
        });
    RgbaFrame::new(ow as u32, oh as u32, out)
}

/// Cuts `crop` (normalised) out of `frame` and scales it to `out_w × out_h`
/// with bilinear filtering, so zoomed-in footage stays smooth, not blocky.
pub fn resample_crop(
    frame: &RgbaFrame,
    crop: crate::model::NormRect,
    out_w: u32,
    out_h: u32,
) -> RgbaFrame {
    let (sw, sh) = (frame.width as usize, frame.height as usize);
    let (ow, oh) = (out_w.max(1) as usize, out_h.max(1) as usize);
    let src = frame.pixels();
    let mut out = vec![0u8; ow * oh * 4];
    if sw == 0 || sh == 0 {
        return RgbaFrame::new(ow as u32, oh as u32, out);
    }
    let (x0, y0) = (f64::from(crop.x) * sw as f64, f64::from(crop.y) * sh as f64);
    let (sx, sy) = (
        f64::from(crop.w) * sw as f64 / ow as f64,
        f64::from(crop.h) * sh as f64 / oh as f64,
    );
    // Per output column: byte offsets of the two source pixels and the right one's weight (of 256).
    let cols: Vec<(usize, usize, u16)> = (0..ow)
        .map(|x| {
            let fx = (x0 + (x as f64 + 0.5) * sx - 0.5).clamp(0.0, (sw - 1) as f64);
            let i = fx.floor() as usize;
            (
                i * 4,
                (i + 1).min(sw - 1) * 4,
                ((fx - i as f64) * 256.0).round() as u16,
            )
        })
        .collect();
    // One source row stretched to the output width, in 8.8 fixed point.
    let stretch = |j: usize, row: &mut Vec<u16>| {
        let line = &src[j * sw * 4..(j + 1) * sw * 4];
        row.clear();
        row.extend(cols.iter().flat_map(|&(l, r, t)| {
            let (l, r) = (&line[l..l + 4], &line[r..r + 4]);
            [0, 1, 2, 3].map(|c| u16::from(l[c]) * (256 - t) + u16::from(r[c]) * t)
        }));
    };
    // Rows are done in bands: when enlarging, neighbouring output rows share
    // their source rows, so each is stretched only once per band.
    const BAND: usize = 16;
    out.par_chunks_mut(ow * 4 * BAND)
        .enumerate()
        .for_each(|(band, rows)| {
            let (mut top, mut bottom) = (Vec::with_capacity(ow * 4), Vec::with_capacity(ow * 4));
            let (mut have_top, mut have_bottom) = (usize::MAX, usize::MAX);
            for (k, row) in rows.chunks_exact_mut(ow * 4).enumerate() {
                let y = band * BAND + k;
                let fy = (y0 + (y as f64 + 0.5) * sy - 0.5).clamp(0.0, (sh - 1) as f64);
                let j = fy.floor() as usize;
                let j1 = (j + 1).min(sh - 1);
                let ty = ((fy - j as f64) * 256.0).round() as u32;
                if have_top != j {
                    if have_bottom == j {
                        std::mem::swap(&mut top, &mut bottom);
                        std::mem::swap(&mut have_top, &mut have_bottom);
                    } else {
                        stretch(j, &mut top);
                        have_top = j;
                    }
                }
                if have_bottom != j1 {
                    stretch(j1, &mut bottom);
                    have_bottom = j1;
                }
                for ((px, &a), &b) in row.iter_mut().zip(&top).zip(&bottom) {
                    *px = ((u32::from(a) * (256 - ty) + u32::from(b) * ty + 32_768) >> 16) as u8;
                }
            }
        });
    RgbaFrame::new(ow as u32, oh as u32, out)
}

const OUTSIDE: usize = usize::MAX;

/// Nearest-neighbour source index for each destination index, sampling at
/// pixel centres: `src = floor((dst + 0.5 - offset) · src_len / dst_len)`.
fn sample_lut(dst_len: usize, src_len: usize, offset: f32) -> Vec<usize> {
    let scale = src_len as f32 / dst_len as f32;
    (0..dst_len)
        .map(|d| {
            let s = ((d as f32 + 0.5 - offset) * scale).floor();
            if s < 0.0 || s >= src_len as f32 {
                OUTSIDE
            } else {
                s as usize
            }
        })
        .collect()
}

struct LayerPlan<'a> {
    data: &'a [u8],
    src_stride: usize,
    /// Canvas origin of the LUTs (non-zero only for tiles).
    origin: (usize, usize),
    /// Source column for each canvas column in `cols` (relative to `origin`).
    x_lut: Vec<usize>,
    /// Canvas columns (relative to `origin`) this layer draws.
    cols: std::ops::Range<usize>,
    /// Source columns are consecutive, so a row can be read as one slice.
    contiguous: bool,
    y_lut: Vec<usize>,
    opacity: f32,
    blend: BlendMode,
    region: Region,
    boat: Option<BoatPlan<'a>>,
}

impl<'a> LayerPlan<'a> {
    fn new(layer: &LayerInput<'a>, dst_w: usize, dst_h: usize) -> Self {
        let (src_w, src_h) = (layer.frame.width as usize, layer.frame.height as usize);
        let (origin, lut_w, lut_h) = match layer.region {
            Region::Tile { x, y, w, h } => {
                // Clamp to the canvas so a bad rect can never index out of bounds.
                let (x, y) = (x.min(dst_w), y.min(dst_h));
                ((x, y), w.min(dst_w - x), h.min(dst_h - y))
            }
            _ => ((0, 0), dst_w, dst_h),
        };
        // Offsets (stabilisation) are in canvas pixels; tiles are scaled
        // copies, so scale the offset with the tile.
        let (ox, oy) = (
            layer.offset.0 * lut_w as f32 / dst_w as f32,
            layer.offset.1 * lut_h as f32 / dst_h as f32,
        );
        let x_lut = sample_lut(lut_w, src_w, ox);
        // Sampling is monotonic, so the columns inside the source form one run.
        let from = match layer.region {
            Region::RightOf(at) => at.min(lut_w),
            _ => 0,
        };
        let start = x_lut[from..]
            .iter()
            .position(|&s| s != OUTSIDE)
            .map_or(lut_w, |i| from + i);
        let end = x_lut[start..]
            .iter()
            .position(|&s| s == OUTSIDE)
            .map_or(lut_w, |i| start + i);
        let contiguous = x_lut[start..end].windows(2).all(|w| w[1] == w[0] + 1);
        Self {
            data: layer.frame.pixels(),
            src_stride: src_w * 4,
            origin,
            x_lut,
            cols: start..end,
            contiguous,
            y_lut: sample_lut(lut_h, src_h, oy),
            opacity: layer.opacity.clamp(0.0, 1.0),
            blend: layer.blend,
            region: layer.region,
            boat: layer
                .boat
                .filter(|b| b.mask.width > 0 && b.mask.height > 0)
                .map(|b| BoatPlan::new(b, origin.1, (lut_w, lut_h), (ox, oy))),
        }
    }

    /// Source row shown on canvas row `y`, if this layer draws there.
    fn src_row(&self, y: usize) -> Option<&'a [u8]> {
        if matches!(self.region, Region::Below(at) if y < at) {
            return None;
        }
        let sy = *self.y_lut.get(y.checked_sub(self.origin.1)?)?;
        (sy != OUTSIDE).then(|| &self.data[sy * self.src_stride..(sy + 1) * self.src_stride])
    }

    /// Fills the whole row by plain copy when this layer hides everything
    /// under it there. Returns `false` (row untouched) otherwise.
    fn copy_full_row(&self, y: usize, row: &mut [u8]) -> bool {
        if self.opacity < 1.0
            || self.blend != BlendMode::Normal
            || !self.contiguous
            || self.cols != (0..row.len() / 4)
            || self.origin.0 != 0
        {
            return false;
        }
        let Some(src) = self.src_row(y) else {
            return false;
        };
        let from = self.x_lut[0] * 4;
        let src = &src[from..from + row.len()];
        if !is_opaque(src) {
            return false;
        }
        row.copy_from_slice(src);
        true
    }

    /// This layer's pixels for canvas row `y`, and the column they start at.
    /// `scratch` is reused between rows.
    fn row_pixels<'s>(&'s self, y: usize, scratch: &'s mut Vec<u8>) -> Option<(usize, &'s [u8])> {
        let src_row = self.src_row(y)?;
        if self.cols.is_empty() {
            return None;
        }
        let xs = &self.x_lut[self.cols.clone()];
        let src: &[u8] = if self.contiguous {
            &src_row[xs[0] * 4..(xs[0] + xs.len()) * 4]
        } else {
            let pixels = src_row.as_chunks::<4>().0;
            scratch.clear();
            scratch.extend(xs.iter().flat_map(|&sx| pixels[sx]));
            scratch
        };
        Some((self.origin.0 + self.cols.start, src))
    }

    /// Draws this layer's part of canvas row `y`.
    fn blend_row(&self, y: usize, row: &mut [u8], scratch: &mut Vec<u8>) {
        let Some((at, src)) = self.row_pixels(y, scratch) else {
            return;
        };
        let dst = &mut row[at * 4..at * 4 + src.len()];
        if is_opaque(src) {
            blend_opaque(src, dst, self.blend, (self.opacity * 256.0).round() as u16);
        } else {
            blend_with_alpha(src, dst, self.blend, self.opacity);
        }
    }
}

/// Every pixel's alpha is 255 (always so for ordinary video).
fn is_opaque(px: &[u8]) -> bool {
    px.as_chunks::<4>().0.iter().fold(255, |a, p| a & p[3]) == 255
}

/// `d + (s - d)·k/256`, rounded.
fn mix(d: u8, s: u8, k: u16) -> u8 {
    ((u16::from(d) * (256 - k) + u16::from(s) * k + 128) >> 8) as u8
}

/// Porter-Duff "over" onto an opaque destination for opaque source pixels, in
/// integer arithmetic the compiler turns into SIMD. `k` is the opacity of 256.
fn blend_opaque(src: &[u8], dst: &mut [u8], blend: BlendMode, k: u16) {
    match blend {
        BlendMode::Normal if k == 256 => dst.copy_from_slice(src),
        BlendMode::Normal => {
            for (d, &s) in dst.iter_mut().zip(src) {
                *d = mix(*d, s, k);
            }
        }
        BlendMode::Difference => {
            for (d, s) in dst
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(src.as_chunks::<4>().0)
            {
                for c in 0..3 {
                    d[c] = mix(d[c], s[c].abs_diff(d[c]), k);
                }
                d[3] = 255;
            }
        }
        BlendMode::Heatmap => {
            for (d, s) in dst
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(src.as_chunks::<4>().0)
            {
                let heat = heat_colour([0, 1, 2].map(|c| s[c].abs_diff(d[c])));
                for c in 0..3 {
                    d[c] = mix(d[c], heat[c], k);
                }
                d[3] = 255;
            }
        }
    }
}

/// The general case: coverage = layer opacity × source alpha, per pixel.
fn blend_with_alpha(src: &[u8], dst: &mut [u8], blend: BlendMode, opacity: f32) {
    for (d, s) in dst
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(src.as_chunks::<4>().0)
    {
        let k = (opacity * f32::from(s[3]) / 255.0 * 256.0).round() as u16;
        let diff = [0, 1, 2].map(|c| s[c].abs_diff(d[c]));
        let target = match blend {
            BlendMode::Normal => [s[0], s[1], s[2]],
            BlendMode::Difference => diff,
            BlendMode::Heatmap => heat_colour(diff),
        };
        for c in 0..3 {
            d[c] = mix(d[c], target[c], k);
        }
    }
}

/// Black -> red -> yellow -> white for a colour difference: its Rec. 709 luma,
/// gained ×4 so subtle motion is visible.
fn heat_colour(diff: [u8; 3]) -> [u8; 3] {
    // Weights sum to 65536; ×12 = gain 4 × three ramp sections.
    let luma =
        13_933 * u32::from(diff[0]) + 46_871 * u32::from(diff[1]) + 4_732 * u32::from(diff[2]);
    let v = (luma * 12 + 32_768) >> 16;
    [
        v.min(255) as u8,
        v.saturating_sub(255).min(255) as u8,
        v.saturating_sub(510).min(255) as u8,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, rgba: [u8; 4]) -> RgbaFrame {
        RgbaFrame::new(w, h, rgba.repeat((w * h) as usize))
    }

    fn input(frame: &RgbaFrame, opacity: f32, blend: BlendMode) -> LayerInput<'_> {
        LayerInput {
            frame,
            opacity,
            blend,
            offset: (0.0, 0.0),
            region: Region::All,
            boat: None,
        }
    }

    fn run(layers: &[LayerInput<'_>], w: u32, h: u32) -> Vec<[u8; 4]> {
        let mut out = vec![0; (w * h * 4) as usize];
        composite(layers, w, h, &mut out);
        out.as_chunks::<4>().0.to_vec()
    }

    #[test]
    fn half_opacity_blends_evenly() {
        let base = solid(2, 2, [200, 0, 0, 255]);
        let top = solid(2, 2, [0, 0, 200, 255]);
        let out = run(
            &[
                input(&base, 1.0, BlendMode::Normal),
                input(&top, 0.5, BlendMode::Normal),
            ],
            2,
            2,
        );
        assert_eq!(out[0], [100, 0, 100, 255]);
    }

    #[test]
    fn difference_of_identical_frames_is_black() {
        let a = solid(4, 2, [90, 120, 30, 255]);
        let out = run(
            &[
                input(&a, 1.0, BlendMode::Normal),
                input(&a, 1.0, BlendMode::Difference),
            ],
            4,
            2,
        );
        assert!(out.iter().all(|p| *p == [0, 0, 0, 255]));
    }

    #[test]
    fn mixed_resolution_layer_is_rescaled() {
        let base = solid(8, 4, [0, 0, 0, 255]);
        let small = solid(2, 1, [255, 255, 255, 255]);
        let out = run(
            &[
                input(&base, 1.0, BlendMode::Normal),
                input(&small, 1.0, BlendMode::Normal),
            ],
            8,
            4,
        );
        assert!(out.iter().all(|p| *p == [255, 255, 255, 255]));
    }

    #[test]
    fn wipe_region_and_offset() {
        let base = solid(4, 1, [10, 10, 10, 255]);
        let top = solid(4, 1, [200, 200, 200, 255]);
        let mut wiped = input(&top, 1.0, BlendMode::Normal);
        wiped.region = Region::RightOf(2);
        let out = run(&[input(&base, 1.0, BlendMode::Normal), wiped], 4, 1);
        assert_eq!(
            out.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![10, 10, 200, 200]
        );

        let mut shifted = input(&top, 1.0, BlendMode::Normal);
        shifted.offset = (1.0, 0.0);
        let out = run(&[input(&base, 1.0, BlendMode::Normal), shifted], 4, 1);
        // Shifted one pixel right: column 0 is uncovered.
        assert_eq!(
            out.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![10, 200, 200, 200]
        );
    }

    #[test]
    fn tiles_place_layers_side_by_side() {
        let a = solid(2, 2, [200, 0, 0, 255]);
        let b = solid(2, 2, [0, 0, 200, 255]);
        let tile = |frame, x| LayerInput {
            frame,
            opacity: 1.0,
            blend: BlendMode::Normal,
            offset: (0.0, 0.0),
            region: Region::Tile {
                x,
                y: 0,
                w: 2,
                h: 2,
            },
            boat: None,
        };
        let out = run(&[tile(&a, 0), tile(&b, 2)], 4, 2);
        assert_eq!(out[0], [200, 0, 0, 255]);
        assert_eq!(out[1], [200, 0, 0, 255]);
        assert_eq!(out[2], [0, 0, 200, 255]);
        assert_eq!(out[7], [0, 0, 200, 255]);
    }

    #[test]
    fn boats_are_solid_and_the_rest_is_blended() {
        let base = solid(8, 1, [200, 0, 0, 255]);
        let top = solid(8, 1, [0, 0, 200, 255]);
        // Base's boat on the left, top's in the middle, both on the right.
        let mask = |px: [u8; 8]| Mask {
            width: 8,
            height: 1,
            px: px.to_vec(),
            unknown: Vec::new(),
        };
        let (a, b) = (
            mask([255, 255, 0, 0, 0, 0, 255, 255]),
            mask([0, 0, 0, 255, 255, 0, 255, 255]),
        );
        let whole = NormRect {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        };
        let with = |frame, opacity, mask, crop| LayerInput {
            boat: Some(Boat { mask, crop }),
            ..input(frame, opacity, BlendMode::Normal)
        };
        let out = run(
            &[with(&base, 1.0, &a, whole), with(&top, 0.5, &b, whole)],
            8,
            1,
        );
        let (red, blue, both) = ([200, 0, 0, 255], [0, 0, 200, 255], [100, 0, 100, 255]);
        assert_eq!(out, vec![red, red, both, blue, blue, both, both, both]);

        // A zoomed layer's boat is where the zoom shows it, and one shifted
        // by stabilisation moves with its picture.
        let middle = NormRect {
            x: 0.25,
            y: 0.0,
            w: 0.5,
            h: 1.0,
        };
        let out = run(
            &[
                input(&base, 1.0, BlendMode::Normal),
                with(&top, 0.5, &b, middle),
            ],
            8,
            1,
        );
        assert_eq!((out[0], out[3], out[4]), (both, blue, blue));
        let shifted = LayerInput {
            offset: (2.0, 0.0),
            ..with(&top, 0.5, &b, whole)
        };
        let out = run(&[input(&base, 1.0, BlendMode::Normal), shifted], 8, 1);
        assert_eq!((out[1], out[3], out[5], out[6]), (red, both, blue, blue));

        // In a tile of a bigger canvas, away from its corner.
        let at = Region::Tile {
            x: 2,
            y: 1,
            w: 8,
            h: 1,
        };
        let placed = [
            LayerInput {
                region: at,
                ..with(&base, 1.0, &a, whole)
            },
            LayerInput {
                region: at,
                ..with(&top, 0.5, &b, whole)
            },
        ];
        let out = run(&placed, 12, 3);
        assert_eq!(
            out[12 + 2..12 + 10],
            [red, red, both, blue, blue, both, both, both]
        );
        assert!(
            out[..12]
                .iter()
                .chain(&out[24..])
                .chain([&out[12], &out[13], &out[22]])
                .all(|p| *p == [0, 0, 0, 255])
        );
    }

    #[test]
    fn resample_crop_zooms_into_the_right_corner() {
        // 4×4 frame: left half black, right half white.
        let mut px = Vec::new();
        for _y in 0..4 {
            for x in 0..4 {
                let v = if x < 2 { 0 } else { 255 };
                px.extend([v, v, v, 255]);
            }
        }
        let frame = RgbaFrame::new(4, 4, px);
        let right = crate::model::NormRect {
            x: 0.5,
            y: 0.0,
            w: 0.5,
            h: 0.5,
        };
        let z = resample_crop(&frame, right, 8, 8);
        assert_eq!((z.width, z.height), (8, 8));
        // Away from the crop's left edge (which blends with its neighbour)
        // only the white half shows.
        for (k, p) in z.pixels().chunks(4).enumerate() {
            if k % 8 >= 2 {
                assert_eq!(p[0], 255, "pixel {k}");
            }
        }
        let full = crate::model::NormRect {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        };
        let same = resample_crop(&frame, full, 4, 4);
        assert_eq!(same.pixels(), frame.pixels());
    }
}
