//! What the comparison shows at one master-clock position: composite spec,
//! overlay scene and HUD. The live view and every export build frames here.

use std::sync::atomic::AtomicBool;

use super::*;
use crate::app::notes_ui::{OpenNote, note_drawings, note_texts, seen_notes};
use crate::camera::{self, BankPair, Banks, Clicked, Laid};
use crate::export::Output;
use crate::model::{
    CameraSetup, Framed, NormRect, NoteSize, Shapes, TalkView, fit_in, largest, same_shape,
};
use crate::render::{BoatFinder, Ghost, Space};
use crate::solid::Stretch;

/// Strobe settings: `count` ghosts, `spacing` source frames apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GhostOpts {
    pub count: u32,
    pub spacing: u32,
}

/// "Solid boats": every boat at full strength, only the river blended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolidOpts {
    pub sensitivity: f32,
    /// Learn a river that is still missing on the spot (exports) instead of
    /// showing that layer without it for now (live view).
    pub wait: bool,
}

/// "Match backgrounds": every run as the camera of the lowest one saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BankOpts {
    /// Find out on the spot what is not known yet (exports) instead of showing
    /// those runs as they are for now (live view).
    pub wait: bool,
}

/// View toggles read from the UI; they shape both the live view and exports.
#[derive(Debug, Clone, Copy, Default)]
pub struct CompareOpts {
    pub timing: Timing,
    pub layout: Layout,
    pub water: bool,
    pub gates: bool,
    /// Purple/pink sync & alignment markers (display only: syncing still uses them).
    pub markers: bool,
    /// Thickness multiplier for overlay lines.
    pub line_scale: f32,
    /// Show the zoom in a corner window instead of zooming the whole view.
    pub zoom_inset: bool,
    pub trails: bool,
    /// Racing-line comparison: colour each run's line by its distance from
    /// layer 1's line (same camera only).
    pub line_gap: bool,
    pub hull: bool,
    pub hud: bool,
    /// Notes written at moments of the runs.
    pub notes: NotesShown,
    /// How large their text is, unless they say so themselves.
    pub note_size: NoteSize,
    /// Go slower and faster where the clips say so.
    pub paces: bool,
    pub annotations: bool,
    /// Tiled layouts: show every drawing in every tile, not only in the tile
    /// it was drawn on.
    pub mirror_drawings: bool,
    pub stabilize: bool,
    pub wipe: Option<Wipe>,
    pub ghosts: Option<GhostOpts>,
    pub solid: Option<SolidOpts>,
    pub banks: Option<BankOpts>,
    /// The picture shapes of the runs.
    pub shapes: Shapes,
    /// The shape and size of exported pictures.
    pub output: Output,
    /// Canvas width cap for the live preview; `None` (exports) = full resolution.
    pub max_width: Option<u32>,
}

/// What a voice-over keeps of them, and brings back.
impl CompareOpts {
    #[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
    pub fn view(&self) -> TalkView {
        TalkView {
            layout: self.layout.index(),
            sync: self.timing.sync,
            pauses: self.timing.pauses,
            gate_lock: self.timing.gate_lock,
            wipe: self.wipe.map(|w| w.position),
            wipe_vertical: self.wipe.is_some_and(|w| w.vertical),
            zoom_inset: self.zoom_inset,
            stabilize: self.stabilize,
            ghosts: self.ghosts.map(|g| (g.count, g.spacing)),
            solid: self.solid.map(|s| s.sensitivity),
            banks: self.banks.is_some(),
            shapes: self.shapes,
            trails: self.trails,
            line_gap: self.line_gap,
            hull: self.hull,
            hud: self.hud,
            markers: self.markers,
            gates: self.gates,
            water: self.water,
            notes: self.notes != NotesShown::Off,
            drawings: self.annotations,
            mirror_drawings: self.mirror_drawings,
        }
    }

    pub fn with_view(self, v: &TalkView) -> Self {
        Self {
            timing: v.timing(),
            layout: Layout::from_index(v.layout),
            water: v.water,
            gates: v.gates,
            markers: v.markers,
            zoom_inset: v.zoom_inset,
            trails: v.trails,
            line_gap: v.line_gap,
            hull: v.hull,
            hud: v.hud,
            // A recording goes on like a video, also where the picture is held.
            notes: if v.notes {
                NotesShown::Playing(NotesShown::SPOKEN_OVER)
            } else {
                NotesShown::Off
            },
            annotations: v.drawings,
            mirror_drawings: v.mirror_drawings,
            stabilize: v.stabilize,
            wipe: v.wipe.map(|position| Wipe {
                vertical: v.wipe_vertical,
                position: position.clamp(0.0, 1.0),
            }),
            // Within what the window offers, whatever a project file says.
            ghosts: v.ghosts.map(|(count, spacing)| GhostOpts {
                count: count.clamp(1, 12),
                spacing: spacing.clamp(1, 30),
            }),
            solid: v.solid.map(|sensitivity| SolidOpts {
                sensitivity: sensitivity.clamp(0.0, 1.0),
                wait: self.solid.is_some_and(|s| s.wait),
            }),
            banks: v.banks.then_some(BankOpts {
                wait: self.banks.is_some_and(|b| b.wait),
            }),
            shapes: match v.shapes {
                Shapes::All(shape) if !shape.is_sound() => Shapes::Own,
                shapes => shapes,
            },
            // Belong to this window.
            line_scale: self.line_scale,
            note_size: self.note_size,
            // What was recorded went as fast as it went.
            paces: false,
            output: self.output,
            max_width: self.max_width,
        }
    }
}

impl CompareOpts {
    /// Whether the runs lie over each other, in pairs too.
    pub fn stacked(&self) -> bool {
        !self.layout.is_tiled() || self.layout == Layout::Pairs
    }

    /// Which part of the runs is shown.
    pub fn framed(&self) -> Framed {
        Framed {
            shapes: self.shapes,
            stacked: self.stacked(),
            unzoomed: self.zoom_inset,
        }
    }
}

/// Draws the split-screen line into `scene`.
pub fn wipe_line(scene: &mut Scene, opts: &CompareOpts) {
    let Some(w) = opts.wipe.filter(|_| !opts.layout.is_tiled()) else {
        return;
    };
    let (a, b) = if w.vertical {
        (Pt::new(w.position, 0.0), Pt::new(w.position, 1.0))
    } else {
        (Pt::new(0.0, w.position), Pt::new(1.0, w.position))
    };
    scene.line(a, b, [255, 255, 255, 230], 2.0);
}

/// Everything needed to show (or export) one master-clock position.
pub struct FrameBundle {
    pub spec: CompositeSpec,
    /// Overlays in normalised canvas coordinates (tiles already mapped).
    pub scene: Scene,
    /// HUD lines for the overlay layout (tiled layouts caption each tile instead).
    pub hud: Vec<HudLine>,
    /// Size of the whole picture in pixels as filmed.
    pub canvas: (f64, f64),
    /// How many times larger than filmed the most enlarged picture is in it.
    pub enlarged: f64,
    pub samples: Vec<Option<LayerSample>>,
    /// From the view each layer is brought to, to its own picture.
    pub warps: Vec<Option<Warp>>,
    /// Rivers "Solid boats" still has to learn, with their clip's name.
    pub rivers_missing: Vec<(Stretch, String)>,
    /// Pairs "Match backgrounds" still has to look at, with the upper clip's
    /// name.
    pub banks_missing: Vec<(BankPair, String)>,
    /// Layers it is not sure about here, and whether it knows anything of them.
    pub banks_unsure: Vec<(usize, bool)>,
}

/// Why "Match backgrounds" can do nothing for the comparison as it is shown.
pub(super) fn banks_blocked(project: &Project, opts: &CompareOpts) -> Option<&'static str> {
    if opts.layout.is_tiled() && opts.layout != Layout::Pairs {
        Some("Choose the Overlay or Pairs layout to match backgrounds")
    } else if project.comparison.iter().filter(|l| l.visible).count() < 2 {
        Some("Show two or more layers to match backgrounds")
    } else {
        None
    }
}

/// The pair of these two layers' clips.
pub(super) fn bank_pair(project: &Project, under: usize, over: usize) -> Option<BankPair> {
    let stretch = |i: usize| {
        let clip = project.clip(project.comparison.get(i)?.clip_id)?;
        let source = project.clip_source(clip)?;
        Some(Stretch {
            path: source.file_path.clone(),
            lens: source.lens,
            first: clip.in_frame,
            last: clip.out_frame,
        })
    };
    Some(BankPair {
        under: stretch(under)?,
        over: stretch(over)?,
    })
}

/// How a layer is brought to the view of the lowest one.
struct Brought {
    banks: Arc<Banks>,
    /// Whether this is the lowest one itself.
    is_lowest: bool,
    laid: Laid,
}

impl Brought {
    /// From the lowest layer's view now to this layer's frame `frame`, while it
    /// shows `now`.
    fn to_frame(&self, now: u64, frame: u64) -> Warp {
        let path = if self.is_lowest {
            &self.banks.under
        } else {
            &self.banks.over
        };
        self.laid.warp.then(&path.warp(now, frame))
    }

    /// The clip with its boat where it was past the bank, as seen now.
    fn carried(&self, clip: &ClipCut, now: u64) -> ClipCut {
        let carry = |k: &HullKeyFrame| {
            let back = self.to_frame(now, k.frame).inverse()?;
            Some(HullKeyFrame {
                bow: back.pt(k.bow)?,
                stern: back.pt(k.stern)?,
                ..*k
            })
        };
        ClipCut {
            hull_keys: clip.hull_keys.iter().filter_map(carry).collect(),
            ..clip.clone()
        }
    }
}

/// Why "Solid boats" can do nothing for the comparison as it is shown now.
pub(super) fn solid_blocked(project: &Project, opts: &CompareOpts) -> Option<&'static str> {
    let mut shown = project.comparison.iter().filter(|l| l.visible);
    if opts.layout.is_tiled() && opts.layout != Layout::Pairs {
        Some("Choose the Overlay or Pairs layout to see solid boats")
    } else if opts.wipe.is_some() && !opts.layout.is_tiled() {
        Some("Turn the wipe off to see solid boats")
    } else if shown.clone().count() < 2 {
        Some("Show two or more layers to see solid boats")
    } else if shown.any(|l| l.blend_mode != BlendMode::Normal) {
        Some("Set every layer to Normal blending to see solid boats")
    } else {
        None
    }
}

/// Deterministic, UI-independent frame description: shared by the live view,
/// pop-out viewer, PNG stills, MP4 export and the PDF report so they always agree.
pub fn build_compare_frame(project: &Project, master: i64, opts: &CompareOpts) -> FrameBundle {
    build_compare_frame_with(
        project,
        master,
        opts,
        project.annotations.iter().collect(),
        None,
    )
}

/// Tile slot of each layer: visible layers that have something to show get
/// one, in stack order. All `None` in the overlay layout. In pairs the lowest
/// one has none either, being in every tile (unless it is alone).
pub(super) fn tile_slots(
    project: &Project,
    samples: &[Option<LayerSample>],
    layout: Layout,
) -> Vec<Option<usize>> {
    let mut slots: Vec<Option<usize>> = vec![None; samples.len()];
    if layout.is_tiled() {
        let mut next = 0;
        for (i, (layer, sample)) in project.comparison.iter().zip(samples).enumerate() {
            if layer.visible && sample.is_some() {
                slots[i] = Some(next);
                next += 1;
            }
        }
        if layout == Layout::Pairs && next > 1 {
            for slot in &mut slots {
                *slot = slot.and_then(|s: usize| s.checked_sub(1));
            }
        }
    }
    slots
}

/// Where the pictures of the layers go.
pub(super) struct Places {
    /// See [`tile_slots`].
    pub slots: Vec<Option<usize>>,
    /// How many tiles there are, at least one.
    pub tiles: usize,
    layout: Layout,
    /// How large a tile is, and that in pixels as filmed.
    pub space: Option<Space>,
    pub tile: (f64, f64),
    /// Where in its tile a layer's picture is, if it does not fill it.
    fits: Vec<Option<NormRect>>,
}

impl Places {
    pub fn new(project: &Project, samples: &[Option<LayerSample>], layout: Layout) -> Self {
        let slots = tile_slots(project, samples, layout);
        // The size of each picture as filmed, before zooming in, and of its video.
        let sizes: Vec<Option<[(f64, f64); 2]>> = (project.comparison.iter().zip(samples))
            .map(|(layer, sample)| {
                let s = sample.as_ref().filter(|_| layer.visible)?;
                let source = project.source(s.source)?;
                let (w, h) = (f64::from(source.width), f64::from(source.height));
                let (pw, ph) = s.crop.map_or((1.0, 1.0), |c| {
                    let shown = f64::from(c.w) * w / (f64::from(c.h) * h).max(1e-6);
                    largest(shown, w, h)
                });
                Some([(pw * w, ph * h), (w, h)])
            })
            .collect();
        let ratio = |i: usize| sizes[i].map(|[(w, h), _]| w / h.max(1.0));
        let shown = || (0..sizes.len()).filter_map(|i| Some((i, ratio(i)?)));
        // Pictures beside each other share tiles of one shape: the one they fill
        // most of, all together. Those over each other have the lowest one's.
        let alone = layout.is_tiled() && layout != Layout::Pairs;
        let mut best: Option<(usize, f64, f64)> = None;
        for (i, own) in shown() {
            let filled: f64 = shown().map(|(_, r)| (r / own).min(own / r)).sum();
            let better = best.is_none_or(|(_, wide, most)| {
                filled > most + 1e-3
                    || (filled > most - 1e-3 && own > wide && !same_shape(own, wide))
            });
            if better && (alone || best.is_none()) {
                best = Some((i, own, filled));
            }
        }
        let fits = (0..sizes.len())
            .map(|i| {
                let (own, (_, of_tile, _)) = (ratio(i)?, best?);
                (alone && !same_shape(own, of_tile)).then(|| fit_in(NormRect::WHOLE, own, of_tile))
            })
            .collect();
        let like = best.and_then(|(lane, ..)| Some((lane, sizes[lane]?)));
        Self {
            tiles: slots.iter().flatten().count().max(1),
            slots,
            layout,
            space: like.map(|(lane, [(w, h), (vw, vh)])| Space {
                lane,
                w: w / vw.max(1.0),
                h: h / vh.max(1.0),
            }),
            tile: like.map_or((1920.0, 1080.0), |(_, [size, _])| size),
            fits,
        }
    }

    /// The tile of layer `i` on the canvas. `None` if it has none of its own.
    pub fn tile_of(&self, i: usize) -> Option<NormRect> {
        let slot = (*self.slots.get(i)?)?;
        let (x, y, w, h) = self.layout.tile_rect(slot, self.tiles);
        Some(NormRect { x, y, w, h })
    }

    /// The picture of layer `i` on the canvas, without bars beside it.
    pub fn picture_of(&self, i: usize) -> Option<NormRect> {
        let tile = self.tile_of(i)?;
        Some(self.fits[i].map_or(tile, |f| f.within(tile)))
    }

    /// The size of the canvas in pixels as filmed.
    pub fn canvas(&self) -> (f64, f64) {
        let (cols, rows) = self.layout.grid(self.tiles);
        (self.tile.0 * cols as f64, self.tile.1 * rows as f64)
    }
}

/// Opacity of a layer paired with the lowest one alone, from its opacity in a
/// stack with `below` visible layers under it. An even share of the stack
/// becomes an even share of the pair; 0 and 100 % stay as they are.
fn pair_opacity(opacity: f32, below: usize) -> f32 {
    let weight = opacity * below as f32;
    if below == 0 {
        opacity
    } else {
        weight / (1.0 - opacity + weight)
    }
}

/// Like [`build_compare_frame`], with these drawings instead of the project's.
pub(super) fn build_compare_frame_with(
    project: &Project,
    master: i64,
    opts: &CompareOpts,
    drawings: Vec<&Annotation>,
    open: Option<&OpenNote>,
) -> FrameBundle {
    let mut samples = project.layer_samples(master, opts.timing, opts.framed());
    // Picture-in-picture: the zoom goes in a corner window and the layers
    // themselves are not zoomed.
    let inset = project
        .zoom_leader()
        .filter(|_| opts.zoom_inset)
        .and_then(|lane| {
            let zoomed = Framed {
                unzoomed: false,
                ..opts.framed()
            };
            let near = project.layer_samples(master, opts.timing, zoomed);
            let crop = near.get(lane).copied().flatten()?.crop?;
            Some(Inset { lane, crop })
        });

    let tiled = opts.layout.is_tiled();
    let places = Places::new(project, &samples, opts.layout);
    let slots = &places.slots;
    let pairs = opts.layout == Layout::Pairs;
    // The layer every pair is compared with, if there is a pair.
    let paired = (0..slots.len()).find(|&i| {
        pairs && slots[i].is_none() && project.comparison[i].visible && samples[i].is_some()
    });

    let solid = opts
        .solid
        .filter(|_| solid_blocked(project, opts).is_none());
    let mut rivers_missing = Vec::new();

    let matching = opts
        .banks
        .filter(|_| banks_blocked(project, opts).is_none());
    let (mut banks_missing, mut banks_unsure) = (Vec::new(), Vec::new());
    let mut brought: Vec<Option<Brought>> = samples.iter().map(|_| None).collect();
    if let Some(how) = matching
        && let Some(lowest) = project.lowest_shown(&samples)
        && let Some(LayerSample {
            frame,
            source,
            crop,
            follows,
            ..
        }) = samples[lowest]
    {
        for i in lowest + 1..samples.len() {
            let layer = &project.comparison[i];
            let Some(sample) = samples[i].as_mut().filter(|_| layer.visible) else {
                continue;
            };
            let Some(pair) = bank_pair(project, lowest, i) else {
                continue;
            };
            let known = camera::matched(&pair).or_else(|| {
                how.wait
                    .then(|| camera::match_banks(&pair, &AtomicBool::new(false), |_| ()))
            });
            let banks = match known {
                Some(Ok(banks)) => banks,
                Some(Err(_)) => {
                    banks_unsure.push((i, false));
                    continue;
                }
                None => {
                    let name = project.clip(layer.clip_id).map(|c| c.name.clone());
                    banks_missing.push((pair, name.unwrap_or_default()));
                    continue;
                }
            };
            let (under, over) = ((source, &pair.under), (sample.source, &pair.over));
            let clicked = project.clicked_banks(
                (under.0, under.1.first..=under.1.last),
                (over.0, over.1.first..=over.1.last),
            );
            let clicked: Vec<Clicked<'_>> = (clicked.iter())
                .map(|c| Clicked {
                    under: c.frame_a,
                    over: c.frame_b,
                    points: &c.points,
                })
                .collect();
            let laid = banks.laid(frame, sample.frame, &clicked);
            if laid.is_none_or(|l| !l.sure) {
                banks_unsure.push((i, laid.is_some()));
            }
            let Some(laid) = laid else { continue };
            // All of them show the same part of the same view.
            (sample.crop, sample.follows) = (crop, follows);
            brought[lowest].get_or_insert_with(|| Brought {
                banks: Arc::clone(&banks),
                is_lowest: true,
                laid: Laid {
                    warp: Warp::IDENTITY,
                    sure: true,
                },
            });
            brought[i] = Some(Brought {
                banks,
                is_lowest: false,
                laid,
            });
        }
    }

    let layers = project
        .comparison
        .iter()
        .zip(&samples)
        .enumerate()
        .filter_map(|(lane, (layer, sample))| {
            let s = (*sample)?;
            let clip = project.clip(layer.clip_id)?;
            let source = project.source(s.source)?;
            let ghosts = opts
                .ghosts
                .filter(|g| g.count > 0 && g.spacing > 0)
                .map(|g| {
                    (1..=u64::from(g.count))
                        .rev()
                        .filter_map(|k| {
                            let f = s
                                .frame
                                .checked_sub(k * u64::from(g.spacing))
                                .filter(|f| *f >= clip.in_frame)?;
                            // Oldest ghosts faintest.
                            let age = (k - 1) as f32 / g.count as f32;
                            Some(Ghost {
                                frame: f,
                                opacity: 0.45 - 0.33 * age,
                                warp: brought[lane].as_ref().map(|b| b.to_frame(s.frame, f)),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let boat = solid.filter(|_| layer.visible).and_then(|o| {
                let key = Stretch {
                    path: source.file_path.clone(),
                    lens: source.lens,
                    first: clip.in_frame,
                    last: clip.out_frame,
                };
                let river = crate::solid::learned(&key).or_else(|| {
                    o.wait
                        .then(|| crate::solid::learn(&key, &AtomicBool::new(false)).ok())
                        .flatten()
                });
                if river.is_none() {
                    rivers_missing.push((key, clip.name.clone()));
                }
                Some(BoatFinder {
                    river: river?,
                    sensitivity: o.sensitivity,
                })
            });
            Some(LayerSpec {
                lane,
                source: s.source,
                path: source.file_path.clone(),
                lens: source.lens,
                frame: s.frame,
                sync_frame: clip.sync_frame,
                opacity: slots[lane]
                    .filter(|_| pairs)
                    .map_or(layer.opacity, |slot| pair_opacity(layer.opacity, slot + 1)),
                blend: layer.blend_mode,
                visible: layer.visible,
                roi: project.setup_for(clip).stabilize_roi,
                tile: slots[lane],
                ghosts,
                fit: places.fits[lane],
                crop: s.crop,
                follows: s.follows,
                warp: (brought[lane].as_ref())
                    .filter(|b| !b.is_lowest)
                    .map(|b| b.laid.warp),
                boat,
            })
        })
        .collect();
    let spec = CompositeSpec {
        layers,
        wipe: if tiled { None } else { opts.wipe },
        // Shake is matched too, and the camera is free to turn.
        stabilize: opts.stabilize && matching.is_none(),
        layout: opts.layout,
        tiles: places.tiles,
        space: places.space,
        max_width: opts.max_width,
        inset,
    };

    let base = project
        .comparison
        .first()
        .and_then(|l| project.clip(l.clip_id));
    let (w, h) = base
        .and_then(|c| project.clip_source(c))
        .map_or((1920.0, 1080.0), |s| {
            (f64::from(s.width), f64::from(s.height))
        });
    // Beside each other every run keeps its own shape; over each other they are
    // all drawn over the lowest one.
    let dims = |i: usize| {
        let source = samples[i].and_then(|s| project.source(s.source));
        (source.filter(|_| !opts.stacked()))
            .map_or((w, h), |s| (f64::from(s.width), f64::from(s.height)))
    };
    let setup_layers = SetupLayers {
        markers: opts.markers,
        gates: opts.gates,
        water: opts.water,
        ..SetupLayers::default()
    };
    let hud = if opts.hud {
        hud_lines(project, master, &samples, opts.timing)
    } else {
        Vec::new()
    };

    let hull_style = |i: usize, setup: &CameraSetup, s: &LayerSample| {
        let (w, h) = dims(i);
        HullStyle {
            color: project.layer_rgb(i),
            trail_until: Some(s.frame as f64),
            show_trail: opts.trails,
            axis_at: opts.hull.then_some(s.frame as f64),
            show_keys: false,
            horizon_deg: setup.horizon_deg(w, h),
            ..HullStyle::default()
        }
    };
    // Each layer's clip, with its boat in the view it is shown in.
    let clips: Vec<Option<Cow<'_, ClipCut>>> = (project.comparison.iter().zip(&samples))
        .zip(&brought)
        .map(|((layer, sample), brought)| {
            let clip = project.clip(layer.clip_id)?;
            Some(match brought.as_ref().zip(sample.as_ref()) {
                Some((b, s)) => Cow::Owned(b.carried(clip, s.frame)),
                None => Cow::Borrowed(clip),
            })
        })
        .collect();
    let warps: Vec<Option<Warp>> = (brought.iter().zip(&samples))
        .map(|(b, s)| Some(b.as_ref()?.to_frame(s.as_ref()?.frame, s.as_ref()?.frame)))
        .collect();
    // The run under every pair: its clip and sample.
    let under = paired.and_then(|i| Some((i, clips[i].as_deref()?, samples[i].as_ref()?)));

    // What is drawn in the notes of a run, in the view it is shown in.
    let sketched = |i: usize, seen: &[crate::model::SeenNote]| -> Vec<TelestratorShape> {
        let drawn = note_drawings(seen);
        match warps[i].map(|w| w.inverse()) {
            None => drawn,
            Some(None) => Vec::new(),
            Some(Some(back)) => drawn
                .iter()
                .filter_map(|d| d.mapped(|p| back.pt(p)))
                .collect(),
        }
    };

    let mut scene = Scene::default();
    // Notes of the stacked overlay: of all runs together.
    let mut noted = Vec::new();
    // Over the stacked overlay, canvas coordinates are the base layer's view.
    let base_crop = samples.first().copied().flatten().and_then(|s| s.crop);
    if !tiled && let Some(base) = base {
        scene.extend(
            setup_scene(project.setup_for(base), setup_layers, w, h).through_crop(base_crop),
        );
    }
    for (i, (layer, sample)) in project.comparison.iter().zip(&samples).enumerate() {
        let (Some(s), Some(clip)) = (sample, clips[i].as_deref()) else {
            continue;
        };
        if !layer.visible {
            continue;
        }
        let seen = seen_notes(project, i, s, master, opts, open);
        let notes = note_texts(project, i, &seen, opts.note_size);
        let sketch = sketched(i, &seen);
        let setup = project.setup_for(clip);
        let style = hull_style(i, setup, s);
        // Racing-line comparison with the run in `to` that lies under this one.
        let gap_to = |(k, to): (usize, &ClipCut), crop: Option<NormRect>| {
            let mapper = setup.calibration.and_then(|c| c.mapper(w, h));
            // Not between one that was brought to another view and one that was not.
            let same_view = brought[k].is_some() == brought[i].is_some();
            (opts.line_gap && same_view && project.same_camera(to, clip))
                .then(|| line_gap_scene(to, clip, mapper.as_ref(), w, h).through_crop(crop))
        };
        match slots[i].zip(places.tile_of(i)).zip(places.picture_of(i)) {
            Some(((slot, tile_area), picture)) if tiled => {
                let (w, h) = dims(i);
                // Each tile carries its own run's setup, track, drawings and
                // caption, cut to the tile so nothing spills into its neighbour.
                let mut tile = Scene::default();
                // A pair is an overlay of its own: the gates and river of the
                // run underneath, and both boats.
                if let Some((k, below, sample)) = under {
                    let setup = project.setup_for(below);
                    let mut own = setup_scene(setup, setup_layers, w, h);
                    own.extend(hull_scene(below, hull_style(k, setup, sample), w, h));
                    let seen = seen_notes(project, k, sample, master, opts, open);
                    own.extend(annotation_scene(sketched(k, &seen).iter(), w, h));
                    tile.extend(own.through_crop(sample.crop));
                }
                let mut own = if under.is_some() {
                    Scene::default()
                } else {
                    setup_scene(setup, setup_layers, w, h)
                };
                own.extend(hull_scene(clip, style, w, h));
                if opts.annotations {
                    let mirror = opts.mirror_drawings;
                    let shown = drawings.iter().filter(|a| {
                        a.shows_on(clip.id, mirror)
                            || under.is_some_and(|(_, c, _)| a.shows_on(c.id, mirror))
                    });
                    own.extend(annotation_scene(shown.map(|a| &a.shape), w, h));
                }
                own.extend(annotation_scene(sketch.iter(), w, h));
                tile.extend(own.through_crop(s.crop));
                if let Some((k, below, sample)) = under
                    && let Some(gap) = gap_to((k, below), sample.crop)
                {
                    tile.extend(gap);
                }
                scene.extend(
                    tile.clip_to_unit()
                        .map_into(picture.x, picture.y, picture.w, picture.h),
                );
                if opts.hud {
                    let mut captions = Scene::default();
                    // By run and not by colour: two can have the same one.
                    let line = |i: Option<usize>| {
                        let found = hud.iter().find(|(run, _)| *run == i);
                        found.map(|(_, line)| line)
                    };
                    let clock = line(None).filter(|_| slot == 0);
                    let lines = clock
                        .into_iter()
                        .chain(under.and_then(|(k, ..)| line(Some(k))))
                        .chain(line(Some(i)));
                    for (n, (text, c)) in lines.enumerate() {
                        captions.label(
                            Pt {
                                x: 0.015,
                                y: 0.07 + 0.06 * n as f32,
                            },
                            text.clone(),
                            opaque(*c),
                        );
                    }
                    let NormRect { x, y, w, h } = tile_area;
                    scene.extend(captions.map_into(x, y, w, h));
                }
                let mut shown = under.map_or_else(Vec::new, |(k, _, s)| {
                    let seen = seen_notes(project, k, s, master, opts, open);
                    note_texts(project, k, &seen, opts.note_size)
                });
                shown.extend(notes);
                scene.add_notes(tile_area, shown);
            }
            // Under every pair: already drawn in each tile.
            _ if tiled => {}
            _ => {
                noted.extend(notes);
                let mut own = hull_scene(clip, style, w, h);
                own.extend(annotation_scene(sketch.iter(), w, h));
                scene.extend(own.through_crop(s.crop));
                if i > 0
                    && let Some(base) = clips.first().and_then(Option::as_deref)
                    && let Some(gap) = gap_to((0, base), base_crop)
                {
                    scene.extend(gap);
                }
            }
        }
    }
    if opts.annotations && !tiled {
        // Over the stacked overlay a clip frame is the whole canvas. Drawings
        // tied to a clip that is not loaded stay hidden.
        let loaded = |a: &&&Annotation| {
            a.clip
                .is_none_or(|c| project.comparison.iter().any(|l| l.clip_id == c))
        };
        scene.extend(
            annotation_scene(drawings.iter().filter(loaded).map(|a| &a.shape), w, h)
                .through_crop(base_crop),
        );
    }
    scene.add_notes(
        NormRect {
            w: 1.0,
            h: 1.0,
            ..NormRect::default()
        },
        noted,
    );
    if let Some(inset) = spec.inset {
        // Outline the picture-in-picture window (drawn over the video by the renderer).
        let (canvas_w, canvas_h) = places.canvas();
        let (w, h) = (samples[inset.lane].and_then(|s| project.source(s.source)))
            .map_or((w, h), |s| (f64::from(s.width), f64::from(s.height)));
        let part = (w * f64::from(inset.crop.w), h * f64::from(inset.crop.h));
        let r = inset_rect(canvas_w, canvas_h, part.0, part.1);
        let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
        // Notes stay beside it where there is room.
        for n in scene.notes.iter_mut().map(|n| &mut n.area) {
            if n.y + n.h > y0 && n.x + n.w > x0 && x0 - n.x > 0.4 * n.w {
                n.w = x0 - n.x;
            }
        }
        let c = opaque(project.layer_rgb(inset.lane));
        let corners = [
            Pt { x: x0, y: y0 },
            Pt { x: x1, y: y0 },
            Pt { x: x1, y: y1 },
            Pt { x: x0, y: y1 },
            Pt { x: x0, y: y0 },
        ];
        scene.polyline(corners.to_vec(), c, 2.0, false);
        scene.label(
            Pt {
                x: x0 + 0.01,
                y: y0 + 0.035,
            },
            "ZOOM",
            c,
        );
    }
    let hud = if tiled {
        Vec::new()
    } else {
        hud.into_iter().map(|(_, line)| line).collect()
    };
    scene.scale_widths(opts.line_scale);
    let enlarged = (project.comparison.iter().zip(&samples).enumerate())
        .filter(|(_, (layer, _))| layer.visible)
        .filter_map(|(i, (_, sample))| {
            let s = sample.as_ref()?;
            let part = places.picture_of(i).unwrap_or(NormRect::WHOLE);
            let filmed = f64::from(project.source(s.source)?.width);
            let filmed = filmed * s.crop.map_or(1.0, |c| f64::from(c.w));
            Some(places.canvas().0 * f64::from(part.w) / filmed.max(1.0))
        })
        .fold(1.0, f64::max);
    FrameBundle {
        spec,
        scene,
        hud,
        canvas: places.canvas(),
        enlarged,
        samples,
        warps,
        rivers_missing,
        banks_missing,
        banks_unsure,
    }
}

/// Master frame at which a layer's bow crossed trigger `id`, if recorded.
pub(super) fn crossing_master(
    project: &Project,
    layer: &ComparisonLayer,
    id: u64,
    timing: Timing,
) -> Option<i64> {
    let clip = project.clip(layer.clip_id)?;
    let fps = project.clip_source(clip)?.fps;
    let f = clip.crossing(id)?;
    project.master_frame_for(layer, fps.exact_seconds(f - clip.sync_frame as f64), timing)
}

/// Each layer's real split times (own clock, so simulated pauses count but the
/// gate-lock warp does not), seconds since its start gate, one per non-start gate.
pub fn layer_splits(
    project: &Project,
    layer: &ComparisonLayer,
    timing: Timing,
) -> Vec<Option<f64>> {
    let Some(clip) = project.clip(layer.clip_id) else {
        return Vec::new();
    };
    let setup = project.setup_for(clip);
    let start = setup
        .start_gate()
        .and_then(|g| project.own_crossing(layer, g.id, timing));
    setup
        .gates
        .iter()
        .filter(|g| g.kind != GateKind::Start)
        .map(|g| Some(project.own_crossing(layer, g.id, timing)? - start?))
        .collect()
}

/// How far layer `i` is behind (+) or ahead of (−) the top layer at the spot
/// where the top layer's boat is now: the time this run's boat passes that
/// spot minus the time the top boat is there, both counted from their sync
/// point. Needs both runs tracked from the same camera spot. With a speed
/// calibration the current distance between the boats is added.
pub(super) fn live_gap(
    project: &Project,
    samples: &[Option<LayerSample>],
    timing: Timing,
    i: usize,
) -> Option<String> {
    use crate::model::kinematics::{frame_at_spot, hull_at};
    let layer = |k: usize| {
        project
            .comparison
            .get(k)
            .and_then(|l| project.clip(l.clip_id))
    };
    let (base, other) = (layer(0)?, layer(i)?);
    let (s0, si) = (
        samples.first().copied().flatten()?,
        samples.get(i).copied().flatten()?,
    );
    if !project.same_camera(base, other) {
        return None;
    }
    let (bsrc, osrc) = (project.clip_source(base)?, project.clip_source(other)?);
    let (w, h) = (f64::from(bsrc.width), f64::from(bsrc.height));
    let (bow, stern) = hull_at(&base.hull_keys, s0.frame as f64)?;
    let spot = bow.midpoint(stern);
    let [bx, by] = bow.to_px(w, h);
    let [sx, sy] = stern.to_px(w, h);
    let reach = 0.6 * (bx - sx).hypot(by - sy);
    let f_spot = frame_at_spot(other, spot, reach, w, h)?;
    let (sync_b, sync_o) = (
        base.sync_at(timing.sync)? as f64,
        other.sync_at(timing.sync)? as f64,
    );
    let gap =
        (f_spot - sync_o) / osrc.fps.as_f64() - (s0.frame as f64 - sync_b) / bsrc.fps.as_f64();
    let mut text = format!("  gap {gap:+.2}s");
    if let Some(mapper) = project
        .setup_for(base)
        .calibration
        .and_then(|c| c.mapper(w, h))
        && let Some((ob, os)) = hull_at(&other.hull_keys, si.frame as f64)
    {
        let [ax, ay] = mapper.to_world(spot);
        let [cx, cy] = mapper.to_world(ob.midpoint(os));
        let _ = write!(text, " ({:.1} m)", (ax - cx).hypot(ay - cy));
    }
    Some(text)
}

/// A graph curve: `(x, value)` points, layer index, legend label.
pub(super) type Curve = (Vec<(f64, f64)>, usize, String);

/// Time gained or lost against layer 1 at each gate: one curve per other layer,
/// `(x, seconds behind)`, plotted at layer 1's crossing so gates line up.
pub(super) fn time_gap_curves(
    project: &Project,
    timing: Timing,
    norm: &dyn Fn(i64) -> f64,
) -> Vec<Curve> {
    let Some(base) = project.comparison.first() else {
        return Vec::new();
    };
    let Some(base_clip) = project.clip(base.clip_id) else {
        return Vec::new();
    };
    let setup = project.setup_for(base_clip);
    let gates: Vec<u64> = setup
        .gates
        .iter()
        .filter(|g| g.kind != GateKind::Start)
        .map(|g| g.id)
        .collect();
    let base_splits = layer_splits(project, base, timing);
    let start_x = setup
        .start_gate()
        .and_then(|g| crossing_master(project, base, g.id, timing))
        .map(norm);
    let mut curves = Vec::new();
    for (i, layer) in project.comparison.iter().enumerate().skip(1) {
        let Some(clip) = project.clip(layer.clip_id) else {
            continue;
        };
        let splits = layer_splits(project, layer, timing);
        let mut pts: Vec<(f64, f64)> = start_x.map(|x| (x, 0.0)).into_iter().collect();
        for (k, id) in gates.iter().enumerate() {
            let (Some(Some(t)), Some(Some(b))) = (splits.get(k), base_splits.get(k)) else {
                continue;
            };
            if let Some(x) = crossing_master(project, base, *id, timing).map(norm) {
                pts.push((x, t - b));
            }
        }
        if pts.len() > 1 {
            let label = if clip.run.paddler_name.is_empty() {
                clip.name.clone()
            } else {
                clip.run.paddler_name.clone()
            };
            curves.push((pts, i, label));
        }
    }
    curves
}

/// Every layer's split times (see [`layer_splits`]).
type Splits = Rc<Vec<Vec<Option<f64>>>>;

/// Every layer's split times, recomputed only when something they depend on
/// changes (the HUD asks for them on every frame).
pub(super) fn cached_splits(project: &Project, timing: Timing) -> Splits {
    use std::hash::{Hash, Hasher};
    thread_local! {
        static CACHE: RefCell<Option<(u64, Splits)>> = const { RefCell::new(None) };
    }
    // Everything split times are made of: timing, each layer's clip, offset,
    // marks, crossings and pauses, its gates' order and kinds, frame rates.
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (timing.pauses, timing.gate_lock, timing.sync).hash(&mut h);
    for layer in &project.comparison {
        (layer.clip_id.0, layer.frame_offset).hash(&mut h);
        let Some(clip) = project.clip(layer.clip_id) else {
            continue;
        };
        (
            clip.sync_frame,
            clip.extra_syncs,
            &clip.pause_frames,
            &clip.gate_frames,
        )
            .hash(&mut h);
        if let Some(src) = project.clip_source(clip) {
            (src.fps.num, src.fps.den).hash(&mut h);
        }
        for g in &project.setup_for(clip).gates {
            (g.id, g.kind as u8, clip.crossing(g.id).map(f64::to_bits)).hash(&mut h);
        }
    }
    let key = h.finish();
    CACHE.with(|c| {
        if let Some((k, splits)) = c.borrow().as_ref()
            && *k == key
        {
            return splits.clone();
        }
        let splits = Rc::new(
            project
                .comparison
                .iter()
                .map(|l| layer_splits(project, l, timing))
                .collect::<Vec<_>>(),
        );
        *c.borrow_mut() = Some((key, splits.clone()));
        splits
    })
}

/// A line of the HUD and its colour.
pub type HudLine = (String, [u8; 3]);

/// Chronometer (`None`) and split HUD, one coloured line per layer.
pub(super) fn hud_lines(
    project: &Project,
    master: i64,
    samples: &[Option<LayerSample>],
    timing: Timing,
) -> Vec<(Option<usize>, HudLine)> {
    let fps = project.master_fps();
    let master_s = fps.frame_to_seconds(master);
    let mut lines = vec![(
        None,
        (format!("t {}", format_seconds(master_s)), [230, 230, 230]),
    )];
    let splits = cached_splits(project, timing);

    for (i, (layer, sample)) in project.comparison.iter().zip(samples).enumerate() {
        let (Some(clip), Some(s)) = (project.clip(layer.clip_id), sample) else {
            continue;
        };
        let name = if clip.run.paddler_name.is_empty() {
            &clip.name
        } else {
            &clip.run.paddler_name
        };
        let mut text = format!("{name:<14.14}");
        let setup = project.setup_for(clip);
        let now = project.own_clock(layer, master_s, timing);
        match setup
            .start_gate()
            .and_then(|g| project.own_crossing(layer, g.id, timing))
        {
            Some(start) if now >= start => {
                let _ = write!(text, " {:>7.2}s", now - start);
                let passed: Vec<bool> = setup
                    .gates
                    .iter()
                    .filter(|g| g.kind != GateKind::Start)
                    .map(|g| {
                        project
                            .own_crossing(layer, g.id, timing)
                            .is_some_and(|c| now >= c)
                    })
                    .collect();
                if let Some(k) = passed.iter().rposition(|p| *p)
                    && let Some(t) = splits.get(i).and_then(|v| v.get(k)).copied().flatten()
                {
                    let _ = write!(text, "  S{} {t:.2}", k + 1);
                    if i > 0
                        && let Some(base) = splits.first().and_then(|v| v.get(k)).copied().flatten()
                    {
                        let _ = write!(text, " ({:+.2})", t - base);
                    }
                }
            }
            Some(_) => text.push_str("   ready"),
            None => {}
        }
        if i > 0
            && let Some(gap) = live_gap(project, samples, timing, i)
        {
            text.push_str(&gap);
        }
        if let Some(rate) = project
            .clip_source(clip)
            .and_then(|src| clip.stroke_rate_at(src.fps, s.clip_seconds))
        {
            let _ = write!(text, "  {rate:.0}/min");
        }
        if let Some(rem) = s.paused_remaining {
            let _ = write!(text, "  PAUSE +{rem:.1}s");
        }
        lines.push((Some(i), (text, project.layer_rgb(i))));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{FrameRate, SourceId, SourceVideo};

    fn two_clip_project() -> (Project, ClipId, ClipId) {
        let mut p = Project::new();
        let s = p.add_source(SourceVideo {
            id: SourceId(0),
            file_path: "/tmp/a.mp4".into(),
            display_name: "a".into(),
            total_frames: 100,
            fps: FrameRate::new(25, 1),
            width: 1920,
            height: 1080,
            rotation: 0,
            lens: None,
            relative_path: None,
        });
        let mut ids = Vec::new();
        for _ in 0..2 {
            let id = p.new_clip_id();
            let mut c = ClipCut::new(id, s);
            (c.in_frame, c.out_frame, c.sync_frame) = (0, 99, 10);
            p.upsert_clip(c);
            p.comparison.push(ComparisonLayer::new(id, 1.0));
            ids.push(id);
        }
        (p, ids[0], ids[1])
    }

    fn xs(scene: &Scene) -> Vec<f32> {
        scene
            .paths
            .iter()
            .flat_map(|p| p.points.iter().map(|q| q.x))
            .collect()
    }

    #[test]
    fn every_tile_has_the_caption_of_its_own_run() {
        let (mut p, a, b) = two_clip_project();
        for (id, name) in [(a, "Ana"), (b, "Ben")] {
            p.clip_mut(id).expect("clip").run.paddler_name = name.into();
        }
        // One colour for both, as for the first and the seventh run.
        p.comparison[1].color = Some(p.layer_rgb(0));
        let opts = CompareOpts {
            layout: Layout::SideBySide,
            hud: true,
            ..CompareOpts::default()
        };
        let labels = build_compare_frame(&p, 0, &opts).scene.labels;
        let x = |name: &str| {
            let mut found = labels.iter().filter(|l| l.text.contains(name));
            let x = found.next().expect(name).at.x;
            assert!(found.next().is_none(), "{name} twice");
            x
        };
        assert!(x("Ana") < 0.5 && x("Ben") > 0.5);
    }

    #[test]
    fn runs_of_different_shapes_share_a_canvas() {
        use crate::model::{Framing, Shape};
        let shape = |s: &str| Shape::parse(s).expect(s);
        let (mut p, _, b) = two_clip_project();
        let (w, h) = {
            let s = p
                .source(p.clip(b).expect("b").source_video_id)
                .expect("video");
            (f64::from(s.width), f64::from(s.height))
        };
        assert!(same_shape(w / h, 16.0 / 9.0), "the videos are wide");
        p.clip_mut(b).expect("b").framing = Some(Framing::new(shape("9:16")));
        let in_tiles = |p: &Project, shapes| {
            let opts = CompareOpts {
                layout: Layout::SideBySide,
                shapes,
                ..CompareOpts::default()
            };
            build_compare_frame(p, 0, &opts)
        };
        // Wide tiles, in which the upright run has a bar at each side.
        let own = in_tiles(&p, Shapes::Own);
        assert_eq!(own.canvas, (2.0 * w, h));
        let [first, second] = [0, 1].map(|i| own.spec.layers[i].clone());
        assert_eq!((first.fit, first.crop), (None, None));
        let (fit, crop) = (second.fit.expect("bars"), second.crop.expect("a part"));
        assert!((fit.x + fit.w / 2.0 - 0.5).abs() < 1e-3 && fit.h == 1.0);
        assert!((f64::from(fit.w) - 81.0 / 256.0).abs() < 1e-3);
        assert!((fit.w - crop.w).abs() < 1e-3 && own.enlarged < 1.01);
        // The same whichever of them is the lowest.
        p.comparison.swap(0, 1);
        assert_eq!(in_tiles(&p, Shapes::Own).canvas, (2.0 * w, h));
        // One shape for all: no bars.
        for (shapes, tile) in [
            (Shapes::Lowest, 9.0 / 16.0),
            (Shapes::Filmed, 16.0 / 9.0),
            (Shapes::All(shape("1:1")), 1.0),
        ] {
            let all = in_tiles(&p, shapes);
            assert!(
                all.spec.layers.iter().all(|l| l.fit.is_none()),
                "{shapes:?}"
            );
            assert!(
                same_shape(all.canvas.0 / all.canvas.1, 2.0 * tile),
                "{shapes:?}"
            );
        }
        // Over each other all show what the lowest one does.
        for (shown, crops) in [(true, 2), (false, 0)] {
            p.comparison[0].visible = shown;
            let over = build_compare_frame(&p, 0, &CompareOpts::default());
            let part = |i: usize| over.spec.layers[i].crop;
            assert_eq!(part(0), part(1));
            assert_eq!([part(0), part(1)].iter().flatten().count(), crops);
        }
    }

    #[test]
    fn a_zoomed_run_keeps_its_shape() {
        use crate::model::{Framing, Shape, ZoomPath};
        let (mut p, a, b) = two_clip_project();
        let tall = Shape::parse("3:4").expect("a shape");
        for id in [a, b] {
            let clip = p.clip_mut(id).expect("clip");
            let key =
                |f, x: f32| HullKeyFrame::manual(f, Pt::new(x + 0.05, 0.5), Pt::new(x - 0.05, 0.5));
            clip.hull_keys = vec![key(clip.in_frame, 0.5), key(clip.out_frame, 0.5)];
            clip.framing = Some(Framing::new(tall));
        }
        p.clip_mut(a).expect("a").zoom = Some(ZoomPath::default());
        p.comparison[0].zoomed = true;
        let opts = CompareOpts {
            layout: Layout::SideBySide,
            ..CompareOpts::default()
        };
        let near = build_compare_frame(&p, 0, &opts);
        let crop = |f: &FrameBundle, i: usize| f.spec.layers[i].crop.expect("a part");
        assert!(crop(&near, 0).h < 0.9 && near.spec.layers.iter().all(|l| l.follows));
        assert_eq!(crop(&near, 0), crop(&near, 1));
        let (w, h) = near.canvas;
        assert!(same_shape(w / h, 1.5), "{w} × {h}");
        // In a corner window: the runs are not zoomed, but have their shape.
        let corner = CompareOpts {
            zoom_inset: true,
            ..opts
        };
        let corner = build_compare_frame(&p, 0, &corner);
        assert_eq!(crop(&corner, 0).h, 1.0);
        assert_eq!(corner.spec.inset.map(|i| i.crop), Some(crop(&near, 0)));
    }

    #[test]
    fn drawings_follow_their_tile() {
        let (mut p, a, _b) = two_clip_project();
        let line = |clip| Annotation {
            shape: TelestratorShape::Line {
                from: Pt::new(0.2, 0.5),
                to: Pt::new(0.8, 0.5),
                color: [255, 0, 0],
            },
            clip,
        };
        let side = CompareOpts {
            layout: Layout::SideBySide,
            annotations: true,
            ..CompareOpts::default()
        };

        // Drawn over the overlay: copied into both tiles, at the same spot.
        p.annotations = vec![line(None)];
        let x = xs(&build_compare_frame(&p, 0, &side).scene);
        assert_eq!(x, vec![0.1, 0.4, 0.6, 0.9]);

        // Drawn on clip a's tile: only there unless mirrored.
        p.annotations = vec![line(Some(a))];
        assert_eq!(xs(&build_compare_frame(&p, 0, &side).scene), vec![0.1, 0.4]);
        let mirrored = CompareOpts {
            mirror_drawings: true,
            ..side
        };
        assert_eq!(
            xs(&build_compare_frame(&p, 0, &mirrored).scene),
            vec![0.1, 0.4, 0.6, 0.9]
        );

        // Over the overlay a clip frame is the whole canvas.
        let overlay = CompareOpts {
            annotations: true,
            ..CompareOpts::default()
        };
        assert_eq!(
            xs(&build_compare_frame(&p, 0, &overlay).scene),
            vec![0.2, 0.8]
        );
    }

    #[test]
    fn pairs_put_the_lowest_layer_under_each_of_the_others() {
        let (mut p, a, b) = two_clip_project();
        let c = p.new_clip_id();
        let mut clip = p.clip(b).expect("clip").clone();
        clip.id = c;
        p.upsert_clip(clip);
        p.comparison.push(ComparisonLayer::new(c, 1.0 / 3.0));
        p.comparison[1].opacity = 0.5;
        let line = |clip| Annotation {
            shape: TelestratorShape::Line {
                from: Pt::new(0.2, 0.5),
                to: Pt::new(0.8, 0.5),
                color: [255, 0, 0],
            },
            clip: Some(clip),
        };
        let pairs = CompareOpts {
            layout: Layout::Pairs,
            annotations: true,
            ..CompareOpts::default()
        };
        let show = |p: &Project| build_compare_frame(p, 0, &pairs);

        // 100 / 50 / 33 in the stack is half and half in both pairs.
        let spec = show(&p).spec;
        assert_eq!((spec.tiles, spec.layout.grid(spec.tiles)), (2, (2, 1)));
        assert_eq!(
            spec.layers.iter().map(|l| l.tile).collect::<Vec<_>>(),
            [None, Some(0), Some(1)]
        );
        assert!(
            spec.layers[1..]
                .iter()
                .all(|l| (l.opacity - 0.5).abs() < 1e-6)
        );
        assert_eq!(
            (
                pair_opacity(0.0, 2),
                pair_opacity(1.0, 2),
                pair_opacity(0.7, 1)
            ),
            (0.0, 1.0, 0.7)
        );

        // A drawing on the shared run shows in both pairs, others in theirs.
        p.annotations = vec![line(a)];
        assert_eq!(xs(&show(&p).scene), vec![0.1, 0.4, 0.6, 0.9]);
        p.annotations = vec![line(c)];
        assert_eq!(xs(&show(&p).scene), vec![0.6, 0.9]);

        // With the lowest hidden the next one takes its place; one alone
        // fills the picture.
        p.comparison[0].visible = false;
        let spec = show(&p).spec;
        assert_eq!(
            (
                spec.tiles,
                spec.layers.iter().map(|l| l.tile).collect::<Vec<_>>()
            ),
            (1, vec![None, None, Some(0)])
        );
        p.comparison[1].visible = false;
        assert_eq!(show(&p).spec.layers[2].tile, Some(0));
    }

    #[test]
    fn notes_show_on_the_picture_of_their_run() {
        let (mut p, a, b) = two_clip_project();
        let c = p.new_clip_id();
        let mut clip = p.clip(b).expect("clip").clone();
        clip.id = c;
        p.upsert_clip(clip);
        p.comparison.push(ComparisonLayer::new(c, 1.0));
        for (id, who) in [(a, "Ann"), (b, "Bea"), (c, "Cal")] {
            let clip = p.clip_mut(id).expect("clip");
            clip.run.paddler_name = who.into();
            clip.set_note(20, &format!("{who} late"));
        }
        // Where notes start, and whose they are.
        let show = |p: &Project, layout, notes, master| -> Vec<(f32, f32, Vec<String>)> {
            let opts = CompareOpts {
                layout,
                notes,
                ..CompareOpts::default()
            };
            let scene = build_compare_frame(p, master, &opts).scene;
            let who = |n: &crate::overlay::VNotes| n.notes.iter().map(|n| n.who.clone()).collect();
            scene
                .notes
                .iter()
                .map(|n| (n.area.x, n.area.w, who(n)))
                .collect()
        };
        let here = NotesShown::Here;
        let names = |n: &[&str]| n.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            show(&p, Layout::Overlay, here, 10),
            [(0.0, 1.0, names(&["Ann", "Bea", "Cal"]))]
        );
        assert_eq!(
            show(&p, Layout::Pairs, here, 10),
            [
                (0.0, 0.5, names(&["Ann", "Bea"])),
                (0.5, 0.5, names(&["Ann", "Cal"]))
            ]
        );
        // Those of a hidden layer are hidden with it.
        p.comparison[0].visible = false;
        assert_eq!(
            show(&p, Layout::SideBySide, here, 10),
            [(0.0, 0.5, names(&["Bea"])), (0.5, 0.5, names(&["Cal"]))]
        );
        // They stay for as long as they last, also where the video is paused.
        let overlay = |notes, master| show(&p, Layout::Overlay, notes, master).len();
        assert_eq!(overlay(NotesShown::Off, 10), 0);
        let paused = [9, 11, 80, 90].map(|m| overlay(here, m));
        assert_eq!(paused, [0, 1, 1, 0]);
        let playing = |speed, freezes| {
            NotesShown::Playing(NotesPlaying {
                speed,
                freezes,
                ..NotesShown::SPOKEN_OVER
            })
        };
        assert_eq!(overlay(playing(1.0, true), 9), 0);
        assert_eq!(overlay(playing(1.0, true), 80), 1);
        // As long on the clock on the wall when the video plays slowly.
        assert_eq!(overlay(playing(0.5, true), 40), 1);
        assert_eq!(overlay(playing(0.5, true), 80), 0);
        // One for which the video waits is seen then, and not after it.
        for clip in &mut p.clips {
            for n in &mut clip.moment_notes {
                n.freeze = true;
            }
        }
        let overlay = |notes, master| show(&p, Layout::Overlay, notes, master).len();
        assert_eq!(overlay(playing(1.0, true), 10), 1);
        assert_eq!(overlay(playing(1.0, true), 11), 0);
        assert_eq!((overlay(here, 10), overlay(here, 11)), (1, 0));
        assert_eq!(overlay(playing(1.0, false), 11), 1, "it does not wait");
        // The same paddler twice: by the names of the clips.
        for (id, name) in [(b, "Run 1"), (c, "Run 2")] {
            let clip = p.clip_mut(id).expect("clip");
            clip.name = name.into();
            clip.run.paddler_name = "Bea".into();
        }
        assert_eq!(
            show(&p, Layout::Overlay, here, 10),
            [(0.0, 1.0, names(&["Run 1", "Run 2"]))]
        );
    }

    #[test]
    fn boats_are_solid_only_over_a_plain_overlay() {
        let (mut p, a, _) = two_clip_project();
        p.sources[0].file_path = "/tmp/solid-boats-test.mp4".into();
        // Two cuts of one video: each has its own river.
        p.clip_mut(a).expect("clip").out_frame = 90;
        let on = CompareOpts {
            solid: Some(SolidOpts {
                sensitivity: 0.5,
                wait: false,
            }),
            ..CompareOpts::default()
        };
        let boats = |p: &Project, o: &CompareOpts| {
            build_compare_frame(p, 0, o)
                .spec
                .layers
                .iter()
                .filter(|l| l.boat.is_some())
                .count()
        };

        // Not learned yet: shown as before, and asked for.
        let missing = build_compare_frame(&p, 0, &on).rivers_missing;
        assert_eq!((missing.len(), boats(&p, &on)), (2, 0));
        for (key, _) in missing {
            crate::solid::remember(key, Ok(crate::solid::tests::river())).expect("river");
        }
        assert!(build_compare_frame(&p, 0, &on).rivers_missing.is_empty());
        assert_eq!((boats(&p, &on), boats(&p, &CompareOpts::default())), (2, 0));

        // Where layers are not simply stacked there is nothing to do.
        assert_eq!(
            boats(
                &p,
                &CompareOpts {
                    layout: Layout::Grid,
                    ..on
                }
            ),
            0
        );
        // A pair is a small overlay. The wipe is not in use there.
        let wipe = Some(Wipe {
            vertical: true,
            position: 0.5,
        });
        assert_eq!(
            boats(
                &p,
                &CompareOpts {
                    layout: Layout::Pairs,
                    wipe,
                    ..on
                }
            ),
            2
        );
        assert_eq!(
            boats(
                &p,
                &CompareOpts {
                    wipe: Some(Wipe {
                        vertical: true,
                        position: 0.5
                    }),
                    ..on
                }
            ),
            0
        );
        p.comparison[1].blend_mode = BlendMode::Difference;
        assert_eq!(boats(&p, &on), 0);
        p.comparison[1].blend_mode = BlendMode::Normal;
        p.comparison[1].visible = false;
        assert_eq!(boats(&p, &on), 0);
    }
}
