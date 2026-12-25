//! Linux: `/proc`, `/sys` and glibc.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::Memory;

/// Hands freed video frames back to the system at once. Otherwise the
/// allocator holds on to them after a view closes, up to 1 GB in tests.
pub fn return_freed_frames() {
    #[cfg(target_env = "gnu")]
    // SAFETY: sets one documented allocator parameter; called before any
    // other thread is started.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 1 << 20);
    }
}

/// Lets everything else go first: the calling thread, and the threads it
/// starts from here on, only get processor time nobody else wants.
#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
pub fn run_in_background() {
    // SAFETY: on Linux `0` means the calling thread; raising the nice value
    // is always allowed and failure is harmless.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 15);
    }
}

/// A helper program such as `ffmpeg`.
pub fn program(name: &str) -> Command {
    Command::new(name)
}

/// Programs started from a terminal can write to it as they are.
pub fn use_terminal() {}

/// Here the system closes windows and gives files as arguments.
pub fn answer_the_system(_may_quit: fn() -> bool, _open: fn(Vec<PathBuf>)) {}

pub fn memory() -> Memory {
    let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let bytes = |key: &str| {
        let line = info.lines().find_map(|l| l.strip_prefix(key))?;
        line.split_whitespace()
            .next()?
            .parse::<usize>()
            .ok()
            .map(|kb| kb << 10)
    };
    Memory {
        total: bytes("MemTotal:"),
        available: bytes("MemAvailable:"),
    }
}

/// The system and its desktop, for a report: "Fedora Linux 45, GNOME, wayland".
pub fn name() -> String {
    let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = release
        .lines()
        .find_map(|l| l.strip_prefix("PRETTY_NAME="))
        .map_or("Linux", |n| n.trim_matches('"'))
        .to_owned();
    ["XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE"]
        .into_iter()
        .filter_map(|v| std::env::var(v).ok())
        .fold(name, |all, part| format!("{all}, {part}"))
}

/// The graphics cards, for a report.
pub fn graphics() -> Vec<String> {
    let nvidia = std::fs::read_dir("/proc/driver/nvidia/gpus")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|card| {
            let about = std::fs::read_to_string(card.path().join("information")).ok()?;
            let model = about.lines().find_map(|l| l.strip_prefix("Model:"))?;
            Some(model.trim().to_owned())
        });
    let others = cards()
        .into_iter()
        .map(|(_, driver)| driver)
        .filter(|d| d != "nvidia");
    nvidia.chain(others).collect()
}

/// Display drivers without 3D hardware behind them: drawing through OpenGL
/// would run on the processor, slower than drawing there directly.
const UNACCELERATED: [&str; 11] = [
    "ast",
    "bochs-drm",
    "cirrus",
    "hyperv_drm",
    "mgag200",
    "qxl",
    "simple-framebuffer",
    "udl",
    "vgem",
    "virtio_gpu",
    "vkms",
];

/// Whether there is a graphics card (built-in graphics count).
pub fn has_gpu() -> bool {
    if std::env::var_os("LIBGL_ALWAYS_SOFTWARE").is_some_and(|v| v == "1" || v == "true") {
        return false;
    }
    let drivers = cards().into_iter().map(|(_, driver)| driver);
    any_accelerated(drivers) || Path::new("/proc/driver/nvidia/version").exists()
}

fn any_accelerated(drivers: impl IntoIterator<Item = String>) -> bool {
    drivers
        .into_iter()
        .any(|d| !UNACCELERATED.contains(&d.as_str()))
}

/// Cards that can draw or decode: name in `/dev/dri` and kernel driver.
fn cards() -> Vec<(String, String)> {
    let nodes = std::fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten();
    let mut cards: Vec<_> = nodes
        .map(|n| (n.file_name().to_string_lossy().into_owned(), n.path()))
        .filter(|(name, _)| name.starts_with("renderD"))
        .map(|(name, path)| {
            let driver = std::fs::read_link(path.join("device/driver")).unwrap_or_default();
            (
                name,
                driver
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            )
        })
        .collect();
    cards.sort();
    cards
}

/// Cards to decode video on through VAAPI: all but NVIDIA's, which have their
/// own decoder.
#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
pub fn vaapi_cards() -> Vec<PathBuf> {
    if has_vaapi() {
        for_vaapi(cards())
    } else {
        Vec::new()
    }
}

/// Whether the system's libraries for VAAPI are there, and new enough. The
/// FFmpeg in the AppImage is made for any Linux and only looks for them when a
/// card is opened. If one, or a function it uses, is missing then, it ends the
/// program. `vaMapBuffer2` is the newest of them, from libva 2.21.
#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
fn has_vaapi() -> bool {
    // SAFETY: valid C strings, and libraries that do nothing when loaded. They
    // stay loaded for FFmpeg.
    unsafe {
        let load = |name: &std::ffi::CStr| libc::dlopen(name.as_ptr(), libc::RTLD_LAZY);
        let video = load(c"libva.so.2");
        !video.is_null()
            && !load(c"libva-drm.so.2").is_null()
            && !load(c"libdrm.so.2").is_null()
            && !libc::dlsym(video, c"vaMapBuffer2".as_ptr()).is_null()
    }
}

#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
fn for_vaapi(cards: Vec<(String, String)>) -> Vec<PathBuf> {
    cards
        .into_iter()
        .filter(|(_, driver)| driver != "nvidia")
        .map(|(name, _)| Path::new("/dev/dri").join(name))
        .collect()
}

/// Whether there is an NVIDIA card without the package that decodes video.
pub fn lacks_nvidia_decoder() -> bool {
    const FOLDERS: [&str; 3] = ["/usr/lib64", "/usr/lib", "/usr/lib/x86_64-linux-gnu"];
    let installed = |file: &str| FOLDERS.iter().any(|d| Path::new(d).join(file).exists());
    Path::new("/proc/driver/nvidia/version").exists()
        && !(installed("libcuda.so.1") && installed("libnvcuvid.so.1"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_displays_are_not_graphics_cards() {
        let any = |names: &[&str]| any_accelerated(names.iter().map(|&n| n.to_owned()));
        assert!(!any(&[]));
        assert!(!any(&["virtio_gpu", "vkms"]));
        assert!(any(&["i915"]));
        assert!(any(&["vkms", "amdgpu"]));
    }

    #[test]
    fn nvidia_cards_are_not_used_through_vaapi() {
        let card = |n: &str, d: &str| (n.to_owned(), d.to_owned());
        let laptop = vec![card("renderD128", "nvidia"), card("renderD129", "i915")];
        assert_eq!(for_vaapi(laptop), [Path::new("/dev/dri/renderD129")]);
        assert!(for_vaapi(vec![card("renderD128", "nvidia")]).is_empty());
    }
}
