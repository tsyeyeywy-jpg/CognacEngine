//! The mouse on the title's menus and map, ported from Darner's
//! `gameinput.rs` (v2026.12.04.01): the system cursor shows and points.
//!
//! On a menu the item under the cursor is selected (`mouselook`'s screen
//! hook), left click is A, right click B, the wheel the d-pad's up and
//! down, the side buttons the shoulders. On the map the cursor is the map's
//! own: dragging with the left (or middle) button pans it 1:1, the wheel
//! zooms about the cursor, a left click (no drag) is A (a waypoint), right
//! click B, a middle click X. Dragging with the right button turns the map
//! left and right and tilts it up and down, as a controller's right stick.
//!
//! The window's thread feeds it (`window_message`), the poll takes the pad
//! it makes (`pad`), the title's map and menu threads take the cursor, drag
//! and zoom (`mouselook`).

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use larp_core::pad::PadControl;

use super::{
    A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER, RIGHT_STICK, UP, VIEW, X, Y,
};

/// What the mouse is for now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UiMode {
    /// The world (or F10, or no hooks): not the menus'.
    #[default]
    None,
    Menu,
    Map,
}

/// Between presses to close the lists open on the map, and the most for one click.
const BACK_GAP: Duration = Duration::from_millis(120);
/// The longest a list just closed is given to make way for the one before it.
const BACK_WAIT: Duration = Duration::from_millis(900);
const MAX_BACKS: u32 = 4;

/// The longest a press on the map waits for the menus' frame to look at its place.
const PRESS_WAIT: Duration = Duration::from_millis(100);

/// The longest a click on a menu waits for the hover to get to its row.
const CLICK_WAIT: Duration = Duration::from_millis(1500);

/// Drag past this (squared pixels) before the map pans.
const DRAG_THRESHOLD_SQ: i32 = 16;
// WM_MOUSEMOVE carries the button state at the time of the move.
const MK_LBUTTON: usize = 0x0001;
const MK_RBUTTON: usize = 0x0002;
const MK_MBUTTON: usize = 0x0010;
/// Client-pixel motion squared required on the open map before mouse takes over the map cursor
/// (ignores stationary/synthetic `WM_MOUSEMOVE` messages when a gamepad user opens the map).
const MAP_CURSOR_ACTIVATE_SQ: i32 = 4;
/// How long a click's button is pressed.
const PULSE: Duration = Duration::from_millis(80);
/// Between the bumper presses of a click on a tab: each switches the page.
const TAB_GAP: Duration = Duration::from_millis(250);
/// After this long without a press the stand-in pad is woken before a click.
const PAD_QUIET: Duration = Duration::from_secs(2);
/// How long the wake bit is held before the click's A.
const PAD_WAKE: Duration = Duration::from_millis(100);
/// A button bit the title has no button for.
const WAKE: u32 = 0x4000;
/// A wheel notch on a menu: pressed this long, then let go this long.
const WHEEL_PULSE: Duration = Duration::from_millis(70);
const WHEEL_GAP: Duration = Duration::from_millis(40);

/// One drag step since the map last took one: where the cursor was and is
/// (normalized to the client area), and by how many pixels it moved.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DragStep {
    pub prev_norm: [f32; 2],
    pub cur_norm: [f32; 2],
    pub dx_px: i32,
    pub dy_px: i32,
}

/// The right button's drag on the map: the degrees to turn since they were last taken, and
/// the tilt while it is held (-1, 0 or 1; down positive, as this title's stick).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turn {
    pub degrees: f32,
    pub tilt: f32,
}

/// A drag as long as the picture is high turns the map this far.
const TURN_DEGREES: f32 = 200.0;
/// The part of the picture's height the drag goes up or down before the map tilts: well past
/// what a sideways drag strays.
const TILT_AFTER: f32 = 0.08;

static TURN: Mutex<Turn> = Mutex::new(Turn { degrees: 0.0, tilt: 0.0 });

/// The turn since it was last taken; the tilt stays until the button is let go.
pub fn take_turn() -> Turn {
    let mut turn = lock(&TURN);
    Turn { degrees: std::mem::take(&mut turn.degrees), tilt: turn.tilt }
}

/// A drag of `dx` pixels, now `down` pixels below where it began, on a picture `height` high.
fn turned(was: Turn, dx: i32, down: i32, height: i32) -> Turn {
    let height = height.max(1) as f32;
    let down = down as f32 / height;
    Turn {
        // As the stick: to the right the heading goes down.
        degrees: was.degrees - dx as f32 / height * TURN_DEGREES,
        tilt: if down.abs() >= TILT_AFTER { down.signum() } else { 0.0 },
    }
}

static CURSOR_X: AtomicU32 = AtomicU32::new(0x3f00_0000);
static CURSOR_Y: AtomicU32 = AtomicU32::new(0x3f00_0000);
static HOVER_SEQ: AtomicU64 = AtomicU64::new(0);
static HOVER_TAKEN: AtomicU64 = AtomicU64::new(0);
static MAP_CURSOR_ACTIVE: AtomicBool = AtomicBool::new(false);
static ZOOM_WHEEL: AtomicI32 = AtomicI32::new(0);
static DRAG: Mutex<Option<DragStep>> = Mutex::new(None);

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The cursor, as a part of the title's picture in the window (0..1 each way).
pub fn cursor_norm() -> [f32; 2] {
    [f32::from_bits(CURSOR_X.load(Ordering::Relaxed)), f32::from_bits(CURSOR_Y.load(Ordering::Relaxed))]
}

/// The cursor, if it moved since a menu last took it.
pub fn take_hover_if_moved() -> Option<[f32; 2]> {
    let seq = HOVER_SEQ.load(Ordering::Acquire);
    (HOVER_TAKEN.swap(seq, Ordering::AcqRel) != seq).then(cursor_norm)
}

/// The cursor moved since a menu last took it.
pub fn hover_pending() -> bool {
    HOVER_TAKEN.load(Ordering::Acquire) != HOVER_SEQ.load(Ordering::Acquire)
}

/// The map's cursor follows the mouse (it moved, clicked or scrolled on the map).
pub fn map_cursor_active() -> bool {
    MAP_CURSOR_ACTIVE.load(Ordering::Relaxed)
}

pub fn set_map_cursor_active(on: bool) {
    MAP_CURSOR_ACTIVE.store(on, Ordering::Relaxed);
}

/// The wheel's delta on the map since it was last taken (positive: in).
pub fn take_zoom_wheel() -> i32 {
    ZOOM_WHEEL.swap(0, Ordering::AcqRel)
}

/// The drag since it was last taken.
pub fn take_drag() -> Option<DragStep> {
    lock(&DRAG).take()
}

fn clear_map_inputs() {
    ZOOM_WHEEL.store(0, Ordering::Relaxed);
    *lock(&DRAG) = None;
    *lock(&TURN) = Turn::default();
}

/// Discard any gesture interrupted by focus loss or the F10 overlay.
pub(super) fn cancel() {
    lock(&UI).sync(UiMode::None);
}

/// Real host gamepad input arrived: yield the map cursor back to the controller
/// immediately so a resting Windows cursor never blocks gamepad map navigation.
pub(crate) fn on_pad_activity() {
    let was_cursor = MAP_CURSOR_ACTIVE.swap(false, Ordering::Relaxed);
    let had_wheel = ZOOM_WHEEL.swap(0, Ordering::Relaxed) != 0;
    if !was_cursor && !had_wheel {
        return;
    }
    let mut ui = lock(&UI);
    let mode = ui.mode;
    *ui = Ui { mode, ..Default::default() };
    *lock(&DRAG) = None;
    *lock(&TURN) = Turn::default();
}

#[derive(Clone, Copy, Debug, Default)]
struct Held {
    down: bool,
    origin: (i32, i32),
    last: (i32, i32),
    origin_norm: [f32; 2],
    last_norm: [f32; 2],
    dragged: bool,
}

impl Held {
    fn release(&mut self) -> bool {
        let was = std::mem::take(self);
        was.down && !was.dragged
    }

    fn press(&mut self, at: (i32, i32), norm: [f32; 2]) {
        *self = Held { down: true, origin: at, last: at, origin_norm: norm, last_norm: norm, dragged: false };
    }

    /// The pixels moved and the step's start, `None` short of a drag.
    fn moved(&mut self, at: (i32, i32), norm: [f32; 2]) -> Option<((i32, i32), [f32; 2])> {
        if !self.down {
            return None;
        }
        let from = if self.dragged {
            (self.last, self.last_norm)
        } else {
            let (dx, dy) = (at.0 - self.origin.0, at.1 - self.origin.1);
            if dx * dx + dy * dy < DRAG_THRESHOLD_SQ {
                return None;
            }
            self.dragged = true;
            (self.origin, self.origin_norm)
        };
        self.last = at;
        self.last_norm = norm;
        Some(((at.0 - from.0.0, at.1 - from.0.1), from.1))
    }
}

#[derive(Debug, Default)]
struct Ui {
    mode: UiMode,
    last_xy: Option<(i32, i32)>,
    lmb: Held,
    mmb: Held,
    rmb: bool,
    /// The right button on the map: a click is back, a drag turns the map.
    map_rmb: Held,
    xb1: bool,
    xb2: bool,
    pulses: Vec<(u32, Instant)>,
    wheel_steps: i32,
    wheel_rest: i32,
    /// The wheel's press: up or down, and since when; then a gap until.
    wheel_now: Option<(bool, Instant)>,
    wheel_free_at: Option<Instant>,
    /// A menu click, sent once the hover has put the focus on the row under
    /// the cursor (and its d-pad steps, if any, are done).
    a_after_steps: bool,
    /// Since when that click waits for the hover alone.
    click_waits: Option<Instant>,
    /// Bumper presses still to send for a click on a tab (positive: RB).
    tab_steps: i32,
    tab_now: Option<(bool, Instant)>,
    /// The page of the pause menu a click on its tab goes to.
    page: Option<PageWay>,
    /// A map press to check against the map's tab bar on the pad poll.
    map_press_check: Option<Instant>,
    /// The left button went up before that check: a map click, if the press
    /// turns out to be on the map.
    map_release_waits: bool,
    /// A press on a row of the map's lists, until the row has the focus.
    map_row_click: bool,
    /// Where that click was.
    map_row_at: [f32; 2],
    /// The presses to close the open list so far for that click, the last, and the
    /// lists that showed at that one.
    map_backs: Option<(u32, Instant, u64)>,
    /// The button of the prompt clicked, until it is pressed; and the one
    /// held down with the mouse since.
    prompt_click: Option<u32>,
    prompt_held: Option<u32>,
    /// The slider the mouse took hold of.
    slider: Option<SliderWay>,
    /// When the stand-in pad last sent a button, and since when it is being
    /// woken before a click.
    pad_sent_at: Option<Instant>,
    waking_since: Option<Instant>,
}

/// A slider on its way to the value under the mouse, a press of left or right for each step:
/// the next goes out once the title has taken the last.
#[derive(Clone, Copy, Debug, Default)]
struct SliderWay {
    /// The value to go to: the cursor's while the button is held, then the last.
    want: f32,
    held: bool,
    /// The last press, the value before it.
    sent: Option<(Instant, f32)>,
    free_at: Option<Instant>,
    /// One step, once seen, and the presses in a row that changed nothing.
    step: f32,
    deaf: u32,
}

/// A press that changed nothing for this long is over.
const SLIDER_WAIT: Duration = Duration::from_millis(300);
/// The button is up this long between two steps, for the title to see it.
const SLIDER_GAP: Duration = Duration::from_millis(40);

impl SliderWay {
    /// The press to make now: -1 left, 1 right, 0 none. `None` once done.
    fn next(&mut self, value: f32, range: f32, now: Instant) -> Option<i32> {
        if let Some((at, from)) = self.sent {
            if value != from {
                (self.step, self.deaf) = ((value - from).abs(), 0);
            } else if now.duration_since(at) < SLIDER_WAIT {
                return Some(0);
            } else {
                self.deaf += 1;
            }
            self.sent = None;
            self.free_at = Some(now + SLIDER_GAP);
        }
        if self.deaf >= 3 {
            return None;
        }
        if self.free_at.is_some_and(|t| now < t) {
            return Some(0);
        }
        let way = self.want - value;
        if way.abs() <= (self.step * 0.5).max(range * 0.005) {
            return self.held.then_some(0);
        }
        self.sent = Some((now, value));
        Some(if way < 0.0 { -1 } else { 1 })
    }
}

/// The way to a page of the pause menu. One press goes to it; the others are for
/// the title, which counts them (the room of the two characters is empty if some are missing).
#[derive(Clone, Copy, Debug)]
struct PageWay {
    /// On (`true`) or back, and the presses it takes.
    next: bool,
    presses: u32,
    sent: u32,
    /// Times the press now waited for was sent again.
    again: u32,
    last: Option<Instant>,
}

/// A press not taken this long after it was sent goes out again.
const PAGE_WAIT: Duration = Duration::from_millis(600);
/// From one press to the next: the button comes up in between.
const PAGE_GAP: Duration = Duration::from_millis(140);

impl PageWay {
    fn new(way: i32) -> Self {
        PageWay { next: way > 0, presses: way.unsigned_abs(), sent: 0, again: 0, last: None }
    }

    /// Whether to press now; `taken`: how many presses the title has seen. `Err` once done, or given up.
    fn next(&mut self, taken: u32, now: Instant) -> Result<bool, ()> {
        let since = self.last.map(|l| now.duration_since(l));
        if self.sent > taken {
            if since.is_some_and(|s| s < PAGE_WAIT) {
                return Ok(false);
            }
            if self.again == 2 {
                return Err(());
            }
            self.again += 1;
        } else {
            if since.is_some_and(|s| s < PAGE_GAP) {
                return Ok(false);
            }
            if self.sent >= self.presses {
                return Err(());
            }
            self.sent += 1;
            self.again = 0;
        }
        self.last = Some(now);
        Ok(true)
    }
}

static UI: Mutex<Ui> = Mutex::new(Ui {
    mode: UiMode::None,
    last_xy: None,
    lmb: Held { down: false, origin: (0, 0), last: (0, 0), origin_norm: [0.5; 2], last_norm: [0.5; 2], dragged: false },
    mmb: Held { down: false, origin: (0, 0), last: (0, 0), origin_norm: [0.5; 2], last_norm: [0.5; 2], dragged: false },
    rmb: false,
    map_rmb: Held { down: false, origin: (0, 0), last: (0, 0), origin_norm: [0.5; 2], last_norm: [0.5; 2], dragged: false },
    xb1: false,
    xb2: false,
    pulses: Vec::new(),
    wheel_steps: 0,
    wheel_rest: 0,
    wheel_now: None,
    wheel_free_at: None,
    a_after_steps: false,
    click_waits: None,
    tab_steps: 0,
    tab_now: None,
    page: None,
    map_press_check: None,
    map_release_waits: false,
    map_row_click: false,
    map_row_at: [0.5; 2],
    map_backs: None,
    prompt_click: None,
    prompt_held: None,
    slider: None,
    pad_sent_at: None,
    waking_since: None,
});

/// Move a menu's focus by `steps` d-pad presses (positive: up), replacing
/// any not yet sent. The hover uses it to reach the row under the cursor.
pub fn set_menu_steps(steps: i32) {
    lock(&UI).wheel_steps = steps.clamp(-16, 16);
}

/// No d-pad steps are queued or being pressed.
pub fn menu_steps_idle() -> bool {
    let ui = lock(&UI);
    ui.wheel_steps == 0 && ui.wheel_now.is_none()
}

impl Ui {
    fn poll_buttons(&mut self, buttons_held: u32) {
        let held = |vk: u32| buttons_held & (1 << vk) != 0;
        // A map click is emitted on button-up. The physical poll can see
        // a release before the window receives that message (#218,
        // @hodenbaer in #1201). Use the message order for map gestures.
        if self.mode != UiMode::Map && !held(1) {
            self.lmb = Held::default();
        }
        if !held(1) {
            self.prompt_held = None;
        }
        if !held(2) {
            self.rmb = false;
        }
        if !held(5) {
            self.xb1 = false;
        }
        if !held(6) {
            self.xb2 = false;
        }
    }

    fn map_move_buttons(&mut self, wparam: usize) {
        // If a release was lost outside the client area, the next move
        // must not drag the map or finish the old click.
        if wparam & MK_LBUTTON == 0 {
            self.lmb = Held::default();
        }
        if wparam & MK_MBUTTON == 0 {
            self.mmb = Held::default();
        }
        if wparam & MK_RBUTTON == 0 {
            self.map_rmb = Held::default();
            *lock(&TURN) = Turn::default();
        }
    }

    fn note_move_xy(&mut self, x: i32, y: i32) -> bool {
        match self.last_xy {
            None => {
                self.last_xy = Some((x, y));
                false
            }
            Some((lx, ly)) => {
                let (dx, dy) = (x - lx, y - ly);
                if dx * dx + dy * dy >= MAP_CURSOR_ACTIVATE_SQ {
                    self.last_xy = Some((x, y));
                    true
                } else {
                    false
                }
            }
        }
    }

    fn pulse(&mut self, button: u32) {
        self.pulses.retain(|(b, _)| *b != button);
        self.pulses.push((button, Instant::now()));
    }

    /// Follows the mode: a new mode starts clean (a button held across
    /// the change is never a click in it).
    fn sync(&mut self, mode: UiMode) {
        if self.mode != mode {
            // Tab presses go on across the switch between the map and the
            // pause menu's other tabs that they cause.
            let keep = self.mode != UiMode::None && mode != UiMode::None;
            let (tab_steps, tab_now, page) = if keep { (self.tab_steps, self.tab_now, self.page) } else { (0, None, None) };
            *self = Ui { mode, tab_steps, tab_now, page, ..Default::default() };
            clear_map_inputs();
            if mode != UiMode::Map {
                set_map_cursor_active(false);
            }
        }
    }
}

/// A list closed `since` ago is still on its way out: another press now would
/// close one more than it takes. `was` and `shown` are the lists at the press and now.
fn closing(since: Duration, was: u64, shown: u64) -> bool {
    since < BACK_GAP || since < BACK_WAIT && (shown == was || shown == 0)
}

fn client(hwnd: *mut std::ffi::c_void) -> Option<(i32, i32)> {
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: a plain query on a window of this process.
    (unsafe { wm::GetClientRect(hwnd, &mut rect) } != 0 && rect.right > 0 && rect.bottom > 0)
        .then_some((rect.right, rect.bottom))
}

/// Whether the Windows pointer is where the map's own cursor ring follows it and stands for it, so that only the
/// ring shows: all of the map, on a wide picture too, but not the bar of the tabs, which covers the ring.
pub(super) fn pointer_on_map(hwnd: *mut std::ffi::c_void) -> bool {
    let Some(size) = client(hwnd) else { return false };
    let mut at = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    // SAFETY: plain queries on a live window of this process.
    if unsafe { wm::GetCursorPos(&mut at) == 0 || windows_sys::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut at) == 0 } {
        return false;
    }
    // Beside the picture the arrow shows: the ring stays at its edge.
    let picture = picture(size);
    let inside = on_picture(at.x, at.y, picture);
    // The lists at the left take the arrow too: the ring is not under the mouse there.
    let [x, y] = norm_at(at.x, at.y, picture);
    inside && !crate::mouselook::on_tab_bar(y) && !crate::mouselook::over_map_list([x, y])
}

/// The shape (width by height) of the title's picture, as its own screen has it; 0 while not known.
static PICTURE: AtomicU32 = AtomicU32::new(0);

/// The title's screen is `w` by `h`: what its interface is laid out on, so the shape of its picture.
pub fn note_picture(w: f32, h: f32) {
    // Its interface is 2160 high on any screen; anything smaller is a part of one.
    if h >= 1000.0 && w >= h && w.is_finite() {
        PICTURE.store((w / h).to_bits(), Ordering::Relaxed);
    }
}

/// The launcher was told to fill the window whatever its shape.
fn stretched() -> bool {
    static STRETCHED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *STRETCHED.get_or_init(|| {
        ["LARP_STRETCH", "DARNER_STRETCH"].iter().any(|name| std::env::var(name).is_ok_and(|v| matches!(v.trim(), "1" | "on")))
    })
}

/// Where the picture lies in a window of `size` pixels (left, top, width, height): as large as fits and in the
/// middle, as every launcher shows it, with black beside it when the window has another shape. All of the window
/// when they are the same but for 1 % (the launchers fill it then), and while the picture's shape is not known.
fn picture_in(size: (i32, i32), shape: f32) -> [f32; 4] {
    let (w, h) = (size.0 as f32, size.1 as f32);
    if shape <= 0.0 || (w / h / shape - 1.0).abs() < 0.01 {
        return [0.0, 0.0, w, h];
    }
    let (pw, ph) = if w / h > shape { (h * shape, h) } else { (w, w / shape) };
    [(w - pw) / 2.0, (h - ph) / 2.0, pw, ph]
}

fn picture(size: (i32, i32)) -> [f32; 4] {
    picture_in(size, if stretched() { 0.0 } else { f32::from_bits(PICTURE.load(Ordering::Relaxed)) })
}

fn on_picture(x: i32, y: i32, [left, top, w, h]: [f32; 4]) -> bool {
    (left..left + w).contains(&(x as f32)) && (top..top + h).contains(&(y as f32))
}

/// A point of the window as a part of the picture; its edge for one beside it.
fn norm_at(x: i32, y: i32, [left, top, w, h]: [f32; 4]) -> [f32; 2] {
    [((x as f32 - left) / w).clamp(0.0, 1.0), ((y as f32 - top) / h).clamp(0.0, 1.0)]
}

/// The messages the menus do not take while the title is held for its
/// pipelines (`larp_gpu::pipeline::holding_input`): a press or a wheel turn
/// then would queue a pulse, or leave a button held, that presses the title's
/// buttons once the hold ends. A button pressed then is not held after it;
/// its release is still taken.
fn ignored_while_held(message: u32) -> bool {
    matches!(
        message,
        wm::WM_LBUTTONDOWN | wm::WM_RBUTTONDOWN | wm::WM_MBUTTONDOWN | wm::WM_XBUTTONDOWN | wm::WM_MOUSEWHEEL
    )
}

/// The pad button a prompt with these controls asks for.
fn prompt_button(controls: &[PadControl]) -> Option<u32> {
    let [control] = *controls else { return None };
    Some(match control {
        PadControl::Menu => MENU,
        PadControl::View => VIEW,
        PadControl::A => A,
        PadControl::B => B,
        PadControl::X => X,
        PadControl::Y => Y,
        PadControl::Up => UP,
        PadControl::Down => DOWN,
        PadControl::Left => LEFT,
        PadControl::Right => RIGHT,
        PadControl::LeftShoulder => LEFT_SHOULDER,
        PadControl::RightShoulder => RIGHT_SHOULDER,
        PadControl::LeftStick => LEFT_STICK,
        PadControl::RightStick => RIGHT_STICK,
        _ => return None,
    })
}

/// A window message while the mouse is the menus' (`mode` not `None`):
/// the cursor's position, clicks, drags and the wheel. Returns whether it
/// was taken (the bindings do not see it).
pub(super) fn window_message(mode: UiMode, hwnd: *mut std::ffi::c_void, message: u32, wparam: usize, lparam: isize) -> bool {
    let mut ui = lock(&UI);
    ui.sync(mode);
    if mode == UiMode::None {
        return false;
    }
    if larp_gpu::pipeline::holding_input() && ignored_while_held(message) {
        return true;
    }
    let at = ((lparam & 0xffff) as u16 as i16 as i32, ((lparam >> 16) & 0xffff) as u16 as i16 as i32);
    let size = client(hwnd);
    let norm = size.map_or_else(cursor_norm, |s| norm_at(at.0, at.1, picture(s)));
    // A press on the black beside the picture is on nothing of the title's.
    if matches!(message, wm::WM_LBUTTONDOWN | wm::WM_RBUTTONDOWN | wm::WM_MBUTTONDOWN)
        && size.is_some_and(|s| !on_picture(at.0, at.1, picture(s)))
    {
        return true;
    }
    let place = |norm: [f32; 2]| {
        let moved = cursor_norm() != norm;
        CURSOR_X.store(norm[0].to_bits(), Ordering::Relaxed);
        CURSOR_Y.store(norm[1].to_bits(), Ordering::Relaxed);
        if moved {
            HOVER_SEQ.fetch_add(1, Ordering::AcqRel);
        }
    };
    let map = mode == UiMode::Map;
    match message {
        wm::WM_MOUSEMOVE => {
            if map {
                ui.map_move_buttons(wparam);
                let already_active = map_cursor_active();
                let moved_enough = ui.note_move_xy(at.0, at.1);
                if !already_active && !moved_enough && !ui.lmb.down && !ui.mmb.down && !ui.map_rmb.down {
                    return false;
                }
                if size.is_some() {
                    place(norm);
                }
                set_map_cursor_active(true);
                let step = ui.lmb.moved(at, norm).or_else(|| ui.mmb.moved(at, norm));
                if let Some(((dx, dy), prev)) = step {
                    let mut drag = lock(&DRAG);
                    match drag.as_mut() {
                        Some(s) => {
                            s.cur_norm = norm;
                            s.dx_px = s.dx_px.saturating_add(dx);
                            s.dy_px = s.dy_px.saturating_add(dy);
                        }
                        None => *drag = Some(DragStep { prev_norm: prev, cur_norm: norm, dx_px: dx, dy_px: dy }),
                    }
                }
                if let Some(((dx, _), _)) = ui.map_rmb.moved(at, norm)
                    && let Some((_, height)) = size
                {
                    let mut turn = lock(&TURN);
                    *turn = turned(*turn, dx, at.1 - ui.map_rmb.origin.1, height);
                }
            } else if size.is_some() {
                place(norm);
            }
        }
        wm::WM_LBUTTONDOWN => {
            place(norm);
            if let Some(controls) = crate::mouselook::prompt_at(norm) {
                // On a prompt (Select, Back...): its button, and nothing
                // for one of a stick or of two buttons.
                ui.lmb = Held::default();
                ui.prompt_click = prompt_button(controls);
                return true;
            }
            ui.lmb.press(at, norm);
            if map {
                ui.last_xy = Some(at);
                set_map_cursor_active(true);
                ui.map_press_check = Some(Instant::now());
            } else {
                // Sent from the pad poll, once the hover has moved the focus
                // to the row under the cursor; the hover looks again even if
                // the cursor hasn't moved (the keys may have moved the focus).
                HOVER_SEQ.fetch_add(1, Ordering::AcqRel);
                ui.a_after_steps = true;
                ui.click_waits = None;
            }
        }
        wm::WM_LBUTTONUP => {
            if ui.lmb.release() && map {
                if ui.map_press_check.is_some() {
                    ui.map_release_waits = true;
                } else {
                    ui.pulse(A);
                }
            }
        }
        wm::WM_MBUTTONDOWN if map => {
            place(norm);
            ui.last_xy = Some(at);
            set_map_cursor_active(true);
            ui.mmb.press(at, norm);
        }
        wm::WM_MBUTTONUP if map => {
            if ui.mmb.release() {
                ui.pulse(X);
            }
        }
        wm::WM_MBUTTONDOWN | wm::WM_MBUTTONUP => {}
        wm::WM_RBUTTONDOWN => {
            if map {
                // Back goes out once the button is up again without a drag.
                place(norm);
                ui.last_xy = Some(at);
                set_map_cursor_active(true);
                ui.map_rmb.press(at, norm);
            } else {
                ui.rmb = true;
                ui.pulse(B);
            }
        }
        wm::WM_RBUTTONUP => {
            ui.rmb = false;
            if ui.map_rmb.release() && map {
                ui.pulse(B);
            }
            lock(&TURN).tilt = 0.0;
        }
        wm::WM_XBUTTONDOWN | wm::WM_XBUTTONUP => {
            let down = message == wm::WM_XBUTTONDOWN;
            let (held, button) =
                if (wparam >> 16) & 0xffff == 2 { (&mut ui.xb2, RIGHT_SHOULDER) } else { (&mut ui.xb1, LEFT_SHOULDER) };
            *held = down;
            if down {
                ui.pulse(button);
            }
        }
        wm::WM_MOUSEWHEEL => {
            let delta = i32::from((wparam >> 16) as u16 as i16);
            if crate::mod_page::wheel(delta) {
                return true;
            }
            let on_list = map && crate::mouselook::over_map_panel(cursor_norm());
            if map && !on_list && crate::mouselook::map_zoom_hooked() {
                set_map_cursor_active(true);
                ZOOM_WHEEL.fetch_add(delta, Ordering::Relaxed);
            } else {
                ui.wheel_rest += delta;
                let notches = ui.wheel_rest / 120;
                ui.wheel_rest %= 120;
                if map {
                    tracing::debug!(on_list, "menu mouse: the wheel is for the list on the map");
                }
                if (!map || on_list) && crate::mouselook::frame_hover_live() {
                    // The menus' frame moves the focus row by row at once.
                    crate::mouselook::add_menu_wheel(notches);
                } else {
                    ui.wheel_steps = (ui.wheel_steps + notches).clamp(-16, 16);
                }
            }
        }
        _ => return false,
    }
    true
}

/// A click on one of the pause menu's four tabs, `None` elsewhere: the way there, none for the
/// tab that is open or while the last click's presses still go out.
fn page_click(ui: &Ui) -> Option<Option<PageWay>> {
    crate::mouselook::page_clicked(cursor_norm())?;
    if ui.page.is_some() {
        return Some(None);
    }
    Some(crate::mouselook::page_way(cursor_norm()).filter(|&way| way != 0).map(PageWay::new))
}

/// The way back was pressed (`Ctrl`, the right button, its prompt) or is still held, on the title's menus:
/// whether that press is taken. With one of the two characters up close it goes back to both, by their
/// arrow, and not out of the page as the title has it.
pub(crate) fn back_taken() -> bool {
    static LAST: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let now = Instant::now();
    let mut last = lock(&LAST);
    let taken = match *last {
        // The same press still: not let go for a moment.
        Some((at, taken)) if now.duration_since(at) < BACK_HELD => taken,
        _ => match crate::mouselook::character_back() {
            Some(way) => {
                tracing::debug!(way, "menu: back to the two characters");
                lock(&UI).pulse(if way < 0 { LEFT } else { RIGHT });
                true
            }
            None => false,
        },
    };
    *last = Some((now, taken));
    taken
}

/// Seen pressed again within this long, the way back was never let go.
const BACK_HELD: Duration = Duration::from_millis(120);

/// The pad the mouse makes on the menus now; `buttons` the mouse buttons
/// held now (bits by virtual key, as `GetAsyncKeyState` has them), so a
/// release the window missed lets go.
pub(super) fn pad(mode: UiMode, buttons_held: u32) -> PadState {
    crate::mouselook::hover_poll();
    larp_game::prompts::place::ask(mode != UiMode::None);
    crate::mod_page::poll(mode != UiMode::None);
    let mut ui = lock(&UI);
    ui.sync(mode);
    if mode == UiMode::None {
        return PadState::default();
    }
    ui.poll_buttons(buttons_held);
    let now = Instant::now();
    ui.pulses.retain(|(_, at)| now.duration_since(*at) < PULSE);
    let mut buttons = ui.pulses.iter().fold(0, |v, (b, _)| v | b);
    let steps_busy = ui.wheel_steps != 0 || ui.wheel_now.is_some() || ui.wheel_free_at.is_some_and(|t| now < t);
    // The title drops the first press of a pad that has been quiet: a bit with
    // no button wakes the stand-in first (as the bike's lean does).
    let asleep = ui.pad_sent_at.is_none_or(|t| now.duration_since(t) > PAD_QUIET);
    // Only for a button that goes out as the pad's.
    let on_pad = |button: u32| crate::native::menu_keys() & button == 0;
    let clicked = ui.a_after_steps && on_pad(A) || ui.map_row_click && on_pad(RIGHT) || ui.prompt_click.is_some_and(on_pad);
    if clicked && asleep && ui.waking_since.is_none() {
        ui.waking_since = Some(now);
    }
    let waking = ui.waking_since.is_some_and(|t| now.duration_since(t) < PAD_WAKE);
    if !clicked || !waking {
        ui.waking_since = None;
    }
    if waking {
        buttons |= WAKE;
    } else if let Some(button) = ui.prompt_click.take() {
        ui.pulse(button);
        ui.prompt_held = (buttons_held & 0b10 != 0).then_some(button);
        buttons |= button;
    }
    buttons |= ui.prompt_held.unwrap_or(0);
    let mut settled = false;
    if ui.a_after_steps && !waking && !steps_busy {
        settled = crate::mouselook::hover_settled();
        let since = *ui.click_waits.get_or_insert(now);
        if !settled && now.duration_since(since) >= CLICK_WAIT {
            if crate::mouselook::frame_hover_live() {
                // The hover cannot get to the row under the cursor: A would
                // press the one that has the focus, on the Save page another slot.
                ui.a_after_steps = false;
                ui.lmb = Held::default();
                crate::mouselook::note_lost_click();
            } else {
                // A menu without the menus' frame: A is all there is.
                settled = true;
            }
        }
    }
    if ui.a_after_steps && settled {
        ui.a_after_steps = false;
        // A click on a tab bar switches tabs with the bumpers instead.
        if let Some(way) = page_click(&ui) {
            ui.page = way.or(ui.page);
            ui.lmb = Held::default();
        } else if let Some(steps) = crate::mouselook::tab_click(cursor_norm()) {
            ui.tab_steps = steps.clamp(-16, 16);
            // Held on, it would press A on the page the tab opens.
            ui.lmb = Held::default();
        } else if let Some(side) = crate::mouselook::character_side(cursor_norm()) {
            // Jason's side or Lucia's: the arrow that goes to them.
            ui.lmb = Held::default();
            if side != 0 {
                ui.pulse(if side < 0 { LEFT } else { RIGHT });
            }
        } else if crate::mouselook::slider_take(cursor_norm()) {
            // The row has the focus: its slider follows the mouse.
            ui.lmb = Held::default();
            ui.slider = Some(SliderWay::default());
        } else if let Some(way) = crate::mouselook::arrow_clicked(cursor_norm()) {
            // The row has the focus: one choice back or on.
            ui.lmb = Held::default();
            ui.pulse(if way < 0 { LEFT } else { RIGHT });
        } else if crate::mouselook::click_lands(cursor_norm()) == Some(false) {
            // Off the menu's rows: nothing to click (a held A would open the
            // focused row).
            ui.lmb = Held::default();
        } else {
            ui.pulse(A);
            buttons |= A;
        }
    }
    if let Some(mut way) = ui.slider.take() {
        way.held = buttons_held & 0b10 != 0;
        if let Some((value, want, range)) = crate::mouselook::slider_held() {
            if way.held || way.sent.is_none() && way.free_at.is_none() {
                way.want = want;
            }
            let was = way.sent.is_some();
            if let Some(press) = way.next(value, range, now) {
                if was && way.sent.is_none() {
                    // Taken: the button comes up for the next.
                    ui.pulses.retain(|(b, _)| b & (LEFT | RIGHT) == 0);
                    buttons &= !(LEFT | RIGHT);
                }
                if press != 0 {
                    ui.pulse(if press < 0 { LEFT } else { RIGHT });
                }
                ui.slider = Some(way);
            }
        }
    }
    if ui.slider.is_none() {
        crate::mouselook::slider_drop();
    }
    // Once the menus' frame has looked at where the press was.
    let map_press = ui.map_press_check.is_some_and(|t| crate::mouselook::looked_at(cursor_norm()) || now.duration_since(t) >= PRESS_WAIT);
    if map_press {
        ui.map_press_check = None;
    }
    let map_press = map_press && mode == UiMode::Map;
    if map_press {
        let released = std::mem::take(&mut ui.map_release_waits);
        if let Some(way) = page_click(&ui) {
            ui.lmb = Held::default();
            ui.page = way.or(ui.page);
        } else if let Some(steps) = crate::mouselook::tab_click(cursor_norm()) {
            // On the map's tab bar: switch tabs, no map click or drag.
            ui.lmb = Held::default();
            ui.tab_steps = steps.clamp(-16, 16);
        } else if crate::mouselook::click_lands(cursor_norm()) == Some(true) || crate::mouselook::section_waits(cursor_norm()) == Some(true) {
            // On a row of the map's sections or of the list one opens: that
            // row, nothing on the map behind it.
            ui.lmb = Held::default();
            ui.map_row_click = true;
            ui.map_row_at = cursor_norm();
            ui.map_backs = None;
            HOVER_SEQ.fetch_add(1, Ordering::AcqRel);
        } else if released {
            ui.pulse(A);
        }
    } else if ui.map_row_click && ui.map_backs.is_some_and(|(_, t, shown)| closing(now.duration_since(t), shown, crate::mouselook::lists_shown())) {
        // The list just closed is still leaving.
    } else if ui.map_row_click && crate::mouselook::section_waits(cursor_norm()) == Some(true) {
        // A section while the list of one is open: close that first, then the
        // hover can take the section.
        let backs = ui.map_backs.map_or(0, |(n, ..)| n);
        if backs < MAX_BACKS {
            ui.map_backs = Some((backs + 1, now, crate::mouselook::lists_shown()));
            tracing::debug!(backs, "menu mouse: closes the open list for the section clicked");
            ui.pulse(LEFT);
        } else {
            ui.map_row_click = false;
            ui.map_backs = None;
        }
    } else if ui.map_row_click && ui.map_backs.take().is_some() {
        HOVER_SEQ.fetch_add(1, Ordering::AcqRel);
    } else if ui.map_row_click && !waking && crate::mouselook::hover_settled() {
        // Right opens the section or row that has the focus; A is for a row that
        // opens nothing. Every section opens, also when it shows no prompt for it.
        let opens = crate::mouselook::section_waits(cursor_norm()).is_some() || crate::mouselook::row_opens(cursor_norm());
        if opens || crate::mouselook::map_followed() {
            ui.map_row_click = false;
            tracing::debug!(opens, "menu mouse: a click on a row of the map's lists");
            ui.pulse(if opens { RIGHT } else { A });
        } else if !crate::mouselook::same_row(ui.map_row_at, cursor_norm()) {
            // Gone from the row before the map got to its place: the press would be for another.
            ui.map_row_click = false;
        }
    }
    if let Some((_, since)) = ui.tab_now
        && now.duration_since(since) >= WHEEL_PULSE
    {
        ui.tab_now = None;
        ui.wheel_free_at = Some(now + TAB_GAP);
    }
    if ui.tab_now.is_none() && ui.tab_steps != 0 && ui.wheel_free_at.is_none_or(|t| now >= t) {
        let next = ui.tab_steps > 0;
        ui.tab_steps -= if next { 1 } else { -1 };
        ui.tab_now = Some((next, now));
    }
    if ui.tab_now.is_none()
        && let Some(mut way) = ui.page
    {
        match way.next(crate::mouselook::page_taken(), now) {
            Ok(press) => {
                ui.page = Some(way);
                if press {
                    ui.tab_now = Some((way.next, now));
                }
            }
            Err(()) => {
                ui.page = None;
                crate::mouselook::page_way_done();
            }
        }
    }
    if let Some((next, _)) = ui.tab_now {
        buttons |= if next { RIGHT_SHOULDER } else { LEFT_SHOULDER };
    }
    let tab_busy = ui.tab_now.is_some() || ui.tab_steps != 0 || ui.page.is_some();
    if mode == UiMode::Menu && ui.lmb.down && !ui.a_after_steps && !steps_busy && !tab_busy {
        buttons |= A;
    }
    if ui.rmb {
        buttons |= B;
    }
    if ui.xb1 {
        buttons |= LEFT_SHOULDER;
    }
    if ui.xb2 {
        buttons |= RIGHT_SHOULDER;
    }
    // The wheel: one press per notch, a gap between.
    if let Some((_, since)) = ui.wheel_now
        && now.duration_since(since) >= WHEEL_PULSE
    {
        ui.wheel_now = None;
        ui.wheel_free_at = Some(now + WHEEL_GAP);
    }
    if ui.wheel_now.is_none() && ui.wheel_steps != 0 && ui.wheel_free_at.is_none_or(|t| now >= t) {
        let up = ui.wheel_steps > 0;
        ui.wheel_steps -= if up { 1 } else { -1 };
        ui.wheel_now = Some((up, now));
    }
    let mut pad = PadState { buttons, ..Default::default() };
    if ui.wheel_now.is_some() || pad.buttons != 0 {
        ui.pad_sent_at = Some(now);
    }
    if let Some((up, _)) = ui.wheel_now {
        match mode {
            UiMode::Menu => pad.buttons |= if up { UP } else { DOWN },
            // The map without the zoom hook: the triggers zoom.
            _ => {
                if up {
                    pad.right_trigger = 1.0;
                } else {
                    pad.left_trigger = 1.0;
                }
            }
        }
    }
    pad
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_list_closes_only_once_the_last_has_gone() {
        let ms = Duration::from_millis;
        assert!(closing(ms(50), 1, 2));
        assert!(closing(ms(400), 1, 1));
        assert!(closing(ms(400), 1, 0));
        assert!(!closing(ms(400), 1, 2));
        assert!(!closing(ms(1000), 1, 1));
    }

    #[test]
    fn a_page_takes_as_many_presses_as_it_is_tabs_away() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut way = PageWay::new(-3);
        assert!(!way.next);
        assert_eq!(way.next(0, at(0)), Ok(true));
        assert_eq!(way.next(0, at(200)), Ok(false));
        // Taken: the others follow, each once the button came up.
        assert_eq!(way.next(1, at(210)), Ok(true));
        assert_eq!(way.next(2, at(300)), Ok(false));
        assert_eq!(way.next(2, at(350)), Ok(true));
        assert_eq!(way.next(3, at(400)), Ok(false));
        assert_eq!(way.next(3, at(500)), Err(()));
        // Any press the title dropped goes out again, twice at most.
        let mut way = PageWay::new(2);
        assert_eq!(way.next(0, at(0)), Ok(true));
        assert_eq!(way.next(1, at(200)), Ok(true));
        assert_eq!(way.next(1, at(800)), Ok(true));
        assert_eq!(way.next(1, at(1400)), Ok(true));
        assert_eq!(way.next(1, at(2000)), Err(()));
    }

    #[test]
    fn a_poll_before_the_map_receives_button_up_must_not_lose_the_click() {
        let mut ui = Ui { mode: UiMode::Map, ..Default::default() };
        ui.lmb.press((100, 100), [0.5; 2]);
        ui.mmb.press((100, 100), [0.5; 2]);
        // The poll sees the physical release before Windows dispatches either up message.
        ui.poll_buttons(0);
        assert!(ui.lmb.release());
        assert!(ui.mmb.release());
        assert!(!ui.lmb.release());
        assert!(!ui.mmb.release());
    }

    #[test]
    fn a_right_drag_turns_the_map_and_tilts_it_only_well_up_or_down() {
        let turn = turned(Turn::default(), 108, 20, 1080);
        assert!((turn.degrees + TURN_DEGREES / 10.0).abs() < 0.01 && turn.tilt == 0.0, "{turn:?}");
        // Not taken yet: the next step adds to it.
        assert!((turned(turn, 108, 20, 1080).degrees + TURN_DEGREES / 5.0).abs() < 0.01);
        assert_eq!(turned(Turn::default(), 0, 200, 1080).tilt, 1.0);
        assert_eq!(turned(Turn::default(), 0, -200, 1080).tilt, -1.0);
    }

    #[test]
    fn a_right_click_on_the_map_is_back_and_a_right_drag_is_not() {
        let mut ui = Ui { mode: UiMode::Map, ..Default::default() };
        ui.map_rmb.press((100, 100), [0.5; 2]);
        assert!(ui.map_rmb.moved((101, 101), [0.5; 2]).is_none());
        assert!(ui.map_rmb.release());
        ui.map_rmb.press((100, 100), [0.5; 2]);
        assert!(ui.map_rmb.moved((140, 100), [0.6; 2]).is_some());
        assert!(!ui.map_rmb.release());
    }

    #[test]
    fn queued_drag_and_missed_release_do_not_set_waypoints() {
        let mut ui = Ui { mode: UiMode::Map, ..Default::default() };
        ui.lmb.press((100, 100), [0.5; 2]);
        ui.poll_buttons(0);
        ui.map_move_buttons(MK_LBUTTON);
        assert!(ui.lmb.moved((120, 120), [0.6; 2]).is_some());
        assert!(!ui.lmb.release());

        ui.lmb.press((100, 100), [0.5; 2]);
        ui.mmb.press((100, 100), [0.5; 2]);
        ui.map_move_buttons(0);
        assert!(ui.lmb.moved((120, 120), [0.6; 2]).is_none());
        assert!(ui.mmb.moved((120, 120), [0.6; 2]).is_none());
        assert!(!ui.lmb.release());
        assert!(!ui.mmb.release());
    }

    #[test]
    fn menu_hold_still_ends_even_when_button_up_is_lost() {
        let mut ui = Ui { mode: UiMode::Menu, ..Default::default() };
        ui.lmb.press((100, 100), [0.5; 2]);
        ui.poll_buttons(0);
        assert!(!ui.lmb.down);
    }

    #[test]
    fn a_prompt_of_one_button_is_that_button_and_a_pair_is_none() {
        assert_eq!(prompt_button(&[PadControl::X]), Some(X));
        assert_eq!(prompt_button(&[PadControl::LeftTrigger]), None);
        assert_eq!(prompt_button(&[PadControl::Up, PadControl::Down]), None);
        let mut ui = Ui { mode: UiMode::Menu, prompt_held: Some(X), ..Default::default() };
        ui.poll_buttons(0b10);
        assert_eq!(ui.prompt_held, Some(X));
        ui.poll_buttons(0);
        assert_eq!(ui.prompt_held, None);
    }

    #[test]
    fn presses_and_the_wheel_wait_out_the_pipeline_hold_but_releases_do_not() {
        for down in [wm::WM_LBUTTONDOWN, wm::WM_RBUTTONDOWN, wm::WM_MBUTTONDOWN, wm::WM_XBUTTONDOWN, wm::WM_MOUSEWHEEL] {
            assert!(ignored_while_held(down));
        }
        for other in [wm::WM_LBUTTONUP, wm::WM_RBUTTONUP, wm::WM_MBUTTONUP, wm::WM_XBUTTONUP, wm::WM_MOUSEMOVE] {
            assert!(!ignored_while_held(other));
        }
    }

    #[test]
    fn a_picture_with_black_beside_it_has_the_pointer_where_it_shows() {
        // 16:9 in the middle of a 32:9 window.
        let wide = picture_in((7680, 2160), 16.0 / 9.0);
        assert_eq!(wide, [1920.0, 0.0, 3840.0, 2160.0]);
        for (x, part) in [(0, 0.0), (1920, 0.0), (2880, 0.25), (3840, 0.5), (5760, 1.0), (7679, 1.0)] {
            assert_eq!(norm_at(x, 1080, wide), [part, 0.5]);
        }
        assert!(!on_picture(1900, 1080, wide) && on_picture(1930, 1080, wide) && !on_picture(5760, 1080, wide));
        // Black above and below.
        let tall = picture_in((1920, 1200), 16.0 / 9.0);
        assert_eq!(tall, [0.0, 60.0, 1920.0, 1080.0]);
        assert_eq!(norm_at(960, 60, tall), [0.5, 0.0]);
        // The window's own shape, one that is a pixel off, and a picture not known yet: all of the window.
        for (size, shape) in [((3840, 2160), 16.0 / 9.0), ((7680, 2160), 32.0 / 9.0), ((1366, 768), 16.0 / 9.0), ((7680, 2160), 0.0)] {
            assert_eq!(picture_in(size, shape), [0.0, 0.0, size.0 as f32, size.1 as f32]);
        }
    }

    #[test]
    fn stationary_mouse_does_not_steal_map_cursor_and_pad_yields_it_back() {
        let mut ui = Ui::default();
        assert!(!ui.note_move_xy(500, 300));
        assert!(!ui.note_move_xy(500, 300));
        assert!(!ui.note_move_xy(501, 300));
        assert!(ui.note_move_xy(503, 300));

        set_map_cursor_active(true);
        ZOOM_WHEEL.store(120, Ordering::Relaxed);
        on_pad_activity();
        assert!(!map_cursor_active());
        assert_eq!(ZOOM_WHEEL.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_slider_goes_to_the_value_under_the_mouse() {
        let start = Instant::now();
        // From, wanted, one step: the title takes a press after 20 ms.
        for (from, want, step) in [(7.0_f32, 11.3_f32, 1.0_f32), (7.0, 0.0, 1.0), (50.0, 71.0, 5.0), (0.4, 0.44, 0.1), (3.0, 3.2, 1.0)] {
            let mut way = SliderWay { want, held: true, ..Default::default() };
            let (mut value, mut taken_at, mut presses) = (from, None, 0);
            for ms in 0..4000 {
                let now = start + Duration::from_millis(ms);
                if let Some((at, press)) = taken_at
                    && now >= at
                {
                    value += press as f32 * step;
                    taken_at = None;
                }
                match way.next(value, 14.0_f32.max(step * 14.0), now) {
                    Some(0) => {}
                    Some(press) => {
                        assert!(taken_at.is_none(), "one press at a time");
                        taken_at = Some((now + Duration::from_millis(20), press));
                        presses += 1;
                    }
                    None => panic!("held on"),
                }
            }
            assert!((value - want).abs() <= step * 0.51, "{from} to {want}: {value}");
            assert!(presses <= ((want - from) / step).abs().ceil() as i32 + 2, "{presses} presses");
            way.held = false;
            assert_eq!(way.next(value, 14.0, start + Duration::from_secs(5)), None);
        }
    }

    #[test]
    fn a_slider_that_takes_no_press_is_let_go() {
        let start = Instant::now();
        let mut way = SliderWay { want: 9.0, held: true, ..Default::default() };
        assert!((0..2000).any(|ms| way.next(2.0, 10.0, start + Duration::from_millis(ms)).is_none()));
    }
}
