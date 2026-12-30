//! `PhoneOnly = 1`: the phone by touch and nothing else of the mod, beside whatever keyboard and mouse the player
//! has: the launcher's own, TrueKeys, or a controller.
//!
//! The screen itself is `larp_hle::mouselook::phone`, as ever. What native input does for it otherwise is done here
//! without it: telling that the phone is out, the mouse (`crate::phone_mouse`), and the presses. The title asks for
//! an action's value in one function, for its value the frame before in another and for its pressed bit in a third;
//! while we press an action they are given a copy of it with the press in it. No key or pad button is made up:
//! TrueKeys, for one, would take that for a controller in use.

use std::cell::UnsafeCell;
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use larp_hle::mouselook::phone as touch;
use larp_hle::standalone::{MenuAct, menu_key, menu_mouse, menu_open, turn_menu};
use larp_loader::callhook::{self, Regs};

use crate::native_input::{CONTROL_SIZE, CONTROLS_COUNT, action_hash, copy, mapping_candidates, phone_out, rd_u32, rd_u64};
use crate::phone_mouse::{self, LEFT, MIDDLE, RIGHT};

/// `(state, entry, flags)`: an action's value now; its value the frame before. The state is in the action, at [`STATE`].
const VALUE: usize = 0x4db_8640;
const VALUE_BEFORE: usize = 0x501_bd10;
const VALUE_PROLOGUE: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28];
const STATE: u64 = 0xd0;
/// `(action)`: its pressed bit.
const PRESSED: usize = 0x7c_cb90;
const PRESSED_PROLOGUE: [u8; 5] = [0x53, 0x48, 0x83, 0xec, 0x20];
/// The title's frames, counted.
const FRAME: usize = 0xa95_835c;

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(usize)]
enum Press {
    Up,
    Down,
    Left,
    Right,
    Accept,
    Cancel,
}

/// Every press and the actions it is: those of the phone's apps and of the menus they open.
const ACTIONS: [(Press, &str); 15] = [
    (Press::Up, "INPUT_GAME_MENU_UP"),
    (Press::Up, "INPUT_FRONTEND_UP"),
    (Press::Down, "INPUT_GAME_MENU_DOWN"),
    (Press::Down, "INPUT_FRONTEND_DOWN"),
    (Press::Left, "INPUT_GAME_MENU_LEFT"),
    (Press::Left, "INPUT_FRONTEND_LEFT"),
    (Press::Right, "INPUT_GAME_MENU_RIGHT"),
    (Press::Right, "INPUT_FRONTEND_RIGHT"),
    (Press::Accept, "INPUT_GAME_MENU_ACCEPT"),
    (Press::Accept, "INPUT_FRONTEND_ACCEPT"),
    (Press::Accept, "INPUT_FRONTEND_RDOWN"),
    (Press::Cancel, "INPUT_GAME_MENU_CANCEL"),
    (Press::Cancel, "INPUT_FRONTEND_CANCEL"),
    (Press::Cancel, "INPUT_FRONTEND_RRIGHT"),
    (Press::Cancel, "INPUT_CELLPHONE_CANCEL"),
];
/// Where each of them is in the title's memory; 0: not known yet.
static AT: [AtomicU64; ACTIONS.len()] = [const { AtomicU64::new(0) }; ACTIONS.len()];

const NONE: usize = usize::MAX;
/// What is pressed ([`Press`]), and in which frames: from the first up to the second.
static PRESS: AtomicUsize = AtomicUsize::new(NONE);
static FROM: AtomicU32 = AtomicU32::new(0);
static TO: AtomicU32 = AtomicU32::new(0);
static BASE: AtomicUsize = AtomicUsize::new(0);

/// The title is mapped at `base` and does not run yet.
pub fn install(base: usize) {
    BASE.store(base, Relaxed);
    let hooks: [(usize, &[u8], callhook::Before); 3] = [
        (VALUE, &VALUE_PROLOGUE, value_asked),
        (VALUE_BEFORE, &VALUE_PROLOGUE, value_before_asked),
        (PRESSED, &PRESSED_PROLOGUE, pressed_asked),
    ];
    for (at, prologue, before) in hooks {
        // SAFETY: the title's image, before it runs; whole instructions each.
        if let Err(e) = unsafe { callhook::hook_entry(base + at, prologue, before) } {
            tracing::error!("phone only: not in, the title's actions cannot be pressed ({e})");
            return;
        }
    }
    if !phone_mouse::install() {
        return;
    }
    larp_hle::mouselook::install_phone(base);
    match std::thread::Builder::new().name("native input: phone".into()).spawn(move || run(base)) {
        Ok(_) => tracing::info!("phone only: the mouse is a finger on the phone; the rest of the input is left alone"),
        Err(e) => tracing::error!("phone only: no thread for the phone: {e}"),
    }
}

fn frame() -> u32 {
    // SAFETY: the mapped title's data.
    unsafe { ((BASE.load(Relaxed) + FRAME) as *const u32).read_volatile() }
}

/// Whether `frame` is one of those from `from` up to `to`. The count goes round.
fn within(frame: u32, from: u32, to: u32) -> bool {
    frame.wrapping_sub(from) < to.wrapping_sub(from)
}

/// Whether we press the action at `at` in this frame, or did in the one before.
fn is_pressed(at: u64, before: bool) -> bool {
    let press = PRESS.load(Relaxed);
    if press == NONE || !(0..ACTIONS.len()).any(|i| ACTIONS[i].0 as usize == press && AT[i].load(Relaxed) == at) {
        return false;
    }
    within(frame().wrapping_sub(u32::from(before)), FROM.load(Relaxed), TO.load(Relaxed))
}

/// An action's entry: its value is at 4, the one before at 0xc.
const ROW: usize = 48;
const ROWS: usize = 8;

/// What a thread's question is answered from: the function is done with it before the thread asks again.
#[repr(C, align(16))]
struct Copied {
    action: [u8; CONTROL_SIZE],
    rows: [u8; ROW * ROWS],
}

thread_local! {
    static COPIED: UnsafeCell<Copied> = const { UnsafeCell::new(Copied { action: [0; CONTROL_SIZE], rows: [0; ROW * ROWS] }) };
}

unsafe extern "C" fn value_asked(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers.
    unsafe { answer(&mut *regs, false) };
}
unsafe extern "C" fn value_before_asked(regs: *mut Regs) {
    // SAFETY: as above.
    unsafe { answer(&mut *regs, true) };
}

/// Puts a copy with the press in it in place of the state in `rcx`, if that action is pressed.
///
/// # Safety
/// `regs` are those of one of the two functions as the title calls it.
unsafe fn answer(regs: &mut Regs, before: bool) {
    /// What of the state the two functions read.
    const READ: usize = 0x50;
    let (state, entry) = (regs.rcx, regs.rdx as u32 as usize);
    if PRESS.load(Relaxed) == NONE || state < STATE || !is_pressed(state - STATE, before) {
        return;
    }
    let Ok(copied) = COPIED.try_with(UnsafeCell::get) else { return };
    // SAFETY: a live action of the title's, whose own thread asks for it; the copy is this thread's alone.
    unsafe {
        let count = ((state + 4) as *const u32).read_unaligned() as usize;
        let rows = ((state + 8) as *const u64).read_unaligned();
        if entry >= count.min(ROWS) || rows == 0 {
            return;
        }
        let (to, to_rows) = ((&raw mut (*copied).action).cast::<u8>(), (&raw mut (*copied).rows).cast::<u8>());
        std::ptr::copy_nonoverlapping(state as *const u8, to, READ);
        let row = to_rows.add(entry * ROW);
        std::ptr::copy_nonoverlapping((rows as *const u8).add(entry * ROW), row, ROW);
        row.add(if before { 0xc } else { 4 }).cast::<f32>().write_unaligned(1.0);
        to.add(8).cast::<u64>().write_unaligned(to_rows as u64);
        regs.rcx = to as u64;
    }
}

unsafe extern "C" fn pressed_asked(regs: *mut Regs) {
    /// The action's bits; the lowest is the press.
    const BITS: usize = 0x158;
    // SAFETY: `callhook`'s saved registers.
    let regs = unsafe { &mut *regs };
    if PRESS.load(Relaxed) == NONE || !is_pressed(regs.rcx, false) {
        return;
    }
    let Ok(copied) = COPIED.try_with(UnsafeCell::get) else { return };
    // SAFETY: as in [`answer`].
    unsafe {
        let to = (&raw mut (*copied).action).cast::<u8>();
        std::ptr::copy_nonoverlapping(regs.rcx as *const u8, to, CONTROL_SIZE);
        *to.add(BITS) |= 1;
        regs.rcx = to as u64;
    }
}

#[derive(Debug, PartialEq)]
enum Step {
    Nothing,
    Begin(Press),
    End,
    /// The last one is over for everybody.
    Clear,
}

/// The presses, one after another.
#[derive(Default)]
struct Presses {
    waiting: VecDeque<Press>,
    since: Option<Instant>,
    /// When the last one ended, until it is cleared.
    ended: Option<Instant>,
}

impl Presses {
    /// How long one is, at least, and how many frames for a slow game; then the gap.
    const LONG: Duration = Duration::from_millis(50);
    const FRAMES: u32 = 3;
    const GAP: Duration = Duration::from_millis(50);
    /// The title's frames do not go on: it loads something.
    const STUCK: Duration = Duration::from_secs(1);

    fn add(&mut self, press: Press) {
        if self.waiting.len() < 4 {
            self.waiting.push_back(press);
        }
    }

    /// `frames`: how many the press under way has had.
    fn step(&mut self, now: Instant, frames: u32) -> Step {
        if let Some(since) = self.since {
            let age = now.duration_since(since);
            if (age < Self::LONG || frames < Self::FRAMES) && age < Self::STUCK {
                return Step::Nothing;
            }
            (self.since, self.ended) = (None, Some(now));
            return Step::End;
        }
        if let Some(ended) = self.ended {
            if now.duration_since(ended) < Self::GAP {
                return Step::Nothing;
            }
            self.ended = None;
            return Step::Clear;
        }
        let Some(press) = self.waiting.pop_front() else { return Step::Nothing };
        self.since = Some(now);
        Step::Begin(press)
    }

    fn feed(&mut self, now: Instant) {
        /// A press has no end yet.
        const OPEN: u32 = 1 << 30;
        let frame = frame();
        // From and up to the next frame, so that all of one frame sees the same.
        let next = frame.wrapping_add(1);
        let had = next.wrapping_sub(FROM.load(Relaxed));
        match self.step(now, had) {
            Step::Nothing => {}
            Step::Begin(press) => {
                FROM.store(next, Relaxed);
                TO.store(next.wrapping_add(OPEN), Relaxed);
                PRESS.store(press as usize, Relaxed);
            }
            Step::End => TO.store(next, Relaxed),
            Step::Clear => PRESS.store(NONE, Relaxed),
        }
    }
}

/// The actions on now, by name hash, as native input tells them (`native_input::bind_keyboard`); and notes where ours
/// are ([`AT`]).
fn actions_on(base: usize) -> HashSet<u32> {
    static OURS: OnceLock<[u32; ACTIONS.len()]> = OnceLock::new();
    let mut on = HashSet::new();
    let Some(head) = copy((base + CONTROLS_COUNT) as u64, 12) else { return on };
    let (count, controls) = (rd_u32(&head, 0) as usize, rd_u64(&head, 4));
    if count == 0 || count >= 100_000 {
        return on;
    }
    let Some(all) = copy(controls, count * CONTROL_SIZE) else { return on };
    let name = |control: usize| rd_u32(&all, control * CONTROL_SIZE + 0x128);
    let ours = OURS.get_or_init(|| ACTIONS.map(|a| action_hash(a.1)));
    for control in 0..count {
        if let Some(i) = ours.iter().position(|&hash| hash == name(control)) {
            AT[i].store(controls + (control * CONTROL_SIZE) as u64, Relaxed);
        }
    }
    for mapping in mapping_candidates(base as u64, &all, count) {
        let Some(m) = copy(mapping, 0x48) else { continue };
        let control = usize::from(u16::from_le_bytes([m[0x18], m[0x19]]));
        if control < count && m[0x41] == 1 {
            on.insert(name(control));
        }
    }
    on
}

/// The menu's pointer, in pixels of the game's picture.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pointer {
    at: (f32, f32),
    /// Windows' own is hidden, so we draw one.
    ours: bool,
}

impl Pointer {
    /// Where it is now. `cursor`: Windows' own, if it shows. It does in the title's menus before a game is loaded,
    /// where a launcher may not read the raw mouse, so that there is no `motion` either.
    fn moved(was: Option<Self>, cursor: Option<(f32, f32)>, motion: (i32, i32), (wide, high): (f32, f32)) -> Self {
        let (x, y) = cursor.unwrap_or_else(|| match was {
            Some(Self { at: (x, y), .. }) => (x + motion.0 as f32 * high / 1080.0, y + motion.1 as f32 * high / 1080.0),
            None => (wide / 2.0, high / 2.0),
        });
        Self { at: (x.clamp(0.0, wide - 1.0), y.clamp(0.0, high - 1.0)), ours: cursor.is_none() }
    }
}

/// `None`: the menu is closed.
static POINTER: Mutex<Option<Pointer>> = Mutex::new(None);

/// Where to draw a pointer, if there is to be one of ours.
pub fn pointer() -> Option<(i32, i32)> {
    let pointer = (*POINTER.lock().unwrap_or_else(PoisonError::into_inner))?;
    pointer.ours.then_some((pointer.at.0 as i32, pointer.at.1 as i32))
}

/// The left and the right button.
#[derive(Clone, Copy, Default)]
struct Buttons([bool; 2]);

/// The menu: its key, and the mouse on it. The window's own pointer may be hidden and held in the middle by whoever
/// has the game's mouse; the menu has one of its own then (`crate::overlay`).
fn menu(window: *mut std::ffi::c_void, (wide, high): (i32, i32), was: Buttons, is: Buttons) {
    let size = (wide as f32, high as f32);
    turn_menu(phone_mouse::down(u32::from(menu_key())));
    let mut pointer = POINTER.lock().unwrap_or_else(PoisonError::into_inner);
    if !menu_open() {
        *pointer = None;
        return;
    }
    let now = Pointer::moved(*pointer, crate::window::cursor(window), phone_mouse::motion(), size);
    let (before, at) = (pointer.replace(now), now.at);
    if before.is_none_or(|b| b.at != at) {
        menu_mouse(MenuAct::Move, at, size);
    }
    for (i, key) in [LEFT as u8, RIGHT as u8].into_iter().enumerate() {
        if is.0[i] != was.0[i] {
            menu_mouse(if is.0[i] { MenuAct::Press(key) } else { MenuAct::Release(key) }, at, size);
        }
    }
    let notches = phone_mouse::notches();
    if notches != 0 {
        menu_mouse(MenuAct::Wheel(notches * 120), at, size);
    }
}

/// The finger: the mouse moves it, the left button taps or drags, the wheel scrolls, the right one goes back.
fn finger(look: bool, was: Buttons, is: Buttons, presses: &mut Presses) {
    if is.0[0] && !was.0[0] {
        touch::press();
    }
    if is.0[1] && !was.0[1] {
        presses.add(Press::Cancel);
    }
    if touch::tapped() {
        presses.add(Press::Accept);
    }
    let motion = if look { (0, 0) } else { phone_mouse::motion() };
    match touch::steer(motion, larp_hle::native::phone_step(), is.0[0]) {
        Some([x, _]) if x != 0 => presses.add(if x > 0 { Press::Right } else { Press::Left }),
        Some([_, y]) if y != 0 => presses.add(if y > 0 { Press::Down } else { Press::Up }),
        _ => {}
    }
    let notches = phone_mouse::notches();
    if notches != 0 {
        touch::wheel(notches);
    }
    let arrows = touch::arrows();
    for _ in 0..arrows.abs() {
        presses.add(if arrows > 0 { Press::Up } else { Press::Down });
    }
}

fn run(base: usize) {
    /// How often the mouse is read, and the phone looked for.
    const EVERY: Duration = Duration::from_millis(4);
    const LOOK: Duration = Duration::from_millis(100);
    let (mut out, mut looked, mut shown) = (false, Instant::now(), false);
    let (mut was, mut presses) = (Buttons::default(), Presses::default());
    // The middle button is down, and went down with the phone out.
    let (mut middle_was, mut middle_fresh) = (false, false);
    loop {
        std::thread::sleep(EVERY);
        let now = Instant::now();
        presses.feed(now);
        let Some((window, size)) = crate::window::in_front() else {
            phone_mouse::hold(false, false);
            touch::lift();
            continue;
        };
        if !std::mem::replace(&mut shown, true) {
            crate::overlay::start();
        }
        phone_mouse::follow(window);
        if now.duration_since(looked) >= LOOK {
            looked = now;
            let on = actions_on(base);
            let is = phone_out(|a| on.contains(&action_hash(a)));
            if std::mem::replace(&mut out, is) != is {
                tracing::info!(out, "phone only: the phone");
            }
            touch::set_out(out);
            if out || menu_open() {
                phone_mouse::ask_if_nobody_did();
            }
        }
        let is = Buttons([LEFT, RIGHT].map(phone_mouse::down));
        menu(window, size, was, is);
        let in_menu = menu_open();
        let on_phone = !in_menu && out && touch::cursor();
        // As with the whole mod: the middle button gives the mouse back to the camera.
        // Not the press that took the phone out: that one moved the mouse for nothing on a camera not shown yet.
        let middle = phone_mouse::down(MIDDLE);
        middle_fresh = middle && (middle_fresh || !middle_was && on_phone);
        middle_was = middle;
        let look = on_phone && middle_fresh;
        larp_hle::mouselook::phone_look(look);
        phone_mouse::hold(in_menu || on_phone, in_menu || (on_phone && !look));
        if on_phone {
            finger(look, was, is, &mut presses);
        } else {
            touch::lift();
            presses.waiting.clear();
        }
        was = is;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_is_new_in_one_frame_only() {
        for start in [10u32, u32::MAX - 1] {
            let at = |n: u32| start.wrapping_add(n);
            let (from, to) = (at(2), at(5));
            let seen: Vec<(bool, bool)> = (0..7).map(|n| (within(at(n), from, to), within(at(n).wrapping_sub(1), from, to))).collect();
            assert_eq!(seen.iter().filter(|s| **s == (true, false)).count(), 1);
            assert_eq!(seen.iter().filter(|s| **s == (false, true)).count(), 1);
            assert_eq!(seen.iter().filter(|s| s.0).count(), 3);
        }
    }

    #[test]
    fn presses_follow_one_another_with_a_gap() {
        let (mut p, start) = (Presses::default(), Instant::now());
        let at = |ms: u64| start + Duration::from_millis(ms);
        p.add(Press::Accept);
        p.add(Press::Cancel);
        assert_eq!(p.step(at(0), 0), Step::Begin(Press::Accept));
        assert_eq!(p.step(at(49), 9), Step::Nothing);
        assert_eq!(p.step(at(60), 2), Step::Nothing, "a slow game has not seen it yet");
        assert_eq!(p.step(at(90), 3), Step::End);
        assert_eq!(p.step(at(100), 4), Step::Nothing);
        assert_eq!(p.step(at(140), 8), Step::Clear);
        assert_eq!(p.step(at(144), 8), Step::Begin(Press::Cancel));
        assert_eq!(p.step(at(1144), 0), Step::End, "it loads");
    }

    /// The copy has the press in it and the rest as it was; the title's own is left alone.
    #[test]
    fn the_copy_has_the_press_in_it() {
        let mut title = vec![0u8; 0x1000];
        let action = title.as_mut_ptr() as u64;
        let mut rows = [0.25f32; 24];
        let count = 2u32;
        title[0xd4..0xd8].copy_from_slice(&count.to_le_bytes());
        title[0xd8..0xe0].copy_from_slice(&(rows.as_mut_ptr() as u64).to_le_bytes());
        title[0xd0 + 0x45] = 1;
        title[0x158] = 2;
        // A title whose frames are counted here.
        let counter = Box::leak(Box::new(7u32)) as *const u32 as usize;
        BASE.store(counter.wrapping_sub(FRAME), Relaxed);
        AT[8].store(action, Relaxed);
        let ask = |rcx: u64, rdx: u64| Regs { r11: 0, r10: 0, r9: 0, r8: 0, rdx, rcx, rax: 0, flags: 0, ret: 0 };
        let value = |regs: &Regs, at: usize| {
            // SAFETY: the copy, or the rows above.
            unsafe {
                let rows = ((regs.rcx + 8) as *const u64).read_unaligned() as usize;
                ((rows + regs.rdx as usize * ROW + at) as *const f32).read_unaligned()
            }
        };
        // SAFETY: registers as the title's call would have them, over the buffers above.
        unsafe {
            let mut regs = ask(action + STATE, 1);
            value_asked(&mut regs);
            assert_eq!(regs.rcx, action + STATE, "nothing is pressed");

            FROM.store(7, Relaxed);
            TO.store(9, Relaxed);
            PRESS.store(Press::Accept as usize, Relaxed);
            value_asked(&mut regs);
            assert_ne!(regs.rcx, action + STATE);
            assert_eq!((value(&regs, 4), value(&regs, 0xc)), (1.0, 0.25));
            assert_eq!(((regs.rcx + 0x45) as *const u8).read(), 1);

            let mut regs = ask(action + STATE, 1);
            value_before_asked(&mut regs);
            assert_eq!(regs.rcx, action + STATE, "not in the frame before");
            let mut regs = ask(action + STATE, 2);
            value_asked(&mut regs);
            assert_eq!(regs.rcx, action + STATE, "there is no third entry");

            let mut regs = ask(action, 0);
            pressed_asked(&mut regs);
            assert_eq!(((regs.rcx + 0x158) as *const u8).read(), 3);
            let mut regs = ask(action + 0x160, 0);
            pressed_asked(&mut regs);
            assert_eq!(regs.rcx, action + 0x160, "another action");
            PRESS.store(NONE, Relaxed);
        }
        assert_eq!(title[0x158], 2);
        assert!(rows.iter().all(|&v| v == 0.25));
    }

    #[test]
    fn the_menus_pointer_is_windows_own_while_that_shows() {
        const SIZE: (f32, f32) = (7680.0, 2160.0);
        let hidden = Pointer::moved(None, None, (9, 9), SIZE);
        assert_eq!(hidden, Pointer { at: (3840.0, 1080.0), ours: true }, "it begins in the middle");
        let shown = Pointer::moved(Some(hidden), Some((7000.0, 50.0)), (0, 0), SIZE);
        assert_eq!(shown, Pointer { at: (7000.0, 50.0), ours: false }, "with no motion told");
        let hidden = Pointer::moved(Some(shown), None, (-10, 5), SIZE);
        assert_eq!(hidden, Pointer { at: (6980.0, 60.0), ours: true }, "on from there");
        assert_eq!(Pointer::moved(Some(hidden), Some((-400.0, 9000.0)), (0, 0), SIZE).at, (0.0, 2159.0), "another screen");
    }

    #[test]
    fn the_actions_are_named_once() {
        let hashes: HashSet<u32> = ACTIONS.iter().map(|a| action_hash(a.1)).collect();
        assert_eq!(hashes.len(), ACTIONS.len());
    }
}
