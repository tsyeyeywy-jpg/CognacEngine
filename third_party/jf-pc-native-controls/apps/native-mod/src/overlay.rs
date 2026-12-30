//! The mod's menu, the trigger box, the speed bar and the gym's meter, over the game: the launcher draws its own panels into the
//! frame, which we cannot; ours go in see-through windows above the game's that take no
//! clicks and no focus. They show over a window or a borderless one (the launchers' full screen).

use std::ffi::c_void;
use std::time::Duration;

use larp_gpu::overlay::shown_low;
use larp_hle::standalone::{Picture, gas_bar, panel, trigger_box};
use windows_sys::Win32::Foundation::{POINT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, ClientToScreen, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, SelectObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, HWND_TOPMOST, IsWindowVisible, MSG, PM_REMOVE, PeekMessageW, RegisterClassExW, SW_HIDE,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

/// About one look per frame: the meter moves with the game.
const EVERY: Duration = Duration::from_millis(12);

pub fn start() {
    let started = std::thread::Builder::new().name("native input: overlay".into()).spawn(run);
    if let Err(e) = started {
        tracing::error!("no thread for the overlay: {e}");
    }
}

/// What a window is for.
#[derive(Clone, Copy)]
enum What {
    Menu,
    /// The trigger box (Shift + the menu's key). It takes no clicks either: the game's window hands it the
    /// ones over it (`larp_hle::standalone::window_message`).
    Box,
    /// The low place of `larp_gpu::overlay`.
    Meter,
    /// The speed bar while driving (`crate::native_throttle`).
    Gas,
    /// The menu's own pointer, with the phone alone (`crate::phone_only`).
    Pointer,
}

/// What is to be shown now: its number, where in the game's client area, and the picture if it
/// is not the one numbered `drawn`.
fn wanted(what: What, drawn: u64, at: (i32, i32), size: (i32, i32)) -> Option<(u64, (i32, i32), Option<Picture>)> {
    let (width, height) = (size.0 as u32, size.1 as u32);
    match what {
        What::Menu => panel(drawn, width, height).map(|s| (s.number, (s.left, s.top), s.picture)),
        What::Box => trigger_box(drawn, width, height).map(|s| (s.number, (s.left, s.top), s.picture)),
        What::Gas => gas_bar(drawn, width, height).map(|s| (s.number, (s.left, s.top), s.picture)),
        What::Pointer => crate::phone_only::pointer().map(|at| (1, at, (drawn != 1).then(|| pointer(size.1 as f32 / 1080.0)))),
        What::Meter => Some(match shown_low(drawn, width, height)? {
            Err(number) => (number, at, None),
            Ok(shown) => {
                let p = shown.painted;
                let pixels = p.pixels.iter().map(|&[r, g, b]| [b, g, r, 255]).collect();
                (shown.number, (p.left as i32, p.top as i32), Some(Picture { width: p.width, height: p.height, pixels }))
            }
        }),
    }
}

/// An arrow with its point at the top left, `k` times the size it has on a screen 1080 high.
fn pointer(k: f32) -> Picture {
    const SHAPE: [(f32, f32); 7] = [(0.0, 0.0), (0.0, 20.0), (4.6, 15.8), (7.8, 23.2), (11.2, 21.8), (8.0, 14.4), (14.2, 14.4)];
    const FINE: u32 = 4;
    let k = k.max(0.5) * 1.3;
    // In the shape, and how far from its edge.
    let place = |x: f32, y: f32| {
        let (mut inside, mut far) = (false, f32::MAX);
        for (i, &(ax, ay)) in SHAPE.iter().enumerate() {
            let (bx, by) = SHAPE[(i + 1) % SHAPE.len()];
            if (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax {
                inside = !inside;
            }
            let along = (((x - ax) * (bx - ax) + (y - ay) * (by - ay)) / ((bx - ax).powi(2) + (by - ay).powi(2))).clamp(0.0, 1.0);
            far = far.min((x - ax - along * (bx - ax)).hypot(y - ay - along * (by - ay)));
        }
        (inside, far)
    };
    let (width, height) = ((16.0 * k).ceil() as u32, (25.0 * k).ceil() as u32);
    let pixels = (0..width * height)
        .map(|i| {
            let (mut solid, mut white) = (0, 0);
            for n in 0..FINE * FINE {
                let at = |pixel: u32, part: u32| (pixel as f32 + (part as f32 + 0.5) / FINE as f32) / k;
                let (inside, far) = place(at(i % width, n % FINE), at(i / width, n / FINE));
                solid += u32::from(inside);
                white += u32::from(inside && far > 1.2);
            }
            let share = |n: u32| (n * 255 / (FINE * FINE)) as u8;
            [share(white), share(white), share(white), share(solid)]
        })
        .collect();
    Picture { width, height, pixels }
}

/// One window and what it shows.
struct Place {
    what: What,
    window: *mut c_void,
    /// The window it is right under while that one shows, or the topmost place ([`place_under`]).
    under: *mut c_void,
    drawn: u64,
    /// The game's client size it was drawn for, and where in it.
    size: (i32, i32),
    at: (i32, i32),
    visible: bool,
}

impl Place {
    fn hide(&mut self) {
        if std::mem::take(&mut self.visible) {
            // SAFETY: our window, on its thread.
            unsafe { ShowWindow(self.window, SW_HIDE) };
        }
    }

    fn follow(&mut self, game: *mut c_void, size: (i32, i32)) {
        if size != self.size {
            (self.size, self.drawn) = (size, 0);
        }
        let Some((number, at, picture)) = wanted(self.what, self.drawn, self.at, size) else {
            // The numbers do not go back, so what comes next is drawn.
            return self.hide();
        };
        if let Some(picture) = picture {
            if !draw(self.window, &picture) {
                return self.hide();
            }
            self.drawn = number;
        }
        self.at = at;
        let mut origin = POINT { x: self.at.0, y: self.at.1 };
        // SAFETY: the game's window and ours.
        unsafe {
            ClientToScreen(game, &mut origin);
            SetWindowPos(self.window, place_under(self.under), origin.x, origin.y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        self.visible = true;
    }
}

/// A hidden window is wherever it was left, which is behind a game that is topmost itself: under it nothing is seen.
fn place_under(window: *mut c_void) -> *mut c_void {
    // SAFETY: a plain query; the topmost place is no window.
    if window != HWND_TOPMOST && unsafe { IsWindowVisible(window) } == 0 { HWND_TOPMOST } else { window }
}

fn run() {
    let Some(mut places) = windows() else {
        tracing::error!("no overlay windows: {}", std::io::Error::last_os_error());
        return;
    };
    loop {
        // SAFETY: this thread's own messages.
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&message);
            }
        }
        let game = crate::window::in_front();
        for place in &mut places {
            match game {
                Some((window, size)) => place.follow(window, size),
                None => place.hide(),
            }
        }
        std::thread::sleep(EVERY);
    }
}

fn windows() -> Option<Vec<Place>> {
    // Real pixels on this thread whatever the launcher asked for, so that places and sizes agree.
    // SAFETY: a setting of this thread's.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let class: Vec<u16> = "NativeInputOverlay\0".encode_utf16().collect();
    // SAFETY: a class of our own and windows of it on this thread.
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let mut about: WNDCLASSEXW = std::mem::zeroed();
        about.cbSize = size_of::<WNDCLASSEXW>() as u32;
        about.lpfnWndProc = Some(DefWindowProcW);
        about.hInstance = instance;
        about.lpszClassName = class.as_ptr();
        RegisterClassExW(&about);
        let make = |what, under| {
            let window = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                std::ptr::null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            (!window.is_null()).then_some(Place { what, window, under, drawn: 0, size: (0, 0), at: (0, 0), visible: false })
        };
        if larp_hle::standalone::phone_only() {
            let pointer = make(What::Pointer, HWND_TOPMOST)?;
            let menu = make(What::Menu, pointer.window)?;
            return Some(vec![pointer, menu]);
        }
        let menu = make(What::Menu, HWND_TOPMOST)?;
        let trigger_box = make(What::Box, menu.window)?;
        let gas = make(What::Gas, menu.window)?;
        Some(vec![menu, trigger_box, gas, make(What::Meter, HWND_TOPMOST)?])
    }
}

/// Gives `window` the picture and its size.
fn draw(window: *mut c_void, picture: &Picture) -> bool {
    let size = SIZE { cx: picture.width as i32, cy: picture.height as i32 };
    // SAFETY: a bitmap of `size` with four bytes a pixel, written whole and freed here.
    unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        let mut about: BITMAPINFO = std::mem::zeroed();
        about.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.cx,
            // Top row first.
            biHeight: -size.cy,
            biPlanes: 1,
            biBitCount: 32,
            ..std::mem::zeroed()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(dc, &about, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if bitmap.is_null() || bits.is_null() {
            DeleteDC(dc);
            return false;
        }
        let pixels = std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), picture.pixels.len());
        pixels.copy_from_slice(&picture.pixels);
        let before = SelectObject(dc, bitmap);
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let from = POINT { x: 0, y: 0 };
        let done = UpdateLayeredWindow(window, std::ptr::null_mut(), std::ptr::null(), &size, dc, &from, 0, &blend, ULW_ALPHA);
        SelectObject(dc, before);
        DeleteObject(bitmap);
        DeleteDC(dc);
        done != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};

    /// Nothing is seen of it: a layered window never drawn shows nothing.
    #[test]
    fn it_is_over_a_topmost_game_with_the_menu_never_opened() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GW_HWNDNEXT, GetWindow, SWP_NOMOVE};
        let all = windows().unwrap();
        let find = |what: fn(&What) -> bool| all.iter().find(|p| what(&p.what)).unwrap();
        let (gas, trigger_box, game) = (find(|w| matches!(w, What::Gas)), find(|w| matches!(w, What::Box)), find(|w| matches!(w, What::Meter)));
        let to = |window, under| unsafe { SetWindowPos(window, under, 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE) };
        let over = |upper: *mut c_void, lower: *mut c_void| {
            let mut next = upper;
            // SAFETY: plain queries.
            while !next.is_null() && next != lower {
                next = unsafe { GetWindow(next, GW_HWNDNEXT) };
            }
            next == lower
        };
        for place in [gas, trigger_box] {
            to(game.window, HWND_TOPMOST);
            to(place.window, place.under);
            assert!(over(game.window, place.window), "right under the hidden menu it is behind");
            to(place.window, place_under(place.under));
            assert!(over(place.window, game.window));
        }
    }

    #[test]
    fn the_pointer_is_white_with_a_dark_edge() {
        for k in [0.1, 1.0, 2.0] {
            let p = pointer(k);
            assert_eq!(p.pixels.len(), (p.width * p.height) as usize);
            assert!(p.pixels.iter().all(|p| p[0] <= p[3]), "colours times alpha");
            assert!(p.pixels.contains(&[255; 4]) && p.pixels.iter().any(|p| p[0] == 0 && p[3] == 255) && p.pixels.contains(&[0; 4]));
        }
    }

    #[test]
    #[ignore = "shows a small picture on the desktop for a moment"]
    fn a_picture_is_on_the_screen_as_painted() {
        let (w, h) = (40u32, 20u32);
        let pixels = (0..w * h).map(|i| if i < w * h / 2 { [50, 100, 200, 255] } else { [240, 20, 10, 255] }).collect();
        let picture = Picture { width: w, height: h, pixels };
        let place = windows().unwrap().remove(0);
        assert!(draw(place.window, &picture));
        // SAFETY: our window and the screen.
        unsafe {
            SetWindowPos(place.window, HWND_TOPMOST, 60, 60, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            std::thread::sleep(Duration::from_millis(150));
            let screen = GetDC(std::ptr::null_mut());
            let (upper, lower) = (GetPixel(screen, 70, 63), GetPixel(screen, 70, 77));
            ReleaseDC(std::ptr::null_mut(), screen);
            assert_eq!((upper, lower), (0x0032_64C8, 0x00F0_140A));
        }
    }
}
