//! The trigger box: a small window over the game that works the controller's triggers by hand, for
//! a minigame native input does not handle (or handles badly). Shift + the menu's key opens it, or
//! the "Stuck?" prompt in the menu's title.
//!
//! While it is open each trigger ticked is the box's: its key (the left and the right mouse at
//! first) no longer reaches the game, and works the trigger in the trigger's mode, inside a range
//! set by two handles on its ring. With Link (on at first) either key works both triggers and the
//! two rings are set as one.
//!
//! The box takes the mouse only where the pointer shows over it (the game paused, or the mouse let
//! go by the launcher's key): the game keeps the rest of the screen and every other key. It is always
//! solid: minimised or hidden, it is out of the way.
//!
//! The threads are the panel's (`super`): the window's gives the mouse ([`window_message`]), the
//! input poll ([`poll`]) acts on it and works the triggers, the overlay paints ([`shown`]).

mod look;
pub(crate) mod model;

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use super::super::binds;
use super::super::menu::{BACK, TRIGGER_BOX};
use super::{Act, Shown};
use crate::modules::gameinput::mnk;
use model::{Mode, Run, Setup};

/// The box's measures, scaled by the output's height (1080 is 1).
pub(super) const W: f32 = 440.0;
pub(super) const H: f32 = 360.0;
/// The help at its right.
pub(super) const HELP_W: f32 = 330.0;
/// The help's text scrolls between these.
pub(super) const HELP_TOP: f32 = 40.0;
/// The help's text ends here on a picture `tall` high (the warning makes it taller).
pub(super) fn help_bottom(tall: f32) -> f32 {
    tall - 8.0
}
/// How far the help's text scrolls at most, as last painted (`f32` bits).
static HELP_MAX: AtomicU32 = AtomicU32::new(0);

pub(super) fn help_max() -> f32 {
    f32::from_bits(HELP_MAX.load(Relaxed))
}

pub(super) fn set_help_max(max: f32) {
    HELP_MAX.store(max.to_bits(), Relaxed);
}

/// The help's scrollbar track.
pub(super) fn help_bar(bottom: f32) -> Rect {
    (W + HELP_W - 13.0, HELP_TOP + 6.0, W + HELP_W - 5.0, bottom - 2.0)
}

/// Its thumb, scrolled `scroll` of `max`.
pub(super) fn help_thumb(scroll: f32, max: f32, bottom: f32) -> Rect {
    let t = help_bar(bottom);
    let (track, view) = (t.3 - t.1, bottom - HELP_TOP);
    let long = (track * view / (view + max)).clamp(24.0, track);
    let top = t.1 + if max > 0.0 { (track - long) * (scroll / max).clamp(0.0, 1.0) } else { 0.0 };
    (t.0, top, t.2, top + long)
}
/// The title bar's height: all there is of it minimised.
pub(super) const BAR: f32 = 40.0;
/// A line of the warning of what the box's keys took.
pub(super) const WARN_LINE: f32 = 22.0;
/// The warning's first line starts this far under its top (its title above).
pub(super) const WARN_TOP: f32 = 42.0;

const LMB: u8 = 1;
const RMB: u8 = 2;
const ESCAPE: u8 = 0x1B;
const WAIT_FOR_KEY: Duration = Duration::from_secs(10);

pub(super) type Rect = (f32, f32, f32, f32);

pub(super) const MINI: Rect = (W - 100.0, 8.0, W - 72.0, 32.0);
pub(super) const HELP: Rect = (W - 68.0, 8.0, W - 40.0, 32.0);
pub(super) const CLOSE: Rect = (W - 36.0, 8.0, W - 8.0, 32.0);
pub(super) const LINK: Rect = (14.0, 322.0, 180.0, 350.0);
pub(super) const KEEP: Rect = (190.0, 322.0, W - 6.0, 350.0);
pub(super) const RING_R: f32 = 48.0;
pub(super) const RING_T: f32 = 10.0;
/// The handles' circle.
pub(super) const HANDLE_R: f32 = RING_R + 14.0;

fn left(i: usize) -> f32 {
    14.0 + 213.0 * i as f32
}

/// A trigger's key (its name, its key, reset, take off), over its own card and at the card's right.
fn group(i: usize) -> f32 {
    card(i).2 - 130.0
}

pub(super) fn chip(i: usize) -> Rect {
    (group(i) + 24.0, 50.0, group(i) + 86.0, 72.0)
}

pub(super) fn reset(i: usize) -> Rect {
    (group(i) + 88.0, 50.0, group(i) + 108.0, 72.0)
}

pub(super) fn unbind(i: usize) -> Rect {
    (group(i) + 110.0, 50.0, group(i) + 130.0, 72.0)
}

pub(super) fn card(i: usize) -> Rect {
    (left(i), 84.0, left(i) + 199.0, 316.0)
}

pub(super) fn check(i: usize) -> Rect {
    (left(i) + 8.0, 90.0, left(i) + 80.0, 112.0)
}

pub(super) fn latch(i: usize) -> Rect {
    (left(i) + 122.0, 90.0, left(i) + 192.0, 112.0)
}

pub(super) fn centre(i: usize) -> (f32, f32) {
    (left(i) + 99.5, 178.0)
}

pub(super) fn mode(i: usize, m: usize) -> Rect {
    let x = left(i) + 8.0 + 46.5 * m as f32;
    (x, 252.0, x + 43.5, 274.0)
}

pub(super) fn number(i: usize) -> Rect {
    (left(i) + 8.0, 280.0, left(i) + 191.0, 308.0)
}

/// Where on the ring a share of it is (0 at the bottom left, 1 at the bottom right, clockwise over the top).
pub(super) fn on_ring(share: f32, r: f32, (cx, cy): (f32, f32)) -> (f32, f32) {
    let a = (135.0 + 270.0 * share).to_radians();
    (cx + r * a.cos(), cy + r * a.sin())
}

/// The share of the ring a point is at; the gap at the bottom goes to the nearer end.
pub(super) fn ring_share((x, y): (f32, f32), (cx, cy): (f32, f32)) -> f32 {
    let a = (y - cy).atan2(x - cx).to_degrees();
    let from = (a - 135.0).rem_euclid(360.0);
    if from <= 270.0 { from / 270.0 } else if from < 315.0 { 1.0 } else { 0.0 }
}

fn inside(r: Rect, (x, y): (f32, f32)) -> bool {
    x >= r.0 && x < r.2 && y >= r.1 && y < r.3
}

/// Something the mouse can be on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Spot {
    Title,
    /// Minimise, or put back.
    Mini,
    Help,
    Close,
    Chip(usize),
    Reset(usize),
    Unbind(usize),
    Check(usize),
    Latch(usize),
    Ring(usize),
    /// A range's handle: the top one (`true`) or the bottom one.
    Handle(usize, bool),
    Mode(usize, Mode),
    Number(usize),
    Link,
    /// Keep working when closed.
    Keep,
    /// The help's scrollbar.
    HelpBar,
    Blank,
}

/// What is painted.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Scene {
    pub setups: [Setup; 2],
    pub link: bool,
    /// Closed, the triggers keep working (the box hidden whole); Shift + the menu's key brings it back.
    pub keep: bool,
    pub help: bool,
    pub under: Option<Spot>,
    pub waiting: Option<usize>,
    /// The depth each trigger is at, percent.
    pub values: [u8; 2],
    /// Only the title bar shows.
    pub minimised: bool,
    /// How far the help's text is scrolled.
    pub help_scroll: f32,
    pub place: Option<[f32; 2]>,
    pub open_key: String,
    /// The game's actions on now that the box's keys took, a line per key (`LMB: Menu accept, ...`).
    pub conflicts: Vec<String>,
    /// The pin's keys as the bindings have them (`TriggerBoxPinUp` / `PinDown` / `BigStep`), for Pin's line.
    pub pin_hint: String,
}

impl Default for Scene {
    fn default() -> Scene {
        Scene {
            setups: [Setup::new(LMB), Setup::new(RMB)],
            link: true,
            keep: false,
            help: false,
            under: None,
            waiting: None,
            values: [0; 2],
            minimised: false,
            help_scroll: 0.0,
            place: None,
            open_key: String::new(),
            conflicts: Vec::new(),
            pin_hint: String::new(),
        }
    }
}

impl Scene {
    pub(super) fn wide(&self) -> f32 {
        W + if self.help && !self.minimised { HELP_W } else { 0.0 }
    }

    pub(super) fn tall(&self) -> f32 {
        if self.minimised { BAR } else { H + self.warning_tall() }
    }

    /// The warning's strip under the box: a line per key that took something.
    pub(super) fn warning_tall(&self) -> f32 {
        if self.conflicts.is_empty() { 0.0 } else { WARN_TOP + WARN_LINE * self.conflicts.len() as f32 + 12.0 }
    }

    /// Whether the help shows beside it.
    pub(super) fn helping(&self) -> bool {
        self.help && !self.minimised
    }

    fn spot(&self, at: (f32, f32)) -> Option<Spot> {
        if self.minimised {
            if !inside((0.0, 0.0, W, BAR), at) {
                return None;
            }
            let buttons = [(MINI, Spot::Mini), (CLOSE, Spot::Close)];
            return Some(buttons.iter().find(|(r, _)| inside(*r, at)).map_or(Spot::Title, |(_, spot)| *spot));
        }
        if !inside((0.0, 0.0, W, self.tall()), at) {
            if !self.help || !inside((W, 0.0, self.wide(), self.tall()), at) {
                return None;
            }
            let bar = help_bar(help_bottom(self.tall()));
            return Some(if help_max() > 0.0 && inside((bar.0 - 4.0, bar.1, bar.2 + 4.0, bar.3), at) { Spot::HelpBar } else { Spot::Blank });
        }
        for (r, spot) in [(MINI, Spot::Mini), (HELP, Spot::Help), (CLOSE, Spot::Close), (LINK, Spot::Link), (KEEP, Spot::Keep)] {
            if inside(r, at) {
                return Some(spot);
            }
        }
        if at.1 < 40.0 {
            return Some(Spot::Title);
        }
        if at.1 >= H {
            return Some(Spot::Blank);
        }
        for i in 0..2 {
            let rects = [(chip(i), Spot::Chip(i)), (reset(i), Spot::Reset(i)), (unbind(i), Spot::Unbind(i)), (check(i), Spot::Check(i)), (latch(i), Spot::Latch(i)), (number(i), Spot::Number(i))];
            if let Some((_, spot)) = rects.iter().find(|(r, _)| inside(*r, at)) {
                return Some(*spot);
            }
            if let Some(m) = (0..Mode::ALL.len()).find(|&m| inside(mode(i, m), at)) {
                return Some(Spot::Mode(i, Mode::ALL[m]));
            }
            let s = &self.setups[i];
            let c = centre(i);
            for (top, share) in [(true, s.hi()), (false, s.lo())] {
                let (hx, hy) = on_ring(share, HANDLE_R, c);
                if (at.0 - hx).hypot(at.1 - hy) < 11.0 {
                    return Some(Spot::Handle(i, top));
                }
            }
            let far = (at.0 - c.0).hypot(at.1 - c.1);
            if far > RING_R - 22.0 && far < HANDLE_R + 6.0 {
                return Some(Spot::Ring(i));
            }
        }
        Some(Spot::Blank)
    }
}

/// The box on a client area: its scale and its corner, in pixels.
#[derive(Clone, Copy, Debug)]
struct Geo {
    k: f32,
    x: f32,
    y: f32,
}

fn geo((w, h): (f32, f32), place: Option<[f32; 2]>, wide: f32, tall: f32) -> Geo {
    let k = (h / 1080.0).min(w / (wide + 40.0)).max(0.1);
    let room = ((w - W * k).max(0.0), (h - H * k).max(0.0));
    // At the top right of the middle 16:9.
    let (x, y) = match place {
        Some([x, y]) => (room.0 * x, room.1 * y),
        None => (w / 2.0 + w.min(h * 16.0 / 9.0) / 2.0 - (W + 40.0) * k, h * 0.1),
    };
    // The help pushes it to the left at the edge.
    let x = x.min(w - wide * k);
    let y = y.min(h - tall * k);
    Geo { k, x: x.clamp(0.0, room.0).round(), y: y.clamp(0.0, room.1).round() }
}

#[derive(Clone, Copy, Debug)]
struct Event {
    act: Act,
    at: (f32, f32),
    size: (f32, f32),
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    /// The box, by this place in it (pixels).
    Title(f32, f32),
    /// A handle, taken this many percent off where the pointer is on the ring: it moves by the drag, not to the click.
    Handle(usize, bool, f32),
    Ring(usize),
    Close,
    /// The help's thumb, held this far below its top.
    HelpBar(f32),
}

#[derive(Default)]
struct Trigger {
    open: bool,
    scene: Scene,
    runs: [Run; 2],
    drag: Option<Drag>,
    loaded: bool,
    held: u32,
    keys: Vec<u8>,
    wait: Option<(Instant, Vec<u8>)>,
    /// Keys down as the box opened: not the box's until let go.
    ignored: Vec<u8>,
    last: Option<Instant>,
    /// Settings changed and not yet saved.
    dirty: bool,
    /// Closed with Keep working ticked: the triggers still work, nothing shows.
    hidden: bool,
    pin_keys: PinKeys,
    /// The pin's keys down at the last poll.
    pin_down: Vec<u8>,
    /// What [`Scene::conflicts`] was found for: the actions' number and the keys taken.
    conflicts_for: Option<(u64, [Option<u8>; 2])>,
}

static BOX: Mutex<Option<Trigger>> = Mutex::new(None);
static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());
static OPEN: AtomicBool = AtomicBool::new(false);
static SHOWN: Mutex<(u64, Option<Scene>)> = Mutex::new((0, None));
/// The menu's prompt asked for the box.
static ASKED: AtomicBool = AtomicBool::new(false);
/// The box has the whole mouse: a drag, or a key awaited.
static GRAB: AtomicBool = AtomicBool::new(false);
/// The pointer shows over the box.
static HOVER: AtomicBool = AtomicBool::new(false);
/// The mouse buttons pressed on the box, a bit each: not a trigger's, nor the game's.
static ON_BOX: AtomicU32 = AtomicU32::new(0);
/// The box works the triggers: open, or closed with Keep working ticked.
static WORKING: AtomicBool = AtomicBool::new(false);
/// The wheel in play is the box's (a trigger on Pin), and what it turned.
static WHEEL_PINS: AtomicBool = AtomicBool::new(false);
static WHEEL: AtomicI32 = AtomicI32::new(0);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The menu's "Stuck?" prompt: the box opens at the next poll.
pub(crate) fn ask_open() {
    ASKED.store(true, Relaxed);
}

/// `drawn`: the number of what is on the screen now, 0 for nothing.
pub fn shown(drawn: u64, width: u32, height: u32) -> Option<Shown> {
    let (number, scene) = {
        let shown = lock(&SHOWN);
        (shown.0, shown.1.clone()?)
    };
    let geo = geo((width as f32, height as f32), scene.place, scene.wide(), scene.tall());
    let picture = if drawn == number {
        None
    } else {
        Some(look::paint(&scene, geo.k)?)
    };
    Some(Shown { number, left: geo.x as i32, top: geo.y as i32, picture })
}

/// Whether the pointer shows (the game let the mouse go).
fn pointer_shows() -> bool {
    // SAFETY: a plain query.
    unsafe {
        let mut about: wm::CURSORINFO = std::mem::zeroed();
        about.cbSize = size_of::<wm::CURSORINFO>() as u32;
        wm::GetCursorInfo(&mut about) != 0 && about.flags & wm::CURSOR_SHOWING != 0 && !about.hCursor.is_null()
    }
}

/// A message of the title's window while the box is open: the mouse is the box's where the pointer shows over it.
pub fn window_message(hwnd: *mut std::ffi::c_void, message: u32, wparam: usize, lparam: isize) -> Option<isize> {
    static LAST: Mutex<(f32, f32)> = Mutex::new((-1.0, -1.0));
    if !OPEN.load(Relaxed) {
        return None;
    }
    let act = match message {
        wm::WM_KILLFOCUS => Act::Lost,
        wm::WM_MOUSEMOVE => Act::Move,
        wm::WM_MOUSEWHEEL => Act::Wheel(i32::from((wparam >> 16) as u16 as i16)),
        _ => match mnk::panel_button(message, wparam, lparam)? {
            (vk, true) => Act::Press(vk),
            (vk, false) => Act::Release(vk),
        },
    };
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: a plain query on the window's thread.
    unsafe { wm::GetClientRect(hwnd, &mut rect) };
    let size = (rect.right.max(1) as f32, rect.bottom.max(1) as f32);
    let shows = pointer_shows();
    // The wheel's place is the screen's, so it is taken from the last move.
    if !matches!(act, Act::Wheel(_) | Act::Lost) {
        let now = (f32::from(lparam as u16 as i16), f32::from((lparam >> 16) as u16 as i16));
        let was = std::mem::replace(&mut *lock(&LAST), now);
        // Depth, with the pointer out: its moves are the mouse's.
        if act == Act::Move && shows && was.1 >= 0.0 {
            crate::native::add_box_motion((now.1 - was.1) as i32);
        }
    }
    let at = *lock(&LAST);
    let over = shows && {
        let scene = lock(&SHOWN).1.clone();
        scene.is_some_and(|s| {
            let g = geo(size, s.place, s.wide(), s.tall());
            let (x, y) = ((at.0 - g.x) / g.k, (at.1 - g.y) / g.k);
            inside((0.0, 0.0, W, s.tall()), (x, y)) || (s.helping() && inside((W, 0.0, s.wide(), s.tall()), (x, y)))
        })
    };
    let grab = GRAB.load(Relaxed);
    let push = |act| {
        let event = Event { act, at, size };
        let mut events = lock(&EVENTS);
        match events.last_mut() {
            Some(last) if act == Act::Move && last.act == Act::Move => *last = event,
            _ => events.push(event),
        }
    };
    match act {
        Act::Lost => {
            push(act);
            None
        }
        Act::Move => {
            HOVER.store(over, Relaxed);
            if over || grab || pointer_shows() {
                push(act);
            }
            grab.then_some(0)
        }
        Act::Release(vk) => {
            let was = ON_BOX.fetch_and(!(1 << vk), Relaxed) & (1 << vk) != 0;
            (was || grab).then(|| {
                push(act);
                0
            })
        }
        Act::Press(vk) if over || grab => {
            ON_BOX.fetch_or(1 << vk, Relaxed);
            push(act);
            Some(0)
        }
        Act::Wheel(_) if over || grab => {
            push(act);
            Some(0)
        }
        _ => None,
    }
}

/// What a wheel notch up and one down do to the pin (+1, -1, 0: nothing), as the pin's lines bind the wheel.
static WHEEL_UP_MEANS: AtomicI32 = AtomicI32::new(1);
static WHEEL_DOWN_MEANS: AtomicI32 = AtomicI32::new(-1);

/// A wheel turn in play, before the game's: the box's while a trigger it works is on Pin and the pin's lines have
/// the wheel.
pub(crate) fn wheel(delta: i32) -> bool {
    if !WORKING.load(Relaxed) || !WHEEL_PINS.load(Relaxed) {
        return false;
    }
    let means = if delta > 0 { WHEEL_UP_MEANS.load(Relaxed) } else { WHEEL_DOWN_MEANS.load(Relaxed) };
    if means == 0 {
        return false;
    }
    WHEEL.fetch_add(means * delta.abs(), Relaxed);
    true
}

const WHEEL_UP: u8 = 0x0A;
const WHEEL_DOWN: u8 = 0x0B;

/// The pin's keys (`TriggerBoxPinUp`, `TriggerBoxPinDown`, `TriggerBoxBigStep`): the wheel and Shift unless the
/// bindings say otherwise.
#[derive(Clone, Debug, PartialEq)]
struct PinKeys {
    up: Vec<u8>,
    down: Vec<u8>,
    big: Vec<u8>,
}

impl Default for PinKeys {
    fn default() -> PinKeys {
        PinKeys { up: vec![WHEEL_UP], down: vec![WHEEL_DOWN], big: vec![0x10] }
    }
}

impl PinKeys {
    fn read(text: &str) -> PinKeys {
        let base = PinKeys::default();
        let keys = |name: &str, or: Vec<u8>| {
            value_of(text, name).map_or(or, |v| {
                v.split(',').filter_map(|k| {
                    let (alone, with) = binds::bare(k.trim());
                    if with.is_empty() { key_of(alone) } else { None }
                }).collect()
            })
        };
        PinKeys { up: keys("TriggerBoxPinUp", base.up), down: keys("TriggerBoxPinDown", base.down), big: keys("TriggerBoxBigStep", base.big) }
    }

    /// The pin's line: `Wheel up / Wheel down: 1%   Shift: 5%`.
    fn hint(&self) -> String {
        let names = |keys: &[u8]| keys.iter().map(|&k| binds::cap_text(&binds::shown_name(k))).collect::<Vec<_>>().join(" ");
        let (up, down) = (names(&self.up), names(&self.down));
        let steps = match (up.is_empty(), down.is_empty()) {
            (true, true) => "Pin: no keys".to_owned(),
            _ if self.up == [WHEEL_UP] && self.down == [WHEEL_DOWN] => "Wheel 1%".to_owned(),
            (false, true) => format!("{up} +1%"),
            (true, false) => format!("{down} -1%"),
            (false, false) => format!("{up}/{down} 1%"),
        };
        if self.big.is_empty() { steps } else { format!("{steps}  ({} 5%)", names(&self.big)) }
    }

    /// The keys besides the wheel, which the box takes from the game while a trigger is on Pin.
    fn taken(&self) -> impl Iterator<Item = u8> + '_ {
        self.up.iter().chain(&self.down).copied().filter(|&k| k != WHEEL_UP && k != WHEEL_DOWN)
    }
}

/// Whether key `k` is down: the mouse's buttons as Windows has them, the rest in `keys`, either side of a modifier.
fn key_held(k: u8, keys: &[u8]) -> bool {
    match k {
        0x10 => keys.iter().any(|&x| matches!(x, 0x10 | 0xA0 | 0xA1)),
        0x11 => keys.iter().any(|&x| matches!(x, 0x11 | 0xA2 | 0xA3)),
        0x12 => keys.iter().any(|&x| matches!(x, 0x12 | 0xA4 | 0xA5)),
        _ if mouse_button(k) => async_down(k),
        _ => keys.contains(&k),
    }
}

/// The box's share of a poll of the input: `held`, the menu's actions; `keys`, the keyboard's. The keys it
/// takes from the game are in `crate::native` ([`crate::native::trigger_box_took`]).
pub(crate) fn poll(held: u32, keys: &[u8]) {
    if !crate::standalone::on() || crate::standalone::phone_only() {
        return;
    }
    let events = std::mem::take(&mut *lock(&EVENTS));
    lock(&BOX).get_or_insert_default().step(held, keys, &events, Instant::now());
}

fn modifier(vk: u8) -> bool {
    matches!(vk, 0x10..=0x12 | 0xA0..=0xA5)
}

fn mouse_button(vk: u8) -> bool {
    matches!(vk, 1 | 2 | 4 | 5 | 6)
}

impl Trigger {
    fn step(&mut self, held: u32, keys: &[u8], events: &[Event], now: Instant) {
        if !std::mem::replace(&mut self.loaded, true) {
            load(&mut self.scene);
        }
        let pressed = held & !self.held;
        let fresh: Vec<u8> = keys.iter().copied().filter(|k| !self.keys.contains(k)).collect();
        self.held = held;
        self.keys = keys.to_vec();
        if ASKED.swap(false, Relaxed) && !self.open {
            self.open_box();
        } else if pressed & TRIGGER_BOX != 0 {
            if self.open { self.close() } else { self.open_box() }
        }
        if !self.open {
            if self.hidden {
                self.work(keys, now);
            }
            return;
        }
        let before = self.scene.clone();
        for event in events {
            self.mouse(*event, now);
            if !self.open {
                return;
            }
        }
        if let Some((since, ignored)) = &mut self.wait {
            ignored.retain(|k| keys.contains(k));
            let key = fresh.iter().copied().find(|k| !modifier(*k) && !ignored.contains(k));
            if key == Some(ESCAPE) || pressed & BACK != 0 || now.duration_since(*since) > WAIT_FOR_KEY {
                self.stop_waiting();
            } else if let Some(vk) = key {
                self.give(vk);
            }
        }
        self.work(keys, now);
        if self.dirty && self.drag.is_none() {
            self.dirty = false;
            save(&self.scene);
        }
        WHEEL_PINS.store(self.scene.setups.iter().any(|s| s.on && s.mode == Mode::Pin), Relaxed);
        GRAB.store(self.drag.is_some() || self.wait.is_some(), Relaxed);
        if self.scene != before {
            self.show();
        }
    }

    /// The triggers for this poll.
    fn work(&mut self, keys: &[u8], now: Instant) {
        let dt = self.last.map_or(0.0, |t| now.duration_since(t).as_secs_f32()).min(0.1);
        self.last = Some(now);
        self.ignored.retain(|&k| if mouse_button(k) { async_down(k) } else { keys.contains(&k) });
        let on_box = ON_BOX.load(Relaxed);
        let waiting = self.wait.is_some();
        let down = |key: Option<u8>| {
            key.is_some_and(|k| {
                !waiting && !self.ignored.contains(&k) && if mouse_button(k) { on_box & (1 << k) == 0 && async_down(k) } else { keys.contains(&k) }
            })
        };
        let held = [down(self.scene.setups[0].key), down(self.scene.setups[1].key)];
        let mut notches = {
            let turned = WHEEL.load(Relaxed);
            let n = turned / 120;
            WHEEL.fetch_sub(n * 120, Relaxed);
            n
        };
        // The pin's other keys: a step at each press.
        let now_down: Vec<u8> = self.pin_keys.taken().filter(|&k| !waiting && key_held(k, keys)).collect();
        for &k in &now_down {
            if !self.pin_down.contains(&k) {
                notches += i32::from(self.pin_keys.up.contains(&k)) - i32::from(self.pin_keys.down.contains(&k));
            }
        }
        self.pin_down = now_down;
        if notches != 0 {
            let big = self.pin_keys.big.iter().any(|&k| key_held(k, keys));
            for i in 0..2 {
                if self.scene.setups[i].on && self.scene.setups[i].mode == Mode::Pin {
                    self.scene.setups[i].nudge(notches, big);
                }
            }
            self.dirty = true;
        }
        let dy = crate::native::take_box_motion() as f32;
        let s = &self.scene.setups;
        let out = if self.scene.link {
            let any = (s[0].on && held[0]) || (s[1].on && held[1]);
            let v = self.runs[1].step(&s[1], any, dy, dt);
            [s[0].on.then_some(v), s[1].on.then_some(v)]
        } else {
            let a = self.runs[0].step(&s[0], held[0], dy, dt);
            let b = self.runs[1].step(&s[1], held[1], dy, dt);
            [s[0].on.then_some(a), s[1].on.then_some(b)]
        };
        let took = [0, 1].map(|i| s[i].key.filter(|_| s[i].on));
        let pinning = s.iter().any(|s| s.on && s.mode == Mode::Pin);
        let mut all: Vec<u8> = took.iter().flatten().copied().collect();
        if pinning {
            all.extend(self.pin_keys.taken());
        }
        crate::native::set_trigger_box(out, &all);
        let for_now = (crate::native::active_actions_number(), took);
        if self.conflicts_for != Some(for_now) {
            self.conflicts_for = Some(for_now);
            self.scene.conflicts = conflicts(&took);
            self.read_pin_keys();
        }
        self.scene.values = out.map(|v| (v.unwrap_or(0.0) * 100.0).round() as u8);
    }

    /// The pin's keys from the bindings file, which the menu may have changed.
    fn read_pin_keys(&mut self) {
        let keys = crate::native::bindings_text().map(|text| PinKeys::read(&text)).unwrap_or_default();
        let means = |wheel: u8| i32::from(keys.up.contains(&wheel)) - i32::from(keys.down.contains(&wheel));
        WHEEL_UP_MEANS.store(means(WHEEL_UP), Relaxed);
        WHEEL_DOWN_MEANS.store(means(WHEEL_DOWN), Relaxed);
        self.scene.pin_hint = keys.hint();
        self.pin_keys = keys;
    }

    fn open_box(&mut self) {
        self.open = true;
        self.hidden = false;
        WORKING.store(true, Relaxed);
        self.scene.open_key = format!("Shift+{}", binds::shown_name(crate::standalone::menu_key()));
        // What is down now (the click on the prompt, the keys of the shortcut) is not a trigger's yet.
        self.ignored = (1u8..=6).filter(|&k| mouse_button(k) && async_down(k)).chain(self.keys.iter().copied()).collect();
        self.runs = Default::default();
        self.last = None;
        self.conflicts_for = None;
        lock(&EVENTS).clear();
        WHEEL.store(0, Relaxed);
        crate::native::take_box_motion();
        OPEN.store(true, Relaxed);
        tracing::info!(link = self.scene.link, "native input: trigger box open");
        self.show();
    }

    fn close(&mut self) {
        self.open = false;
        OPEN.store(false, Relaxed);
        (self.drag, self.wait, self.scene.waiting, self.scene.under) = (None, None, None, None);
        GRAB.store(false, Relaxed);
        HOVER.store(false, Relaxed);
        // Keep working: hidden whole, the triggers and their keys still the box's.
        self.hidden = self.scene.keep;
        if !self.hidden {
            WORKING.store(false, Relaxed);
            self.runs.iter_mut().for_each(Run::reset);
            crate::native::set_trigger_box([None; 2], &[]);
        }
        tracing::info!(hidden = self.hidden, "native input: trigger box closed");
        if std::mem::take(&mut self.dirty) {
            save(&self.scene);
        }
        let mut shown = lock(&SHOWN);
        *shown = (shown.0 + 1, None);
    }

    fn show(&self) {
        let mut shown = lock(&SHOWN);
        *shown = (shown.0 + 1, self.open.then(|| self.scene.clone()));
    }

    fn mouse(&mut self, event: Event, now: Instant) {
        let place = self.scene.place;
        let g = geo(event.size, place, self.scene.wide(), self.scene.tall());
        let at = ((event.at.0 - g.x) / g.k, (event.at.1 - g.y) / g.k);
        match event.act {
            Act::Lost => {
                self.drag = None;
                self.scene.under = None;
            }
            Act::Move => {
                match self.drag {
                    Some(Drag::Title(gx, gy)) => {
                        let room = ((event.size.0 - W * g.k).max(1.0), (event.size.1 - H * g.k).max(1.0));
                        self.scene.place = Some([((event.at.0 - gx) / room.0).clamp(0.0, 1.0), ((event.at.1 - gy) / room.1).clamp(0.0, 1.0)]);
                        self.dirty = true;
                    }
                    Some(Drag::Handle(i, top, off)) => self.handle(i, top, at, off),
                    Some(Drag::Ring(i)) => self.pin_at(i, at),
                    Some(Drag::HelpBar(grip)) => self.scroll_to_thumb(at.1 - grip),
                    _ => {}
                }
                self.scene.under = if HOVER.load(Relaxed) || self.drag.is_some() { self.scene.spot(at) } else { None };
            }
            Act::Press(vk) if self.wait.is_some() => {
                // The left button on the chip awaited does not bind itself; anything else is the key.
                if !(vk == LMB && self.scene.waiting.is_some_and(|i| self.scene.spot(at) == Some(Spot::Chip(i)))) {
                    self.give(vk);
                }
            }
            Act::Press(LMB) => {
                let grip = (event.at.0 - g.x, event.at.1 - g.y);
                if let Some(spot) = self.scene.spot(at) {
                    self.press(spot, at, grip, now);
                }
            }
            Act::Press(RMB) => {
                if let Some(Spot::Chip(i)) = self.scene.spot(at) {
                    self.unbind(i);
                }
            }
            Act::Press(_) => {}
            Act::Release(LMB) => {
                if matches!(self.drag, Some(Drag::Close)) && self.scene.spot(at) == Some(Spot::Close) {
                    self.drag = None;
                    self.close();
                    return;
                }
                self.drag = None;
            }
            Act::Release(_) => {}
            Act::Wheel(delta) => {
                let notches = delta.signum();
                let big = self.pin_keys.big.iter().any(|&k| key_held(k, &self.keys));
                match self.scene.spot(at) {
                    Some(Spot::Ring(i) | Spot::Handle(i, _)) => {
                        let s = &mut self.scene.setups[i];
                        s.set_pin(i32::from(s.pin) + notches * if big { 5 } else { 1 });
                        self.edited(i);
                    }
                    Some(Spot::Number(i)) => {
                        self.scene.setups[i].nudge(notches, big);
                        self.edited(i);
                    }
                    Some(Spot::HelpBar | Spot::Blank) if at.0 >= W => {
                        self.scene.help_scroll = (self.scene.help_scroll - notches as f32 * 45.0).clamp(0.0, help_max());
                    }
                    _ => {}
                }
            }
        }
    }

    fn press(&mut self, spot: Spot, at: (f32, f32), grip: (f32, f32), now: Instant) {
        match spot {
            Spot::Title => self.drag = Some(Drag::Title(grip.0, grip.1)),
            Spot::Close => self.drag = Some(Drag::Close),
            Spot::Mini => {
                self.scene.minimised = !self.scene.minimised;
                self.scene.under = None;
            }
            Spot::Help => {
                self.scene.help = !self.scene.help;
                self.dirty = true;
            }
            Spot::Keep => {
                self.scene.keep = !self.scene.keep;
                self.dirty = true;
            }
            Spot::Link => {
                self.scene.link = !self.scene.link;
                if self.scene.link {
                    // The right one's settings for both, as the box draws them.
                    let s = &self.scene.setups;
                    self.scene.setups[0] = s[0].mirrored(&s[1]);
                }
                self.runs = Default::default();
                self.dirty = true;
            }
            Spot::Chip(i) => {
                self.wait = Some((now, self.keys.clone()));
                self.scene.waiting = Some(i);
            }
            Spot::Reset(i) => {
                self.scene.setups[i].key = Some([LMB, RMB][i]);
                self.dirty = true;
            }
            Spot::Unbind(i) => self.unbind(i),
            Spot::Check(i) => {
                self.scene.setups[i].on = !self.scene.setups[i].on;
                self.dirty = true;
            }
            Spot::Latch(i) => {
                self.scene.setups[i].latch = !self.scene.setups[i].latch;
                self.edited(i);
            }
            Spot::Mode(i, m) => {
                self.scene.setups[i].mode = m;
                self.edited(i);
            }
            Spot::Handle(i, top) => {
                let s = &self.scene.setups[i];
                let was = f32::from(if top { s.max } else { s.min });
                self.drag = Some(Drag::Handle(i, top, was - ring_share(at, centre(i)) * 100.0));
            }
            Spot::Ring(i) => {
                self.drag = Some(Drag::Ring(i));
                self.pin_at(i, at);
            }
            Spot::HelpBar => {
                let thumb = help_thumb(self.scene.help_scroll, help_max(), help_bottom(self.scene.tall()));
                // On the thumb it is held where it was taken; on the track the thumb's middle jumps there.
                let grip = if at.1 >= thumb.1 && at.1 < thumb.3 { at.1 - thumb.1 } else { (thumb.3 - thumb.1) / 2.0 };
                self.drag = Some(Drag::HelpBar(grip));
                self.scroll_to_thumb(at.1 - grip);
            }
            Spot::Number(_) | Spot::Blank => {}
        }
    }

    /// The help scrolled so that its thumb's top is at `top`.
    fn scroll_to_thumb(&mut self, top: f32) {
        let max = help_max();
        let bottom = help_bottom(self.scene.tall());
        let (bar, thumb) = (help_bar(bottom), help_thumb(0.0, max, bottom));
        let room = (bar.3 - bar.1) - (thumb.3 - thumb.1);
        self.scene.help_scroll = if room > 0.0 { ((top - bar.1) / room).clamp(0.0, 1.0) * max } else { 0.0 };
    }

    fn handle(&mut self, i: usize, top: bool, at: (f32, f32), off: f32) {
        let share = ring_share(at, centre(i));
        // At an end of the ring (or past it, in the gap) the handle is at that end, wherever it was taken.
        let to = if share >= 0.99 { 100 } else if share <= 0.01 { 0 } else { (share * 100.0 + off).round() as i32 };
        let s = &mut self.scene.setups[i];
        if top { s.set_max(to) } else { s.set_min(to) }
        self.edited(i);
    }

    fn pin_at(&mut self, i: usize, at: (f32, f32)) {
        let to = (ring_share(at, centre(i)) * 100.0).round() as i32;
        self.scene.setups[i].set_pin(to);
        self.edited(i);
    }

    /// Trigger `i`'s settings changed: with Link, the other's are the same.
    fn edited(&mut self, i: usize) {
        if self.scene.link {
            let other = self.scene.setups[1 - i].mirrored(&self.scene.setups[i]);
            self.scene.setups[1 - i] = other;
        }
        self.dirty = true;
    }

    fn unbind(&mut self, i: usize) {
        self.scene.setups[i].key = None;
        self.stop_waiting();
        self.dirty = true;
    }

    fn give(&mut self, vk: u8) {
        if let Some(i) = self.scene.waiting
            && vk != ESCAPE
        {
            self.scene.setups[i].key = Some(vk);
            // Not a trigger's press until let go.
            self.ignored.push(vk);
            self.dirty = true;
        }
        self.stop_waiting();
    }

    fn stop_waiting(&mut self) {
        (self.wait, self.scene.waiting) = (None, None);
    }
}

/// The game's actions on now that the keys `took` take from it, a line per key: by-name lines only (`INPUT_...`,
/// `Axis INPUT_...`). A pad button's line (`RT = Mouse1`) is left out: which actions are on that button now is not
/// known here, and on a trigger's own button the box's trigger is the same one.
fn conflicts(took: &[Option<u8>; 2]) -> Vec<String> {
    let mut keys: Vec<u8> = took.iter().flatten().copied().collect();
    keys.dedup();
    if keys.is_empty() {
        return Vec::new();
    }
    let rows = binds::rows();
    let hash = |line: &str| {
        let name = line.trim();
        let name = name.strip_prefix("Axis ").or_else(|| name.strip_prefix("AXIS ")).unwrap_or(name).trim();
        let upper = name.to_ascii_uppercase();
        if !upper.starts_with("INPUT_") {
            return None;
        }
        Some(upper.strip_prefix("INPUT_0X").and_then(|h| u32::from_str_radix(h, 16).ok()).unwrap_or_else(|| crate::native_actions::joaat(name)))
    };
    keys.iter()
        .filter_map(|&vk| {
            let mut labels: Vec<String> = Vec::new();
            for row in &rows {
                let on_key = row.keys.iter().any(|k| {
                    let (alone, with) = binds::bare(k);
                    with.is_empty() && key_of(alone) == Some(vk)
                });
                if on_key && row.lines.iter().filter_map(|l| hash(l)).any(crate::native::action_active) && !labels.contains(&row.label) {
                    labels.push(row.label.clone());
                }
            }
            (!labels.is_empty()).then(|| format!("{}: {}", binds::cap_text(&binds::shown_name(vk)), labels.join(", ")))
        })
        .take(3)
        .collect()
}

fn async_down(vk: u8) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    // SAFETY: a plain query.
    unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }
}

/// A key by the name the box saves it under.
fn key_of(name: &str) -> Option<u8> {
    let name = name.trim();
    let alias = [("LMB", 1), ("RMB", 2), ("MMB", 4)].iter().find(|(a, _)| a.eq_ignore_ascii_case(name));
    if let Some(&(_, vk)) = alias {
        return Some(vk);
    }
    (1u8..=254).find(|&vk| binds::key_name(vk).eq_ignore_ascii_case(name))
}

/// The window's pin, gone since: its line is taken out at the next save.
const OLD_LINE: &str = "TriggerBoxPinned";

const LINES: [&str; 5] = ["TriggerBoxLT", "TriggerBoxRT", "TriggerBoxLink", "TriggerBoxKeepWorking", "TriggerBoxPlace"];

fn setup_line(s: &Setup) -> String {
    format!(
        "{}, {}, {}, {}-{}, {}, {}, {}, {}, {}",
        if s.on { "on" } else { "off" },
        s.key.map_or("none".to_owned(), binds::key_name),
        s.mode.name(),
        s.min,
        s.max,
        s.pin,
        if s.latch { "latch" } else { "hold" },
        s.speed,
        s.rate,
        s.reach
    )
}

fn read_setup(value: &str, mut s: Setup) -> Setup {
    let parts: Vec<&str> = value.split(',').map(str::trim).collect();
    let num = |i: usize| parts.get(i).and_then(|p| p.parse::<i32>().ok());
    if let Some(&on) = parts.first() {
        s.on = !on.eq_ignore_ascii_case("off");
    }
    if let Some(&key) = parts.get(1) {
        s.key = if key.eq_ignore_ascii_case("none") { None } else { key_of(key).or(s.key) };
    }
    if let Some(m) = parts.get(2).and_then(|m| Mode::parse(m)) {
        s.mode = m;
    }
    if let Some((lo, hi)) = parts.get(3).and_then(|r| r.split_once('-'))
        && let (Ok(lo), Ok(hi)) = (lo.trim().parse::<i32>(), hi.trim().parse::<i32>())
    {
        s.set_max(100);
        s.set_min(lo);
        s.set_max(hi);
    }
    if let Some(pin) = num(4) {
        s.set_pin(pin);
    }
    if let Some(&l) = parts.get(5) {
        s.latch = l.eq_ignore_ascii_case("latch");
    }
    if let Some(v) = num(6) {
        s.speed = v.clamp(model::SPEEDS.0.into(), model::SPEEDS.1.into()) as u16;
    }
    if let Some(v) = num(7) {
        s.rate = v.clamp(model::RATES.0.into(), model::RATES.1.into()) as u8;
    }
    if let Some(v) = num(8) {
        s.reach = v.clamp(model::REACHES.0.into(), model::REACHES.1.into()) as u16;
    }
    s
}

fn value_of<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (n, v) = line.split(['#', ';']).next()?.split_once('=')?;
        n.trim().eq_ignore_ascii_case(name).then_some(v.trim())
    })
}

fn read_scene(text: &str, scene: &mut Scene) {
    let base = Scene::default();
    for i in 0..2 {
        scene.setups[i] = value_of(text, LINES[i]).map_or_else(|| base.setups[i].clone(), |v| read_setup(v, base.setups[i].clone()));
    }
    scene.link = value_of(text, LINES[2]).is_none_or(|v| v != "0");
    scene.keep = value_of(text, LINES[3]).is_some_and(|v| v == "1");
    scene.place = value_of(text, LINES[4]).and_then(|v| {
        let (x, y) = v.split_once(',')?;
        let share = |v: &str| v.trim().parse::<f32>().ok().filter(|v| (0.0..=1.0).contains(v));
        Some([share(x)?, share(y)?])
    });
}

fn with_scene(text: &str, scene: &Scene) -> String {
    let mut values = vec![setup_line(&scene.setups[0]), setup_line(&scene.setups[1]), u8::from(scene.link).to_string(), u8::from(scene.keep).to_string()];
    if let Some([x, y]) = scene.place {
        values.push(format!("{x:.4}, {y:.4}"));
    }
    let mut lines: Vec<String> = text.lines().filter(|l| value_of(l, OLD_LINE).is_none()).map(str::to_owned).collect();
    let mut first = true;
    for (name, value) in LINES.iter().zip(values) {
        let line = format!("{name} = {value}");
        match lines.iter().position(|l| value_of(l, name).is_some()) {
            Some(at) => lines[at] = line,
            None => {
                if std::mem::take(&mut first) {
                    lines.extend([String::new(), "# The trigger simulator (Shift + the menu's key), as it was last set. On / off, key, mode, range, pin, hold / latch, ramp speed, pulse rate, depth reach.".to_owned()]);
                }
                lines.push(line);
            }
        }
    }
    lines.join("\n") + "\n"
}

fn options() -> Option<std::path::PathBuf> {
    crate::standalone::dir().map(|d| d.join("native-input.ini"))
}

fn load(scene: &mut Scene) {
    if let Some(text) = options().and_then(|p| std::fs::read_to_string(p).ok()) {
        read_scene(&text, scene);
    }
}

fn save(scene: &Scene) {
    let Some(path) = options() else { return };
    let before = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return,
    };
    if let Err(e) = std::fs::write(&path, with_scene(&before, scene)) {
        tracing::warn!(error = %e, "the trigger simulator's settings were not saved");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_keys_follow_the_bindings() {
        let none = PinKeys::read("");
        assert_eq!((none.hint(), none.taken().count()), ("Wheel 1%  (Shift 5%)".to_owned(), 0));
        let keys = PinKeys::read("TriggerBoxPinUp = Up\nTriggerBoxPinDown = Down\nTriggerBoxBigStep = none\n");
        assert_eq!((keys.up.clone(), keys.down.clone(), keys.big.clone()), (vec![0x26], vec![0x28], vec![]));
        assert_eq!(keys.taken().collect::<Vec<_>>(), vec![0x26, 0x28]);
    }

    /// `PANEL_PICTURES` names a folder: the box as drawn, to look at.
    #[test]
    fn every_state_is_painted() {
        let help = Scene { help: true, conflicts: vec!["RMB: Focus, Menu back".to_owned()], ..Scene::default() };
        let mini = Scene { minimised: true, ..Scene::default() };
        for (name, scene) in [("box", Scene::default()), ("box-help", help), ("box-mini", mini)] {
            let p = look::paint(&scene, 1.5).unwrap();
            assert_eq!(p.pixels.len(), (p.width * p.height) as usize);
            let Some(dir) = std::env::var_os("PANEL_PICTURES") else { continue };
            let mut out = format!("P6\n{} {}\n255\n", p.width, p.height).into_bytes();
            out.extend(p.pixels.iter().flat_map(|c| [c[2], c[1], c[0]]));
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.ppm")), out).unwrap();
        }
    }

    #[test]
    fn the_ring_goes_clockwise_from_the_bottom_left_over_the_top() {
        let c = (0.0, 0.0);
        for share in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let at = on_ring(share, 10.0, c);
            assert!((ring_share(at, c) - share).abs() < 1e-4, "{share}");
        }
        assert!(on_ring(0.5, 10.0, c).1 < -9.9, "the middle is at the top");
        assert_eq!(ring_share((-1.0, 10.0), c), 0.0, "the gap's left half is the bottom");
        assert_eq!(ring_share((1.0, 10.0), c), 1.0, "its right half the top");
    }

    #[test]
    fn the_settings_are_saved_and_read_back() {
        let mut scene = Scene::default();
        scene.setups[1] = Setup { mode: Mode::Ramp, min: 22, max: 38, pin: 30, latch: true, speed: 150, key: Some(0x51), ..Setup::new(RMB) };
        scene.setups[0].on = false;
        scene.setups[0].key = None;
        (scene.link, scene.keep, scene.place) = (false, true, Some([0.25, 0.5]));
        let text = with_scene("MenuKey = F2\nTriggerBoxPinned = 1\n", &scene);
        assert!(text.starts_with("MenuKey = F2\n") && !text.contains(OLD_LINE));
        let mut back = Scene::default();
        read_scene(&text, &mut back);
        assert_eq!((back.setups, back.link, back.keep, back.place), (scene.setups.clone(), false, true, Some([0.25, 0.5])));
        assert_eq!(with_scene(&text, &scene), text, "saved again in place");
    }

    #[test]
    fn with_nothing_saved_both_triggers_are_on_and_linked_on_the_mouse() {
        let mut scene = Scene::default();
        read_scene("", &mut scene);
        assert!(scene.link && scene.setups.iter().all(|s| s.on));
        assert_eq!(scene.setups.clone().map(|s| s.key), [Some(LMB), Some(RMB)]);
    }

    #[test]
    fn the_spots_are_found() {
        let scene = Scene::default();
        assert_eq!(scene.spot((20.0, 20.0)), Some(Spot::Title));
        assert_eq!(scene.spot(((CLOSE.0 + CLOSE.2) / 2.0, 20.0)), Some(Spot::Close));
        for i in 0..2 {
            assert_eq!(scene.spot((chip(i).0 + 5.0, 60.0)), Some(Spot::Chip(i)));
            assert!(group(i) > card(i).0 && unbind(i).2 <= card(i).2, "each key is over its own card");
        }
        let top = on_ring(1.0, HANDLE_R, centre(0));
        assert_eq!(scene.spot(top), Some(Spot::Handle(0, true)));
        let mid = on_ring(0.5, RING_R, centre(1));
        assert_eq!(scene.spot(mid), Some(Spot::Ring(1)));
        assert_eq!(scene.spot((mode(0, 2).0 + 2.0, 260.0)), Some(Spot::Mode(0, Mode::Depth)));
        assert_eq!(scene.spot((W + 10.0, 10.0)), None, "the help is shut");
    }
}
