//! FFmpeg backend with frame-accurate seeking.
//!
//! Strategy: seek to the nearest keyframe at or before the target timestamp,
//! then decode forward, mapping each frame's PTS back to a frame index, until
//! the target index is reached. Short forward jumps skip the seek entirely.
//! Every frame decoded inside the ring-buffer window is converted and cached.

use std::ffi::CStr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use ff::codec::{discard::Discard, threading};
use ff::format::Pixel;
use ff::software::scaling;
use ff::util::frame::Video as AvFrame;
use ff::{Packet, Rational, media};
use ffmpeg_next as ff;

use super::decoder::{DecodeOptions, VideoInfo};
use super::{DecodeError, FrameDecoder, FrameRing, RgbaFrame};
use crate::model::FrameRate;

/// Forward gaps up to this many frames are decoded through instead of seeking.
const SEQUENTIAL_WINDOW: u64 = 48;
/// FFmpeg's `AV_NOPTS_VALUE`.
const NO_PTS: i64 = i64::MIN;
/// `avformat_seek_file` with stream index -1 takes `AV_TIME_BASE` (µs) units.
const AV_TIME_BASE: f64 = 1_000_000.0;

/// Set once the graphics card could not be opened: decoders stop asking it.
static GPU_FAILED: AtomicBool = AtomicBool::new(false);
/// The NVIDIA card, shared by every decoder: each connection to it takes a
/// moment to open and memory on the card.
static NVIDIA: Mutex<Option<HwDevice>> = Mutex::new(None);

/// One reference to a graphics card opened for decoding. A codec context
/// keeps its own; this one is released on drop.
struct HwDevice(*mut ff::ffi::AVBufferRef);

// SAFETY: FFmpeg counts references atomically and lets decoders on several
// threads share a device.
unsafe impl Send for HwDevice {}

impl HwDevice {
    /// Opens the graphics card, unless that failed before. The app says so in
    /// its window (see [`gpu_failed`]), so FFmpeg does not on the terminal.
    ///
    /// NVIDIA cards are used through their own decoder (NVDEC), others through
    /// the system's: VAAPI on Linux, Direct3D 11 on Windows, VideoToolbox on
    /// macOS. NVIDIA's VAAPI driver is never used: after a jump it sometimes
    /// hands over the picture of an earlier frame.
    fn get() -> Option<Self> {
        // One at a time: decoders opening together would all find out.
        let mut nvidia = NVIDIA.lock().unwrap_or_else(PoisonError::into_inner);
        if gpu_failed() {
            return None;
        }
        if let Some(shared) = nvidia.as_ref() {
            return shared.another();
        }
        ff::util::log::set_level(ff::util::log::Level::Quiet);
        *nvidia = Self::open(ff::ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_CUDA, None);
        let device = match nvidia.as_ref() {
            Some(shared) => shared.another(),
            None => Self::other(),
        };
        ff::util::log::set_level(LOG_LEVEL);
        GPU_FAILED.store(device.is_none(), Ordering::Relaxed);
        device
    }

    /// The first card that is not NVIDIA's.
    #[cfg(target_os = "linux")]
    fn other() -> Option<Self> {
        use std::os::unix::ffi::OsStrExt;
        crate::sys::vaapi_cards()
            .iter()
            .filter_map(|card| std::ffi::CString::new(card.as_os_str().as_bytes()).ok())
            .find_map(|card| {
                Self::open(ff::ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_VAAPI, Some(&card))
            })
    }

    /// The card the system prefers, whoever made it.
    #[cfg(not(target_os = "linux"))]
    fn other() -> Option<Self> {
        use ff::ffi::AVHWDeviceType::{AV_HWDEVICE_TYPE_D3D11VA, AV_HWDEVICE_TYPE_VIDEOTOOLBOX};
        let kind = if cfg!(windows) {
            AV_HWDEVICE_TYPE_D3D11VA
        } else {
            AV_HWDEVICE_TYPE_VIDEOTOOLBOX
        };
        Self::open(kind, None)
    }

    fn open(kind: ff::ffi::AVHWDeviceType, card: Option<&CStr>) -> Option<Self> {
        let mut device = std::ptr::null_mut();
        // SAFETY: plain FFmpeg C call; `device` is only used if it succeeds.
        let r = unsafe {
            ff::ffi::av_hwdevice_ctx_create(
                &mut device,
                kind,
                card.map_or(std::ptr::null(), CStr::as_ptr),
                std::ptr::null_mut(),
                0,
            )
        };
        (r >= 0 && !device.is_null()).then_some(Self(device))
    }

    fn another(&self) -> Option<Self> {
        // SAFETY: `self` holds a valid reference.
        let device = unsafe { ff::ffi::av_buffer_ref(self.0) };
        (!device.is_null()).then_some(Self(device))
    }
}

impl Drop for HwDevice {
    fn drop(&mut self) {
        // SAFETY: we own exactly one reference.
        unsafe { ff::ffi::av_buffer_unref(&mut self.0) };
    }
}

/// Picks the graphics card's own picture format when the codec offers it, else
/// the first format in ordinary memory, so files the card can't decode quietly
/// fall back to the processor.
unsafe extern "C" fn pick_format(
    ctx: *mut ff::ffi::AVCodecContext,
    formats: *const ff::ffi::AVPixelFormat,
) -> ff::ffi::AVPixelFormat {
    use ff::ffi::AVHWDeviceType::{
        AV_HWDEVICE_TYPE_CUDA, AV_HWDEVICE_TYPE_D3D11VA, AV_HWDEVICE_TYPE_VIDEOTOOLBOX,
    };
    use ff::ffi::AVPixelFormat::{
        AV_PIX_FMT_CUDA, AV_PIX_FMT_D3D11, AV_PIX_FMT_NONE, AV_PIX_FMT_VAAPI,
        AV_PIX_FMT_VIDEOTOOLBOX,
    };
    // SAFETY: FFmpeg passes its own context, whose device was set before it was
    // opened, and a list terminated by AV_PIX_FMT_NONE.
    unsafe {
        let device = (*(*ctx).hw_device_ctx)
            .data
            .cast::<ff::ffi::AVHWDeviceContext>();
        let card = match (*device).type_ {
            AV_HWDEVICE_TYPE_CUDA => AV_PIX_FMT_CUDA,
            AV_HWDEVICE_TYPE_D3D11VA => AV_PIX_FMT_D3D11,
            AV_HWDEVICE_TYPE_VIDEOTOOLBOX => AV_PIX_FMT_VIDEOTOOLBOX,
            _ => AV_PIX_FMT_VAAPI,
        };
        let mut plain = AV_PIX_FMT_NONE;
        let mut p = formats;
        while *p != AV_PIX_FMT_NONE {
            if *p == card {
                return card;
            }
            let about = ff::ffi::av_pix_fmt_desc_get(*p);
            let on_card =
                !about.is_null() && (*about).flags & ff::ffi::AV_PIX_FMT_FLAG_HWACCEL as u64 != 0;
            if plain == AV_PIX_FMT_NONE && !on_card {
                plain = *p;
            }
            p = p.add(1);
        }
        plain
    }
}

/// Whether a graphics card that decodes video can be opened here.
pub fn gpu_available() -> bool {
    HwDevice::get().is_some()
}

/// The card gave an error while decoding (it does after the computer slept):
/// the next decoder opens it afresh.
pub fn reopen_gpu() {
    *NVIDIA.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Whether a decoder wanted the graphics card and could not have it.
pub fn gpu_failed() -> bool {
    GPU_FAILED.load(Ordering::Relaxed)
}

/// Lets the next decoder try the graphics card again, and frees its memory
/// once the decoders using it are closed.
pub fn retry_gpu() {
    reopen_gpu();
    GPU_FAILED.store(false, Ordering::Relaxed);
}

const LOG_LEVEL: ff::util::log::Level = ff::util::log::Level::Error;

pub fn init() -> Result<(), DecodeError> {
    ff::init()?;
    ff::util::log::set_level(LOG_LEVEL);
    Ok(())
}

/// Which YUV matrix a picture uses (an `SWS_CS_*` value) and whether its
/// values span the full 0–255 range.
type Colours = (i32, bool);

struct Scaler {
    ctx: scaling::Context,
    src: (Pixel, u32, u32, Colours),
}

/// Scales pictures from the graphics card on several threads: the processor is
/// free while the card decodes, and one thread is slower than the card with 4K.
struct SharedScaler {
    ctx: *mut ff::ffi::SwsContext,
    src: (Pixel, u32, u32, Colours),
    size: (u32, u32),
}

// SAFETY: the context belongs to this value alone and is only used through
// `&mut self`.
unsafe impl Send for SharedScaler {}

impl Drop for SharedScaler {
    fn drop(&mut self) {
        // SAFETY: made by `sws_alloc_context` and freed only here.
        unsafe { ff::ffi::sws_freeContext(self.ctx) };
    }
}

impl SharedScaler {
    /// More threads than this gain nothing: the copy from the card remains.
    const THREADS: usize = 4;

    fn new(src: (Pixel, u32, u32, Colours), size: (u32, u32)) -> Option<Self> {
        let threads =
            std::thread::available_parallelism().map_or(1, |n| n.get().min(Self::THREADS));
        let options = [
            (c"srcw", i64::from(src.1)),
            (c"srch", i64::from(src.2)),
            (c"src_format", ff::ffi::AVPixelFormat::from(src.0) as i64),
            (c"dstw", i64::from(size.0)),
            (c"dsth", i64::from(size.1)),
            (
                c"dst_format",
                ff::ffi::AVPixelFormat::from(Pixel::RGBA) as i64,
            ),
            (c"sws_flags", i64::from(scaling::Flags::BILINEAR.bits())),
            (c"threads", threads as i64),
        ];
        // SAFETY: a new context, checked for null and freed by `drop` whatever
        // happens; its options are set before it is initialised.
        unsafe {
            let ctx = ff::ffi::sws_alloc_context();
            if ctx.is_null() {
                return None;
            }
            let new = Self { ctx, src, size };
            for (name, value) in options {
                if ff::ffi::av_opt_set_int(ctx.cast(), name.as_ptr(), value, 0) < 0 {
                    return None;
                }
            }
            if ff::ffi::sws_init_context(ctx, std::ptr::null_mut(), std::ptr::null_mut()) < 0 {
                return None;
            }
            set_colours_of(ctx, src.3, false);
            Some(new)
        }
    }

    /// The picture as tightly packed RGBA.
    fn run(&mut self, frame: &AvFrame) -> Option<Vec<u8>> {
        let mut rgba = AvFrame::new(Pixel::RGBA, self.size.0, self.size.1);
        // SAFETY: both frames are valid and have the sizes and formats the
        // context was made for.
        let r = unsafe { ff::ffi::sws_scale_frame(self.ctx, rgba.as_mut_ptr(), frame.as_ptr()) };
        (r >= 0).then(|| packed(&rgba, self.size))
    }
}

/// An RGBA picture without FFmpeg's padding at the end of every row.
fn packed(rgba: &AvFrame, (w, h): (u32, u32)) -> Vec<u8> {
    let (row, stride, data) = (w as usize * 4, rgba.stride(0), rgba.data(0));
    let mut out = Vec::with_capacity(row * h as usize);
    for y in 0..h as usize {
        out.extend_from_slice(&data[y * stride..y * stride + row]);
    }
    out
}

/// The colours a frame says it has. Untagged video follows the usual rule:
/// BT.709 for HD, BT.601 for smaller pictures.
fn colours_of(frame: &AvFrame) -> Colours {
    use ff::ffi::{AVColorRange, AVColorSpace as Cs};
    // SAFETY: reading plain fields of a valid frame.
    let (space, range) = unsafe { ((*frame.as_ptr()).colorspace, (*frame.as_ptr()).color_range) };
    let matrix = match space {
        Cs::AVCOL_SPC_BT709 => 1,
        Cs::AVCOL_SPC_FCC => 4,
        Cs::AVCOL_SPC_BT470BG | Cs::AVCOL_SPC_SMPTE170M => 5,
        Cs::AVCOL_SPC_SMPTE240M => 7,
        Cs::AVCOL_SPC_BT2020_NCL | Cs::AVCOL_SPC_BT2020_CL => 9,
        _ => default_matrix(frame.width(), frame.height()),
    };
    (matrix, range == AVColorRange::AVCOL_RANGE_JPEG)
}

/// The matrix for a picture size: 1 = BT.709 (HD), 5 = BT.601.
pub fn default_matrix(w: u32, h: u32) -> i32 {
    if w.max(h) >= 1280 || w.min(h) > 576 {
        1
    } else {
        5
    }
}

/// Tells a scaler which YUV matrix and range its YUV side uses (`from` when
/// reading YUV, `to` when writing it); the other side is RGB.
pub fn set_colours(ctx: &mut scaling::Context, colours: Colours, writing: bool) {
    // SAFETY: the context is valid and borrowed for the call.
    unsafe { set_colours_of(ctx.as_mut_ptr(), colours, writing) }
}

/// # Safety
/// `c` must be a valid, initialised context.
unsafe fn set_colours_of(c: *mut ff::ffi::SwsContext, (matrix, full): Colours, writing: bool) {
    // SAFETY: a valid context; the tables are static and only read.
    unsafe {
        let table = ff::ffi::sws_getCoefficients(matrix);
        let (mut a, mut b) = (std::ptr::null_mut(), std::ptr::null_mut());
        let (mut src, mut dst, mut bright, mut contrast, mut sat) = (0, 0, 0, 1 << 16, 1 << 16);
        if ff::ffi::sws_getColorspaceDetails(
            c,
            &mut a,
            &mut src,
            &mut b,
            &mut dst,
            &mut bright,
            &mut contrast,
            &mut sat,
        ) < 0
        {
            return;
        }
        if writing {
            dst = i32::from(full);
        } else if full {
            src = 1;
        }
        ff::ffi::sws_setColorspaceDetails(c, table, src, table, dst, bright, contrast, sat);
    }
}

/// Clockwise degrees to turn a stream's pictures by, from its display matrix.
fn rotation_of(stream: &ff::format::stream::Stream<'_>) -> u16 {
    use ff::codec::packet::side_data::Type;
    let Some(matrix) = stream.side_data().find(|s| s.kind() == Type::DisplayMatrix) else {
        return 0;
    };
    let bytes = matrix.data();
    if bytes.len() < 36 {
        return 0;
    }
    let mut m = [0i32; 9];
    for (v, b) in m.iter_mut().zip(bytes.as_chunks::<4>().0) {
        *v = i32::from_ne_bytes(*b);
    }
    // SAFETY: `m` holds the nine values the function reads.
    let anticlockwise = unsafe { ff::ffi::av_display_rotation_get(m.as_ptr()) };
    if anticlockwise.is_nan() {
        return 0;
    }
    // Only quarter turns: phones record nothing else.
    ((-anticlockwise / 90.0).round() as i32).rem_euclid(4) as u16 * 90
}

/// A packed RGBA picture turned clockwise by `degrees`; returns its new size.
fn turn_rgba(px: &[u8], w: usize, h: usize, degrees: u16) -> (usize, usize, Vec<u8>) {
    use rayon::prelude::*;
    if w == 0 || h == 0 {
        return (w, h, px.to_vec());
    }
    let px = px.as_chunks::<4>().0;
    let (ow, oh) = if degrees % 180 == 90 { (h, w) } else { (w, h) };
    let mut out = vec![0u8; ow * oh * 4];
    // Blocks of rows keep the column-wise reads within the processor's cache.
    out.par_chunks_mut(ow * 4 * 16)
        .enumerate()
        .for_each(|(block, rows)| {
            let first = block * 16;
            let count = rows.len() / (ow * 4);
            let rows = rows.as_chunks_mut::<4>().0;
            for x in 0..ow {
                for r in 0..count {
                    let y = first + r;
                    let (sx, sy) = match degrees {
                        90 => (y, h - 1 - x),
                        180 => (w - 1 - x, h - 1 - y),
                        _ => (w - 1 - y, x),
                    };
                    rows[r * ow + x] = px[sy * w + sx];
                }
            }
        });
    (ow, oh, out)
}

pub struct FfmpegDecoder {
    input: ff::format::context::Input,
    stream_index: usize,
    decoder: ff::decoder::Video,
    scaler: Option<Scaler>,
    /// Size frames are converted at, before they are turned by `info.rotation`.
    out_size: (u32, u32),
    time_base: Rational,
    start_pts: i64,
    info: VideoInfo,
    /// Index of the most recently decoded frame since the last seek.
    position: Option<u64>,
    /// The highest index among the packets read since the last seek.
    read_to: Option<u64>,
    /// The last frame there is, once a request went past it: a file can say it
    /// has more frames than can be read, for example after a cut without
    /// encoding again, or when its sound goes on for longer.
    end: Option<u64>,
    eof_sent: bool,
    ring: FrameRing,
    shared_scaler: Option<SharedScaler>,
    /// The last picture came from the graphics card.
    on_card: bool,
}

// SAFETY: every FFmpeg object in here is owned by this decoder alone and none
// is tied to the thread that made it; `&mut self` keeps use to one thread at a time.
unsafe impl Send for FfmpegDecoder {}

impl FfmpegDecoder {
    pub fn open(path: &Path, options: DecodeOptions) -> Result<Self, DecodeError> {
        let input = ff::format::input(path).map_err(|e| DecodeError::Open {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?;

        let (
            stream_index,
            time_base,
            start_pts,
            fps,
            stream_frames,
            stream_duration,
            params,
            rotation,
        ) = {
            let stream = input
                .streams()
                .best(media::Type::Video)
                .ok_or_else(|| DecodeError::NoVideoStream(path.to_path_buf()))?;
            let to_rate = |r: Rational| {
                Some(FrameRate::new(
                    u32::try_from(r.numerator()).ok()?,
                    u32::try_from(r.denominator()).ok()?,
                ))
            };
            let fps = FrameRate::pick(to_rate(stream.avg_frame_rate()), to_rate(stream.rate()))
                .ok_or(DecodeError::InvalidFrameRate)?;
            let start = match stream.start_time() {
                NO_PTS => 0,
                t => t,
            };
            (
                stream.index(),
                stream.time_base(),
                start,
                fps,
                stream.frames(),
                stream.duration(),
                stream.parameters(),
                rotation_of(&stream),
            )
        };

        let mut ctx = ff::codec::context::Context::from_parameters(params)?;
        let hw = if options.hardware {
            HwDevice::get()
        } else {
            None
        };
        match &hw {
            // SAFETY: the context is not opened yet; it takes its own device reference.
            Some(device) => unsafe {
                let raw = ctx.as_mut_ptr();
                (*raw).hw_device_ctx = ff::ffi::av_buffer_ref(device.0);
                (*raw).get_format = Some(pick_format);
            },
            // Frame threading conflicts with hardware surfaces; use it for software only.
            None => ctx.set_threading(threading::Config::kind(threading::Type::Frame)),
        }
        let decoder = ctx.decoder().video()?;

        let total_frames = if stream_frames > 0 {
            stream_frames as u64
        } else {
            let seconds = if stream_duration > 0 && stream_duration != NO_PTS {
                stream_duration as f64 * f64::from(time_base)
            } else {
                input.duration().max(0) as f64 / AV_TIME_BASE
            };
            fps.seconds_to_frame(seconds).max(1) as u64
        };

        let on_side = rotation % 180 == 90;
        let swap = |(w, h): (u32, u32)| if on_side { (h, w) } else { (w, h) };
        let (width, height) = swap((decoder.width(), decoder.height()));
        let info = VideoInfo {
            width,
            height,
            rotation,
            fps,
            total_frames,
        };
        // The opened context holds its own device reference.
        drop(hw);
        Ok(Self {
            input,
            stream_index,
            decoder,
            scaler: None,
            out_size: swap(options.output_size(info.width, info.height)),
            time_base,
            start_pts,
            info,
            position: None,
            read_to: None,
            end: None,
            eof_sent: false,
            ring: FrameRing::new(options.cache_radius, options.cache_budget_bytes),
            shared_scaler: None,
            on_card: false,
        })
    }

    /// index = round((pts - start) · time_base · fps)
    /// Whether the graphics card really decodes this video: it is asked for
    /// with [`DecodeOptions::hardware`], but may not know the format. Known
    /// once a frame was read.
    pub fn on_card(&self) -> bool {
        self.on_card
    }

    fn pts_to_index(&self, pts: i64) -> u64 {
        let seconds = (pts - self.start_pts) as f64 * f64::from(self.time_base);
        self.info.fps.seconds_to_frame(seconds).max(0) as u64
    }

    fn seek_to(&mut self, index: u64, backoff_seconds: f64) -> Result<(), DecodeError> {
        let start_seconds = self.start_pts as f64 * f64::from(self.time_base);
        let seconds =
            start_seconds + self.info.fps.frame_to_seconds(index as i64) - backoff_seconds;
        let ts = (seconds * AV_TIME_BASE).round() as i64;
        // `..ts` lands on the last keyframe at or before `ts`.
        self.input.seek(ts, ..ts)?;
        self.decoder.flush();
        self.eof_sent = false;
        self.position = None;
        self.read_to = None;
        Ok(())
    }

    /// Pulls the next decoded frame in presentation order, feeding packets as
    /// needed. Frames before `wanted_from` that no other frame depends on may
    /// be left out, which makes seeking into long GOPs quicker.
    fn next_frame(&mut self, wanted_from: u64) -> Result<Option<(u64, AvFrame)>, DecodeError> {
        let mut frame = AvFrame::empty();
        loop {
            match self.decoder.receive_frame(&mut frame) {
                Ok(()) => {
                    let pts = frame.timestamp().or(frame.pts()).unwrap_or(self.start_pts);
                    return Ok(Some((self.pts_to_index(pts), frame)));
                }
                Err(ff::Error::Eof) => return Ok(None),
                Err(ff::Error::Other { errno }) if errno == ff::util::error::EAGAIN => {
                    if self.eof_sent {
                        return Ok(None);
                    }
                }
                Err(e) => return Err(e.into()),
            }

            let mut packet = Packet::empty();
            match packet.read(&mut self.input) {
                Ok(()) if packet.stream() == self.stream_index => {
                    let index = packet.pts().map(|pts| self.pts_to_index(pts));
                    self.read_to = self.read_to.max(index);
                    // One frame of slack for rounded timestamps.
                    let skippable = index.is_some_and(|i| i + 1 < wanted_from);
                    self.decoder.skip_frame(if skippable {
                        Discard::NonReference
                    } else {
                        Discard::Default
                    });
                    match self.decoder.send_packet(&packet) {
                        // Skip corrupt packets rather than failing the whole frame request.
                        Ok(()) | Err(ff::Error::InvalidData) => {}
                        Err(e) => return Err(e.into()),
                    }
                }
                Ok(()) => {}
                Err(ff::Error::Eof) => {
                    self.decoder.send_eof()?;
                    self.eof_sent = true;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    fn convert_to_rgba(&mut self, frame: &AvFrame) -> Result<RgbaFrame, DecodeError> {
        let (w, h, px) = self.convert_stored(frame)?;
        if self.info.rotation == 0 {
            return Ok(RgbaFrame::new(w, h, px));
        }
        let (w, h, px) = turn_rgba(&px, w as usize, h as usize, self.info.rotation);
        Ok(RgbaFrame::new(w as u32, h as u32, px))
    }

    /// The frame as RGBA the way it is stored, at the wanted size.
    fn convert_stored(&mut self, frame: &AvFrame) -> Result<(u32, u32, Vec<u8>), DecodeError> {
        let colours = colours_of(frame);
        // GPU surface: download to system memory (NV12 / P010) first.
        let downloaded;
        self.on_card = matches!(
            frame.format(),
            Pixel::CUDA | Pixel::VAAPI | Pixel::D3D11 | Pixel::VIDEOTOOLBOX
        );
        let frame = if self.on_card {
            let mut sw = AvFrame::empty();
            // SAFETY: both frames are valid; FFmpeg allocates `sw`'s buffers.
            let r =
                unsafe { ff::ffi::av_hwframe_transfer_data(sw.as_mut_ptr(), frame.as_ptr(), 0) };
            if r < 0 {
                return Err(DecodeError::Backend(format!(
                    "GPU frame download failed ({r})"
                )));
            }
            downloaded = sw;
            &downloaded
        } else {
            frame
        };
        let src = (frame.format(), frame.width(), frame.height(), colours);
        if self.on_card {
            if self.shared_scaler.as_ref().is_none_or(|s| s.src != src) {
                self.shared_scaler = SharedScaler::new(src, self.out_size);
            }
            // If that is not possible, one thread does it below.
            if let Some(out) = self.shared_scaler.as_mut().and_then(|s| s.run(frame)) {
                return Ok((self.out_size.0, self.out_size.1, out));
            }
        }
        if self.scaler.as_ref().is_none_or(|s| s.src != src) {
            let (ow, oh) = self.out_size;
            let mut ctx = scaling::Context::get(
                src.0,
                src.1,
                src.2,
                Pixel::RGBA,
                ow,
                oh,
                scaling::Flags::BILINEAR,
            )?;
            set_colours(&mut ctx, colours, false);
            self.scaler = Some(Scaler { ctx, src });
        }
        let Some(scaler) = self.scaler.as_mut() else {
            return Err(DecodeError::Backend("scaler unavailable".into()));
        };

        let (w, h) = self.out_size;
        let row = w as usize * 4;
        // libswscale's SIMD writes whole blocks, so rows are only written
        // straight into the packed buffer when they are block-aligned; the
        // spare bytes cover the end of the last row.
        if row.is_multiple_of(64) {
            let mut out = vec![0u8; row * h as usize + 64];
            let dst = [
                out.as_mut_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ];
            let strides = [row as i32, 0, 0, 0];
            // SAFETY: the context was made for this source format and size and
            // an RGBA output of `w × h`, which `out` holds with room to spare.
            let rows = unsafe {
                let f = &*frame.as_ptr();
                ff::ffi::sws_scale(
                    scaler.ctx.as_mut_ptr(),
                    f.data.as_ptr().cast(),
                    f.linesize.as_ptr(),
                    0,
                    frame.height() as i32,
                    dst.as_ptr(),
                    strides.as_ptr(),
                )
            };
            if rows <= 0 {
                return Err(DecodeError::Backend("frame conversion failed".into()));
            }
            out.truncate(row * h as usize);
            return Ok((w, h, out));
        }
        let mut rgba = AvFrame::empty();
        scaler.ctx.run(frame, &mut rgba)?;
        Ok((w, h, packed(&rgba, (w, h))))
    }

    /// Decodes up to `target`, caching every frame that lands in the ring
    /// window. `None` if the video ends before it.
    fn decode_until(&mut self, target: u64) -> Result<Option<RgbaFrame>, DecodeError> {
        let mut backoff = 0.0;
        let mut first_after_seek = self.position.is_none();
        // Frames the cache wants on the way to `target`.
        let wanted_from = self.ring.window_start().min(target);

        loop {
            let Some((index, frame)) = self.next_frame(wanted_from)? else {
                if self.position.is_some() {
                    return Ok(None);
                }
                // The seek went past the last picture: retry further back.
                let all = self.info.fps.frame_to_seconds(target as i64);
                if backoff >= all {
                    return Err(DecodeError::FrameUnavailable(target));
                }
                backoff = (backoff * 2.0).clamp(1.0_f64.min(all), all);
                self.seek_to(target, backoff)?;
                continue;
            };

            // Inexact keyframe index: the seek overshot, so retry further back.
            if first_after_seek && index > target && target > 0 && backoff < 8.0 {
                backoff = if backoff == 0.0 { 1.0 } else { backoff * 2.0 };
                self.seek_to(target, backoff)?;
                continue;
            }
            first_after_seek = false;
            self.position = Some(index);

            if index >= target {
                let rgba = self.convert_to_rgba(&frame)?;
                self.ring.insert(index, rgba.clone());
                return Ok(Some(rgba));
            }
            if self.ring.in_window(index) && self.ring.get(index).is_none() {
                let rgba = self.convert_to_rgba(&frame)?;
                self.ring.insert(index, rgba);
            }
        }
    }

    /// The last frame there is, as far as known.
    fn last_index(&self) -> u64 {
        let told = self.info.total_frames.saturating_sub(1);
        self.end.map_or(told, |end| end.min(told))
    }

    /// Frame `index`, or the last one if the video ends before it.
    fn fetch(&mut self, index: u64) -> Result<RgbaFrame, DecodeError> {
        let mut index = index.min(self.last_index());
        loop {
            if let Some(frame) = self.ring.get(index) {
                return Ok(frame);
            }
            let sequential =
                matches!(self.position, Some(p) if index > p && index - p <= SEQUENTIAL_WINDOW);
            if !sequential {
                self.seek_to(index, 0.0)?;
            }
            if let Some(frame) = self.decode_until(index)? {
                return Ok(frame);
            }
            // Some of the last frames may have been left out on the way, but
            // not their packets; the very last of those may not be readable.
            let end = self
                .read_to
                .max(self.position)
                .filter(|end| *end < index)
                .or(self.position.filter(|end| *end < index))
                .ok_or(DecodeError::FrameUnavailable(index))?;
            self.end = Some(end);
            self.ring.recenter(self.ring.center().min(end));
            index = end;
        }
    }
}

impl FrameDecoder for FfmpegDecoder {
    fn info(&self) -> VideoInfo {
        self.info
    }

    fn frame(&mut self, index: u64) -> Result<RgbaFrame, DecodeError> {
        let index = index.min(self.last_index());
        self.ring.recenter(index);
        self.fetch(index)
    }

    fn extra_frame(&mut self, index: u64) -> Result<RgbaFrame, DecodeError> {
        self.fetch(index)
    }

    fn set_cache_budget(&mut self, bytes: usize) {
        self.ring.set_budget(bytes);
    }

    fn prefetch(&mut self, forward: bool) -> Result<bool, DecodeError> {
        match self.ring.next_missing(forward, self.last_index() + 1) {
            Some(index) => self.fetch(index).map(|_| true),
            None => Ok(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::process::Command;

    use super::*;

    /// Encodes a 4 s, 25 fps fixture with a keyframe every 25 frames and B-frames.
    /// Returns `None` when the `ffmpeg` CLI or the encoder isn't available.
    fn fixture(dir: &Path, name: &str, codec_args: &[&str]) -> Option<PathBuf> {
        let path = dir.join(name);
        let status = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x180:rate=25:duration=4",
            ])
            .args(codec_args)
            .args(["-pix_fmt", "yuv420p"])
            .arg(&path)
            .status()
            .ok()?;
        status.success().then_some(path)
    }

    /// Random-access frames must be byte-identical to a straight sequential decode.
    fn assert_seek_accurate(path: &Path, hardware: bool) {
        init().expect("init");
        let opts = DecodeOptions {
            max_width: None,
            cache_radius: 60,
            cache_budget_bytes: 640 << 20,
            hardware,
            proxy_epoch: 0,
        };
        let mut seq = FfmpegDecoder::open(path, opts).expect("open");
        let total = seq.info().total_frames;
        assert_eq!(total, 100, "{}", path.display());
        let frames: Vec<RgbaFrame> = (0..total)
            .map(|i| seq.frame(i).expect("sequential"))
            .collect();
        assert!(
            frames.windows(2).all(|w| w[0].data != w[1].data),
            "fixture frames must differ"
        );

        // Radius 0: nothing but the target is cached, so every jump really seeks.
        let no_cache = DecodeOptions {
            max_width: None,
            cache_radius: 0,
            cache_budget_bytes: 64 << 20,
            hardware,
            proxy_epoch: 0,
        };
        let mut rand = FfmpegDecoder::open(path, no_cache).expect("open");
        // A graphics card is asked more often: a driver that hands pictures
        // over too early does so only now and then.
        let more = (0..if hardware { 300 } else { 0 }).map(|k| (k * 37 + k / 100 * 11) % 100);
        for i in [73, 2, 99, 50, 49, 26, 25, 24, 0, 98, 51, 12]
            .into_iter()
            .chain(more)
        {
            let got = rand.frame(i).expect("random access");
            assert!(
                got.data == frames[i as usize].data,
                "{}: frame {i} mismatch after seek",
                path.display()
            );
        }
    }

    /// 40 s at 30 and at 29.97 frames per second, in a file that knows how many
    /// frames it has and in one that does not: every frame has its own number,
    /// up to the last one.
    #[test]
    fn the_last_frames_of_a_long_video_can_be_shown() {
        init().expect("init");
        let dir = std::env::temp_dir().join(format!("rvc-rates-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let rates = [(30, 1), (30000, 1001)];
        for (kind, (num, den)) in ["mp4", "mkv"].iter().flat_map(|k| rates.map(|r| (k, r))) {
            let path = dir.join(format!("{num}.{kind}"));
            let made = Command::new("ffmpeg")
                .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
                .arg(format!("testsrc2=size=64x64:rate={num}/{den}"))
                .args(["-frames:v", "1200", "-c:v", "mpeg4", "-g", "30"])
                .arg(&path)
                .status();
            if !made.is_ok_and(|s| s.success()) {
                eprintln!("skipped: no ffmpeg program");
                continue;
            }
            let options = DecodeOptions {
                max_width: None,
                cache_radius: 2,
                cache_budget_bytes: 16 << 20,
                hardware: false,
                proxy_epoch: 0,
            };
            let mut video = FfmpegDecoder::open(&path, options).expect("open");
            assert_eq!(video.info().fps, FrameRate::new(num, den));
            assert_eq!(video.info().total_frames, 1200);
            let mut before = None;
            for i in (498..504).chain(1190..1200) {
                let shown = video.frame(i).expect("frame").data;
                assert!(
                    before.as_ref() != Some(&shown),
                    "{num}/{den} {kind}: frame {i} twice"
                );
                before = Some(shown);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Files that promise more frames than can be read: cut without encoding
    /// again (the frames from the key picture to the cut are there, but
    /// hidden), and with sound that goes on after the last picture.
    #[test]
    fn a_video_shorter_than_it_says_holds_its_last_picture() {
        let dir = std::env::temp_dir().join(format!("rvc-end-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        init().expect("init");
        let whole = dir.join("whole.mp4");
        let (cut, sound) = (dir.join("cut.mp4"), dir.join("sound.mkv"));
        let from = whole.to_string_lossy();
        let made = run_ffmpeg(
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x180:rate=25:duration=8",
                "-c:v",
                "mpeg4",
                "-g",
                "50",
                "-bf",
                "2",
            ],
            &whole,
        ) && run_ffmpeg(&["-ss", "3", "-i", &from, "-c", "copy"], &cut)
            && run_ffmpeg(
                &[
                    "-i",
                    &from,
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=duration=12",
                    "-c:v",
                    "copy",
                ],
                &sound,
            );
        if !made {
            eprintln!("skipped: no ffmpeg program");
            return;
        }
        let open = |path: &Path, cache_radius| {
            let options = DecodeOptions {
                cache_radius,
                ..DecodeOptions::export()
            };
            FfmpegDecoder::open(path, options).expect("open")
        };
        let mut whole = open(&whole, 2);
        // The first frame of each, how many there are, and how many it says.
        for (path, first, real, told) in [(&cut, 75, 125, 150), (&sound, 0, 200, 300)] {
            let name = path.display();
            let mut there: Vec<RgbaFrame> = (0..real)
                .map(|i| whole.frame(first + i).expect("whole"))
                .collect();
            there.resize(told as usize, there[real as usize - 1].clone());
            let is = |i: u64, f: &RgbaFrame| {
                assert!(f.data == there[i as usize].data, "{name}: frame {i}");
            };
            let mut d = open(path, 2);
            let says = d.info().total_frames;
            assert!(says.abs_diff(told) <= 2, "{name} says {says} frames");
            // One after the other, as an export reads them.
            for i in 0..told {
                is(i, &d.frame(i).expect("in order"));
            }
            // Straight to the end, and all over it.
            for radius in [0, 2, 60] {
                for start in [told - 1, real, real - 1, real + 3] {
                    let mut d = open(path, radius);
                    for i in [
                        start,
                        7,
                        told - 1,
                        real - 2,
                        real + 1,
                        real - 1,
                        60,
                        told - 2,
                    ] {
                        is(i, &d.frame(i).expect("anywhere"));
                        is(told - 1, &d.extra_frame(told - 1).expect("a ghost"));
                    }
                }
            }
            // Reading ahead comes to an end too.
            let mut d = open(path, 20);
            is(real - 5, &d.frame(real - 5).expect("near the end"));
            let mut steps = 0;
            while d.prefetch(true).expect("prefetch") {
                steps += 1;
                assert!(steps < 100, "{name}: reading ahead must end");
            }
            is(real - 1, &d.ring.get(real - 1).expect("read ahead"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn random_seek_matches_sequential_decode() {
        let dir = std::env::temp_dir().join(format!("rvc-seek-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let cases: [(&str, &[&str]); 3] = [
            (
                "mpeg4.mp4",
                &["-c:v", "mpeg4", "-g", "25", "-bf", "2", "-q:v", "4"],
            ),
            (
                "h264_high.mp4",
                &[
                    "-c:v",
                    "libx264",
                    "-profile:v",
                    "high",
                    "-g",
                    "25",
                    "-bf",
                    "3",
                ],
            ),
            (
                "hevc.mp4",
                &[
                    "-c:v",
                    "libx265",
                    "-x265-params",
                    "keyint=25:min-keyint=25:bframes=3:log-level=error",
                ],
            ),
        ];
        let mut tested = 0;
        for (name, args) in cases {
            match fixture(&dir, name, args) {
                Some(path) => {
                    assert_seek_accurate(&path, false);
                    tested += 1;
                    if gpu_available() {
                        assert_seek_accurate(&path, true);
                        eprintln!("{name}: verified on the graphics card");
                    } else {
                        eprintln!(
                            "{name}: no graphics card that decodes video, only the processor verified"
                        );
                    }
                }
                None => eprintln!("skipping {name}: encoder unavailable"),
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        eprintln!("seek-accuracy verified for {tested} codec(s)");
    }

    fn run_ffmpeg(args: &[&str], out: &Path) -> bool {
        Command::new("ffmpeg")
            .args(["-v", "error", "-y"])
            .args(args)
            .arg(out)
            .status()
            .is_ok_and(|s| s.success())
    }

    fn pixel(f: &RgbaFrame, x: u32, y: u32) -> [i32; 3] {
        let o = ((y * f.width + x) * 4) as usize;
        [0, 1, 2].map(|c| i32::from(f.pixels()[o + c]))
    }

    fn near(a: [i32; 3], b: [i32; 3], within: i32) -> bool {
        a.iter().zip(&b).all(|(x, y)| (x - y).abs() <= within)
    }

    #[test]
    fn phone_videos_are_shown_the_right_way_up() {
        let dir = std::env::temp_dir().join(format!("rvc-turn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        init().expect("init");
        // Stored lying down: red top-left, green top-right, blue bottom-left, white bottom-right.
        let quarters = "color=red:s=160x90:r=25:d=1[a];color=lime:s=160x90:r=25:d=1[b];color=blue:s=160x90:r=25:d=1[c];color=white:s=160x90:r=25:d=1[d];[a][b]hstack[t];[c][d]hstack[u];[t][u]vstack";
        let flat = dir.join("flat.mp4");
        if !run_ffmpeg(
            &[
                "-filter_complex",
                quarters,
                "-c:v",
                "mpeg4",
                "-q:v",
                "2",
                "-pix_fmt",
                "yuv420p",
            ],
            &flat,
        ) {
            return;
        }
        let (red, green, blue, white) = ([255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255]);
        // `-display_rotation` counts anticlockwise. Corners as shown: top-left, top-right, bottom-left, bottom-right.
        for (anticlockwise, turned, size, corners) in [
            ("0", 0, (320, 180), [red, green, blue, white]),
            ("-90", 90, (180, 320), [blue, red, white, green]),
            ("180", 180, (320, 180), [white, blue, green, red]),
            ("90", 270, (180, 320), [green, white, red, blue]),
        ] {
            let path = dir.join(format!("r{turned}.mp4"));
            assert!(run_ffmpeg(
                &[
                    "-display_rotation",
                    anticlockwise,
                    "-i",
                    &flat.to_string_lossy(),
                    "-c",
                    "copy"
                ],
                &path
            ));
            let mut d = FfmpegDecoder::open(&path, DecodeOptions::export()).expect("open");
            assert_eq!(
                (d.info().rotation, (d.info().width, d.info().height)),
                (turned, size)
            );
            let f = d.frame(5).expect("frame");
            assert_eq!((f.width, f.height), size);
            let (w, h) = size;
            let got = [
                (w / 4, h / 4),
                (3 * w / 4, h / 4),
                (w / 4, 3 * h / 4),
                (3 * w / 4, 3 * h / 4),
            ]
            .map(|(x, y)| pixel(&f, x, y));
            for (g, want) in got.into_iter().zip(corners) {
                assert!(near(g, want, 8), "{turned}°: {got:?}");
            }
            // Small previews keep the shown shape.
            let small = DecodeOptions {
                max_width: Some(size.0 / 2),
                ..DecodeOptions::export()
            };
            let f = FfmpegDecoder::open(&path, small)
                .expect("open")
                .frame(5)
                .expect("frame");
            assert_eq!((f.width, f.height), (size.0 / 2, size.1 / 2));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn colours_follow_the_video() {
        let dir = std::env::temp_dir().join(format!("rvc-colour-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        init().expect("init");
        let want = [200, 60, 40];
        let mut tested = 0;
        for (name, size, matrix, range, tags) in [
            ("hd-tagged", "1280x720", "bt709", "tv", true),
            ("hd-untagged", "1280x720", "bt709", "tv", false),
            ("hd-601", "1280x720", "smpte170m", "tv", true),
            ("sd-untagged", "320x180", "smpte170m", "tv", false),
            ("sd-709", "320x180", "bt709", "tv", true),
            ("hd-full", "1280x720", "bt709", "pc", true),
        ] {
            let path = dir.join(format!("{name}.mp4"));
            let source = format!(
                "color=0xC83C28:s={size}:r=25:d=0.4,format=gbrp,scale=out_color_matrix={matrix}:out_range={range},format=yuv420p"
            );
            // setparams decides what is written in the file.
            let (space, r) = if tags {
                (matrix, range)
            } else {
                ("unknown", "unknown")
            };
            let source = format!("{source},setparams=colorspace={space}:range={r}");
            if !run_ffmpeg(
                &["-f", "lavfi", "-i", &source, "-c:v", "libx264", "-qp", "4"],
                &path,
            ) {
                eprintln!("skipping {name}");
                continue;
            }
            let f = FfmpegDecoder::open(&path, DecodeOptions::export())
                .expect("open")
                .frame(3)
                .expect("frame");
            let got = pixel(&f, f.width / 2, f.height / 2);
            assert!(near(got, want, 4), "{name}: {got:?}");
            tested += 1;
        }
        // What the app writes reads back the same, HD and small.
        for (w, h) in [(1280u32, 720u32), (320, 180)] {
            let path = dir.join(format!("own-{w}.mp4"));
            let px: Vec<u8> = [200u8, 60, 40, 255].repeat((w * h) as usize);
            let mut wr =
                crate::export::Mp4Writer::create(&path, w, h, FrameRate::new(25, 1), false)
                    .expect("create");
            for _ in 0..6 {
                wr.write(&px).expect("write");
            }
            wr.finish().expect("finish");
            let f = FfmpegDecoder::open(&path, DecodeOptions::export())
                .expect("open")
                .frame(3)
                .expect("frame");
            let got = pixel(&f, w / 2, h / 2);
            assert!(near(got, want, 4), "own {w}: {got:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
        eprintln!("colours verified for {tested} kinds of file");
    }

    #[test]
    fn proxy_scaling_and_prefetch() {
        let dir = std::env::temp_dir().join(format!("rvc-proxy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let Some(path) = fixture(&dir, "proxy.mp4", &["-c:v", "mpeg4", "-g", "25"]) else {
            return;
        };
        init().expect("init");
        let mut d = FfmpegDecoder::open(
            &path,
            DecodeOptions {
                max_width: Some(160),
                ..DecodeOptions::export()
            },
        )
        .expect("open");
        d.ring = FrameRing::new(60, 640 << 20);
        let f = d.frame(10).expect("frame");
        assert_eq!((f.width, f.height), (160, 90));
        let mut steps = 0;
        while d.prefetch(true).expect("prefetch") {
            steps += 1;
            assert!(steps < 500, "prefetch must terminate");
        }
        // Window is ±60 around frame 10; earlier frames were cached on the way to it.
        assert!((0..=70).all(|i| d.ring.get(i).is_some()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
