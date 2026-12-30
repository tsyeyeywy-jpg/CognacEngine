//! Turn signals on keys (`BlinkerLeft` and `BlinkerRight` in the bindings file).
//!
//! The title has two actions for them (`INPUT_VEH_INDICATOR_LEFT` / `_RIGHT`, a controller's D-pad left / right) that do
//! nothing. The lights themselves work, other drivers use them: a key here switches the player's own as the title's script
//! call for them does. The same key again switches them off, the other one changes side, both together are the hazard
//! lights.

use std::sync::{Mutex, OnceLock, PoisonError};

use larp_hle::steering::{Kind, driven};

use crate::item_use::{Native, PLAYER_PED_ID, fits, native};
use crate::native_input::{LOCK_FN, UNLOCK_FN, copy, our_window_in_front, vk_down};
use crate::nitrous::calls;

const VEHICLE_PED_IS_USING: Native = (0x4bf_5050, 0xe5d1_5782_9f6b_52fe);
/// The title's own call for the two sides (it has none for the hazard lights): its work, and what that calls: the
/// vehicle's entity from its handle, that one's part with the lights, and the switch of one light by its name.
const SET_VEHICLE_INDICATOR_LIGHTS: Native = (0x4a9_38a0, 0x1561_a233_a564_614a);
const SET_WORK: usize = 0x4a9_d340;
const ENTITY_OF: usize = 0xd3_5050;
const LIGHTS_PART: usize = 0x4e9_dbe0;
const SWITCH: usize = 0x6_be10;
/// Held while it switches.
const SCRIPT_LOCK: usize = 0xaad_44e0;
/// Who switches a light, for the title: a script.
const BY_SCRIPT: u8 = 4;
/// Whether a light is on, by its name, and where the title's own drivers ask it for the three below, in their order.
const IS_ON: usize = 0x6_bd00;
const ASKS: [usize; 3] = [0xb9_3c51, 0xb9_3c68, 0xb9_3c75];
const HAZARD: u32 = 0x4549_7c0d;
const LEFT: u32 = 0xe91d_4563;
const RIGHT: u32 = 0xf9c8_d7fc;

/// Left, right.
type Held = [bool; 2];

/// The title has one on at a time: a side goes off as the other or the hazard lights come on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Lights {
    #[default]
    Off,
    Left,
    Right,
    Hazard,
}

#[derive(Debug, Default)]
struct Keys {
    held: Held,
    /// A press ended the hazard lights: nothing more until both keys are up, or the second key would light them again.
    ended: bool,
}

impl Keys {
    /// What the lights become with the keys `held` now, `lit` being what they are. `None`: no key went down.
    fn step(&mut self, held: Held, lit: Lights) -> Option<Lights> {
        let pressed = [held[0] && !self.held[0], held[1] && !self.held[1]];
        self.held = held;
        self.ended &= held != [false; 2];
        if self.ended || pressed == [false; 2] {
            return None;
        }
        if lit == Lights::Hazard {
            self.ended = true;
            return Some(Lights::Off);
        }
        let wanted = match (held, pressed) {
            ([true, true], _) => Lights::Hazard,
            (_, [true, _]) => Lights::Left,
            _ => Lights::Right,
        };
        Some(if lit == wanted { Lights::Off } else { wanted })
    }
}

#[derive(Debug, Default)]
struct State {
    keys: Keys,
    /// The vehicle whose lights a key switched on, and which: the title may switch them off by itself.
    on: Option<([u64; 2], Lights)>,
    /// It did, said once for each press.
    said: bool,
}

fn ready(base: usize) -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    *READY.get_or_init(|| {
        let named = |at: usize, name: u32| copy((base + at) as u64, 5).is_some_and(|b| b[0] == 0xba && b[1..5] == name.to_le_bytes());
        let fits = fits(base, &[PLAYER_PED_ID, VEHICLE_PED_IS_USING, SET_VEHICLE_INDICATOR_LIGHTS])
            && calls(base, SET_VEHICLE_INDICATOR_LIGHTS.0 + 0x19, LOCK_FN)
            && calls(base, SET_VEHICLE_INDICATOR_LIGHTS.0 + 0x3d, SET_WORK)
            && calls(base, SET_WORK + 0x29, ENTITY_OF)
            && calls(base, SET_WORK + 0x39, LIGHTS_PART)
            && calls(base, SET_WORK + 0x86, SWITCH)
            && calls(base, ASKS[1] + 5, IS_ON)
            && ASKS.into_iter().zip([HAZARD, LEFT, RIGHT]).all(|(at, name)| named(at, name));
        if !fits {
            tracing::warn!("native input: the title's turn signal calls are not the expected ones; no turn signal keys");
        }
        fits
    })
}

/// The vehicle's part with the lights. `None`: it has none.
fn part(base: usize, vehicle: [u64; 2]) -> Option<*const u8> {
    // SAFETY: the calls the title's own switch makes (checked in `ready`), with what it gives them: the handle's copy,
    // and the entity's +0x9c.
    unsafe {
        let entity_of: extern "system" fn(*const [u64; 2]) -> *const u8 = std::mem::transmute(base + ENTITY_OF);
        let part_of: extern "system" fn(u32) -> *const u8 = std::mem::transmute(base + LIGHTS_PART);
        let entity = entity_of(&vehicle);
        if entity.is_null() {
            return None;
        }
        let part = part_of(entity.add(0x9c).cast::<u32>().read_unaligned());
        (!part.is_null()).then_some(part)
    }
}

fn lit(base: usize, part: *const u8) -> Lights {
    // SAFETY: the title's own question about a light of that part (checked in `ready`).
    let is_on: extern "system" fn(*const u8, u32) -> u8 = unsafe { std::mem::transmute(base + IS_ON) };
    [(HAZARD, Lights::Hazard), (LEFT, Lights::Left), (RIGHT, Lights::Right)]
        .into_iter()
        .find(|&(name, _)| is_on(part, name) != 0)
        .map_or(Lights::Off, |(_, lights)| lights)
}

fn set(base: usize, part: *const u8, lights: Lights) {
    /// What the title can call once a light is switched: nothing.
    #[repr(C, align(16))]
    struct Then([u64; 14]);
    type Switch = extern "system" fn(*const u8, *const u32, u8, u8, u32, u32, *mut Then);
    let all = [(HAZARD, Lights::Hazard), (LEFT, Lights::Left), (RIGHT, Lights::Right)];
    // SAFETY: the title's lock and switch, called as its script call does (checked in `ready`).
    unsafe {
        let lock: extern "system" fn(usize) = std::mem::transmute(base + LOCK_FN);
        let unlock: extern "system" fn(usize) = std::mem::transmute(base + UNLOCK_FN);
        let switch: Switch = std::mem::transmute(base + SWITCH);
        lock(base + SCRIPT_LOCK);
        // Off first: a light switched on over another would bring that one back as it goes off.
        for on in [false, true] {
            for (name, _) in all.iter().filter(|(_, l)| (*l == lights) == on) {
                switch(part, name, BY_SCRIPT, u8::from(on), 0, 0, &mut Then([0; 14]));
            }
        }
        unlock(base + SCRIPT_LOCK);
    }
}

/// Every frame, on the input update: a tap can be over in a few.
pub fn frame(base: usize) {
    static STATE: Mutex<State> = Mutex::new(State { keys: Keys { held: [false; 2], ended: false }, on: None, said: false });
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let play = our_window_in_front() && larp_hle::native::mouse_captured();
    let held: Held = crate::native_live::read(|live| [&live.blinkers[0], &live.blinkers[1]].map(|keys| play && keys.iter().any(|&vk| vk_down(vk))));
    if held == state.keys.held && state.on.is_none() {
        return;
    }
    let drives = driven().is_some_and(|kind| !kind.flies() && kind != Kind::Boat);
    let vehicle = (drives && base != 0 && ready(base)).then(|| {
        let ped = native(base, PLAYER_PED_ID, &mut []);
        let vehicle = native(base, VEHICLE_PED_IS_USING, &mut [ped[0], ped[1], 0]);
        [vehicle[0], vehicle[1]]
    });
    let Some((vehicle, part)) = vehicle.filter(|v| v[0] != 0).and_then(|v| Some((v, part(base, v)?))) else {
        // Left as they are, as on a parked car.
        state.keys.held = held;
        state.on = None;
        return;
    };
    if state.on.is_some_and(|(v, _)| v != vehicle) {
        state.on = None;
    }
    let was = lit(base, part);
    if let Some(lights) = state.keys.step(held, was) {
        set(base, part, lights);
        let now = lit(base, part);
        // One that did not come on is not asked for again each frame.
        state.on = (lights != Lights::Off && now == lights).then_some((vehicle, lights));
        state.said = false;
        tracing::info!(?was, asked = ?lights, ?now, "native input: turn signals");
    } else if let Some((_, lights)) = state.on
        && lights != was
    {
        set(base, part, lights);
        if !state.said {
            state.said = true;
            tracing::info!(found = ?was, "native input: turn signals switched back on, the title had changed them");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Lights::{Hazard, Left, Off, Right};
    use super::{Held, Keys, Lights};

    const NONE: Held = [false, false];
    const L: Held = [true, false];
    const R: Held = [false, true];
    const BOTH: Held = [true, true];

    /// The lights after each of `holds`, from none lit.
    fn play(holds: &[Held]) -> Vec<Lights> {
        let (mut keys, mut lit) = (Keys::default(), Off);
        holds
            .iter()
            .map(|&held| {
                lit = keys.step(held, lit).unwrap_or(lit);
                lit
            })
            .collect()
    }

    #[test]
    fn a_key_switches_its_side_on_and_off() {
        assert_eq!(play(&[L, L, NONE, L, NONE]), [Left, Left, Left, Off, Off], "held is one press");
        assert_eq!(play(&[L, NONE, R, NONE]), [Left, Left, Right, Right], "the other key changes side");
        assert_eq!(play(&[L, NONE, L, NONE, L, NONE, L]), [Left, Left, Off, Off, Left, Left, Off], "a frame down is a press");
    }

    #[test]
    fn both_keys_are_the_hazard_lights() {
        assert_eq!(play(&[L, BOTH, R, NONE]), [Left, Hazard, Hazard, Hazard]);
        assert_eq!(play(&[BOTH, NONE, L, BOTH, NONE, R]), [Hazard, Hazard, Off, Off, Off, Right], "the second key does not light them again");
        assert_eq!(play(&[BOTH, NONE, BOTH]), [Hazard, Hazard, Off]);
    }
}
