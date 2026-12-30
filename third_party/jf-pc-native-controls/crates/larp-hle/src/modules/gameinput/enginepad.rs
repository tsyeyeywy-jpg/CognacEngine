//! Darner's native version (`darner_native.dll`, since v2026.12.24) has the title's own controller functions replaced and never
//! calls `GameInputCreate`, so what the mod hands out there reaches nobody. Its replacements still give the title every button,
//! trigger and stick through four small functions of the title's ([`SET_BUTTON`] and the rest). They are taken here: what Darner
//! gives them is the launcher's pad for the hub ([`pad`]), and the title gets the hub's pad instead, with the mouse's and the
//! keys' presses on it. The keys are read from the table Darner fills for the title ([`keys`]).
//!
//! Read in Darner's source: native/crates/darner-input/src/engine.rs, release v2026.12.24.04.
//!
//! Tequila's native version (`tequila_native.dll`, v0.7.2) does the same: its `GameInputCreate` answers E_NOTIMPL, and its
//! `tequila-input` `engine.rs` calls the same functions in the same order (the buttons 2 to 15, both triggers, the left stick,
//! the right one) and replaces [`PRESSED_FREE_PAD`] with the same arguments. Read in its code. Its key tables stay empty while
//! its own keyboard is off, as the mod has it, so there the keys are the system's ([`gives_keys`]).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

use super::*;

type Object = *mut u8;

const SET_BUTTON: (usize, &[u8]) = (0x439_eeb0, &[0xb8, 1, 0, 0, 0]);
const SET_TRIGGER: (usize, &[u8]) = (0x439_eef0, &[0x56, 0x57, 0x48, 0x83, 0xec, 0x28]);
const SET_LEFT_STICK: (usize, &[u8]) = (0x1f_ec90, &[0x56, 0x48, 0x83, 0xec, 0x60]);
const SET_RIGHT_STICK: (usize, &[u8]) = (0x20c_d2b0, &[0x56, 0x48, 0x83, 0xec, 0x60]);
/// Which of the free pads was pressed, for the title to give to a player (the start screen). Darner's own is asked too.
const PRESSED_FREE_PAD: usize = 0x6a_ece0;
/// The first bytes of the title's own.
const PRESSED_FREE_PAD_OWN: [u8; 5] = [0x41, 0x57, 0x41, 0x56, 0x41];
const ENTRY_IS_ONE: usize = 0x6a_ec10;
const ENTRY_COPY: usize = 0x221_1310;
const ENTRY_SIZE: usize = 0x48;
/// In the title's book of pads: any button counts, not only one let go.
const BOOK_ANY: usize = 0x661;
/// The title's two key tables of 256 bytes, and which of them holds.
const KEY_TABLES: usize = 0x9ab_17e8;
const KEY_TABLE: usize = 0x9ab_1ae8;

/// The title's numbers for the buttons, in the order Darner gives them.
const BUTTONS: [(u32, u32); 14] = [
    (2, LEFT_SHOULDER),
    (3, RIGHT_SHOULDER),
    (4, Y),
    (5, B),
    (6, A),
    (7, X),
    (8, VIEW),
    (9, LEFT_STICK),
    (0xa, RIGHT_STICK),
    (0xb, MENU),
    (0xc, UP),
    (0xd, RIGHT),
    (0xe, DOWN),
    (0xf, LEFT),
];

/// The launchers' native versions that give the title its pad this way: their library, and their name for the log.
const HOSTS: [(&str, &str); 3] = [("darner_native.dll", DARNER), ("tequila_native.dll", "Tequila"), ("congac_native.dll", "Congac")];
const DARNER: &str = "Darner";
static HOST: std::sync::OnceLock<&str> = std::sync::OnceLock::new();

fn host_name() -> &'static str {
    HOST.get().copied().unwrap_or(DARNER)
}

/// The first of [`HOSTS`] that is `loaded`.
fn find_host(loaded: impl Fn(&str) -> bool) -> Option<&'static str> {
    HOSTS.iter().find(|h| loaded(h.0)).map(|h| h.1)
}

static ON: AtomicBool = AtomicBool::new(false);
static BASE: AtomicUsize = AtomicUsize::new(0);
/// The ways to the four functions themselves, and to Darner's [`PRESSED_FREE_PAD`].
static BUTTON: AtomicUsize = AtomicUsize::new(0);
static TRIGGER: AtomicUsize = AtomicUsize::new(0);
static LEFT_WAY: AtomicUsize = AtomicUsize::new(0);
static RIGHT_WAY: AtomicUsize = AtomicUsize::new(0);
static FREE_PAD: AtomicUsize = AtomicUsize::new(0);

struct Frame {
    /// Darner's pad: whole as of the last frame, and as far as this one has come.
    theirs: PadState,
    coming: PadState,
    /// What the title gets this frame.
    ours: PadState,
}

const REST: PadState = PadState { buttons: 0, left_trigger: 0.0, right_trigger: 0.0, left_x: 0.0, left_y: 0.0, right_x: 0.0, right_y: 0.0 };
static FRAME: Mutex<Frame> = Mutex::new(Frame { theirs: REST, coming: REST, ours: REST });
static KEYS: Mutex<[u8; 256]> = Mutex::new([0; 256]);

fn frame() -> MutexGuard<'static, Frame> {
    FRAME.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The title's pad goes through here.
pub fn on() -> bool {
    ON.load(Relaxed)
}

/// Whether the launcher fills the title's key tables with its own keyboard off: a held key missing there says that it has the
/// input itself. Tequila gives the title no key at all then.
pub(super) fn gives_keys() -> bool {
    host_name() == DARNER
}

/// Takes the four functions, if the title runs in a native version of [`HOSTS`]. Whether it does.
///
/// # Safety
/// `base` is the mapped title of build 1.0.2.1, and nothing of it runs yet.
pub unsafe fn install(base: usize) -> bool {
    let host = find_host(|library| {
        let name: Vec<u16> = library.encode_utf16().chain(Some(0)).collect();
        // SAFETY: a NUL-terminated name, only looked up.
        !unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(name.as_ptr()) }.is_null()
    });
    let Some(host) = host else { return false };
    let _ = HOST.set(host);
    BASE.store(base, Relaxed);
    let functions = [
        (SET_BUTTON, button as *const () as usize, &BUTTON),
        (SET_TRIGGER, trigger as *const () as usize, &TRIGGER),
        (SET_LEFT_STICK, left_stick as *const () as usize, &LEFT_WAY),
        (SET_RIGHT_STICK, right_stick as *const () as usize, &RIGHT_WAY),
    ];
    for ((at, bytes), _, _) in functions {
        // SAFETY: inside the mapped title.
        if unsafe { std::slice::from_raw_parts((base + at) as *const u8, bytes.len()) } != bytes {
            tracing::error!("{}'s native version: the title has other code at +{at:x}; the menu pointer and the mod's menu do not work", host_name());
            return false;
        }
    }
    for ((at, bytes), ours, way) in functions {
        // SAFETY: the caller's promise; ours have the functions' signatures, read in their code.
        match unsafe { larp_loader::callhook::detour(base + at, bytes, ours, way) } {
            Ok(()) => {}
            Err(e) => {
                tracing::error!("{}'s native version: +{at:x} was not taken: {e}; the menu pointer and the mod's menu do not work", host_name());
                return false;
            }
        }
    }
    ON.store(true, Relaxed);
    tracing::info!("{}'s native version: the title's pad goes through the mod", host_name());
    true
}

/// Starts the hub, and has the function that finds a pressed pad taken once Darner has put its own there. Not under the
/// loader's lock.
///
/// # Safety
/// After [`install`]; the title does not run yet.
pub unsafe fn start() {
    // SAFETY: the caller's promise.
    let taking = std::thread::Builder::new().name("native input: Darner's pad".into()).spawn(|| unsafe { take_free_pad() });
    if let Err(e) = taking {
        tracing::error!("{}'s native version: no thread to take the start screen's pad with: {e}", host_name());
    }
    let mut out = std::ptr::null();
    let _ = GameInputCreate(&mut out);
}

/// Darner binds the title's imports a few milliseconds before it puts its own functions in, and the title runs about a second
/// later: so this waits for Darner's. Without it the hub's pad is never given to the player, and the title reads none of it:
/// no fire on foot.
///
/// # Safety
/// As [`start`].
unsafe fn take_free_pad() {
    const LONGEST: Duration = Duration::from_secs(30);
    let at = BASE.load(Relaxed) + PRESSED_FREE_PAD;
    // SAFETY: inside the mapped title.
    let read = || unsafe { std::ptr::read_volatile(at as *const [u8; 14]) };
    let began = Instant::now();
    let mut code = read();
    // (Read alike twice, a millisecond apart: not half written.)
    loop {
        std::thread::sleep(Duration::from_millis(1));
        let before = std::mem::replace(&mut code, read());
        if (before == code && jumps_to(at, &code).is_some()) || began.elapsed() > LONGEST {
            break;
        }
    }
    match jumps_to(at, &code) {
        Some(theirs) => {
            FREE_PAD.store(theirs, Relaxed);
            // SAFETY: the caller's promise; aligned, and of this signature.
            if let Err(e) = unsafe { larp_loader::callhook::replace_function(at, pressed_free_pad as *const () as usize) } {
                tracing::warn!("{}'s native version: the mod's pad is not given to the player: {e}", host_name());
            } else {
                tracing::info!(after_ms = began.elapsed().as_millis() as u64, "{}'s native version: the mod's pad can be given to the player", host_name());
            }
        }
        None => tracing::warn!(
            own = code.starts_with(&PRESSED_FREE_PAD_OWN),
            "{0}'s native version: the mod's pad is not given to the player: {0}'s function is not at +{PRESSED_FREE_PAD:x}",
            host_name()
        ),
    }
}

/// Where the jump at `at` goes: `jmp rel32`, `jmp [rip+0]` or `mov rax, imm64; jmp rax`.
fn jumps_to(at: usize, code: &[u8; 14]) -> Option<usize> {
    let eight = |from: usize| usize::from_le_bytes(code[from..from + 8].try_into().unwrap());
    match code {
        [0xe9, a, b, c, d, ..] => Some((at + 5).wrapping_add_signed(i32::from_le_bytes([*a, *b, *c, *d]) as isize)),
        [0xff, 0x25, 0, 0, 0, 0, ..] => Some(eight(6)),
        [0x48, 0xb8, .., 0xff, 0xe0, _, _] => Some(eight(2)),
        _ => None,
    }
}

/// What Darner's pads read in the title's last frame.
pub(super) fn pad() -> PadState {
    frame().theirs
}

/// Whether a menu of Darner's is open, if it can be asked. With one of our windows in front.
pub(super) fn menu_is_open() -> Option<bool> {
    // Only Darner's window procedure is known to keep a character from the system while its menu is open. Tequila's is not
    // asked: its menu's keys are followed.
    if !gives_keys() {
        return None;
    }
    darnermenu::is_open(BASE.load(Relaxed))
}

/// The keys Darner gave the title: none while its own menu has them. The system's where the launcher gives none.
pub(super) fn keys() -> Vec<KeyState> {
    if !gives_keys() {
        return host::keys();
    }
    let table = KEYS.lock().unwrap_or_else(PoisonError::into_inner);
    host::key_states((0x08..=0xfe_u8).filter(|&vk| table[usize::from(vk)] & 0x80 != 0))
}

/// Darner's pad without what it presses there from the keys of the same frame. With its own keys off (the
/// mod has them) its fixed table takes the keyboard for a pad until a real one was used: Tab is View, which opens the map. Always
/// taken out, as Darner does not say when it stops; a real pad only loses a button whose key is down too.
fn without_keys(pad: PadState, table: &[u8; 256]) -> PadState {
    let down = host::key_states((0x08..=0xfe_u8).filter(|&vk| table[usize::from(vk)] & 0x80 != 0));
    launcher::strip(pad, &down)
}

/// Once a frame, before the title makes anything of its keys: keeps what Darner gave, and leaves the title none of it while
/// the mod's menu has them.
pub fn read_keys() {
    if on() {
        look_at_keys(crate::native::blocked());
    }
}

/// Keeps the keys of a new frame; `empty`: the title gets none of them.
fn look_at_keys(empty: bool) {
    static SEEN: AtomicU32 = AtomicU32::new(u32::MAX);
    let base = BASE.load(Relaxed);
    // SAFETY: the title's two tables and its number of the one that holds, on the title's input thread.
    unsafe {
        let holds = ((base + KEY_TABLE) as *const u32).read_volatile() & 1;
        let table = ((base + KEY_TABLES) as *mut [u8; 256]).add(holds as usize);
        // (Darner fills the other table every frame: the same one again is one already read, and perhaps emptied.)
        if SEEN.swap(holds, Relaxed) != holds {
            *KEYS.lock().unwrap_or_else(PoisonError::into_inner) = table.read();
        }
        if empty {
            table.write([0; 256]);
        }
    }
}

/// The hub's newest pad, read as the title reads it (a short press lasts until it was).
fn hubs() -> PadState {
    let hub: &Hub = &HUB;
    let mut out = std::ptr::null();
    if current_reading(&hub.object, GAMEPAD_KIND, &hub.devices[PAD], &mut out) != S_OK {
        return REST;
    }
    let mut pad = REST;
    gamepad_state(out.cast(), &mut pad);
    reading_release(out.cast());
    pad
}

unsafe extern "system" fn button(pad: Object, number: u32, down: u32) {
    let mut down = down;
    if let Some(&(_, bit)) = BUTTONS.iter().find(|b| b.0 == number) {
        // The first of a frame. (Read before our lock: the hub's poll takes both.)
        let new = (number == BUTTONS[0].0).then(hubs);
        let mut frame = frame();
        if let Some(new) = new {
            frame.ours = new;
            frame.coming = REST;
        }
        if down != 0 {
            frame.coming.buttons |= bit;
        }
        down = frame.ours.buttons & bit;
    }
    // SAFETY: the title's own function, with its arguments.
    unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(Object, u32, u32)>(BUTTON.load(Relaxed))(pad, number, down) }
}

unsafe extern "system" fn trigger(pad: Object, number: u32, pull: f32, rest: f32, end: f32) {
    let pull = {
        let mut frame = frame();
        if number == 0 {
            frame.coming.left_trigger = pull;
            frame.ours.left_trigger
        } else {
            frame.coming.right_trigger = pull;
            frame.ours.right_trigger
        }
    };
    // SAFETY: as above.
    unsafe {
        std::mem::transmute::<usize, unsafe extern "system" fn(Object, u32, f32, f32, f32)>(TRIGGER.load(Relaxed))(pad, number, pull, rest, end)
    }
}

/// (The title has up negative.)
unsafe extern "system" fn left_stick(pad: Object, x: f32, y: f32) {
    let (x, y) = {
        let mut frame = frame();
        (frame.coming.left_x, frame.coming.left_y) = (x, -y);
        (frame.ours.left_x, -frame.ours.left_y)
    };
    // SAFETY: as above.
    unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(Object, f32, f32)>(LEFT_WAY.load(Relaxed))(pad, x, y) }
}

/// The last of a frame.
unsafe extern "system" fn right_stick(pad: Object, x: f32, y: f32) {
    // (The keys were read before the pads, for this same frame.)
    look_at_keys(false);
    let mut table = *KEYS.lock().unwrap_or_else(PoisonError::into_inner);
    if !gives_keys() {
        for key in host::keys() {
            table[usize::from(key.virtual_key)] = 0x80;
        }
    }
    let (x, y) = {
        let mut frame = frame();
        (frame.coming.right_x, frame.coming.right_y) = (x, -y);
        frame.theirs = without_keys(frame.coming, &table);
        (frame.ours.right_x, -frame.ours.right_y)
    };
    // SAFETY: as above.
    unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(Object, f32, f32)>(RIGHT_WAY.load(Relaxed))(pad, x, y) }
}

/// A key or the mouse on the start screen is the free pad's press; else Darner looks at its pads.
unsafe extern "system" fn pressed_free_pad(book: Object, out: Object, count: u32, entries: Object) -> Object {
    static BEFORE: AtomicU32 = AtomicU32::new(0);
    let base = BASE.load(Relaxed);
    let buttons = hubs().buttons;
    let before = BEFORE.swap(buttons, Relaxed);
    // SAFETY: the title's book, its list of so many entries and its room for one; its own functions.
    unsafe {
        if pressed(book.add(BOOK_ANY).read() != 0, before, buttons) {
            let is_one: unsafe extern "system" fn(Object) -> bool = std::mem::transmute(base + ENTRY_IS_ONE);
            let copy: unsafe extern "system" fn(Object, Object) = std::mem::transmute(base + ENTRY_COPY);
            if let Some(entry) = (0..count as usize).map(|i| entries.add(i * ENTRY_SIZE)).find(|&e| is_one(e)) {
                copy(out, entry);
                return out;
            }
        }
        std::mem::transmute::<usize, unsafe extern "system" fn(Object, Object, u32, Object) -> Object>(FREE_PAD.load(Relaxed))(book, out, count, entries)
    }
}

/// `any`: a button that is down counts; else one that was let go (Y may still be down).
fn pressed(any: bool, before: u32, now: u32) -> bool {
    if any { now != 0 } else { before != now && now & !Y == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_native_versions_are_known_by_their_library() {
        assert_eq!(find_host(|l| l == "darner_native.dll"), Some(DARNER));
        assert_eq!(find_host(|l| l == "tequila_native.dll"), Some("Tequila"));
        assert_eq!(find_host(|l| l == "congac_native.dll"), Some("Congac"));
        assert_eq!(find_host(|_| false), None);
    }

    #[test]
    fn darners_jump_is_followed() {
        let mut code = [0xcc; 14];
        code[..5].copy_from_slice(&[0xe9, 0xfb, 0xff, 0xff, 0xff]);
        assert_eq!(jumps_to(0x1000, &code), Some(0x1000));
        code[..6].copy_from_slice(&[0xff, 0x25, 0, 0, 0, 0]);
        code[6..].copy_from_slice(&0x7ff8_1234_5678_u64.to_le_bytes());
        assert_eq!(jumps_to(0x1000, &code), Some(0x7ff8_1234_5678));
        code[..2].copy_from_slice(&[0x48, 0xb8]);
        code[2..10].copy_from_slice(&0x7ff8_0000_1111_u64.to_le_bytes());
        code[10..12].copy_from_slice(&[0xff, 0xe0]);
        assert_eq!(jumps_to(0x1000, &code), Some(0x7ff8_0000_1111));
        code[..5].copy_from_slice(&PRESSED_FREE_PAD_OWN);
        assert_eq!(jumps_to(0x1000, &code), None);
    }

    #[test]
    fn darners_keyboard_table_presses_nothing_on_the_pad() {
        let mut table = [0; 256];
        for vk in [0x09, b'W', b'Q'] {
            table[usize::from(vk)] = 0x80;
        }
        let typed = PadState { buttons: VIEW | LEFT_SHOULDER, left_y: 1.0, ..REST };
        assert_eq!(without_keys(typed, &table), REST);
        // A controller's own presses stay.
        let pad = PadState { buttons: VIEW | A, right_x: 0.5, ..REST };
        assert_eq!(without_keys(pad, &table), PadState { buttons: A, right_x: 0.5, ..REST });
        assert_eq!(without_keys(pad, &[0; 256]), pad);
    }

    #[test]
    fn the_start_screen_takes_a_press_as_the_title_does() {
        assert!(pressed(true, 0, A) && !pressed(true, A, 0));
        assert!(pressed(false, A, 0) && !pressed(false, 0, A) && !pressed(false, 0, 0));
        assert!(pressed(false, A | Y, Y));
    }
}
