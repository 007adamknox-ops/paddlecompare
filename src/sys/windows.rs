//! Windows: the Win32 and DXGI functions.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RegDeleteTreeW, RegSetKeyValueW,
};
use windows::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST,
};
use windows::Win32::UI::Shell::{
    DefSubclassProc, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{WM_ENDSESSION, WM_QUERYENDSESSION};
use windows::core::HSTRING;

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

/// Where this user's kinds of files are.
const CLASSES: &str = r"Software\Classes";
/// What shared projects are called there.
const SHARED: &str = "PaddleCompare.Shared";

/// Makes a double-click on a shared project open the app, for this user.
pub fn claim_shared_projects() {
    let Ok(app) = std::env::current_exe() else {
        return;
    };
    let app = app.display();
    let end = crate::share::EXTENSION;
    for (key, value) in [
        (format!(r"{CLASSES}\.{end}"), SHARED.to_owned()),
        (
            format!(r"{CLASSES}\{SHARED}"),
            "Shared PaddleCompare project".to_owned(),
        ),
        (
            format!(r"{CLASSES}\{SHARED}\DefaultIcon"),
            format!("\"{app}\",0"),
        ),
        (
            format!(r"{CLASSES}\{SHARED}\shell\open\command"),
            format!("\"{app}\" \"%1\""),
        ),
    ] {
        let value = HSTRING::from(value);
        // With the zero at its end, in bytes.
        let bytes = (value.len() + 1) * 2;
        // SAFETY: the value holds that many bytes and outlives the call.
        unsafe {
            // Without it the app opens these files from its own menu.
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(key),
                None,
                REG_SZ.0,
                Some(value.as_ptr().cast()),
                bytes as u32,
            );
        }
    }
    tell_explorer();
}

/// Undoes [`claim_shared_projects`], for when the app is removed.
pub fn release_shared_projects() {
    for key in [
        format!(r"{CLASSES}\.{}", crate::share::EXTENSION),
        format!(r"{CLASSES}\{SHARED}"),
    ] {
        // SAFETY: both are the app's own; fails harmlessly if not there.
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key));
        }
    }
    tell_explorer();
}

fn tell_explorer() {
    // SAFETY: this notice has no further details.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// What the app does when Windows wants to sign out or shut down.
pub struct SignOut {
    /// What would be lost, in words for Windows' own screen; `None` = nothing.
    /// Puts it where it is found again, too: Windows may not wait.
    pub at_risk: fn() -> Option<String>,
    /// The sign-out was held up: ask about it in the window.
    pub ask: fn(),
    /// The app is about to be ended.
    pub ending: fn(),
}

/// Holds up signing out and shutting down while something would be lost.
/// Windows then names the app and the reason, and lets the user go back to it
/// or go on. Without this it ends the app without a word. `window` is the
/// app's window, on the thread it was made on; `false` if it is not one.
pub fn watch_sign_out(window: isize, answers: SignOut) -> bool {
    // As long as the window: until the app ends.
    let answers = Box::leak(Box::new(answers));
    // SAFETY: the function has the form Windows asks for, and what it is given
    // stays for good.
    unsafe {
        SetWindowSubclass(
            HWND(window as *mut _),
            Some(on_window_message),
            1,
            std::ptr::from_ref(answers) as usize,
        )
    }
    .as_bool()
}

unsafe extern "system" fn on_window_message(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    answers: usize,
) -> LRESULT {
    // SAFETY: `watch_sign_out` gave the address of something that stays.
    let answers = unsafe { &*(answers as *const SignOut) };
    // SAFETY: called by Windows with a window of this thread.
    unsafe {
        match message {
            WM_QUERYENDSESSION => {
                if let Some(reason) = (answers.at_risk)() {
                    let _ = ShutdownBlockReasonCreate(window, &HSTRING::from(reason));
                    (answers.ask)();
                    return LRESULT(0);
                }
            }
            WM_ENDSESSION if w.0 != 0 => (answers.ending)(),
            // The user went back to the app.
            WM_ENDSESSION => {
                let _ = ShutdownBlockReasonDestroy(window);
            }
            _ => {}
        }
        DefSubclassProc(window, message, w, l)
    }
}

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

/// The system, for a report: "Microsoft Windows [Version 10.0.26100.1]".
pub fn name() -> String {
    program("cmd")
        .args(["/c", "ver"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .ok()
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "Windows".into())
}

/// Whether there is a graphics card (built-in graphics count).
pub fn has_gpu() -> bool {
    !graphics().is_empty()
}

/// The names of the graphics cards. Windows' own stand-in, which draws on the
/// processor, is not one.
pub fn graphics() -> Vec<String> {
    // SAFETY: plain DXGI calls; the objects are released when dropped.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return Vec::new();
        };
        (0..)
            .map_while(|n| factory.EnumAdapters1(n).ok())
            .filter_map(|card| card.GetDesc1().ok())
            .filter(|about| about.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
            .map(|about| String::from_utf16_lossy(&about.Description))
            .map(|name| name.trim_end_matches('\0').to_owned())
            .collect()
    }
}

/// The driver always brings the decoder on Windows.
pub fn lacks_nvidia_decoder() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SendMessageW, WINDOW_EX_STYLE, WS_POPUP,
    };
    use windows::core::w;

    use super::*;

    static UNSAVED: AtomicBool = AtomicBool::new(true);
    static ASKED: AtomicU32 = AtomicU32::new(0);
    static ENDED: AtomicU32 = AtomicU32::new(0);

    #[test]
    fn signing_out_waits_for_unsaved_work() {
        let answers = SignOut {
            at_risk: || UNSAVED.load(Ordering::Relaxed).then(|| "Not saved".into()),
            ask: || {
                ASKED.fetch_add(1, Ordering::Relaxed);
            },
            ending: || {
                ENDED.fetch_add(1, Ordering::Relaxed);
            },
        };
        // SAFETY: a hidden window of this thread, sent what Windows sends.
        unsafe {
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("test"),
                WS_POPUP,
                0,
                0,
                10,
                10,
                None,
                None,
                None,
                None,
            )
            .expect("window");
            assert!(watch_sign_out(window.0 as isize, answers));
            let send = |message, w| SendMessageW(window, message, Some(WPARAM(w)), None).0;
            let counts = || (ASKED.load(Ordering::Relaxed), ENDED.load(Ordering::Relaxed));
            assert_eq!(send(WM_QUERYENDSESSION, 0), 0, "held up");
            assert_eq!(counts(), (1, 0));
            // Back to the app, where the work is saved.
            send(WM_ENDSESSION, 0);
            assert_eq!(counts(), (1, 0));
            UNSAVED.store(false, Ordering::Relaxed);
            assert_ne!(send(WM_QUERYENDSESSION, 0), 0, "may go on");
            send(WM_ENDSESSION, 1);
            assert_eq!(counts(), (1, 1));
            DestroyWindow(window).expect("destroy");
        }
    }
}
