// SPDX-License-Identifier: GPL-3.0-or-later
// After LarpSandwich Native 0.2.0 by MochaMishu (hustler-pc/src/engine/people.rs, GPL-3.0-or-later), of which this is the part that costs nothing.
// Brought to SHI8 on 2026-12-28.
//! People do not change body, face and hair to and fro.
//!
//! People have five levels, from the finest to one plain model, by how far away they are (steps at +0x9251B94). Between two levels the engine has a
//! slack: who has one keeps it until they are so many metres beyond its end (+0x9251CC4). It is a quarter of a metre at every step, so whoever sways, or
//! walks along with the player some 20 m away, gets another body, face and hair again and again. Here it is a metre ([`SLACK`]), put there each time the
//! engine has put its data there (+0x2BC2DC0). `SHI8_PEOPLE_SLACK`: metres, or 0 for the engine's own.
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};

use larp_game::hooks::Function;

/// `push rsi; sub rsp, 20h; mov edx, [the kind of play]`; it takes nothing and gives nothing back.
const TAKES_DATA: Function = Function { rva: 0x2BC_2DC0, entry: &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x8B, 0x15, 0x05, 0xEF, 0x68, 0x06], rip_relative: &[7] };
const ITS_SLACK: usize = 0x925_1CC4;
const SLACK: f32 = 1.0;

static AT: AtomicUsize = AtomicUsize::new(0);
static ENGINES: AtomicUsize = AtomicUsize::new(0);
static LEAST: AtomicU32 = AtomicU32::new(SLACK.to_bits());

/// What the variable says in metres; nought: the engine's own.
fn slack(said: Option<&str>) -> f32 {
    match said.map(str::trim) {
        None | Some("") => SLACK,
        Some(said) => said.parse().ok().filter(|metres| (0.0..=5.0).contains(metres)).unwrap_or(0.0),
    }
}

/// What goes there in place of `its`: only ever more, and nothing where there is no slack one would know.
fn instead(its: f32, least: f32) -> Option<f32> {
    (0.0..least).contains(&its).then_some(least)
}

extern "system" fn takes_data() {
    // SAFETY: the function whose place this took.
    let engine: extern "system" fn() = unsafe { std::mem::transmute(ENGINES.load(Acquire)) };
    engine();
    // SAFETY: a variable of the program's, aligned, which stays as long as the program does.
    let at = unsafe { AtomicU32::from_ptr(AT.load(Relaxed) as *mut u32) };
    let its = f32::from_bits(at.load(Relaxed));
    if let Some(more) = instead(its, f32::from_bits(LEAST.load(Relaxed))) {
        at.store(more.to_bits(), Relaxed);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::info!("the engine: people keep body, face and hair for {more} m beyond a step, not {its} (SHI8_PEOPLE_SLACK)"));
    }
}

/// # Safety
/// The program of this build is mapped at `base`, and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    let least = slack(std::env::var("SHI8_PEOPLE_SLACK").ok().as_deref());
    if least == 0.0 {
        return Err("left as it is (SHI8_PEOPLE_SLACK)".into());
    }
    AT.store(base + ITS_SLACK, Relaxed);
    LEAST.store(least.to_bits(), Relaxed);
    // SAFETY: by contract; the function takes nothing, and its two callers look at nothing it gives back.
    unsafe { super::before(base, &TAKES_DATA, takes_data as *const () as usize, &ENGINES, "how far out people are fine") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_metre_unless_somebody_says_otherwise() {
        assert_eq!([None, Some(""), Some("game"), Some("0"), Some(" 2.5 "), Some("90")].map(slack), [1.0, 1.0, 0.0, 0.0, 2.5, 0.0]);
    }

    #[test]
    fn it_only_ever_grows() {
        assert_eq!([0.25, 0.0, 1.0, 3.0, -1.0, f32::NAN].map(|its| instead(its, 1.0)), [Some(1.0), Some(1.0), None, None, None, None]);
    }
}
