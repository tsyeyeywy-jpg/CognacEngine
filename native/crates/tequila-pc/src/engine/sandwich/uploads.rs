// SPDX-License-Identifier: GPL-3.0-or-later
// From LarpSandwich Native 0.2.0 by MochaMishu (hustler-pc/src/engine/guards.rs, GPL-3.0-or-later). Brought to SHI8 on 2026-12-28.
//! One of the engine's jobs collects the queues that still have work of the card's in them (64 at the most) and goes round them until each is through. One that is through is taken out, and what is behind it moves
//! up. Whether it goes round again it asks of a count all threads share (+0x763A938), not of its own list. So when another thread gives a queue work just as the last one is taken out, it goes on with an empty list:
//! the entry that is there no more is taken out once again, and eight bytes less than none move up, past the end of the thread's stack. A player's game ended so twice, shortly after a teleport, when very much is
//! loaded at once (Darner's 7e3f23788). Here the job ends with its list. The queue that got work meanwhile is the next one's.
/// Where one is out and the list gets shorter by one: `mov eax, [rsi+4]; dec eax; mov [rsi+4], eax; jmp on`. The end of the job is right behind it.
pub(super) const AT: usize = 0x53F_EB7B;
pub(super) const HAS: [u8; 10] = [0x8B, 0x46, 0x04, 0xFF, 0xC8, 0x89, 0x46, 0x04, 0xEB, 0xAF];
/// `dec dword [rsi+4]; mov eax, [rsi+4]; jnz on`, and a filler of two bytes.
pub(super) const GETS: [u8; 10] = [0xFF, 0x4E, 0x04, 0x8B, 0x46, 0x04, 0x75, 0xB1, 0x66, 0x90];

pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    // SAFETY: the caller's; whole instructions that no branch enters but at their first. The bytes are compared.
    unsafe { larp_loader::patch(base + AT, &HAS, &GETS) }.map_err(|e| e.to_string())
}
