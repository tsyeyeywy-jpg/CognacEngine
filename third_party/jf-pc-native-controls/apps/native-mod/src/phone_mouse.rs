//! The mouse for the phone alone (`crate::phone_only`), whoever else reads it: a launcher's own mouse, or a mod's.
//!
//! Windows gives a process's raw mouse to one window, the last that asked. Asking for it here would take it from the
//! launcher or the other mod, which might take it back. So the two functions everybody reads the mouse with are
//! replaced in this process: `GetRawInputData` gives what it always did and the motion is noted here on the way,
//! and while the phone (or the menu) has the mouse, the others get none of the motion, the wheel and the buttons.
//! `GetAsyncKeyState` tells them the buttons are up then, and the window's messages about them are dropped.

use std::cell::Cell;
use std::ffi::{CStr, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::Relaxed};

use larp_loader::callhook;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::Input::{
    GetRegisteredRawInputDevices, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIDEV_INPUTSINK,
    RIM_TYPEMOUSE, RegisterRawInputDevices,
};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

/// The buttons, each the virtual key of its name and a bit of its own.
pub const LEFT: u32 = 1;
pub const RIGHT: u32 = 2;
pub const MIDDLE: u32 = 4;
const BUTTONS: [u32; 3] = [LEFT, RIGHT, MIDDLE];

type RawData = unsafe extern "system" fn(HRAWINPUT, u32, *mut c_void, *mut u32, u32) -> u32;
type KeyState = unsafe extern "system" fn(i32) -> i16;

/// The system calls behind the two functions.
struct Real {
    raw_data: RawData,
    key_state: KeyState,
}
static REAL: OnceLock<Real> = OnceLock::new();

/// The motion is the phone's; the wheel is; the buttons that are.
static MOTION: AtomicBool = AtomicBool::new(false);
static WHEEL: AtomicBool = AtomicBool::new(false);
static HELD: AtomicU32 = AtomicU32::new(0);
static MOVED: [AtomicI32; 2] = [const { AtomicI32::new(0) }; 2];
static TURNED: AtomicI32 = AtomicI32::new(0);

/// Puts our two functions in place of the system's. `false`: the mouse cannot be shared here.
pub fn install() -> bool {
    let find = |module: &str, name: &CStr| {
        let module: Vec<u16> = module.encode_utf16().chain(Some(0)).collect();
        // SAFETY: system modules, NUL-terminated names.
        unsafe {
            let mut at = GetModuleHandleW(module.as_ptr());
            if at.is_null() {
                at = LoadLibraryW(module.as_ptr());
            }
            GetProcAddress(at, name.as_ptr().cast()).map(|f| f as *const () as usize)
        }
    };
    let found = [
        find("win32u.dll", c"NtUserGetRawInputData"),
        find("win32u.dll", c"NtUserGetAsyncKeyState"),
        find("user32.dll", c"GetRawInputData"),
        find("user32.dll", c"GetAsyncKeyState"),
    ];
    let [Some(raw_data), Some(key_state), Some(raw_entry), Some(key_entry)] = found else {
        tracing::error!("phone only: not in, this Windows does not have the mouse functions known: {found:x?}");
        return false;
    };
    // SAFETY: the system calls have the signatures of the functions that lead to them.
    let real = unsafe { Real { raw_data: std::mem::transmute::<usize, RawData>(raw_data), key_state: std::mem::transmute::<usize, KeyState>(key_state) } };
    let _ = REAL.set(real);
    for (entry, ours) in [(raw_entry, our_raw_data as *const () as usize), (key_entry, our_key_state as *const () as usize)] {
        // SAFETY: exported functions of user32 and ours of the same signatures, which do without them.
        if let Err(e) = unsafe { callhook::replace_function(entry, ours) } {
            tracing::error!("phone only: not in, the mouse cannot be shared ({e})");
            return false;
        }
    }
    true
}

/// Whether the key or button `vk` is down, whatever the others are told.
pub fn down(vk: u32) -> bool {
    // SAFETY: a plain query.
    REAL.get().is_some_and(|real| unsafe { (real.key_state)(vk as i32) } < 0)
}

/// Whether the phone (or the menu) has the buttons and the wheel from now on, and whether the motion. A button stays
/// ours until it is let go: what closed the phone is not a shot as well.
pub fn hold(buttons: bool, motion: bool) {
    let still = BUTTONS.into_iter().filter(|&b| down(b)).fold(0, |all, b| all | b) & HELD.load(Relaxed);
    HELD.store(if buttons { LEFT | RIGHT | MIDDLE } else { still }, Relaxed);
    if WHEEL.swap(buttons, Relaxed) != buttons {
        TURNED.store(0, Relaxed);
    }
    if MOTION.swap(motion, Relaxed) != motion {
        for moved in &MOVED {
            moved.store(0, Relaxed);
        }
    }
}

/// Our motion since the last call, in mouse counts.
pub fn motion() -> (i32, i32) {
    (MOVED[0].swap(0, Relaxed), MOVED[1].swap(0, Relaxed))
}

/// Our wheel's whole notches since the last call, up positive.
pub fn notches() -> i32 {
    let notches = TURNED.load(Relaxed) / 120;
    TURNED.fetch_sub(notches * 120, Relaxed);
    notches
}

unsafe extern "system" fn our_raw_data(input: HRAWINPUT, command: u32, data: *mut c_void, size: *mut u32, header: u32) -> u32 {
    let Some(real) = REAL.get() else { return u32::MAX };
    // SAFETY: the caller's arguments, as they are.
    let got = unsafe { (real.raw_data)(input, command, data, size, header) };
    if command == RID_INPUT && !data.is_null() && got != u32::MAX && got as usize >= size_of::<RAWINPUT>() {
        let data = data.cast::<RAWINPUT>();
        // SAFETY: the whole of it was just written; the caller's buffer may not be aligned.
        unsafe {
            let mut raw = data.read_unaligned();
            if raw.header.dwType == RIM_TYPEMOUSE {
                share(&mut raw);
                data.write_unaligned(raw);
            }
        }
    }
    got
}

/// Notes what is ours of a mouse's input and takes it out.
fn share(raw: &mut RAWINPUT) {
    /// The three buttons going down; the wheel turned, and tilted.
    const DOWNS: u16 = 0x01 | 0x04 | 0x10;
    const TURNS: u16 = 0x0400;
    const TILTS: u16 = 0x0800;
    // SAFETY: a mouse's input, of plain numbers.
    let mouse = unsafe { &mut raw.data.mouse };
    if MOTION.load(Relaxed) && mouse.usFlags & MOUSE_MOVE_ABSOLUTE as u16 == 0 {
        MOVED[0].fetch_add(std::mem::take(&mut mouse.lLastX), Relaxed);
        MOVED[1].fetch_add(std::mem::take(&mut mouse.lLastY), Relaxed);
    }
    if WHEEL.load(Relaxed) {
        // SAFETY: as above.
        let buttons = unsafe { &mut mouse.Anonymous.Anonymous };
        if buttons.usButtonFlags & TURNS != 0 {
            TURNED.fetch_add(i32::from(buttons.usButtonData as i16), Relaxed);
        }
        // A button let go is told: it may have been pressed before the phone came out.
        buttons.usButtonFlags &= !(DOWNS | TURNS | TILTS);
    }
}

unsafe extern "system" fn our_key_state(vk: i32) -> i16 {
    if BUTTONS.contains(&(vk as u32)) && HELD.load(Relaxed) & vk as u32 != 0 {
        return 0;
    }
    // SAFETY: a plain query.
    REAL.get().map_or(0, |real| unsafe { (real.key_state)(vk) })
}

/// Has the messages of `window`'s thread pass us. Called again and again; only a new thread's is something to do.
pub fn follow(window: *mut c_void) {
    static THREAD: AtomicU32 = AtomicU32::new(0);
    // SAFETY: plain calls; the hook's procedure is in this pinned module.
    unsafe {
        let thread = wm::GetWindowThreadProcessId(window, std::ptr::null_mut());
        if thread == 0 || THREAD.swap(thread, Relaxed) == thread {
            return;
        }
        if wm::SetWindowsHookExW(wm::WH_GETMESSAGE, Some(message_taken), std::ptr::null_mut(), thread).is_null() {
            tracing::warn!("phone only: the launcher gets the window's mouse messages too: {}", std::io::Error::last_os_error());
        }
    }
}

/// The window's thread takes a message from its queue.
unsafe extern "system" fn message_taken(code: i32, removed: usize, message: isize) -> isize {
    if code >= 0 && removed == wm::PM_REMOVE as usize {
        // SAFETY: the hook's message, which it may change.
        let message = unsafe { &mut *(message as *mut wm::MSG) };
        if is_ours(message.message) {
            message.message = wm::WM_NULL;
        }
    }
    // SAFETY: the hook's own arguments.
    unsafe { wm::CallNextHookEx(std::ptr::null_mut(), code, removed, message) }
}

/// Whether the window is not to hear of this message. A button's release follows its press.
fn is_ours(message: u32) -> bool {
    thread_local! {
        static PASSED: Cell<u32> = const { Cell::new(0) };
    }
    let (button, pressed) = match message {
        wm::WM_MOUSEWHEEL | wm::WM_MOUSEHWHEEL => return WHEEL.load(Relaxed),
        wm::WM_LBUTTONDOWN | wm::WM_LBUTTONDBLCLK => (LEFT, true),
        wm::WM_RBUTTONDOWN | wm::WM_RBUTTONDBLCLK => (RIGHT, true),
        wm::WM_MBUTTONDOWN | wm::WM_MBUTTONDBLCLK => (MIDDLE, true),
        wm::WM_LBUTTONUP => (LEFT, false),
        wm::WM_RBUTTONUP => (RIGHT, false),
        wm::WM_MBUTTONUP => (MIDDLE, false),
        _ => return false,
    };
    if pressed {
        let ours = HELD.load(Relaxed) & button != 0;
        PASSED.set(if ours { PASSED.get() & !button } else { PASSED.get() | button });
        return ours;
    }
    let passed = PASSED.get() & button != 0;
    PASSED.set(PASSED.get() & !button);
    !passed
}

/// Asks for the raw mouse if nobody in this process has. Whoever asks later gets it, and we hear of it there.
pub fn ask_if_nobody_did() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if asked_for() || STARTED.swap(true, Relaxed) {
        return;
    }
    tracing::info!("phone only: nobody else reads the raw mouse, so the mod asks for it");
    let started = std::thread::Builder::new().name("native input: raw mouse".into()).spawn(read_raw);
    if let Err(e) = started {
        tracing::error!("phone only: no thread to read the mouse with: {e}");
    }
}

/// Whether some window of this process has the raw mouse.
fn asked_for() -> bool {
    let size = size_of::<RAWINPUTDEVICE>() as u32;
    let mut count = 0;
    // SAFETY: a query of the count, then room for that many.
    unsafe {
        GetRegisteredRawInputDevices(std::ptr::null_mut(), &mut count, size);
        let mut devices = vec![std::mem::zeroed::<RAWINPUTDEVICE>(); count as usize];
        let got = GetRegisteredRawInputDevices(devices.as_mut_ptr(), &mut count, size);
        got != u32::MAX && devices.iter().take(got as usize).any(|d| (d.usUsagePage, d.usUsage) == (1, 2))
    }
}

/// A window of our own that the raw mouse comes to, for as long as the process runs.
fn read_raw() {
    unsafe extern "system" fn procedure(window: *mut c_void, message: u32, wparam: usize, lparam: isize) -> isize {
        if message == wm::WM_INPUT {
            let mut raw = std::mem::MaybeUninit::<RAWINPUT>::uninit();
            let mut size = size_of::<RAWINPUT>() as u32;
            // SAFETY: room for a mouse's input; a larger one is refused.
            unsafe { our_raw_data(lparam as HRAWINPUT, RID_INPUT, raw.as_mut_ptr().cast(), &mut size, size_of::<RAWINPUTHEADER>() as u32) };
        }
        // SAFETY: as the system called us; it frees the input.
        unsafe { wm::DefWindowProcW(window, message, wparam, lparam) }
    }
    let class: Vec<u16> = "NativeInputPhoneMouse\0".encode_utf16().collect();
    // SAFETY: a class and a message window of our own, on this thread.
    unsafe {
        let mut about: wm::WNDCLASSEXW = std::mem::zeroed();
        about.cbSize = size_of::<wm::WNDCLASSEXW>() as u32;
        about.lpfnWndProc = Some(procedure);
        about.hInstance = GetModuleHandleW(std::ptr::null());
        about.lpszClassName = class.as_ptr();
        wm::RegisterClassExW(&about);
        let none = std::ptr::null_mut();
        let window = wm::CreateWindowExW(0, class.as_ptr(), std::ptr::null(), 0, 0, 0, 0, 0, wm::HWND_MESSAGE, none, about.hInstance, std::ptr::null());
        let mouse = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: RIDEV_INPUTSINK, hwndTarget: window };
        if window.is_null() || RegisterRawInputDevices(&mouse, 1, size_of::<RAWINPUTDEVICE>() as u32) == 0 {
            tracing::error!("phone only: the raw mouse was not given: {}", std::io::Error::last_os_error());
            return;
        }
        let mut message: wm::MSG = std::mem::zeroed();
        while wm::GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            wm::DispatchMessageW(&message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::Input::GetRawInputData;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

    fn input(x: i32, y: i32, flags: u16, data: i16) -> RAWINPUT {
        // SAFETY: plain numbers.
        unsafe {
            let mut raw: RAWINPUT = std::mem::zeroed();
            (raw.data.mouse.lLastX, raw.data.mouse.lLastY) = (x, y);
            raw.data.mouse.Anonymous.Anonymous.usButtonFlags = flags;
            raw.data.mouse.Anonymous.Anonymous.usButtonData = data as u16;
            raw
        }
    }
    /// What the others get of it.
    fn shared(mut raw: RAWINPUT) -> (i32, i32, u16) {
        share(&mut raw);
        // SAFETY: a mouse's.
        unsafe { (raw.data.mouse.lLastX, raw.data.mouse.lLastY, raw.data.mouse.Anonymous.Anonymous.usButtonFlags) }
    }

    /// One test, as the state is the process's.
    #[test]
    fn the_mouse_is_shared() {
        assert!(install());
        // Through the replaced functions, to the system and back.
        // SAFETY: plain calls; a buffer of the size told.
        unsafe {
            assert!(GetAsyncKeyState(0x87) >= 0, "F24 is up");
            let (mut raw, mut size) = (input(0, 0, 0, 0), size_of::<RAWINPUT>() as u32);
            let header = size_of::<RAWINPUTHEADER>() as u32;
            assert_eq!(GetRawInputData(std::ptr::null_mut(), RID_INPUT, (&raw mut raw).cast(), &mut size, header), u32::MAX, "there is no such input");
        }

        // Nobody holds it: all of it goes on, and nothing is noted.
        assert_eq!((shared(input(5, -3, 0x01, 0)), motion()), ((5, -3, 0x01), (0, 0)));
        assert!(!is_ours(wm::WM_RBUTTONDOWN) && !is_ours(wm::WM_MOUSEWHEEL));

        hold(true, true);
        for _ in 0..2 {
            assert_eq!(shared(input(5, -3, 0x01 | 0x08 | 0x0400, 60)), (0, 0, 0x08), "only the release goes on");
        }
        assert_eq!((motion(), motion()), ((10, -6), (0, 0)));
        assert_eq!((notches(), notches()), (1, 0), "two halves");
        assert!(!is_ours(wm::WM_RBUTTONUP), "its press was the window's");
        assert!(is_ours(wm::WM_LBUTTONDOWN) && is_ours(wm::WM_LBUTTONUP) && is_ours(wm::WM_MOUSEWHEEL));
        assert!(!is_ours(wm::WM_MOUSEMOVE) && !is_ours(wm::WM_KEYDOWN));

        // The look around with the phone out: the camera has the motion, the phone the rest.
        hold(true, false);
        assert_eq!((shared(input(5, -3, 0x10, 0)), motion()), ((5, -3, 0), (0, 0)));
        hold(false, false);
        assert_eq!((shared(input(0, 0, 0x0400, 120)), notches()), ((0, 0, 0x0400), 0));
    }
}
