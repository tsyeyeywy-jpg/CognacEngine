//! The display and what the system shell does for a title: HDR mode, screen
//! timeout deferrals, launching URIs, screenshots.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::{c_char, c_void};
use std::time::Duration;

use windows_sys::Win32::System::Power::{
    POWER_REQUEST_TYPE, PowerClearRequest, PowerCreateRequest, PowerRequestDisplayRequired, PowerRequestSystemRequired,
    PowerSetRequest,
};

use super::xgameruntime::{
    Guid, HRESULT, Interface, Methods, NOT_SUPPORTED, Object, add_ref, missing, put, text,
};

/// HDR mode; asked for with this interface id since 2020.
pub const HDR_PROVIDER: Guid = Guid::new(
    0x03f0_fe74,
    0xfdd9,
    0x4e5c,
    [0xb6, 0x30, 0xf9, 0x33, 0x9c, 0x47, 0xac, 0xc5],
);
pub const HDR_IID: Guid = Guid::new(
    0x35f0_7670,
    0x706e,
    0x4bfb,
    [0x94, 0x76, 0x09, 0x07, 0x98, 0xc5, 0xeb, 0xf3],
);
/// Launching URIs and screen timeout deferrals; the interface id is the
/// provider's.
pub const SHELL: Guid = Guid::new(
    0x1b33_9674,
    0x328d,
    0x4283,
    [0xa2, 0x00, 0x31, 0x71, 0xf1, 0x8d, 0x36, 0x39],
);
/// Screenshots and clips.
pub const CAPTURE_PROVIDER: Guid = Guid::new(
    0xa4f1_aee2,
    0x4bf1,
    0x4485,
    [0xb0, 0x08, 0xa7, 0xc2, 0x6d, 0x52, 0xac, 0x27],
);
/// As the title (2026) asks for it; it calls 0x28 (take a
/// screenshot) with the public API's arguments.
pub const CAPTURE_IID_2026: Guid = Guid::new(
    0x22e6_72d7,
    0xb4e3,
    0x406c,
    [0xbd, 0x50, 0x8f, 0x0d, 0x25, 0x23, 0x6f, 0x9e],
);

pub static HDR_OBJECT: Object = Object::new("hdr", &HDR_VTABLE);
pub static SHELL_OBJECT: Object = Object::new("shell", &SHELL_VTABLE);
pub static CAPTURE_OBJECT: Object = Object::new("capture", &CAPTURE_VTABLE);

pub const INTERFACES: &[Interface] = &[
    (HDR_PROVIDER, HDR_IID, &HDR_OBJECT),
    (SHELL, SHELL, &SHELL_OBJECT),
    (CAPTURE_PROVIDER, CAPTURE_IID_2026, &CAPTURE_OBJECT),
];

type This = *const Object;

/// 1: enabled (HDR10 when `COGNAC_HDR=1` and the display is in HDR), 2: disabled (SDR).
extern "system" fn try_enable_hdr(_: This, preference: u32, info: *mut c_void) -> u32 {
    if let Some([min, max, max_full]) = larp_gpu::hdr::display_info() {
        if !info.is_null() {
            // XDisplayHdrModeInfo: { f32 minToneMapLuminance, maxToneMapLuminance, maxFullFrameToneMapLuminance }
            // SAFETY: title-provided out struct of 3 f32s.
            unsafe {
                let out = info.cast::<[f32; 3]>();
                out.write([min, max, max_full]);
            }
        }
        tracing::info!(preference, min, max, max_full, "HDR mode: enabled (HDR10)");
        return 1;
    }
    tracing::debug!(preference, "HDR mode: disabled (SDR presentation)");
    2
}

/// Nothing launches URIs for the title: no store, browser or console app
/// exists here, and the console's are online services.
extern "system" fn launch_uri(_: This, _user: *const c_void, uri: *const c_char) -> HRESULT {
    tracing::debug!(uri = text(uri).unwrap_or_default(), "URI: not launched");
    NOT_SUPPORTED
}

/// A deferral keeps the host display on, as on the console, through a
/// power request; the handle is that request.
extern "system" fn acquire_deferral(_: This, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() {
        return super::xasync::E_INVALIDARG;
    }
    let request = match power_request("Title display deferral") {
        Ok(request) => request,
        Err(hr) => return hr,
    };
    // SAFETY: the request we just created.
    if unsafe { PowerSetRequest(request, PowerRequestDisplayRequired) } == 0 {
        let hr = last_error();
        // SAFETY: as above; not handed out.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(request) };
        return hr;
    }
    put(out, request)
}

extern "system" fn close_deferral(_: This, handle: *mut c_void) {
    use windows_sys::Win32::Foundation::CloseHandle;
    if !handle.is_null() {
        // SAFETY: a request from `acquire_deferral`.
        unsafe {
            PowerClearRequest(handle, PowerRequestDisplayRequired);
            CloseHandle(handle);
        }
    }
}

/// A power request of this process that asks for nothing yet. `why` is what
/// `powercfg /requests` says of it.
fn power_request(why: &str) -> Result<*mut c_void, HRESULT> {
    use windows_sys::Win32::System::Threading::{POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT};
    let mut reason: Vec<u16> = why.encode_utf16().chain([0]).collect();
    let mut context = REASON_CONTEXT {
        Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
        ..Default::default()
    };
    context.Reason.SimpleReasonString = reason.as_mut_ptr();
    // SAFETY: a valid context; the string is copied by the call.
    let request = unsafe { PowerCreateRequest(&context) };
    if request as isize == -1 { Err(last_error()) } else { Ok(request) }
}

/// How often [`keep_on`] looks whether the title is in front. The shortest
/// limit Windows offers for the display is a minute.
const LOOK: Duration = Duration::from_secs(5);

/// What [`keep_on`] asks for: the display, and the PC itself, which may go to
/// sleep while the display is on.
const KEPT: [POWER_REQUEST_TYPE; 2] = [PowerRequestDisplayRequired, PowerRequestSystemRequired];

/// Keeps the display on and the PC awake while the title's window is in front,
/// from now until the process ends. Windows takes a controller for no sign of a
/// user, so the screen could go dark in the middle of a drive. It is a request
/// of this process: none of Windows' settings changes, it is taken back while
/// another window is in front, and Windows drops it with the process.
///
/// After VODKA v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later), apps/larp/src/run.rs,
/// which holds one for the whole run.
pub fn keep_on() {
    let looks = || {
        larp_tracy::thread_name("larp: display kept on");
        let request = match power_request("The game is in front") {
            Ok(request) => request,
            Err(hr) => {
                tracing::info!("display: it may turn off in play with a controller, no request for it ({hr:#x})");
                return;
            }
        };
        let mut held = [false; KEPT.len()];
        loop {
            look(in_front(), &mut held, |kind, on| {
                let ask = if on { PowerSetRequest } else { PowerClearRequest };
                // SAFETY: our own request, which is never closed.
                unsafe { ask(request, kind) != 0 }
            });
            std::thread::sleep(LOOK);
        }
    };
    if let Err(e) = std::thread::Builder::new().name("larp: display kept on".to_owned()).spawn(looks) {
        tracing::info!("display: it may turn off in play with a controller, no thread to prevent it: {e}");
    }
}

/// Has `ask` take up (`true`) or take back what is not `held` as `wanted`.
/// Windows counts the requests of a kind, so one is asked for once and taken
/// back once; a refusal is tried again at the next look.
fn look(wanted: bool, held: &mut [bool; KEPT.len()], mut ask: impl FnMut(POWER_REQUEST_TYPE, bool) -> bool) {
    for (kind, held) in KEPT.into_iter().zip(held) {
        if *held != wanted && ask(kind, wanted) {
            *held = wanted;
        }
    }
}

/// Whether the window in front is of this process.
fn in_front() -> bool {
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut process = 0;
    // SAFETY: plain queries; no window (a locked PC) gives process 0.
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), &mut process);
        process == GetCurrentProcessId()
    }
}

fn last_error() -> HRESULT {
    // SAFETY: no preconditions.
    let code = unsafe { windows_sys::Win32::Foundation::GetLastError() };
    (0x8007_0000 | (code & 0xffff)) as i32
}

// shortcut: screenshots fail as if capture were unavailable. Taking one needs
// a hook in the GPU side: the last presented frame read back as BGRA8 (size,
// row pitch, bytes) on request, e.g. `larp_gpu::last_frame() ->
// Option<Frame>`, copied from the back buffer after `PresentX`.
extern "system" fn take_screenshot(_: This, _user: *const c_void, _result: *mut c_void) -> HRESULT {
    tracing::debug!("screenshot: not taken");
    NOT_SUPPORTED
}

static HDR_VTABLE: Methods<5> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    missing::<3> as *const (),
    try_enable_hdr as *const (), // 0x20
]);

static SHELL_VTABLE: Methods<6> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    launch_uri as *const (),       // 0x18
    acquire_deferral as *const (), // 0x20
    close_deferral as *const (),   // 0x28
]);

static CAPTURE_VTABLE: Methods<6> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    missing::<3> as *const (),    // 0x18 diagnostic screenshot
    missing::<4> as *const (),    // 0x20 diagnostic clip
    take_screenshot as *const (), // 0x28
]);

#[cfg(test)]
mod tests {
    use super::*;

    /// Each kind is asked for once when the title comes to the front and taken
    /// back once when it is no longer there: Windows counts them.
    #[test]
    fn the_display_is_kept_on_only_while_the_title_is_in_front() {
        let [display, system] = KEPT;
        let mut held = [false; 2];
        let mut asked = Vec::new();
        for wanted in [false, true, true, false, false, true] {
            look(wanted, &mut held, |kind, on| {
                asked.push((kind, on));
                true
            });
            assert_eq!(held, [wanted; 2]);
        }
        let turn = |on| [(display, on), (system, on)];
        assert_eq!(asked, [turn(true), turn(false), turn(true)].concat());
    }

    #[test]
    fn a_refused_request_is_tried_again_alone() {
        let [display, system] = KEPT;
        let mut held = [false; 2];
        look(true, &mut held, |kind, _| kind == display);
        assert_eq!(held, [true, false]);
        let mut asked = Vec::new();
        look(true, &mut held, |kind, on| {
            asked.push((kind, on));
            true
        });
        assert_eq!((held, asked), ([true; 2], vec![(system, true)]));
        // One never had is not taken back.
        let mut held = [true, false];
        look(false, &mut held, |kind, on| {
            assert_eq!((kind, on), (display, false));
            true
        });
        assert_eq!(held, [false; 2]);
    }

    /// Windows takes both kinds, and takes them back.
    #[test]
    fn windows_takes_the_requests_and_gives_them_back() {
        let Ok(request) = power_request("A test") else { return };
        for kind in KEPT {
            // SAFETY: the request we just made.
            unsafe {
                assert_ne!(PowerSetRequest(request, kind), 0, "{kind}");
                assert_ne!(PowerClearRequest(request, kind), 0, "{kind}");
                assert_eq!(PowerClearRequest(request, kind), 0, "{kind} was held twice");
            }
        }
        // SAFETY: as above; not used again.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(request) };
    }
}
