// SPDX-License-Identifier: GPL-3.0-or-later
// From LarpSandwich Native 0.2.0 by MochaMishu (hustler-pc/src/engine/gone.rs, GPL-3.0-or-later): of its places those nobody looked after here. (Seats, a
// script's field of nothing, a mission's keeper and the jobs' places are `larp_loader`'s.) Brought to SHI8 on 2026-12-28.
//! Places where the engine stops because of something that is not there (any more), and what it is told instead: "nothing there", in the way the function
//! has for that itself. Nothing of its code is changed: the thread that stopped goes on elsewhere ([`larp_loader::rescue_with`]).
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};

use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, EXCEPTION_BREAKPOINT};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD, ReadProcessMemory};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use super::helped;

/// Where the engine stops, and the code that is relied on.
struct Place {
    at: usize,
    code: &'static [(usize, &'static [u8])],
}

/// The way out with "no" of the search among vehicles.
const NOT_THIS_VEHICLE: usize = 0x4BE_BBB1;
/// Where the list of things to mark goes on with the next: `add rdi, 20h` and so on.
const NEXT_TO_MARK: usize = 0x35B_739A;
/// Where the interpreter goes on with an entry of a list in its place on the stack.
const ENTRY_IS_READ: usize = 0x3DE_82F7;

const VEHICLE: usize = 0;
const STREAMING: usize = 1;
const MARKS: usize = 2;
const LISTS: usize = 3;
const PLACES: [Place; 4] = [
    // `mov rax, [rax+0x650]`: what a vehicle's model says of who sits in it.
    Place {
        at: 0x4BE_BB60,
        code: &[
            (0x4BE_BB60, &[0x48, 0x8B, 0x80, 0x50, 0x06, 0, 0, 0x48, 0x63, 0x48, 0x10]),
            (NOT_THIS_VEHICLE, &[0x31, 0xFF, 0x89, 0xF8, 0x48, 0x83, 0xC4, 0x28, 0x5B, 0x5D, 0x5F, 0x5E, 0xC3]),
        ],
    },
    // `cmp al, 1; ja; test bl, 1; je <its end>; int3; jmp <its end>`.
    Place { at: 0x227_9DAA, code: &[(0x227_9DA1, &[0x3C, 0x01, 0x77, 0x05, 0xF6, 0xC3, 0x01, 0x74, 0x97, 0xCC, 0xEB, 0x94])] },
    // `mov rcx, [r9+28h]; xor edx, edx; shr rax, 8; or [rcx+340h], rax`: what is marked of a thing. And the way to the next one of the list.
    Place {
        at: 0x35B_72AF,
        code: &[
            (0x35B_72A5, &[0x49, 0x8B, 0x49, 0x28, 0x31, 0xD2, 0x48, 0xC1, 0xE8, 0x08, 0x48, 0x09, 0x81, 0x40, 0x03, 0, 0]),
            (NEXT_TO_MARK, &[0x48, 0x83, 0xC7, 0x20, 0x49, 0x83, 0xC7, 0x20, 0x48, 0x39, 0xF7, 0x0F, 0x85, 0x81, 0xFE, 0xFF, 0xFF]),
        ],
    },
    // `cmp edx, [rax+8]; jae`: is this number within the list? And behind it: `add qword [r13], -8; jmp`.
    Place {
        at: 0x3DE_39F1,
        code: &[
            (0x3DE_39E2, &[0x49, 0x8B, 0x4D, 0, 0x8B, 0x51, 0xF8, 0x48, 0x8B, 0x41, 0xF0, 0x48, 0x83, 0xC1, 0xF0, 0x3B, 0x50, 0x08, 0x73, 0x11, 0x0F, 0xAF, 0x50, 0x10]),
            (ENTRY_IS_READ, &[0x49, 0x83, 0x45, 0, 0xF8, 0xE9, 0x24, 0x13, 0, 0]),
        ],
    },
];

static BASE: AtomicUsize = AtomicUsize::new(0);
/// Which of [`PLACES`] are looked after, a bit each.
static ON: AtomicU32 = AtomicU32::new(0);

/// # Safety
/// The program of this build is mapped at `base` for good.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    let mut on = 0;
    for (i, place) in PLACES.iter().enumerate() {
        // SAFETY: in the mapped program.
        let differs = place.code.iter().find(|(at, is)| unsafe { std::slice::from_raw_parts((base + at) as *const u8, is.len()) } != *is);
        match differs {
            None => on |= 1 << i,
            Some((at, _)) => tracing::info!("the engine: what is gone at +{:#x}: another code at +{at:#x}", place.at),
        }
    }
    if on == 0 {
        return Err("another code at all of them".into());
    }
    BASE.store(base, Relaxed);
    ON.store(on, Relaxed);
    larp_loader::rescue_with(goes_on);
    Ok(())
}

/// A thread stopped. Whether it can go on, with the registers as they are then.
fn goes_on(why: &EXCEPTION_RECORD, registers: &mut CONTEXT) -> bool {
    super::early::goes_on(why, registers) || told(BASE.load(Relaxed), ON.load(Relaxed), why, registers)
}

fn told(base: usize, on: u32, why: &EXCEPTION_RECORD, registers: &mut CONTEXT) -> bool {
    static TIMES: [AtomicU64; PLACES.len()] = [const { AtomicU64::new(0) }; PLACES.len()];
    let rva = (registers.Rip as usize).wrapping_sub(base);
    let Some(place) = PLACES.iter().position(|p| p.at == rva).filter(|p| base != 0 && on >> p & 1 != 0) else { return false };
    // (What was read, and from where; or it is the engine's own stop.)
    let read = match why.ExceptionCode {
        _ if why.ExceptionFlags != 0 => return false,
        // (Of these places one alone writes.)
        EXCEPTION_ACCESS_VIOLATION if why.NumberParameters == 2 && why.ExceptionInformation[0] == usize::from(place == MARKS) => Some(why.ExceptionInformation[1]),
        EXCEPTION_BREAKPOINT => None,
        _ => return false,
    };
    let to = match (place, read) {
        // (At the first thing it reads of it, with the stack as at the way out.)
        (VEHICLE, Some(0x650)) => (registers.Rax == 0).then_some(NOT_THIS_VEHICLE),
        (STREAMING, None) => Some(rva + 1),
        // (All that is left to do for it is written into the same thing.)
        (MARKS, Some(0x340)) => (registers.Rcx == 0).then_some(NEXT_TO_MARK),
        (LISTS, Some(8)) => no_list(registers).then_some(ENTRY_IS_READ),
        _ => None,
    };
    let Some(to) = to else { return false };
    registers.Rip = (base + to) as u64;
    if let Some(n) = helped(&TIMES[place]) {
        let what = match place {
            VEHICLE => "a search among vehicles met one whose model is gone: it is not the one that is looked for",
            MARKS => "a thing was taken away while a list still had it: there is nothing to mark",
            LISTS => "a script read an entry of a list that is not there: it is told 0",
            _ => "nothing more fits into the streamed memory while the game loads, and the engine wanted to end the game: it goes on trying",
        };
        tracing::warn!("the engine: {what} ({n} times so far)");
    }
    true
}

/// The list lies on the script's stack as the nought it is, two places below the top, and there the entry is to go: so the answer is there already.
fn no_list(registers: &CONTEXT) -> bool {
    let place = registers.Rcx as usize;
    registers.Rax == 0 && word(registers.R13 as usize) == place.checked_add(16) && word(place) == Some(0)
}

/// Memory that may not be there.
fn word(at: usize) -> Option<usize> {
    let (mut bytes, mut n) = ([0u8; 8], 0);
    // SAFETY: Windows reads our own process, and says so if it cannot; there is room for as much.
    let there = unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const _, bytes.as_mut_ptr().cast(), 8, &mut n) } != 0;
    (there && n == 8).then_some(usize::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: usize = 0x1_4000_0000;

    fn stops(at: usize, code: i32, information: Option<[usize; 2]>) -> (EXCEPTION_RECORD, CONTEXT) {
        // SAFETY: plain data.
        let (mut why, mut registers): (EXCEPTION_RECORD, CONTEXT) = unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
        (why.ExceptionCode, registers.Rip) = (code, (BASE + at) as u64);
        if let Some([way, from]) = information {
            why.NumberParameters = 2;
            (why.ExceptionInformation[0], why.ExceptionInformation[1]) = (way, from);
        }
        (why, registers)
    }

    #[test]
    fn only_what_is_known_goes_on() {
        let (why, mut r) = stops(PLACES[VEHICLE].at, EXCEPTION_ACCESS_VIOLATION, Some([0, 0x650]));
        assert!(told(BASE, 15, &why, &mut r) && r.Rip == (BASE + NOT_THIS_VEHICLE) as u64);
        let (why, mut r) = stops(PLACES[VEHICLE].at, EXCEPTION_ACCESS_VIOLATION, Some([0, 0x650]));
        r.Rax = 0x1000;
        assert!(!told(BASE, 15, &why, &mut r), "a model that is there");
        r.Rax = 0;
        assert!(!told(BASE, 14, &why, &mut r) && !told(0, 15, &why, &mut r), "nobody looks after it");
        let (why, mut r) = stops(PLACES[STREAMING].at, EXCEPTION_BREAKPOINT, None);
        assert!(told(BASE, 15, &why, &mut r) && r.Rip == (BASE + PLACES[STREAMING].at + 1) as u64);
        let (why, mut r) = stops(PLACES[MARKS].at, EXCEPTION_ACCESS_VIOLATION, Some([1, 0x340]));
        assert!(told(BASE, 15, &why, &mut r) && r.Rip == (BASE + NEXT_TO_MARK) as u64);
        let (why, mut r) = stops(PLACES[MARKS].at, EXCEPTION_ACCESS_VIOLATION, Some([0, 0x340]));
        assert!(!told(BASE, 15, &why, &mut r), "it read there");
        let (why, mut r) = stops(PLACES[MARKS].at + 3, EXCEPTION_BREAKPOINT, None);
        assert!(!told(BASE, 15, &why, &mut r), "another place");
    }

    #[test]
    fn a_list_that_is_not_there_is_seen_by_the_scripts_stack() {
        let mut stack = [0usize; 4];
        let top = std::ptr::from_ref(&stack) as usize + 16;
        stack[3] = top;
        let (why, mut r) = stops(PLACES[LISTS].at, EXCEPTION_ACCESS_VIOLATION, Some([0, 8]));
        (r.R13, r.Rcx) = (std::ptr::from_ref(&stack[3]) as u64, (top - 16) as u64);
        assert!(told(BASE, 15, &why, &mut r) && r.Rip == (BASE + ENTRY_IS_READ) as u64);
        let (why, mut r) = stops(PLACES[LISTS].at, EXCEPTION_ACCESS_VIOLATION, Some([0, 8]));
        assert!(!told(BASE, 15, &why, &mut r), "another stack");
    }
}
