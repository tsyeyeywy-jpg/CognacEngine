//! Nitrous and KERS on a key of their own (`Nitrous` in the bindings file).
//!
//! The game has no action for them: the horn's (`INPUT_VEH_HORN`, a controller's left stick click) does both. The horn key
//! reaches it as the pretend pad's left stick click ([`crate::native_input`]). In a car with a boost, on the gas, the
//! game's handler of that click ([`HORN_HANDLER_ASKS`]) asks for the boost, unless the horn is sounding already: then it
//! goes on with the horn. That question is answered here by the key held: "sounding" for the horn key, which only honks
//! then, "not sounding" for the nitrous key, which boosts. With the nitrous key the horn is off, as off the gas the click
//! still honks. In a car with no boost nothing changes: the horn key is the click, the nitrous key does nothing.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use crate::item_use::{Native, PLAYER_PED_ID, fits, native};
use crate::native_live::Live;

const VEHICLE_PED_IS_USING: Native = (0x4bf_5050, 0xe5d1_5782_9f6b_52fe);
/// Vehicle, on.
const SET_HORN_ENABLED: Native = (0x4bf_8ae0, 0xf7a6_b2f1_8929_7c3e);
/// `_HAS_NITROUS`'s work: the vehicle's entity from its handle, then its part with both tanks.
const HAS_NITROUS_WORK: usize = 0x4aa_94d0;
const ENTITY_OF: usize = 0xd3_5050;
const TANKS_PART: usize = 0x505_72a0;
/// In that part: what the nitrous and the KERS tank hold when full (0: the car has none).
const CAPACITY: [usize; 2] = [0xa8, 0xb4];
/// The player's horn button, handled: its one question whether the horn sounds already (entity, [`HORN_SOUNDS`]).
const HORN_HANDLER_ASKS: usize = 0x382_2418;
const ENTITY_FLAG: usize = 0x53b_65a0;
const HORN_SOUNDS: u32 = 0x12;
/// The game may see the click for a moment after the horn key is let go: it is still the horn's.
const HORN_KEY_LINGERS_MS: u64 = 150;

/// The player's vehicle has nitrous or KERS and a `Nitrous` key is set: the split is on.
static SPLIT: AtomicBool = AtomicBool::new(false);
/// The vehicle whose horn is off, while the nitrous key is held.
static MUTED: Mutex<Option<[u64; 2]>> = Mutex::new(None);
static CLICK: Click = Click::new();
/// [`ENTITY_FLAG`], once the question goes through [`horn_sounds`].
static ASKED: AtomicUsize = AtomicUsize::new(0);

type EntityFlag = unsafe extern "win64" fn(*const u8, u32) -> u32;

/// Which key the pretend pad's left stick click stands for.
struct Click {
    nitrous: AtomicBool,
    /// The click is the horn key's until then (`u64::MAX` while it is held).
    horn_until: AtomicU64,
}

impl Click {
    const fn new() -> Self {
        Self { nitrous: AtomicBool::new(false), horn_until: AtomicU64::new(0) }
    }

    fn set(&self, horn_key: bool, nitrous_key: bool, now: u64) {
        let until = match (horn_key, nitrous_key) {
            (_, true) => 0,
            (true, false) => u64::MAX,
            (false, false) if self.horn_until.load(Relaxed) == u64::MAX => now + HORN_KEY_LINGERS_MS,
            (false, false) => self.horn_until.load(Relaxed),
        };
        self.horn_until.store(until, Relaxed);
        self.nitrous.store(nitrous_key, Relaxed);
    }

    /// Whether the horn sounds already, as the handler is told. `None`: neither key's click (a controller's), the game's
    /// own answer.
    fn horn_sounds(&self, now: u64) -> Option<bool> {
        if self.nitrous.load(Relaxed) {
            return Some(false);
        }
        (now < self.horn_until.load(Relaxed)).then_some(true)
    }
}

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// A call to `target` at `at` (`e8` and its offset).
pub(crate) fn calls(base: usize, at: usize, target: usize) -> bool {
    crate::native_input::copy((base + at) as u64, 5)
        .is_some_and(|b| b[0] == 0xe8 && (at as i64 + 5 + i32::from_le_bytes([b[1], b[2], b[3], b[4]]) as i64) == target as i64)
}

/// Before the title runs: the handler's question goes through [`horn_sounds`].
pub fn install(base: usize) {
    ASKED.store(base + ENTITY_FLAG, Relaxed);
    // SAFETY: the mapped title, not running yet; `horn_sounds` has the signature of the function called there.
    match unsafe { larp_loader::callhook::replace_call(base + HORN_HANDLER_ASKS, base + ENTITY_FLAG, horn_sounds as *const () as usize) } {
        Ok(()) => tracing::info!("native input: the horn key only honks in a car with nitrous or KERS"),
        Err(e) => tracing::warn!(error = %e, "native input: the title's horn handler is not the expected one; the horn key boosts too"),
    }
}

/// In [`ENTITY_FLAG`]'s place at [`HORN_HANDLER_ASKS`], asked each frame on the gas in a car with a running engine.
unsafe extern "win64" fn horn_sounds(entity: *const u8, flag: u32) -> u32 {
    // SAFETY: the function called there, set before the call was changed, with what the title gives it.
    let own = unsafe { std::mem::transmute::<usize, EntityFlag>(ASKED.load(Relaxed))(entity, flag) };
    let ours = CLICK.horn_sounds(now_ms()).filter(|_| flag == HORN_SOUNDS && SPLIT.load(Relaxed));
    ours.map_or(own, u32::from)
}

/// Whether the vehicle has nitrous or KERS, as the title asks itself before a boost.
fn boosts(base: usize, vehicle: [u64; 2]) -> bool {
    static FITS: OnceLock<bool> = OnceLock::new();
    let fits = *FITS.get_or_init(|| {
        let fits = calls(base, 0x4a8_819e, HAS_NITROUS_WORK)
            && calls(base, HAS_NITROUS_WORK + 0x1f, ENTITY_OF)
            && calls(base, HAS_NITROUS_WORK + 0x2f, TANKS_PART);
        if !fits {
            tracing::warn!("native input: the title's nitrous reading is not the expected one; nitrous and KERS stay on the horn key");
        }
        fits
    });
    if !fits {
        return false;
    }
    // SAFETY: the two calls `_HAS_NITROUS`'s work makes (checked above), with what it gives them: the handle's copy, and
    // the entity's +0x9c; the part is read only where it gives one.
    unsafe {
        let entity_of: extern "win64" fn(*const [u64; 2]) -> *const u8 = std::mem::transmute(base + ENTITY_OF);
        let part_of: extern "win64" fn(u32) -> *const u8 = std::mem::transmute(base + TANKS_PART);
        let entity = entity_of(&vehicle);
        if entity.is_null() {
            return false;
        }
        let part = part_of(entity.add(0x9c).cast::<u32>().read_unaligned());
        if part.is_null() {
            return false;
        }
        CAPACITY.iter().any(|&at| part.add(at).cast::<f32>().read_unaligned() > 0.0)
    }
}

fn ready(base: usize) -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    *READY.get_or_init(|| {
        let fits = fits(base, &[PLAYER_PED_ID, VEHICLE_PED_IS_USING, SET_HORN_ENABLED]);
        if !fits {
            tracing::warn!("native input: the title's vehicle and horn calls are not the expected ones; nitrous and KERS stay on the horn key");
        }
        fits
    })
}

/// The pretend pad's left stick click: the horn key's, and in a car with nitrous or KERS the nitrous key's too.
pub fn stick_click(horn_key: bool, nitrous_key: bool) -> bool {
    let nitrous_key = nitrous_key && SPLIT.load(Relaxed);
    CLICK.set(horn_key, nitrous_key, now_ms());
    horn_key || nitrous_key
}

/// The nitrous key is pressed for nothing else in a car with a boost: anything it also does on the keyboard there (its
/// `LS` line, a lean's axis) would make the game take the keyboard's horn, which only honks.
pub fn masked(live: &Live, vk: u32) -> bool {
    SPLIT.load(Relaxed) && live.nitrous.contains(&vk)
}

/// Each frame, on the input update: `horn_on` is whether the horn action is live (in a vehicle).
pub fn frame(base: usize, horn_on: bool, front: bool, horn_hash: u32) {
    let (has_key, horn_held, nitrous_held) = crate::native_live::read(|live: &Live| {
        let down = |keys: &[u32]| front && keys.iter().any(|&vk| crate::native_input::vk_down(vk));
        let horn_keys: &[u32] = live.actions.get(&horn_hash).map_or(&[], |a| &a.keys);
        // A key on both lines is the horn as on a controller: the game picks the boost where there is one, no split.
        let shared = live.nitrous.iter().any(|vk| horn_keys.contains(vk));
        (!live.nitrous.is_empty() && !shared, down(horn_keys), down(&live.nitrous))
    });
    let vehicle = (horn_on && has_key && base != 0 && ready(base))
        .then(|| {
            let ped = native(base, PLAYER_PED_ID, &mut []);
            let vehicle = native(base, VEHICLE_PED_IS_USING, &mut [ped[0], ped[1], 0]);
            let vehicle = [vehicle[0], vehicle[1]];
            boosts(base, vehicle).then_some(vehicle)
        })
        .flatten();
    if SPLIT.swap(vehicle.is_some(), Relaxed) != vehicle.is_some() {
        tracing::info!(on = vehicle.is_some(), "native input: nitrous / KERS on its own key, the horn key only honks");
    }
    let mut muted = MUTED.lock().unwrap_or_else(PoisonError::into_inner);
    let mute = vehicle.filter(|_| nitrous_held && !horn_held);
    if *muted != mute {
        if let Some(old) = muted.take() {
            native(base, SET_HORN_ENABLED, &mut [old[0], old[1], 1]);
        }
        if let Some(v) = mute {
            native(base, SET_HORN_ENABLED, &mut [v[0], v[1], 0]);
            *muted = Some(v);
        }
        tracing::info!(off = muted.is_some(), "native input: horn off while the nitrous key is held");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_horn_key_only_honks_and_the_nitrous_key_boosts() {
        let click = Click::new();
        assert_eq!(click.horn_sounds(0), None, "a controller's click: the game's own answer");
        click.set(true, false, 10);
        assert_eq!(click.horn_sounds(99_999), Some(true), "the horn key, however long it is held");
        click.set(false, false, 1000);
        click.set(false, false, 1100);
        assert_eq!(click.horn_sounds(1149), Some(true), "just let go");
        assert_eq!(click.horn_sounds(1150), None, "a controller again");
        click.set(false, true, 2000);
        assert_eq!(click.horn_sounds(2000), Some(false), "the nitrous key");
        click.set(true, true, 2010);
        assert_eq!(click.horn_sounds(2010), Some(false), "both keys");
        click.set(true, false, 2020);
        assert_eq!(click.horn_sounds(2020), Some(true), "the nitrous key let go, the horn key still held");
        click.set(false, true, 2030);
        click.set(false, false, 2040);
        assert_eq!(click.horn_sounds(2040), None, "no horn key since");
    }
}
