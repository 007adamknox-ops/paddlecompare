//! Windows: the Win32 and DXGI functions.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST,
};

use super::Memory;

/// Windows gives large blocks such as video frames back by itself.
pub fn return_freed_frames() {}

/// Lets everything else go first. Unlike on Linux this is the calling thread
/// only: threads it starts have normal priority.
#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
pub fn run_in_background() {
    // SAFETY: the handle stands for the calling thread and needs no closing;
    // failure is harmless.
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
    }
}

/// A helper program such as `ffmpeg`: the one beside the app if there is one,
/// else one on the `PATH`. No terminal window opens for it.
pub fn program(name: &str) -> Command {
    let mut command = Command::new(name);
    command.creation_flags(CREATE_NO_WINDOW.0);
    command
}

/// Lets the app, which has no terminal of its own, answer in the one it was
/// started from.
pub fn use_terminal() {
    // SAFETY: no pointers involved; fails harmlessly without such a terminal.
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// Here the system closes windows and gives files as arguments.
pub fn answer_the_system(_may_quit: fn() -> bool, _open: fn(Vec<PathBuf>)) {}

pub fn memory() -> Memory {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: a valid structure that says its own size.
    if unsafe { GlobalMemoryStatusEx(&mut status) }.is_err() {
        return Memory::default();
    }
    Memory {
        total: usize::try_from(status.ullTotalPhys).ok(),
        available: usize::try_from(status.ullAvailPhys).ok(),
    }
}

/// Whether there is a graphics card (built-in graphics count). Windows' own
/// stand-in, which draws on the processor, does not.
pub fn has_gpu() -> bool {
    // SAFETY: plain DXGI calls; the objects are released when dropped.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return false;
        };
        (0..)
            .map_while(|n| factory.EnumAdapters1(n).ok())
            .filter_map(|card| card.GetDesc1().ok())
            .any(|about| about.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
    }
}

/// The driver always brings the decoder on Windows.
pub fn lacks_nvidia_decoder() -> bool {
    false
}
