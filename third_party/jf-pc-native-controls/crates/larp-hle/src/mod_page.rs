//! The wheel on the page of another mod: Meritline's Achievements covers the game with a window of its own, whose
//! lists only go by the arrow keys. While it shows, a notch of the wheel is one press of the up or down arrow.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, SendInput, VK_DOWN, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

/// The page's window, 0 while it does not show, and its thread once our hook is on it.
static PAGE: AtomicUsize = AtomicUsize::new(0);
static HOOKED: AtomicU32 = AtomicU32::new(0);
static LOOKED_AT: AtomicU64 = AtomicU64::new(0);
/// The wheel's rest short of a notch, and the presses still to send (positive: up).
static REST: AtomicI32 = AtomicI32::new(0);
static PRESSES: AtomicI32 = AtomicI32::new(0);
static PRESSING: AtomicBool = AtomicBool::new(false);

/// The page looks at the keys about every 16 ms.
const DOWN: Duration = Duration::from_millis(45);
const UP: Duration = Duration::from_millis(35);
const MOST: i32 = 12;

fn class(name: &str) -> Vec<u16> {
    name.encode_utf16().chain([0]).collect()
}

/// Meritline's window that takes clicks (its messages let them through), when it shows.
fn find() -> HWND {
    let class = class("VictoryAchievements");
    let mut window: HWND = std::ptr::null_mut();
    loop {
        // SAFETY: plain queries.
        unsafe {
            window = wm::FindWindowExW(std::ptr::null_mut(), window, class.as_ptr(), std::ptr::null());
            if window.is_null() {
                return window;
            }
            let mut pid = 0;
            wm::GetWindowThreadProcessId(window, &mut pid);
            let through = wm::GetWindowLongPtrW(window, wm::GWL_EXSTYLE) as u32 & wm::WS_EX_TRANSPARENT != 0;
            if pid == GetCurrentProcessId() && !through && wm::IsWindowVisible(window) != 0 {
                return window;
            }
        }
    }
}

/// Looks for the page a few times a second, on the menus' poll.
pub(crate) fn poll(on_menus: bool) {
    // SAFETY: no arguments.
    let now = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() };
    if now.saturating_sub(LOOKED_AT.load(Ordering::Relaxed)) < 200 {
        return;
    }
    LOOKED_AT.store(now, Ordering::Relaxed);
    let page = if on_menus { find() } else { std::ptr::null_mut() };
    if PAGE.swap(page as usize, Ordering::AcqRel) == page as usize || page.is_null() {
        return;
    }
    // Windows sends the wheel to the window under the cursor, which is the page's and drops it.
    // SAFETY: a hook on a thread of this process, by a function that stays loaded with the game.
    unsafe {
        let thread = wm::GetWindowThreadProcessId(page, std::ptr::null_mut());
        if HOOKED.swap(thread, Ordering::AcqRel) != thread {
            let on = !wm::SetWindowsHookExW(wm::WH_GETMESSAGE, Some(message), std::ptr::null_mut(), thread).is_null();
            tracing::info!(on, "native input: the wheel scrolls the Achievements page");
        }
    }
}

unsafe extern "system" fn message(code: i32, removed: usize, at: isize) -> isize {
    // SAFETY: a WH_GETMESSAGE hook is given a message.
    unsafe {
        if code >= 0 && removed == wm::PM_REMOVE as usize {
            let message = &*(at as *const wm::MSG);
            if message.message == wm::WM_MOUSEWHEEL && message.hwnd as usize == PAGE.load(Ordering::Acquire) {
                wheel(i32::from((message.wParam >> 16) as u16 as i16));
            }
        }
        wm::CallNextHookEx(std::ptr::null_mut(), code, removed, at)
    }
}

/// The wheel turned while the page may be up: whether it was the page's.
pub(crate) fn wheel(delta: i32) -> bool {
    let page = PAGE.load(Ordering::Acquire) as HWND;
    // SAFETY: plain queries.
    let ours = unsafe {
        let mut pid = 0;
        wm::GetWindowThreadProcessId(wm::GetForegroundWindow(), &mut pid);
        !page.is_null() && wm::IsWindowVisible(page) != 0 && pid == GetCurrentProcessId()
    };
    if !ours {
        return false;
    }
    let (notches, rest) = notches(REST.load(Ordering::Relaxed), delta);
    REST.store(rest, Ordering::Relaxed);
    if notches != 0 {
        let _ = PRESSES.fetch_update(Ordering::AcqRel, Ordering::Acquire, |left| Some(add(left, notches)));
        // The keys go down and up on a thread of their own: none stays down when the menus' poll stops.
        if !PRESSING.swap(true, Ordering::AcqRel) {
            std::thread::spawn(press);
        }
    }
    true
}

/// Whole notches in `rest` and `delta`, and what is left over.
fn notches(rest: i32, delta: i32) -> (i32, i32) {
    // Turned the other way: what was left does not count.
    let all = if rest.signum() * delta.signum() < 0 { delta } else { rest + delta };
    (all / 120, all % 120)
}

/// The presses left after `notches` more: the other way at once, and never a long queue.
fn add(left: i32, notches: i32) -> i32 {
    if left.signum() * notches.signum() < 0 { notches } else { (left + notches).clamp(-MOST, MOST) }
}

fn press() {
    loop {
        let left = PRESSES.load(Ordering::Acquire);
        if left == 0 {
            PRESSING.store(false, Ordering::Release);
            // One more may have come in between.
            if PRESSES.load(Ordering::Acquire) == 0 || PRESSING.swap(true, Ordering::AcqRel) {
                return;
            }
            continue;
        }
        if PRESSES.compare_exchange(left, left - left.signum(), Ordering::AcqRel, Ordering::Acquire).is_err() {
            continue;
        }
        let key = if left > 0 { VK_UP } else { VK_DOWN };
        send(key, 0);
        std::thread::sleep(DOWN);
        send(key, KEYEVENTF_KEYUP);
        std::thread::sleep(UP);
    }
}

fn send(key: u16, flags: u32) {
    let scan = if key == VK_UP { 0x48 } else { 0x50 };
    let ki = KEYBDINPUT { wVk: key, wScan: scan, dwFlags: flags | KEYEVENTF_EXTENDEDKEY, time: 0, dwExtraInfo: 0 };
    let input = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } };
    // SAFETY: one input of the size told.
    unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) };
}

#[cfg(test)]
mod tests {
    use super::{add, notches};

    #[test]
    fn a_notch_is_a_press_and_a_turn_back_drops_the_rest() {
        assert_eq!(notches(0, -120), (-1, 0));
        assert_eq!(notches(60, 60), (1, 0));
        assert_eq!(notches(90, -120), (-1, 0));
        assert_eq!(notches(0, 30), (0, 30));
        assert_eq!(add(3, 1), 4);
        assert_eq!(add(12, 5), 12);
        assert_eq!(add(5, -1), -1);
    }
}
