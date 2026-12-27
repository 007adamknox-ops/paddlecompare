//! Frame assembly shared by the live render worker and the exporter: decode
//! each layer, estimate stabilisation shifts, and composite.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use rayon::prelude::*;

use crate::compositor::stabilize::{DEFAULT_RADIUS, Template};
use crate::compositor::{self, Boat, LayerInput, Region};
use crate::model::{BlendMode, Lens, NormRect, SourceId, Warp};
use crate::solid::{Mask, River};
use crate::video::{
    DecodeError, DecodeOptions, DecoderKey, DecoderPool, FrameRequest, Lane, RgbaFrame,
};

#[derive(Debug, Clone, PartialEq)]
pub struct LayerSpec {
    /// Position in the comparison stack; also selects the decoder lane.
    pub lane: usize,
    pub source: SourceId,
    pub path: PathBuf,
    /// Whose bend is taken out of the pictures.
    pub lens: Option<Lens>,
    pub frame: u64,
    /// Reference frame for stabilisation.
    pub sync_frame: u64,
    pub opacity: f32,
    pub blend: BlendMode,
    /// Hidden layers are still listed so their decoders stay warm.
    pub visible: bool,
    pub roi: Option<NormRect>,
    /// Tile slot in tiled layouts. `None` in overlay mode, and for the layer
    /// every pair is compared with: that one is in all tiles.
    pub tile: Option<usize>,
    /// Strobe ghosts: earlier source frames drawn faintly over this layer,
    /// oldest first.
    pub ghosts: Vec<Ghost>,
    /// Where in its tile the picture is, if it does not fill it: there are
    /// black bars beside it.
    pub fit: Option<NormRect>,
    /// The part (normalised) shown instead of the whole frame.
    pub crop: Option<NormRect>,
    /// `crop` moves with the boat.
    pub follows: bool,
    /// Shown as another camera saw it: where the things in that view are in
    /// this layer's frame. `crop` is then a part of that view.
    pub warp: Option<Warp>,
    /// Draw this layer's boat at full strength.
    pub boat: Option<BoatFinder>,
}

/// An earlier frame drawn faintly over a layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ghost {
    pub frame: u64,
    pub opacity: f32,
    /// Like [`LayerSpec::warp`], for this frame.
    pub warp: Option<Warp>,
}

/// What a layer's boat is found with ("Solid boats").
#[derive(Debug, Clone)]
pub struct BoatFinder {
    pub river: Arc<River>,
    pub sensitivity: f32,
}

impl PartialEq for BoatFinder {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.river, &other.river) && self.sensitivity == other.sensitivity
    }
}

/// How layers share the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    /// Stacked with opacity / blend modes / wipe.
    #[default]
    Overlay,
    /// One tile per layer, left to right.
    SideBySide,
    /// One tile per layer, top to bottom.
    TopBottom,
    /// Near-square grid (2 × 2 for four layers).
    Grid,
    /// The lowest layer overlaid with each of the others in turn: A+B, A+C…
    Pairs,
}

impl Layout {
    pub const ALL: [Layout; 5] = [
        Self::Overlay,
        Self::SideBySide,
        Self::TopBottom,
        Self::Grid,
        Self::Pairs,
    ];

    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub fn index(self) -> i32 {
        Self::ALL.iter().position(|l| *l == self).unwrap_or(0) as i32
    }

    pub fn from_index(i: i32) -> Self {
        usize::try_from(i)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .unwrap_or_default()
    }

    pub fn is_tiled(self) -> bool {
        self != Self::Overlay
    }

    /// `(columns, rows)` for `n` tiles.
    pub fn grid(self, n: usize) -> (usize, usize) {
        let n = n.max(1);
        match self {
            Self::Overlay => (1, 1),
            Self::SideBySide => (n, 1),
            Self::TopBottom => (1, n),
            Self::Grid | Self::Pairs => {
                let cols = (n as f64).sqrt().ceil() as usize;
                (cols, n.div_ceil(cols))
            }
        }
    }

    /// Normalised canvas rectangle `(x, y, w, h)` of tile `i`.
    pub fn tile_rect(self, i: usize, n: usize) -> (f32, f32, f32, f32) {
        let (cols, rows) = self.grid(n);
        let (c, r) = (i % cols, i / cols);
        let (w, h) = (1.0 / cols as f32, 1.0 / rows as f32);
        (c as f32 * w, r as f32 * h, w, h)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wipe {
    pub vertical: bool,
    /// Divider position, `0..=1` across the canvas.
    pub position: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CompositeSpec {
    /// All layers, bottom first.
    pub layers: Vec<LayerSpec>,
    pub wipe: Option<Wipe>,
    pub stabilize: bool,
    pub layout: Layout,
    /// Number of tiles in tiled layouts.
    pub tiles: usize,
    /// How large a tile is; `None` = as the picture of the lowest layer.
    pub space: Option<Space>,
    /// Cap on the composited canvas width (live preview); exports leave it
    /// unset and render every tile at full source resolution.
    pub max_width: Option<u32>,
    /// Picture-in-picture: one layer's zoom-follow crop shown in a corner
    /// window over the full view.
    pub inset: Option<Inset>,
}

/// As large as this part of the picture of the layer `lane`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Space {
    pub lane: usize,
    pub w: f64,
    pub h: f64,
}

/// A corner window showing part of one layer, enlarged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Inset {
    /// The layer (its `lane`) to show.
    pub lane: usize,
    pub crop: NormRect,
}

/// Where the inset window sits on the canvas, normalised: bottom-right, a
/// third of the width (less if the canvas is short), with a small margin. It
/// has the shape of a picture of `w × h`.
pub fn inset_rect(canvas_w: f64, canvas_h: f64, w: f64, h: f64) -> NormRect {
    let aspect = h / w.max(1.0);
    let iw = (0.34 * canvas_w).min(0.45 * canvas_h / aspect);
    let ih = iw * aspect;
    let m = 0.02 * canvas_h;
    NormRect {
        x: ((canvas_w - iw - m) / canvas_w) as f32,
        y: ((canvas_h - ih - m) / canvas_h) as f32,
        w: (iw / canvas_w) as f32,
        h: (ih / canvas_h) as f32,
    }
}

/// Where a composite is drawn: the live view draws straight into the buffer
/// the UI shows, so a frame is not copied once more on its way to the screen.
pub trait PixelBuffer {
    /// A buffer for `width × height` RGBA pixels.
    fn allocate(width: u32, height: u32) -> Self;
    fn bytes_mut(&mut self) -> &mut [u8];
}

impl PixelBuffer for Vec<u8> {
    fn allocate(width: u32, height: u32) -> Self {
        vec![0; width as usize * height as usize * 4]
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        self
    }
}

pub struct Composited<B = Vec<u8>> {
    pub width: u32,
    pub height: u32,
    pub pixels: B,
    pub errors: Vec<String>,
}

/// A visible layer's decoded picture, ready to place on the canvas.
struct DecodedLayer<'a> {
    spec: &'a LayerSpec,
    frame: RgbaFrame,
    /// Camera shake to undo, in frame pixels.
    shift: (i32, i32),
    /// Earlier frames drawn faintly over it.
    ghosts: Vec<(RgbaFrame, Ghost)>,
}

impl DecodedLayer<'_> {
    /// The part that is shown, moved along with the shake of the camera.
    fn crop(&self) -> Option<NormRect> {
        let part = self.spec.crop?;
        Some(NormRect {
            x: part.x + self.shift.0 as f32 / self.frame.width.max(1) as f32,
            y: part.y + self.shift.1 as f32 / self.frame.height.max(1) as f32,
            ..part
        })
    }
}

/// The size of a tile in pixels; `None` if there is no picture.
fn tile_size(spec: &CompositeSpec, decoded: &[DecodedLayer<'_>]) -> Option<(u32, u32)> {
    let first = decoded.first()?;
    let Some(space) = spec.space else {
        return Some((first.frame.width, first.frame.height));
    };
    let like = decoded.iter().find(|d| d.spec.lane == space.lane);
    let frame = &like.unwrap_or(first).frame;
    let side = |n: u32, part: f64| ((f64::from(n) * part).round() as u32).max(1);
    Some((side(frame.width, space.w), side(frame.height, space.h)))
}

/// Canvas size and tiling of one composite.
struct Canvas {
    width: u32,
    height: u32,
    layout: Layout,
    tiles: usize,
}

impl Canvas {
    fn new(spec: &CompositeSpec, (tile_w, tile_h): (u32, u32)) -> Self {
        let (cols, rows) = spec.layout.grid(spec.tiles);
        let (mut width, mut height) = (tile_w * cols as u32, tile_h * rows as u32);
        if let Some(max) = spec.max_width.filter(|&m| width > m && m > 0) {
            height = (u64::from(height) * u64::from(max) / u64::from(width)).max(1) as u32;
            width = max;
        }
        Self {
            width,
            height,
            layout: spec.layout,
            tiles: spec.tiles,
        }
    }

    /// The tiles a layer is shown in; `None` when it fills the canvas.
    fn tiles_of(&self, layer: &LayerSpec) -> Option<std::ops::Range<usize>> {
        self.layout
            .is_tiled()
            .then(|| layer.tile.map_or(0..self.tiles, |t| t..t + 1))
    }

    /// Pixel rectangle `(x, y, w, h)` of tile `slot`.
    fn tile(&self, slot: usize) -> (usize, usize, usize, usize) {
        let (x, y, w, h) = self.layout.tile_rect(slot, self.tiles);
        let (fw, fh) = (self.width as f32, self.height as f32);
        let (x0, y0) = ((x * fw).round() as usize, (y * fh).round() as usize);
        let (x1, y1) = (
            ((x + w) * fw).round() as usize,
            ((y + h) * fh).round() as usize,
        );
        (x0, y0, x1 - x0, y1 - y0)
    }

    /// Size of the area a layer fills.
    fn fill_size(&self, layer: &LayerSpec) -> (u32, u32) {
        self.tiles_of(layer).map_or((self.width, self.height), |t| {
            let (_, _, w, h) = self.spot(layer, t.start);
            (w as u32, h as u32)
        })
    }

    /// Pixel rectangle of the layer's picture in tile `slot`.
    fn spot(&self, layer: &LayerSpec, slot: usize) -> (usize, usize, usize, usize) {
        let (x, y, w, h) = self.tile(slot);
        let Some(fit) = layer.fit else {
            return (x, y, w, h);
        };
        let along = |from: f32, size: f32, n: usize| {
            let size = ((size * n as f32).round() as usize).clamp(1.min(n), n);
            (((from * n as f32).round() as usize).min(n - size), size)
        };
        let ((fx, fw), (fy, fh)) = (along(fit.x, fit.w, w), along(fit.y, fit.h, h));
        (x + fx, y + fy, fw, fh)
    }

    /// Opacity, blending and area of the `i`th visible layer, once for each
    /// place it is drawn.
    fn placements(
        &self,
        layer: &LayerSpec,
        i: usize,
        wipe: Option<Wipe>,
    ) -> Vec<(f32, BlendMode, Region)> {
        if let Some(tiles) = self.tiles_of(layer) {
            // Tiles are independent views: full opacity, plain blending. Only
            // the second layer of a pair is laid over something.
            let (opacity, blend) = if self.layout == Layout::Pairs && i > 0 {
                (layer.opacity, layer.blend)
            } else {
                (1.0, BlendMode::Normal)
            };
            let region = |t| {
                let (x, y, w, h) = self.spot(layer, t);
                Region::Tile { x, y, w, h }
            };
            return tiles.map(|t| (opacity, blend, region(t))).collect();
        }
        vec![match wipe {
            Some(wipe) if i > 0 => {
                let at = wipe.position.clamp(0.0, 1.0);
                let region = if wipe.vertical {
                    Region::RightOf((at * self.width as f32) as usize)
                } else {
                    Region::Below((at * self.height as f32) as usize)
                };
                (1.0, BlendMode::Normal, region)
            }
            // The lowest visible layer is the backdrop: always fully opaque,
            // so hiding layer 1 leaves the next one solid instead of dimmed.
            _ if i == 0 => (1.0, layer.blend, Region::All),
            _ => (layer.opacity, layer.blend, Region::All),
        }]
    }
}

struct Reference {
    source: SourceId,
    path: PathBuf,
    lens: Option<Lens>,
    sync_frame: u64,
    roi: NormRect,
    template: Option<Template>,
}

pub struct Renderer {
    pool: DecoderPool,
    references: HashMap<usize, Reference>,
    shifts: HashMap<(usize, u64), (i32, i32)>,
}

impl Renderer {
    pub fn new(options: DecodeOptions) -> Self {
        Self {
            pool: DecoderPool::new(options),
            references: HashMap::new(),
            shifts: HashMap::new(),
        }
    }

    pub fn set_options(&mut self, options: DecodeOptions) {
        if options != self.pool.options() {
            self.pool.set_options(options);
            self.references.clear();
            self.shifts.clear();
        }
    }

    pub fn editor_frame(
        &mut self,
        source: SourceId,
        path: &std::path::Path,
        lens: Option<Lens>,
        frame: u64,
    ) -> Result<RgbaFrame, DecodeError> {
        let key = DecoderKey {
            source,
            lane: Lane::Editor,
        };
        self.pool.focus([key]);
        self.pool.frame(key, path, lens, frame)
    }

    /// One unit of background prefetch work on the first key that has any.
    pub fn prefetch(&mut self, keys: &[DecoderKey], forward: bool) -> bool {
        keys.iter().any(|k| self.pool.prefetch(*k, forward))
    }

    fn shift_for(&mut self, layer: &LayerSpec, frame: &RgbaFrame) -> (i32, i32) {
        let Some(roi) = layer.roi else { return (0, 0) };
        let stale = self.references.get(&layer.lane).is_none_or(|r| {
            let was = (r.source, &r.path, r.lens, r.sync_frame, r.roi);
            was != (layer.source, &layer.path, layer.lens, layer.sync_frame, roi)
        });
        if stale {
            let key = DecoderKey {
                source: layer.source,
                lane: Lane::Reference(layer.lane),
            };
            let template = self
                .pool
                .frame(key, &layer.path, layer.lens, layer.sync_frame)
                .ok()
                .and_then(|reference| Template::capture(&reference, roi));
            self.references.insert(
                layer.lane,
                Reference {
                    source: layer.source,
                    path: layer.path.clone(),
                    lens: layer.lens,
                    sync_frame: layer.sync_frame,
                    roi,
                    template,
                },
            );
            self.shifts.retain(|(lane, _), _| *lane != layer.lane);
        }
        if self.shifts.len() > 20_000 {
            self.shifts.clear();
        }
        let Some(template) = self
            .references
            .get(&layer.lane)
            .and_then(|r| r.template.as_ref())
        else {
            return (0, 0);
        };
        *self
            .shifts
            .entry((layer.lane, layer.frame))
            .or_insert_with(|| template.estimate_shift(frame, DEFAULT_RADIUS))
    }

    /// Decoder lane for a layer's playback. A zoom-follow crop enlarges a small
    /// part of the picture, so a zoomed layer decodes at full resolution even
    /// when the rest of the preview uses a smaller size. A part of another shape
    /// that is as large as it can be is not enlarged.
    pub fn play_lane(&self, layer: &LayerSpec) -> Lane {
        let enlarged = |c: NormRect| c.w.max(c.h) < 0.999;
        if layer.crop.is_some_and(enlarged) && self.pool.options().max_width.is_some() {
            Lane::Sharp(layer.lane)
        } else {
            Lane::Layer(layer.lane)
        }
    }

    pub fn composite<B: PixelBuffer>(&mut self, spec: &CompositeSpec) -> Option<Composited<B>> {
        let inset_layer = spec
            .inset
            .and_then(|i| spec.layers.iter().find(|l| l.lane == i.lane && l.visible));
        // The corner window enlarges part of the picture: read it at full size.
        let sharp = inset_layer
            .filter(|_| self.pool.options().max_width.is_some())
            .map(|l| {
                (
                    DecoderKey {
                        source: l.source,
                        lane: Lane::Sharp(l.lane),
                    },
                    l,
                )
            });
        self.keep_decoders_for(spec, sharp.map(|(k, _)| k));

        let (decoded, sharp, errors) = self.decode_layers(spec, sharp);
        let canvas = Canvas::new(spec, tile_size(spec, &decoded)?);
        let (width, height) = (canvas.width, canvas.height);

        // Cut out the part that is shown and scale it to the area it fills.
        const WHOLE: NormRect = NormRect::WHOLE;
        let zoom = |frame: &RgbaFrame, d: &DecodedLayer<'_>, warp: Option<Warp>| {
            let (w, h) = canvas.fill_size(d.spec);
            match (warp, d.crop()) {
                (Some(warp), crop) => {
                    compositor::resample_through(frame, crop.unwrap_or(WHOLE), &warp, w, h)
                }
                (None, Some(crop)) => compositor::resample_crop(frame, crop, w, h),
                (None, None) if d.spec.fit.is_some() => {
                    compositor::resample_crop(frame, WHOLE, w, h)
                }
                (None, None) => frame.clone(),
            }
        };
        let pictures: Vec<(RgbaFrame, Vec<RgbaFrame>)> = decoded
            .iter()
            .map(|d| {
                (
                    zoom(&d.frame, d, d.spec.warp),
                    d.ghosts
                        .iter()
                        .map(|(g, how)| zoom(g, d, how.warp))
                        .collect(),
                )
            })
            .collect();

        // Boats are looked for in the whole picture, zoomed in or not.
        let boats: Vec<Option<Mask>> = decoded
            .par_iter()
            .map(|d| {
                let finder = d.spec.boat.as_ref()?;
                let mask = finder.river.boat_in(&d.frame, finder.sensitivity);
                Some(match &d.spec.warp {
                    Some(warp) => mask.through(warp),
                    None => mask,
                })
            })
            .collect();

        let mut inputs: Vec<LayerInput<'_>> = Vec::new();
        for (i, (layer, (frame, ghosts))) in decoded.iter().zip(&pictures).enumerate() {
            // Undo the measured shake, converted from layer pixels to canvas
            // pixels. A part of the picture was already cut out with it.
            let (dx, dy) = layer.crop().map_or(layer.shift, |_| (0, 0));
            let offset = (
                -(dx as f32) * width as f32 / layer.frame.width as f32,
                -(dy as f32) * height as f32 / layer.frame.height as f32,
            );
            let crop = layer.crop().unwrap_or(WHOLE);
            let boat = boats[i].as_ref().map(|mask| Boat { mask, crop });
            for (opacity, blend, region) in canvas.placements(layer.spec, i, spec.wipe) {
                inputs.push(LayerInput {
                    frame,
                    opacity,
                    blend,
                    offset,
                    region,
                    boat,
                });
                // Ghosts sit over their own layer, faded with it, so the boat shows
                // at earlier positions while the static background stays put.
                for (ghost, (_, how)) in ghosts.iter().zip(&layer.ghosts) {
                    inputs.push(LayerInput {
                        frame: ghost,
                        opacity: how.opacity * opacity,
                        blend: BlendMode::Normal,
                        offset,
                        region,
                        boat: None,
                    });
                }
            }
        }

        let mut pixels = B::allocate(width, height);
        compositor::composite(&inputs, width, height, pixels.bytes_mut());
        if let Some(inset) = spec.inset
            && let Some(frame) = sharp.as_ref().or_else(|| {
                decoded
                    .iter()
                    .find(|d| d.spec.lane == inset.lane)
                    .map(|d| &d.frame)
            })
        {
            draw_inset(pixels.bytes_mut(), (width, height), frame, inset.crop);
        }
        Some(Composited {
            width,
            height,
            pixels,
            errors,
        })
    }

    /// Closes decoders of removed layers and gives this view's the memory.
    fn keep_decoders_for(&mut self, spec: &CompositeSpec, sharp: Option<DecoderKey>) {
        let mut playing: Vec<DecoderKey> = spec
            .layers
            .iter()
            .map(|l| DecoderKey {
                source: l.source,
                lane: self.play_lane(l),
            })
            .chain(sharp)
            .collect();
        let references: Vec<DecoderKey> = spec
            .layers
            .iter()
            .map(|l| DecoderKey {
                source: l.source,
                lane: Lane::Reference(l.lane),
            })
            .collect();
        self.pool
            .retain(|k| k.lane == Lane::Editor || playing.contains(k) || references.contains(k));
        playing.retain(|k| {
            spec.layers.iter().any(|l| {
                l.visible
                    && l.source == k.source
                    && matches!(k.lane, Lane::Layer(n) | Lane::Sharp(n) if n == l.lane)
            })
        });
        self.pool.focus(playing);
    }

    /// Decodes every visible layer (in parallel), its ghosts and the inset's
    /// full-size frame, and measures camera shake where asked.
    fn decode_layers<'a>(
        &mut self,
        spec: &'a CompositeSpec,
        sharp: Option<(DecoderKey, &'a LayerSpec)>,
    ) -> (Vec<DecodedLayer<'a>>, Option<RgbaFrame>, Vec<String>) {
        let visible: Vec<&LayerSpec> = spec.layers.iter().filter(|l| l.visible).collect();
        let mut requests: Vec<FrameRequest<'_>> = visible
            .iter()
            .map(|l| FrameRequest {
                key: DecoderKey {
                    source: l.source,
                    lane: self.play_lane(l),
                },
                path: &l.path,
                lens: l.lens,
                index: l.frame,
                extras: l.ghosts.iter().map(|g| g.frame).collect(),
            })
            .collect();
        // A layer already zoomed in is decoded at full size anyway.
        let sharp = sharp.filter(|(key, _)| requests.iter().all(|r| r.key != *key));
        requests.extend(sharp.map(|(key, l)| FrameRequest {
            key,
            path: &l.path,
            lens: l.lens,
            index: l.frame,
            extras: Vec::new(),
        }));

        let mut results = self.pool.frames(requests);
        let sharp = sharp
            .and_then(|_| results.pop())
            .and_then(Result::ok)
            .map(|(frame, _)| frame);
        let mut errors = Vec::new();
        let mut decoded = Vec::new();
        for (layer, result) in visible.into_iter().zip(results) {
            match result {
                Ok((frame, extras)) => {
                    // A zoom-follow crop already follows the boat; stabilising too would fight it.
                    let shift = if spec.stabilize && !layer.follows {
                        self.shift_for(layer, &frame)
                    } else {
                        (0, 0)
                    };
                    let ghosts = extras
                        .into_iter()
                        .zip(&layer.ghosts)
                        .filter_map(|(picture, how)| Some((picture?, *how)))
                        .collect();
                    decoded.push(DecodedLayer {
                        spec: layer,
                        frame,
                        shift,
                        ghosts,
                    });
                }
                Err(e) => errors.push(format!("layer {}: {e}", layer.lane + 1)),
            }
        }
        (decoded, sharp, errors)
    }
}

/// Draws the picture-in-picture window: `crop` of `frame` in the canvas corner.
fn draw_inset(pixels: &mut [u8], (width, height): (u32, u32), frame: &RgbaFrame, crop: NormRect) {
    let r = inset_rect(
        f64::from(width),
        f64::from(height),
        f64::from(frame.width) * f64::from(crop.w),
        f64::from(frame.height) * f64::from(crop.h),
    );
    let (x0, y0) = (
        (r.x * width as f32) as usize,
        (r.y * height as f32) as usize,
    );
    let (iw, ih) = ((r.w * width as f32) as u32, (r.h * height as f32) as u32);
    if iw <= 8 || ih <= 8 {
        return;
    }
    let small = compositor::resample_crop(frame, crop, iw, ih);
    let row_bytes = iw as usize * 4;
    for (y, src) in small.pixels().chunks_exact(row_bytes).enumerate() {
        let start = ((y0 + y) * width as usize + x0) * 4;
        if let Some(dst) = pixels.get_mut(start..start + row_bytes) {
            dst.copy_from_slice(src);
        }
    }
}
