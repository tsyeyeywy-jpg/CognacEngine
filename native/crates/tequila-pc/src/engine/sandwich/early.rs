// SPDX-License-Identifier: GPL-3.0-or-later
// From LarpSandwich Native 0.2.0 by MochaMishu (hustler-pc/src/engine/early.rs, GPL-3.0-or-later); what its head says of others' work stands. Brought to SHI8 on 2026-12-28.
//! A thread asks a frame heap for room before the heaps are laid out: it waits until they are.
//!
//! As the game starts, one thread lays the heaps out that every frame takes its data from , while the one that draws the loading screen has begun already. If that
//! one is first it reads noughts, no heap at all, and the engine stops the game as if the heap were full (`+0x31F50`). On the console that race seems to end well. Here the thread
//! waits, and goes on with what there is then. A heap that is there and full is left to the game, and after ten seconds without one so is this.
//!
//! (After Darner, `darner-loader/src/frame_pools.rs`, GPL-3.0-or-later. Other than there: the engine writes how much a heap has left before it writes where it begins, so the
//! last thing it writes is waited for, and what the thread worked out from the beginning is worked out again. And both ways to ask are looked after, from above and from below.)
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{EXCEPTION_BREAKPOINT, GetLastError, SetLastError};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

use super::helped;

/// Of each heap: bytes left << 32 | bytes in use; where it begins; what is added to that for the multiple; the memory it has in turn, three addresses each.
/// The engine writes them in this order (`+0xCC8570`, `+0xCC8616`, `+0xCC8631`, `+0xCC8651`).
const LEFT: usize = 0x77A_E340;
const BEGINS: usize = 0x77A_E310;
const ADDED: usize = 0x77A_E2A0;
const TURNS: usize = 0x77A_E1D0;
/// The first of them is none.
const HEAPS: std::ops::Range<u64> = 1..6;

/// The stops of who asks from above and from below, and where each looks for room, with `r14` what is left and `rbx` where the heap begins, for the multiple.
const FROM_ABOVE: (usize, usize) = (0x3_1F50, 0x3_1F02);
const FROM_BELOW: (usize, usize) = (0x3_202C, 0x3_1FD5);

const CODE: [(usize, &[u8]); 5] = [
    // `mov ebx, [ADDED+r12*4]; add rbx, [BEGINS+r12*8]; sub rbx, [TURNS+r12*24]; mov r14, [LEFT+r12*8]`, and what is between.
    (
        0x3_1EB2,
        &[
            0x48, 0x8D, 0x0D, 0xE7, 0xC3, 0x77, 0x07, 0x48, 0x8D, 0x35, 0x50, 0xC4, 0x77, 0x07, 0x48, 0x89, 0xD8, 0x49, 0xF7, 0xF0, 0x42, 0x8B, 0x1C, 0xA1, 0x4A, 0x03, 0x1C, 0xE6, 0x48, 0x8D, 0x0D, 0xFB,
            0xC2, 0x77, 0x07, 0x48, 0x89, 0xC7, 0x4B, 0x8D, 0x04, 0x64, 0x48, 0x2B, 0x1C, 0xC1, 0x48, 0x8D, 0x05, 0x59, 0xC4, 0x77, 0x07, 0x4E, 0x8B, 0x34, 0xE0,
        ],
    ),
    // `mov rcx, r14; mov rdx, rbx; mov r8, rdi`.
    (FROM_ABOVE.1, &[0x4C, 0x89, 0xF1, 0x48, 0x89, 0xDA, 0x49, 0x89, 0xF8]),
    (FROM_ABOVE.0, &[0xCC, 0x48, 0x89, 0xE9, 0xE8]),
    // `mov rbp, r14; mov ecx, r14d; mov rdx, rbx; mov r8, rdi; mov r13, rsi`.
    (FROM_BELOW.1, &[0x4C, 0x89, 0xF5, 0x44, 0x89, 0xF1, 0x48, 0x89, 0xDA, 0x49, 0x89, 0xF8, 0x49, 0x89, 0xF5]),
    (FROM_BELOW.0, &[0xCC, 0x48, 0x8D, 0x0D]),
];

const MOST: Duration = Duration::from_secs(10);

static BASE: AtomicUsize = AtomicUsize::new(0);

/// # Safety
/// The program of this build is mapped at `base` for good.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    for (at, want) in CODE {
        // SAFETY: in the mapped program.
        if unsafe { std::slice::from_raw_parts((base + at) as *const u8, want.len()) } != want {
            return Err(format!("another code at +{at:#x}"));
        }
    }
    BASE.store(base, Relaxed);
    Ok(())
}

/// What is left of a heap, and where it begins, for the multiple. Nothing as long as it is not laid out.
fn laid_out(base: usize, heap: usize) -> Option<(u64, u64)> {
    // SAFETY: the engine's variables, which are there from the beginning. (What is written last is read first.)
    unsafe {
        let turn = ((base + TURNS + 24 * heap) as *const u64).read_volatile();
        let added = ((base + ADDED + 4 * heap) as *const u32).read_volatile();
        let begins = ((base + BEGINS + 8 * heap) as *const u64).read_volatile();
        let left = ((base + LEFT + 8 * heap) as *const u64).read_volatile();
        (turn != 0 && begins != 0 && left != 0).then(|| (left, u64::from(added).wrapping_add(begins).wrapping_sub(turn)))
    }
}

/// A thread stopped. Whether it can go on, with the registers as they are then.
pub(super) fn goes_on(why: &EXCEPTION_RECORD, registers: &mut CONTEXT) -> bool {
    waits(why, registers, MOST)
}

fn waits(why: &EXCEPTION_RECORD, registers: &mut CONTEXT, most: Duration) -> bool {
    static TIMES: AtomicU64 = AtomicU64::new(0);
    let base = BASE.load(Relaxed);
    let rva = (registers.Rip as usize).wrapping_sub(base);
    let Some((stop, to)) = [FROM_ABOVE, FROM_BELOW].into_iter().find(|p| p.0 == rva) else { return false };
    // (With anything left, or in use, the heap was there.)
    if base == 0 || why.ExceptionCode != EXCEPTION_BREAKPOINT || why.ExceptionFlags != 0 || registers.R14 != 0 || !HEAPS.contains(&registers.R12) {
        return false;
    }
    // SAFETY: this thread's last error, which the engine may ask for next.
    let last = unsafe { GetLastError() };
    let from = Instant::now();
    let found = loop {
        match laid_out(base, registers.R12 as usize) {
            None if from.elapsed() < most => std::thread::sleep(Duration::from_millis(1)),
            found => break found,
        }
    };
    if let Some((left, begins)) = found {
        (registers.R14, registers.Rbx, registers.Rip) = (left, begins, (base + to) as u64);
        if stop == FROM_BELOW.0 {
            // (Where it keeps the list of beginnings meanwhile.)
            registers.Rsi = registers.R13;
        }
        if let Some(n) = helped(&TIMES) {
            tracing::warn!("the engine: a thread wanted room in frame heap {} before the heaps were laid out; it waited {:.1} ms for them ({n} times so far)", registers.R12, from.elapsed().as_secs_f64() * 1e3);
        }
    }
    // SAFETY: as above.
    unsafe { SetLastError(last) };
    found.is_some()
}
