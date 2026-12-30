//! The launcher's input as ours (`crate::standalone`): its one gamepad and its keyboard, read
//! through the `IGameInput` its own `GameInputCreate` gives. The launcher goes on reading SDL,
//! XInput or HID and keeps its menu's keys and its rumble.
//!
//! Two things it does with no mouse and keyboard mode on have to be undone or noticed here:
//! - its fixed keyboard table ([`super::fallback`]) presses pad buttons from keys until a real pad
//!   has been used: those presses are taken out again ([`strip`]);
//! - while its own menu (or its pipeline wait) has the input it gives no keys: [`Held`].

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

use super::{FALLBACK_BUTTONS, GAMEPAD_KIND, KEYBOARD_KIND, KeyState, PadState, Rumbler, Source, fallback};

type Create = unsafe extern "system" fn(*mut *mut c_void) -> i32;

static CREATE: AtomicUsize = AtomicUsize::new(0);
/// The launcher's `IGameInput`; it lives as long as the process.
static INPUT: AtomicUsize = AtomicUsize::new(0);
/// The launcher's gamepad, for the rumble.
static PAD_DEVICE: AtomicUsize = AtomicUsize::new(0);
/// The launcher's own menu, or its wait for pipelines, has the input.
static TAKEN: AtomicBool = AtomicBool::new(false);

/// `create`: the address the launcher bound the title's `GameInputCreate` import to.
///
/// # Safety
/// It is that function.
pub unsafe fn set_create(create: usize) {
    CREATE.store(create, Relaxed);
}

/// Makes the launcher's input object and a reading now, right after the title's import was taken:
/// their methods are copied before another mod that took the launcher's `GameInputCreate` too can
/// put a wrapper in them ([`Methods`]; the reading's table is wrapped at the first one seen).
///
/// Never under the loader's lock (`DllMain`): the launcher starts its whole input here. larp-more-better 0.9 waits 10 s
/// there for an SDL thread that cannot start, then asks DXGI for the display, which fails in `DllMain`, and keeps "no HDR"
/// for that thread. It is the title's main thread, so the game ran in SDR. Without this call the same is done at the
/// title's own `GameInputCreate`, as without the mod.
pub fn copy_methods() {
    let _ = input();
    drop(current(GAMEPAD_KIND));
}

/// Whether the launcher holds the input back.
pub(super) fn taken() -> bool {
    TAKEN.load(Relaxed)
}

/// Method `slot` (a byte offset) of the COM object at `object`.
///
/// # Safety
/// `object` is a live COM object whose table has that slot, of type `F`.
unsafe fn method<F: Copy>(object: usize, slot: usize) -> F {
    // SAFETY: the caller's object and slot; `F` is a function pointer.
    unsafe {
        let table = *(object as *const usize);
        std::mem::transmute_copy(&*((table + slot) as *const usize))
    }
}

/// The launcher's methods as its tables held them when we first met them, called from those
/// copies. Another mod that took the title's import before ours went in (PandaMart wraps the
/// readings' `GetGamepadState`) has its wrappers in the launcher's tables, and ours are read on the
/// hub's own thread: a wrapper that runs the title's code from there can crash it (PandaMart #20,
/// controls #14). Such a mod wants what the title reads, which it gets when it wraps ours.
struct Methods {
    table: usize,
    slots: Box<[usize]>,
}

/// `IGameInput` up to `GetCurrentReading` (0x20).
static INPUT_METHODS: OnceLock<Methods> = OnceLock::new();
/// `IGameInputReading` up to `GetGamepadState` (0xb0).
static READING_METHODS: OnceLock<Methods> = OnceLock::new();

impl Methods {
    /// Copies the first `count` slots of `object`'s table, and says once in the log if any of
    /// them is already outside the launcher's module (some other mod's wrapper).
    fn copy(object: usize, count: usize, what: &str) -> Self {
        // SAFETY: a live COM object whose table has `count` slots.
        let (table, slots) = unsafe {
            let table = *(object as *const usize);
            (table, std::slice::from_raw_parts(table as *const usize, count).into())
        };
        let methods = Self { table, slots };
        let home = module_of(CREATE.load(Relaxed));
        for (i, &f) in methods.slots.iter().enumerate() {
            if home != 0 && module_of(f) != home {
                tracing::warn!(
                    "the launcher's {what} method {:#x} is already another module's ({f:#x}): a mod took its input before ours went in; it may not see the mouse's presses",
                    i * 8
                );
                break;
            }
        }
        methods
    }

    /// Method `slot` (a byte offset) as copied, if `object` has the copied table.
    ///
    /// # Safety
    /// `object`'s slot is of type `F`.
    unsafe fn get<F: Copy>(&self, object: usize, slot: usize) -> F {
        // SAFETY: a live COM object.
        let table = unsafe { *(object as *const usize) };
        let f = if table == self.table && slot / 8 < self.slots.len() {
            self.slots[slot / 8]
        } else {
            // SAFETY: the caller's object and slot.
            unsafe { *((table + slot) as *const usize) }
        };
        // SAFETY: `F` is a function pointer of the slot's type.
        unsafe { std::mem::transmute_copy(&f) }
    }
}

/// The base of the module `address` is in, 0 if none.
pub(super) fn module_of(address: usize) -> usize {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW,
    };
    let mut module = std::ptr::null_mut();
    // SAFETY: an address only looked up; the count of the module is not changed.
    let ok = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            address as *const u16,
            &mut module,
        )
    };
    if ok == 0 { 0 } else { module as usize }
}

/// Method `slot` of a reading of the launcher's, from the copy of its table.
///
/// # Safety
/// As [`method`].
unsafe fn reading_method<F: Copy>(reading: usize, slot: usize) -> F {
    let methods = READING_METHODS.get_or_init(|| Methods::copy(reading, 0xb0 / 8 + 1, "reading"));
    // SAFETY: the caller's.
    unsafe { methods.get(reading, slot) }
}

/// The launcher's input object, made on the first call.
fn input() -> Option<usize> {
    let made = INPUT.load(Relaxed);
    if made != 0 {
        return Some(made);
    }
    let create = CREATE.load(Relaxed);
    if create == 0 {
        return None;
    }
    // SAFETY: [`set_create`]'s promise.
    let create: Create = unsafe { std::mem::transmute(create) };
    let mut out = std::ptr::null_mut();
    // SAFETY: room for the pointer.
    let hr = unsafe { create(&mut out) };
    if hr < 0 || out.is_null() {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::error!("launcher's GameInputCreate failed: {hr:#x}"));
        return None;
    }
    INPUT_METHODS.get_or_init(|| Methods::copy(out as usize, 0x20 / 8 + 1, "input"));
    INPUT.store(out as usize, Relaxed);
    Some(out as usize)
}

/// A reading of the launcher's, given back when dropped.
struct Reading(usize);

impl Drop for Reading {
    fn drop(&mut self) {
        // SAFETY: the reference `current` was given; slot 0x10 is Release.
        unsafe { reading_method::<unsafe extern "system" fn(usize) -> u32>(self.0, 0x10)(self.0) };
    }
}

fn current(kind: u32) -> Option<Reading> {
    let input = input()?;
    let mut out = 0usize;
    // SAFETY: slot 0x20 is GetCurrentReading(kind, device, out), any device.
    let hr = unsafe {
        let get: unsafe extern "system" fn(usize, u32, *const c_void, *mut usize) -> i32 = match INPUT_METHODS.get() {
            Some(methods) => methods.get(input, 0x20),
            None => method(input, 0x20),
        };
        get(
            input,
            kind,
            std::ptr::null(),
            &mut out,
        )
    };
    (hr >= 0 && out != 0).then_some(Reading(out))
}

fn pad_now() -> Option<PadState> {
    if super::enginepad::on() {
        return Some(super::enginepad::pad());
    }
    let reading = current(GAMEPAD_KIND)?;
    if PAD_DEVICE.load(Relaxed) == 0 {
        let mut device = 0usize;
        // SAFETY: slot 0x30 is GetDevice(out).
        unsafe { reading_method::<unsafe extern "system" fn(usize, *mut usize)>(reading.0, 0x30)(reading.0, &mut device) };
        PAD_DEVICE.store(device, Relaxed);
    }
    let mut state = PadState::default();
    // SAFETY: slot 0xb0 is GetGamepadState(out), 28 bytes.
    let ok = unsafe { reading_method::<unsafe extern "system" fn(usize, *mut PadState) -> bool>(reading.0, 0xb0)(reading.0, &mut state) };
    ok.then_some(state)
}

fn keys_now() -> Option<Vec<KeyState>> {
    if super::enginepad::on() {
        return Some(super::enginepad::keys());
    }
    let reading = current(KEYBOARD_KIND)?;
    // SAFETY: slot 0x70 is GetKeyCount, 0x78 GetKeyState(count, out).
    unsafe {
        let count = reading_method::<unsafe extern "system" fn(usize) -> u32>(reading.0, 0x70)(reading.0).min(256);
        let mut keys = vec![KeyState::default(); count as usize];
        let got = reading_method::<unsafe extern "system" fn(usize, u32, *mut KeyState) -> u32>(reading.0, 0x78)(reading.0, count, keys.as_mut_ptr());
        keys.truncate(got as usize);
        Some(keys)
    }
}

/// The title's motor levels, passed on as it gave them.
pub(super) fn rumble(params: *const [f32; 4]) {
    let device = PAD_DEVICE.load(Relaxed);
    if device != 0 {
        // SAFETY: the launcher's gamepad (never freed); slot 0x50 is SetRumbleState.
        unsafe { method::<unsafe extern "system" fn(usize, *const [f32; 4])>(device, 0x50)(device, params) };
    }
}

/// Takes the keys' presses of the launcher's fixed table out of `pad`: every button, trigger and
/// stick axis a key in `recent` drives there.
pub(super) fn strip(mut pad: PadState, recent: &[KeyState]) -> PadState {
    let typed = fallback(recent);
    pad.buttons &= !typed.buttons;
    // Both keys of an axis held give 0 in the table: look at the keys themselves.
    let any = |vks: [u8; 2]| recent.iter().any(|k| vks.contains(&k.virtual_key));
    for (value, vks) in [
        (&mut pad.left_trigger, [b'Z'; 2]),
        (&mut pad.right_trigger, [b'C'; 2]),
        (&mut pad.left_x, [b'A', b'D']),
        (&mut pad.left_y, [b'W', b'S']),
        (&mut pad.right_x, [b'J', b'L']),
        (&mut pad.right_y, [b'I', b'K']),
    ] {
        if any(vks) {
            *value = 0.0;
        }
    }
    pad
}

/// Whether `vk` is a key the launcher passes on when nothing of its own has the input: not the
/// ones it always keeps (F7, F9, F10 and its other hotkeys' row), nor the sided modifiers' plain codes.
fn passed_on(vk: u8) -> bool {
    !matches!(vk, 0x10..=0x12 | 0x70..=0x87 | 0xE5..=0xFF)
}

/// Follows whether the launcher holds the keys back: a key that is down but not among the ones
/// it gives. Its menu's key, or Escape, ends a hold too, before another key proves it.
#[derive(Default)]
struct Held {
    taken: bool,
    /// Polls in a row a held key was missing: a poll of the launcher's is up to 8 ms behind.
    missing: u32,
    menu_key: bool,
    escape: bool,
    /// The hold may be over: it ends once its last key is up.
    ending: bool,
    /// The keys that were down as the launcher's menu closed, until each is let go.
    closed_with: Vec<u8>,
    /// The keys that were down a poll ago ([`Held::by_its_keys`]).
    before: Vec<u8>,
}

/// Polls a key may be missing from the launcher's reading before it counts as held back.
const LATE: u32 = 4;
/// In Darner's native version the keys come once a frame, and a frame can be long.
const LATE_BY_FRAMES: u32 = 32;

/// The keys of the launcher's own menu: F10, and F1 too in Darner's native version (not in Tequila's).
fn launchers_keys() -> &'static [u8] {
    if super::enginepad::on() && super::enginepad::gives_keys() { &[0x79, 0x70] } else { &[0x79] }
}

impl Held {
    /// The launcher says itself whether its menu is open. The keys that closed it are still the menu's until they are let go.
    fn told(&mut self, open: bool, down: &[u8]) -> bool {
        if open {
            self.closed_with = down.to_vec();
        } else {
            self.closed_with.retain(|vk| down.contains(vk));
        }
        self.taken = open || !self.closed_with.is_empty();
        (self.missing, self.ending) = (0, false);
        self.taken
    }

    /// For a launcher that gives no keys at all (Tequila's native version), so that a missing one says nothing: its menu's key
    /// opens the menu, that key or Escape closes it. It may have closed in another way (a click), so a new press of a key
    /// that does not move in a menu gives the input back at once: this must never hold a player who has no menu open.
    fn by_its_keys(&mut self, down: &[u8]) -> bool {
        const MOVES: [u8; 10] = [0x08, 0x09, 0x0D, 0x20, 0x21, 0x22, 0x25, 0x26, 0x27, 0x28];
        let new: Vec<u8> = down.iter().copied().filter(|vk| !self.before.contains(vk)).collect();
        self.before = down.to_vec();
        if new.iter().any(|vk| launchers_keys().contains(vk)) {
            self.taken = !self.taken;
        } else if new.iter().any(|&vk| passed_on(vk) && !MOVES.contains(&vk)) {
            self.taken = false;
        }
        self.taken
    }

    /// `down`: the keys physically held; `given`: the launcher's. Returns whether it holds them.
    fn step(&mut self, down: &[u8], given: &[KeyState]) -> bool {
        let menu_key = launchers_keys().iter().any(|vk| down.contains(vk));
        let escape = down.contains(&0x1B);
        let pressed = menu_key && !self.menu_key;
        if pressed {
            // F10 opens the launcher's menu or closes it.
            self.ending = self.taken;
            self.taken = true;
        } else if escape && !self.escape && self.taken {
            self.ending = true;
        }
        self.menu_key = menu_key;
        self.escape = escape;
        let held: Vec<u8> = down.iter().copied().filter(|&vk| passed_on(vk)).collect();
        let seen = held.iter().any(|vk| given.iter().any(|k| k.virtual_key == *vk));
        if seen && !menu_key {
            (self.taken, self.missing, self.ending) = (false, 0, false);
        } else if held.is_empty() {
            self.missing = 0;
            if self.ending && !menu_key {
                (self.taken, self.ending) = (false, false);
            }
        } else {
            self.missing += 1;
            if self.missing >= if super::enginepad::on() { LATE_BY_FRAMES } else { LATE } {
                self.taken = true;
            }
        }
        self.taken
    }
}

/// A key press of the launcher's table stays in its pad reading up to this long after the key.
const KEY_TAIL: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(super) struct Launcher {
    held: Held,
    keys: Vec<KeyState>,
    /// The keys seen lately, each with when it was last down.
    recent: Vec<(KeyState, Instant)>,
    /// A real pad has been used, so the launcher's table is off.
    real: bool,
}

impl Launcher {
    fn refresh(&mut self) {
        let front = super::host::focused();
        let down: Vec<u8> = if front {
            // SAFETY: plain queries.
            (0x08..=0xFE_u8).filter(|&vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0).collect()
        } else {
            Vec::new()
        };
        self.keys = keys_now().unwrap_or_default();
        let taken = match (front && super::enginepad::on()).then(super::enginepad::menu_is_open).flatten() {
            Some(open) => self.held.told(open, &down),
            None if super::enginepad::on() && !super::enginepad::gives_keys() => self.held.by_its_keys(&down),
            None => self.held.step(&down, &self.keys),
        };
        if TAKEN.swap(taken, Relaxed) != taken {
            tracing::info!(taken, "the launcher's menu or wait has the input");
        }
        let now = Instant::now();
        // The table's keys, as held and as the launcher gives them.
        let table = |vk: u8| b"ZCWASDIJKL".contains(&vk) || FALLBACK_BUTTONS.iter().any(|b| b.0 == vk);
        let given = self.keys.iter().map(|k| k.virtual_key);
        for vk in down.into_iter().chain(given).filter(|&vk| table(vk)) {
            self.recent.retain(|(k, _)| k.virtual_key != vk);
            self.recent.push((KeyState { virtual_key: vk, ..Default::default() }, now));
        }
        self.recent.retain(|(_, at)| now.duration_since(*at) < KEY_TAIL);
    }
}

impl Source for Launcher {
    fn pad(&mut self, slot: usize) -> Option<(PadState, u32)> {
        if slot != 0 {
            return None;
        }
        self.refresh();
        let pad = pad_now()?;
        // (Darner's native version: taken out already, by the keys of the same frame.)
        if self.real || super::enginepad::on() {
            return Some((pad, 0));
        }
        if pad.pressed() && self.recent.is_empty() {
            tracing::info!("a controller is in use");
            self.real = true;
            return Some((pad, 0));
        }
        let recent: Vec<KeyState> = self.recent.iter().map(|r| r.0).collect();
        Some((strip(pad, &recent), 0))
    }

    fn keys(&mut self) -> Vec<KeyState> {
        std::mem::take(&mut self.keys)
    }

    fn rumbler(&self) -> Rumbler {
        // [`rumble`] passes the title's levels straight on.
        Box::new(|_, _| {})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(vk: u8) -> KeyState {
        KeyState { virtual_key: vk, ..Default::default() }
    }

    #[test]
    fn the_launchers_keyboard_table_is_taken_out_and_a_pad_is_not() {
        let keys = [key(b'W'), key(b'Z'), key(0x1B)];
        assert_eq!(strip(fallback(&keys), &keys), PadState::default());
        // Beside the keys, a pad's other buttons and stick stay.
        let mut pad = fallback(&keys);
        pad.buttons |= super::super::X;
        pad.right_x = 0.5;
        let left = strip(pad, &keys);
        assert_eq!((left.buttons, left.right_x, left.left_y), (super::super::X, 0.5, 0.0));
    }

    #[test]
    fn opposite_keys_do_not_leave_an_axis_behind() {
        // The pad reading is a poll behind: W alone there, W and S held now.
        let pad = fallback(&[key(b'W')]);
        assert_eq!(strip(pad, &[key(b'W'), key(b'S')]), PadState::default());
    }

    #[test]
    fn the_launchers_menu_is_noticed_and_its_end_too() {
        let mut held = Held::default();
        assert!(!held.step(&[b'W'], &[]));
        assert!(!held.step(&[b'W'], &[key(b'W')]));
        // F10: at once.
        assert!(held.step(&[0x79], &[]));
        assert!(held.step(&[], &[]));
        // A key in the menu.
        for _ in 0..10 {
            assert!(held.step(&[0x28], &[]));
        }
        assert!(held.step(&[], &[]));
        // F10 again: over once the key is up, with no other key needed (the mouse works at once).
        assert!(held.step(&[0x79], &[]));
        assert!(!held.step(&[], &[]));
        assert!(!held.step(&[b'W'], &[key(b'W')]));
    }

    #[test]
    fn a_launcher_that_says_so_is_believed() {
        let mut held = Held::default();
        assert!(!held.told(false, &[b'W']));
        // Open, with no key down and with one typed; Escape that only left its search.
        assert!(held.told(true, &[]) && held.told(true, &[b'E']) && held.told(true, &[0x1B]) && held.told(true, &[]));
        // The key that closed it is the menu's until it is up, a new one is the title's.
        assert!(held.told(true, &[0x1B]) && held.told(false, &[0x1B]) && held.told(false, &[0x1B, b'W']));
        assert!(!held.told(false, &[b'W']));
        // Closed by a click: over at once.
        assert!(held.told(true, &[]) && !held.told(false, &[]));
    }

    /// Tequila: W held, with no key ever given, took the input until Escape.
    #[test]
    fn a_launcher_that_gives_no_keys_does_not_hold_the_player() {
        let mut held = Held::default();
        for _ in 0..LATE_BY_FRAMES * 4 {
            assert!(!held.by_its_keys(&[b'W', 0xA0]));
        }
        assert!(!held.by_its_keys(&[]) && !held.by_its_keys(&[0x1B]) && !held.by_its_keys(&[]));
        // Its menu, opened while driving; the arrows move in it, its key closes it.
        assert!(!held.by_its_keys(&[b'W']) && held.by_its_keys(&[b'W', 0x79]) && held.by_its_keys(&[b'W', 0x79]));
        assert!(held.by_its_keys(&[b'W']) && held.by_its_keys(&[0x28]) && held.by_its_keys(&[]));
        assert!(!held.by_its_keys(&[0x79]) && !held.by_its_keys(&[]));
        // Closed by Escape, or by a click that nobody saw: the next key is the player's.
        assert!(held.by_its_keys(&[0x79]) && held.by_its_keys(&[]) && !held.by_its_keys(&[0x1B]));
        assert!(!held.by_its_keys(&[]) && held.by_its_keys(&[0x79]) && held.by_its_keys(&[]) && !held.by_its_keys(&[b'W']));
    }

    #[test]
    fn escape_that_only_left_a_row_is_put_right_by_the_next_key() {
        let mut held = Held::default();
        held.step(&[0x79], &[]);
        held.step(&[], &[]);
        assert!(held.step(&[0x1B], &[]));
        assert!(!held.step(&[], &[]));
        let mut taken = false;
        for _ in 0..LATE {
            taken = held.step(&[0x28], &[]);
        }
        assert!(taken);
    }

    #[test]
    fn a_wait_for_pipelines_holds_until_a_key_comes_through() {
        let mut held = Held::default();
        for _ in 0..LATE {
            held.step(&[b'W'], &[]);
        }
        assert!(held.step(&[b'W'], &[]));
        assert!(!held.step(&[b'W'], &[key(b'W')]));
    }
}
