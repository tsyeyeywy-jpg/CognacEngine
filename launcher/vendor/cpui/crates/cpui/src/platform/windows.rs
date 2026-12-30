//! Windows features winit lacks: clipboard text and images, file dialogs, the system appearance,
//! the taskbar badge and showing a window the pointer goes through.

// Scope: this module and its children. Every `unsafe` block has a `// SAFETY:` comment.
#![allow(unsafe_code)] // Win32 clipboard, dialog, registry and taskbar APIs

pub(crate) mod appearance;
pub(crate) mod badge;
mod file_dialog;

pub(crate) use file_dialog::{raise as raise_file_dialog, show as show_file_dialog};

use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    LWA_ALPHA, MSG, SetLayeredWindowAttributes, WM_MOUSEHWHEEL, WM_MOUSEWHEEL,
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::clipboard::{ClipboardImage, dib_rgba, rgba_dib};

/// The flag of a mouse message that Control is held.
const MK_CONTROL: usize = 0x0008;

thread_local! {
    /// The last wheel message said Control was held.
    static WHEEL_CONTROL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Notes whether each wheel message says Control is held, before it is handled: a precision
/// touchpad pinches as Control with the wheel, which the key state may not report. Lets every
/// message through.
pub(crate) fn watch_wheel(msg: *const std::ffi::c_void) -> bool {
    // SAFETY: winit passes the message it is about to handle, valid during the call.
    let msg = unsafe { &*msg.cast::<MSG>() };
    if matches!(msg.message, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
        WHEEL_CONTROL.set(msg.wParam & MK_CONTROL != 0);
    }
    false
}

/// Whether the last wheel message said Control was held.
pub(crate) fn wheel_control() -> bool {
    WHEEL_CONTROL.get()
}

/// Keeps showing what `window` draws once it is a layered window, as winit makes one the
/// pointer goes through: the system shows such a window only after it is told how. Not for a
/// window that keeps alpha, which is shown from its own bitmap.
pub(crate) fn show_layered(window: &winit::window::Window) {
    let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) else {
        return;
    };
    // SAFETY: the handle is the live window's; full opacity for the whole window has no key.
    unsafe { SetLayeredWindowAttributes(handle.hwnd.get() as _, 0, 255, LWA_ALPHA) };
}

/// NUL-terminated UTF-16 text.
const CF_UNICODETEXT: u32 = 13;
/// A device-independent bitmap.
const CF_DIB: u32 = 8;
/// A device-independent bitmap whose header keeps alpha.
const CF_DIBV5: u32 = 17;

/// Clipboard managers and others hold the clipboard briefly, so retry.
const OPEN_ATTEMPTS: u32 = 5;
const OPEN_RETRY: std::time::Duration = std::time::Duration::from_millis(5);

/// Runs `f` with the clipboard open; `None` if it stays busy.
fn with_clipboard<R>(f: impl FnOnce() -> Option<R>) -> Option<R> {
    for attempt in 0..OPEN_ATTEMPTS {
        // SAFETY: opened without an owner window and, once open, closed whatever `f` returns.
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                let result = f();
                CloseClipboard();
                return result;
            }
        }
        if attempt + 1 < OPEN_ATTEMPTS {
            std::thread::sleep(OPEN_RETRY);
        }
    }
    None
}

pub(crate) fn text() -> Option<String> {
    with_clipboard(|| {
        // SAFETY: the clipboard is open; the valid handle is locked, read as UTF-16 up to a NUL
        // within `GlobalSize` (other programs may omit the NUL), then unlocked.
        unsafe {
            let handle = GetClipboardData(CF_UNICODETEXT);
            if handle.is_null() {
                return None;
            }
            let units = GlobalSize(handle) / 2;
            let data = GlobalLock(handle).cast::<u16>();
            if data.is_null() {
                return None;
            }
            let all = std::slice::from_raw_parts(data, units);
            let len = all.iter().position(|&c| c == 0).unwrap_or(units);
            let text = String::from_utf16_lossy(&all[..len]);
            GlobalUnlock(handle);
            Some(text)
        }
    })
}

pub(crate) fn set_text(text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let bytes: Vec<u8> = wide.iter().flat_map(|unit| unit.to_ne_bytes()).collect();
    with_clipboard(|| {
        // SAFETY: the clipboard is open.
        unsafe { EmptyClipboard() };
        put(CF_UNICODETEXT, &bytes);
        Some(())
    });
}

/// Copies an image: as the PNG that browsers and other programs read first, and as a bitmap with
/// alpha, which the system turns into the other bitmap forms for programs that read only those.
pub(crate) fn set_image(image: &ClipboardImage) {
    let name: Vec<u16> = "PNG".encode_utf16().chain([0]).collect();
    // SAFETY: a NUL-terminated name, copied by the call; registering a known name returns its id.
    let png = unsafe { RegisterClipboardFormatW(name.as_ptr()) };
    let dib = crate::ui::png_rgba(image.png()).ok().map(|(w, h, rgba)| rgba_dib(w, h, &rgba));
    with_clipboard(|| {
        // SAFETY: the clipboard is open.
        unsafe { EmptyClipboard() };
        if png != 0 {
            put(png, image.png());
        }
        if let Some(dib) = &dib {
            put(CF_DIBV5, dib);
        }
        Some(())
    });
}

/// Puts `bytes` on the open clipboard in `format`, in movable global memory, which the system
/// owns once it takes it.
fn put(format: u32, bytes: &[u8]) {
    // SAFETY: the clipboard is open; the memory is written within its size, and freed here if the
    // system does not take it.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if memory.is_null() {
            return;
        }
        let data = GlobalLock(memory).cast::<u8>();
        if data.is_null() {
            GlobalFree(memory);
            return;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
        GlobalUnlock(memory);
        if SetClipboardData(format, memory).is_null() {
            GlobalFree(memory);
        }
    }
}

/// The clipboard's image: the PNG that browsers and other programs add, else the bitmap the
/// system makes of any image, encoded once the clipboard is closed again.
pub(crate) fn image() -> Option<ClipboardImage> {
    let name: Vec<u16> = "PNG".encode_utf16().chain([0]).collect();
    // SAFETY: a NUL-terminated name, copied by the call; registering a known name returns its id.
    let png = unsafe { RegisterClipboardFormatW(name.as_ptr()) };
    enum Read {
        Png(ClipboardImage),
        Pixels(u32, u32, Vec<u8>),
    }
    let read = with_clipboard(|| {
        let file = (png != 0).then(|| data(png)).flatten();
        if let Some(image) = file.and_then(ClipboardImage::from_png) {
            return Some(Read::Png(image));
        }
        // The system makes each of these from the other; the first keeps alpha.
        let pixels = [CF_DIBV5, CF_DIB].into_iter().find_map(|format| dib_rgba(&data(format)?));
        pixels.map(|(width, height, rgba)| Read::Pixels(width, height, rgba))
    })?;
    match read {
        Read::Png(image) => Some(image),
        Read::Pixels(width, height, rgba) => ClipboardImage::from_rgba(width, height, rgba),
    }
}

/// Copies the clipboard's data in `format`, which must be in global memory; `None` if absent.
fn data(format: u32) -> Option<Vec<u8>> {
    // SAFETY: the clipboard is open; the valid handle is locked, read within `GlobalSize` and
    // unlocked.
    unsafe {
        let handle = GetClipboardData(format);
        if handle.is_null() {
            return None;
        }
        let size = GlobalSize(handle);
        let bytes = GlobalLock(handle).cast::<u8>();
        if bytes.is_null() {
            return None;
        }
        let copy = std::slice::from_raw_parts(bytes, size).to_vec();
        GlobalUnlock(handle);
        Some(copy)
    }
}
