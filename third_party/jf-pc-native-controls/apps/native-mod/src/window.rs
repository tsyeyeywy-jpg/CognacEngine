//! Our procedure in front of the title's window's own: the mouse buttons and wheel, the cursor,
//! the focus (`larp_hle::standalone::window_message`). The launcher has the same place for its own
//! copy of that code; it cannot be reached from here.

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering};
use std::time::Duration;

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallWindowProcA, CallWindowProcW, DefWindowProcW, GWLP_WNDPROC, GetClientRect, GetForegroundWindow, GetWindowLongPtrA, GetWindowLongPtrW,
    GetWindowThreadProcessId, IsWindowUnicode, SetWindowLongPtrA, SetWindowLongPtrW, WNDPROC,
};

/// A window whose procedure we took: it and its own procedure.
struct Taken {
    window: AtomicUsize,
    own: AtomicIsize,
}

/// The launchers show one window, two with a backdrop.
static TAKEN: [Taken; 8] = [const { Taken { window: AtomicUsize::new(0), own: AtomicIsize::new(0) } }; 8];

/// A thread is told sizes divided by Windows' display scaling unless it asks for real ones: `f` is told real ones.
pub fn in_real_pixels<T>(f: impl FnOnce() -> T) -> T {
    use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
    // SAFETY: changes this thread only, and is put back.
    let was = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let out = f();
    if !was.is_null() {
        // SAFETY: the context this thread had.
        unsafe { SetThreadDpiAwarenessContext(was) };
    }
    out
}

/// The size of the inside of `window` in real pixels, the same on every thread: the menu is drawn on one and the
/// phone-only pointer moved on another.
fn inside(window: *mut c_void) -> (i32, i32) {
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: a plain query.
    in_real_pixels(|| unsafe { GetClientRect(window, &mut rect) });
    (rect.right, rect.bottom)
}

/// Where Windows' own pointer is in `window`, in real pixels; `None`: it is hidden.
pub fn cursor(window: *mut c_void) -> Option<(f32, f32)> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::UI::WindowsAndMessaging::{CURSOR_SHOWING, CURSORINFO, GetCursorInfo, GetCursorPos};
    in_real_pixels(|| {
        let mut at = POINT { x: 0, y: 0 };
        // SAFETY: plain queries.
        unsafe {
            let mut about: CURSORINFO = std::mem::zeroed();
            about.cbSize = size_of::<CURSORINFO>() as u32;
            // One hidden with `SetCursor(null)` counts as showing, with no picture.
            let shown = GetCursorInfo(&mut about) != 0 && about.flags & CURSOR_SHOWING != 0 && !about.hCursor.is_null();
            (shown && GetCursorPos(&mut at) != 0 && ScreenToClient(window, &mut at) != 0).then_some((at.x as f32, at.y as f32))
        }
    })
}

/// The window in front if it is one of this process's, a game's size, and not our overlay; with its size ([`inside`]).
pub fn in_front() -> Option<(*mut c_void, (i32, i32))> {
    const SMALLEST: i32 = 320;
    // SAFETY: plain queries.
    unsafe {
        let window = GetForegroundWindow();
        let mut process = 0;
        GetWindowThreadProcessId(window, &mut process);
        if window.is_null() || process != GetCurrentProcessId() {
            return None;
        }
        let (width, height) = inside(window);
        (width >= SMALLEST && height >= SMALLEST / 2).then_some((window, (width, height)))
    }
}

/// Takes each window of the game's as it comes to the front, from a thread of its own.
pub fn start() {
    crate::overlay::start();
    let started = std::thread::Builder::new().name("native input: window".into()).spawn(|| {
        loop {
            if let Some((window, _)) = in_front() {
                take(window);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    });
    if let Err(e) = started {
        tracing::error!("no thread to take the window with: {e}");
    }
}

fn take(window: *mut c_void) {
    let procedure = procedure as *const () as isize;
    // SAFETY: a window of this process; its procedure is kept before ours can be called.
    unsafe {
        let unicode = IsWindowUnicode(window) != 0;
        let own = if unicode { GetWindowLongPtrW(window, GWLP_WNDPROC) } else { GetWindowLongPtrA(window, GWLP_WNDPROC) };
        // A window we have (another mod may have put its procedure before ours since).
        if own == 0 || own == procedure || TAKEN.iter().any(|t| t.window.load(Ordering::Acquire) == window as usize) {
            return;
        }
        let Some(free) = TAKEN.iter().find(|t| t.window.load(Ordering::Acquire) == 0) else { return };
        free.own.store(own, Ordering::Release);
        free.window.store(window as usize, Ordering::Release);
        let was = if unicode {
            SetWindowLongPtrW(window, GWLP_WNDPROC, procedure)
        } else {
            SetWindowLongPtrA(window, GWLP_WNDPROC, procedure)
        };
        if was == 0 {
            free.window.store(0, Ordering::Release);
            tracing::warn!("the game's window {window:?} was not taken: {}", std::io::Error::last_os_error());
            return;
        }
        tracing::info!("the game's window {window:?} is taken");
    }
}

unsafe extern "system" fn procedure(window: *mut c_void, message: u32, wparam: usize, lparam: isize) -> isize {
    const WM_NCDESTROY: u32 = 0x82;
    let answer = std::panic::catch_unwind(|| larp_hle::standalone::window_message(window, message, wparam, lparam));
    if let Ok(Some(answer)) = answer {
        return answer;
    }
    let taken = TAKEN.iter().find(|t| t.window.load(Ordering::Acquire) == window as usize);
    let own = taken.map_or(0, |t| t.own.load(Ordering::Acquire));
    // SAFETY: the window's own procedure as it was, called as the system calls it.
    unsafe {
        if own == 0 {
            return DefWindowProcW(window, message, wparam, lparam);
        }
        let own: WNDPROC = std::mem::transmute(own);
        let result = if IsWindowUnicode(window) != 0 {
            CallWindowProcW(own, window, message, wparam, lparam)
        } else {
            CallWindowProcA(own, window, message, wparam, lparam)
        };
        if message == WM_NCDESTROY
            && let Some(taken) = taken
        {
            taken.window.store(0, Ordering::Release);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    /// Only tells the two apart on a screen with display scaling.
    #[test]
    fn the_size_is_the_same_on_a_scaled_thread() {
        use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_UNAWARE, SetThreadDpiAwarenessContext};
        use windows_sys::Win32::UI::WindowsAndMessaging::GetDesktopWindow;
        // SAFETY: this test's own thread, and a plain query.
        let window = unsafe { GetDesktopWindow() };
        let real = super::in_real_pixels(|| super::inside(window));
        // SAFETY: as above.
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_UNAWARE) };
        assert_eq!(super::inside(window), real);
    }
}
