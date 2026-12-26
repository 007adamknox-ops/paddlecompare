//! Background render worker: owns the live view's decoders and does all pixel
//! work off the UI thread.
//!
//! Requests are *coalesced*: the UI overwrites a "latest request" slot per view
//! and pokes a capacity-1 wake channel. The worker always renders the newest
//! state, so fast scrubbing never queues up stale frames and the UI thread
//! never blocks. When idle it prefetches frames into each lane's ring buffer in
//! the direction of travel, so stepping and playback hit RAM.

use std::mem;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, Sender, TryRecvError, TrySendError, bounded};
use slint::{Rgba8Pixel, SharedPixelBuffer};

use crate::model::{Lens, SourceId};
use crate::render::{CompositeSpec, PixelBuffer, Renderer};
use crate::video::{DecodeOptions, DecoderKey, Lane};

#[derive(Debug, Clone)]
pub struct EditorJob {
    pub source: SourceId,
    pub path: PathBuf,
    /// Whose bend is taken out of the picture.
    pub lens: Option<Lens>,
    pub frame: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderTarget {
    Editor,
    Compare,
}

pub enum RenderEvent {
    Frame {
        target: RenderTarget,
        buffer: SharedPixelBuffer<Rgba8Pixel>,
    },
    Cleared(RenderTarget),
    Error {
        target: RenderTarget,
        message: String,
    },
}

impl PixelBuffer for SharedPixelBuffer<Rgba8Pixel> {
    fn allocate(width: u32, height: u32) -> Self {
        Self::new(width, height)
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        self.make_mut_bytes()
    }
}

#[derive(Default)]
struct Pending {
    editor: Option<EditorJob>,
    compare: Option<CompositeSpec>,
    options: Option<DecodeOptions>,
    shutdown: bool,
}

impl Pending {
    fn is_empty(&self) -> bool {
        self.editor.is_none() && self.compare.is_none() && self.options.is_none() && !self.shutdown
    }
}

/// Milliseconds a test lets every picture wider than a small copy take.
#[cfg(test)]
pub static LARGE_PICTURE_TAKES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
fn act_slow(width: u32) {
    if width > crate::video::proxy_cache::PROXY_WIDTH {
        let ms = LARGE_PICTURE_TAKES.load(std::sync::atomic::Ordering::Relaxed);
        thread::sleep(std::time::Duration::from_millis(ms));
    }
}

pub struct RenderEngine {
    pending: Arc<Mutex<Pending>>,
    wake: Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl RenderEngine {
    /// `sink` is called on the worker thread; it must marshal results to the UI
    /// (e.g. with `slint::invoke_from_event_loop`).
    pub fn spawn(
        options: DecodeOptions,
        sink: impl Fn(RenderEvent) + Send + 'static,
    ) -> Result<Self> {
        let pending = Arc::new(Mutex::new(Pending::default()));
        let (wake, wake_rx) = bounded(1);
        let worker_pending = Arc::clone(&pending);
        let worker = thread::Builder::new()
            .name("render".into())
            .spawn(move || Worker::new(options, sink).run(&worker_pending, &wake_rx))
            .context("spawning render thread")?;
        Ok(Self {
            pending,
            wake,
            worker: Some(worker),
        })
    }

    pub fn request_editor(&self, job: EditorJob) {
        self.update(|p| p.editor = Some(job));
    }

    pub fn request_compare(&self, spec: CompositeSpec) {
        self.update(|p| p.compare = Some(spec));
    }

    /// Whether the picture asked for last has not even been started: drawing
    /// cannot keep up with playback.
    pub fn is_behind(&self) -> bool {
        let p = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        p.editor.is_some() || p.compare.is_some()
    }

    pub fn set_options(&self, options: DecodeOptions) {
        self.update(|p| p.options = Some(options));
    }

    fn update(&self, f: impl FnOnce(&mut Pending)) {
        f(&mut self.pending.lock().unwrap_or_else(PoisonError::into_inner));
        // Full means a wake-up is already queued and will see the new state.
        if let Err(TrySendError::Disconnected(())) = self.wake.try_send(()) {
            eprintln!("render thread has exited; dropping request");
        }
    }
}

impl Drop for RenderEngine {
    fn drop(&mut self) {
        self.update(|p| p.shutdown = true);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Worker<S> {
    sink: S,
    renderer: Renderer,
    last_editor_frame: Option<u64>,
    last_compare_frame: Option<u64>,
    /// The comparison on screen; asking for it again needs no work.
    shown: Option<CompositeSpec>,
    /// Lanes to prefetch, most recently used view first.
    prefetch_keys: Vec<DecoderKey>,
    forward: bool,
}

impl<S: Fn(RenderEvent)> Worker<S> {
    fn new(options: DecodeOptions, sink: S) -> Self {
        Self {
            sink,
            renderer: Renderer::new(options),
            last_editor_frame: None,
            last_compare_frame: None,
            shown: None,
            prefetch_keys: Vec::new(),
            forward: true,
        }
    }

    fn run(mut self, pending: &Mutex<Pending>, wake: &Receiver<()>) {
        loop {
            let jobs = mem::take(&mut *pending.lock().unwrap_or_else(PoisonError::into_inner));
            if jobs.shutdown {
                break;
            }
            if jobs.is_empty() {
                // Idle: do one unit of prefetch, or sleep until the next request.
                if self.renderer.prefetch(&self.prefetch_keys, self.forward) {
                    match wake.try_recv() {
                        Ok(()) | Err(TryRecvError::Empty) => continue,
                        Err(TryRecvError::Disconnected) => break,
                    }
                }
                if wake.recv().is_err() {
                    break;
                }
                continue;
            }
            if let Some(options) = jobs.options {
                self.renderer.set_options(options);
                self.shown = None;
            }
            if let Some(job) = jobs.editor {
                self.render_editor(job);
            }
            if let Some(spec) = jobs.compare {
                self.render_compare(spec);
            }
        }
    }

    fn render_editor(&mut self, job: EditorJob) {
        self.forward = self.last_editor_frame.is_none_or(|f| job.frame >= f);
        self.last_editor_frame = Some(job.frame);
        let key = DecoderKey {
            source: job.source,
            lane: Lane::Editor,
        };
        self.prefetch_keys.retain(|k| k.lane != Lane::Editor);
        self.prefetch_keys.insert(0, key);

        let made = (self.renderer).editor_frame(job.source, &job.path, job.lens, job.frame);
        #[cfg(test)]
        act_slow(made.as_ref().map_or(0, |f| f.width));
        let event = match made {
            Ok(frame) => RenderEvent::Frame {
                target: RenderTarget::Editor,
                buffer: SharedPixelBuffer::clone_from_slice(
                    frame.pixels(),
                    frame.width,
                    frame.height,
                ),
            },
            Err(e) => RenderEvent::Error {
                target: RenderTarget::Editor,
                message: e.to_string(),
            },
        };
        (self.sink)(event);
    }

    fn render_compare(&mut self, spec: CompositeSpec) {
        // Overlay, HUD and drawing changes re-request the same picture.
        if self.shown.as_ref() == Some(&spec) {
            return;
        }
        if let Some(base) = spec.layers.first() {
            self.forward = self.last_compare_frame.is_none_or(|f| base.frame >= f);
            self.last_compare_frame = Some(base.frame);
        }
        let mut keys: Vec<DecoderKey> = spec
            .layers
            .iter()
            .filter(|l| l.visible)
            .map(|l| DecoderKey {
                source: l.source,
                lane: self.renderer.play_lane(l),
            })
            .collect();
        keys.extend(self.prefetch_keys.iter().filter(|k| k.lane == Lane::Editor));
        self.prefetch_keys = keys;

        let Some(out) = self
            .renderer
            .composite::<SharedPixelBuffer<Rgba8Pixel>>(&spec)
        else {
            self.shown = None;
            (self.sink)(RenderEvent::Cleared(RenderTarget::Compare));
            return;
        };
        #[cfg(test)]
        act_slow(out.pixels.width());
        // After an error, asking again should try again.
        self.shown = out.errors.is_empty().then_some(spec);
        for message in out.errors {
            (self.sink)(RenderEvent::Error {
                target: RenderTarget::Compare,
                message,
            });
        }
        (self.sink)(RenderEvent::Frame {
            target: RenderTarget::Compare,
            buffer: out.pixels,
        });
    }
}
