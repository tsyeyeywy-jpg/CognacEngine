// SPDX-License-Identifier: GPL-3.0-or-later
// From LarpSandwich Native 0.2.0 by MochaMishu (hustler-pc/src/engine/guards.rs, GPL-3.0-or-later). Brought to SHI8 on 2026-12-28.
//! A car (and what else has the number of its kind) has a list of parts of 160 bytes each, which one of the engine's jobs fills some time after the car was made. That job writes how many there are, then takes the memory
//! for them and makes them ready, and only then writes where they are (`+0x5459260`). Whoever sets the car to a place, a script for one, gives each part a mark that hangs on where the car is (`+0x51043C0`), and takes no
//! lock. If that comes in between, there are 65 parts at nowhere, and the game ends: seen once, when a scene put a car on a road 0.1 s after it was made. Here it ends as if the marks were right already. Nothing is lost
//! by that: the job gives the marks itself once the parts are there (`+0xA6D953`).
//!
//! (Not cured here: a list that is filled anew with another number of parts lies for that long where its old memory was, which is given back by then.)
use std::sync::atomic::AtomicU64;

use super::helped;

/// `mov rcx, [rdi]; mov dl, [rcx+0x94]`: where the parts are, and the first one's marks. Behind it bit 3 of `dl` is compared with `al` (0 or 1), and if they are alike the function ends.
pub(super) const AT: usize = 0x510_4413;
pub(super) const HAS: [u8; 9] = [0x48, 0x8B, 0x0F, 0x8A, 0x91, 0x94, 0x00, 0x00, 0x00];

pub(super) static TIMES: AtomicU64 = AtomicU64::new(0);

extern "system" fn not_there_yet() {
    if let Some(n) = helped(&TIMES) {
        tracing::warn!("the engine: something was set to a place while the list of its parts was being filled: the list is left alone ({n} times so far)");
    }
}

/// ```text
/// mov rcx, [rdi]; test rcx, rcx; jz none
/// mov dl, [rcx+0x94]; ret
/// none: push rax; sub rsp, 0x20; mov rax, <not_there_yet>; call rax; add rsp, 0x20; pop rax
/// mov dl, al; shl dl, 3; ret
/// ```
fn stub() -> Vec<u8> {
    let mut code = HAS[..3].to_vec();
    code.extend([0x48, 0x85, 0xC9, 0x74, 0x07]);
    code.extend(&HAS[3..]);
    code.extend([0xC3, 0x50, 0x48, 0x83, 0xEC, 0x20, 0x48, 0xB8]);
    code.extend((not_there_yet as *const () as u64).to_le_bytes());
    code.extend([0xFF, 0xD0, 0x48, 0x83, 0xC4, 0x20, 0x58, 0x88, 0xC2, 0xC0, 0xE2, 0x03, 0xC3]);
    code
}

pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    // SAFETY: the caller's; two whole instructions that no branch enters but at their first, and what stands in for them does the same, and more.
    unsafe { larp_loader::call_stub(base + AT, &HAS, &stub()) }.map_err(|e| e.to_string())
}
