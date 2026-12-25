//! macOS: AppKit, `sysctl` and Mach.

use std::ffi::c_char;
use std::mem;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

use objc2::ffi::class_addMethod;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
use objc2_foundation::{NSArray, NSURL};

use super::Memory;

/// macOS gives large blocks such as video frames back by itself.
pub fn return_freed_frames() {}

/// Lets everything else go first. Unlike on Linux this is the calling thread
/// only: threads it starts have normal priority.
#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]
pub fn run_in_background() {
    // SAFETY: no pointers involved; failure is harmless.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
    }
}

/// A helper program such as `ffmpeg`: the one beside the app if there is one,
/// else one on the `PATH`, which is a short one for apps opened in the Finder.
pub fn program(name: &str) -> Command {
    let beside = std::env::current_exe()
        .map(|app| app.with_file_name(name))
        .ok()
        .filter(|p| p.is_file());
    Command::new(beside.unwrap_or_else(|| name.into()))
}

/// Programs started from a terminal can write to it as they are.
pub fn use_terminal() {}

pub fn memory() -> Memory {
    Memory {
        total: total_memory(),
        available: available_memory(),
    }
}

fn total_memory() -> Option<usize> {
    let mut bytes = 0_u64;
    let mut size = size_of_val(&bytes);
    // SAFETY: a valid name, and room for the number whose size it is told.
    let r = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&raw mut bytes).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (r == 0).then(|| usize::try_from(bytes).ok()).flatten()
}

/// Free, or holding only what can be read again.
fn available_memory() -> Option<usize> {
    // SAFETY: plain numbers, for which zero is a value; the call is told how
    // much room there is and fills in no more.
    let (r, pages) = unsafe {
        let mut pages: libc::vm_statistics64 = mem::zeroed();
        let mut size = libc::HOST_VM_INFO64_COUNT;
        #[allow(deprecated)] // for a crate that has little else for us
        let host = libc::mach_host_self();
        let r = libc::host_statistics64(
            host,
            libc::HOST_VM_INFO64,
            (&raw mut pages).cast(),
            &mut size,
        );
        (r, pages)
    };
    // SAFETY: no pointers involved.
    let page = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).ok()?;
    let count = pages.free_count as usize + pages.inactive_count as usize;
    (r == libc::KERN_SUCCESS).then_some(count * page)
}

/// The system, for a report: "macOS 15.2".
pub fn name() -> String {
    let version = Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default();
    format!("macOS {version}")
}

/// The chip, which holds the graphics on newer Macs, for a report.
pub fn graphics() -> Vec<String> {
    let mut text = [0_u8; 128];
    let mut size = text.len();
    // SAFETY: a valid name, and room for as many bytes as it is told.
    let r = unsafe {
        libc::sysctlbyname(
            c"machdep.cpu.brand_string".as_ptr(),
            text.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    let name = String::from_utf8_lossy(&text[..size.min(text.len())]);
    let name = name.trim_end_matches('\0').trim();
    (r == 0 && !name.is_empty())
        .then(|| name.to_owned())
        .into_iter()
        .collect()
}

/// Every Mac has one.
pub fn has_gpu() -> bool {
    true
}

pub fn lacks_nvidia_decoder() -> bool {
    false
}

struct Asked {
    may_quit: fn() -> bool,
    open: fn(Vec<PathBuf>),
}

static ASKED: OnceLock<Asked> = OnceLock::new();

/// Lets the app answer what macOS asks of a program as a whole. Quit in its
/// menu or the Dock and logging out would end it on the spot, without closing
/// the window; files opened with it in the Finder do not come as arguments.
/// To be called once the window is there and before it runs.
pub fn answer_the_system(may_quit: fn() -> bool, open: fn(Vec<PathBuf>)) {
    let (Some(main), Some(class)) = (
        MainThreadMarker::new(),
        // The window library's, which allows no other in its place.
        AnyClass::get(c"WinitApplicationDelegate"),
    ) else {
        return;
    };
    if ASKED.set(Asked { may_quit, open }).is_err() {
        return;
    }
    type ShouldTerminate = unsafe extern "C-unwind" fn(
        *mut AnyObject,
        Sel,
        *mut AnyObject,
    ) -> NSApplicationTerminateReply;
    type OpenUrls =
        unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject);
    // SAFETY: both functions take and return what AppKit's documentation says
    // for these names, and the type texts say the same.
    unsafe {
        add(
            class,
            sel!(applicationShouldTerminate:),
            mem::transmute::<ShouldTerminate, Imp>(should_terminate),
            c"Q@:@".as_ptr(),
        );
        add(
            class,
            sel!(application:openURLs:),
            mem::transmute::<OpenUrls, Imp>(open_urls),
            c"v@:@@".as_ptr(),
        );
    }
    // Set again, in case AppKit looked at what it can do when it was set.
    let app = NSApplication::sharedApplication(main);
    let delegate = app.delegate();
    app.setDelegate(None);
    app.setDelegate(delegate.as_deref());
}

/// # Safety
/// `function` must fit `name` and `types`.
unsafe fn add(class: &AnyClass, name: Sel, function: Imp, types: *const c_char) {
    // SAFETY: a class that is there for good; the rest is the caller's.
    unsafe {
        class_addMethod(std::ptr::from_ref(class).cast_mut(), name, function, types);
    }
}

unsafe extern "C-unwind" fn should_terminate(
    _delegate: *mut AnyObject,
    _name: Sel,
    _app: *mut AnyObject,
) -> NSApplicationTerminateReply {
    if ASKED.get().is_none_or(|a| (a.may_quit)()) {
        return NSApplicationTerminateReply::TerminateNow;
    }
    // The app is asking something now: nobody should have to look for it.
    if let Some(main) = MainThreadMarker::new() {
        #[allow(deprecated)] // the new way needs macOS 14
        NSApplication::sharedApplication(main).activateIgnoringOtherApps(true);
    }
    NSApplicationTerminateReply::TerminateCancel
}

unsafe extern "C-unwind" fn open_urls(
    _delegate: *mut AnyObject,
    _name: Sel,
    _app: *mut AnyObject,
    urls: *mut AnyObject,
) {
    // SAFETY: AppKit hands over an array of addresses that lives through the call.
    let Some(urls) = (unsafe { urls.cast::<NSArray<NSURL>>().as_ref() }) else {
        return;
    };
    let files: Vec<PathBuf> = urls.iter().filter_map(|u| u.to_file_path()).collect();
    if let Some(asked) = ASKED.get()
        && !files.is_empty()
    {
        (asked.open)(files);
    }
}
