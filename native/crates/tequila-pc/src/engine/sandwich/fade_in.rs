// SPDX-License-Identifier: GPL-3.0-or-later
// From LarpSandwich Native 0.2.0 by MochaMishu (hustler-pc/src/engine/fade_in.rs, GPL-3.0-or-later); what its head says of others' work stands. Brought to SHI8 on 2026-12-28.
//! What is loaded in sight comes in bit by bit: the engine's own fade by time, for houses and walls and all props too (`SHI8_FADE_IN=0`: only for what it has it for).
//!
//! **How the engine does it** (+0x2628250, for each thing in sight, in every frame). A thing that was loaded just now (+0x94, 40h) begins at nought, and its opacity grows by 51 of 255 a frame at the most
//! until it is what the distance says. Its far one stays whole behind it until all its near ones are there. That is so for things without a far one that are drawn at any distance or are props of a few kinds.
//! For all others it goes by a mask with a bit for each level, and that is written as nought in every frame (+0x3E57175): houses and walls, and all else with a plain form, are there at once.
//!
//! **What is done.** The mask has the near things and the props ([`MASK`]), and the fade takes eight frames and not five ([`STEP`]; 15 in LarpSandwich, which at 25 frames a second is more than half a second of dots). Two numbers in the program's code, and nothing of ours runs.
//!
//! **Never the levels between** (bits 1 to 4: plain forms that have a plainer one themselves). With them the plain road and plain walls stood over the real ones for good, wherever one was. No count and no
//! test of one pair showed it; a picture did.
//!
//! Counted on a drive through the city at 40 m/s, near things loaded in sight that were there at once and that came bit by bit: 11 and 5 as the engine has it, 5 and 16 with the mask. A fade of our own that
//! stood here before (`houses.rs`) waited for things in sight without a shape, which hardly ever are gone through: 25 and 1. Turning the camera makes nothing come in anew, and there is no cost to measure.
//!
//! Trees whose far one is a group of pictures have a bit there and no opacity: they are as the engine has them.

/// A thing's level is its bit.
const NEAR: u8 = 1 << 0;
const PROPS: u8 = 1 << 5;
/// `mov dword ptr [mask], 0`, with the number at its end.
const MASK: (usize, &[u8], &[u8]) = (0x3E5_7175, &[0xC7, 0x05, 0xB1, 0x01, 0xFA, 0x05, 0, 0, 0, 0], &[0xC7, 0x05, 0xB1, 0x01, 0xFA, 0x05, NEAR | PROPS, 0, 0, 0]);
/// `add ecx, 33h`: how much a thing gets in a frame.
const STEP: (usize, &[u8], &[u8]) = (0x262_865B, &[0x83, 0xC1, 0x33], &[0x83, 0xC1, 0x20]);

/// # Safety
/// The program of this build is mapped at `base`, and nothing of it runs yet.
unsafe fn put_in(base: usize) -> Result<(), String> {
    for (rva, old, new) in [STEP, MASK] {
        // SAFETY: by contract; the bytes are compared.
        unsafe { super::change(base, rva, old, new, "what is loaded in sight comes in bit by bit") }?;
    }
    Ok(())
}

fn wanted(value: Option<&str>) -> bool {
    !value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "engine" | "game"))
}

/// # Safety
/// As [`put_in`].
pub(super) unsafe fn install(base: usize) {
    if !wanted(std::env::var("SHI8_FADE_IN").ok().as_deref()) {
        return;
    }
    // SAFETY: by contract.
    match unsafe { put_in(base) } {
        Ok(()) => tracing::info!("the engine: what is loaded in sight comes in bit by bit, houses too (SHI8_FADE_IN)"),
        Err(why) => tracing::warn!("{why}; houses that are loaded in sight are there at once"),
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engines_own_way_is_there_for_the_asking() {
        assert_eq!([None, Some("1"), Some("on"), Some("0"), Some(" Engine "), Some("off")].map(wanted), [true, true, true, false, false, false]);
    }

    /// Plain forms that have a plainer one themselves never fade: theirs would stand over them for good.
    #[test]
    fn only_near_things_and_props_are_in_the_mask() {
        assert_eq!(MASK.2[6..], [0b10_0001, 0, 0, 0]);
        assert_eq!((MASK.1.len(), &MASK.1[..6]), (MASK.2.len(), &MASK.2[..6]));
    }
}
