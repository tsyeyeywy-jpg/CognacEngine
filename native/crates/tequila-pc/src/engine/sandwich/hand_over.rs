// SPDX-License-Identifier: GPL-3.0-or-later
// From LarpSandwich Native 0.2.0 by MochaMishu (hustler-pc/src/engine/hand_over.rs, GPL-3.0-or-later); what its head says of others' work stands. Brought to SHI8 on 2026-12-28.
//! The lists that are finished go to the card, though the next ones are not.
//!
//! The render thread cuts a frame into some fifty jobs for the recording threads ([`super::order`]). Behind the last of them it goes through the jobs in the frame's order: it waits until one is recorded,
//! and puts its lists into the row of its graphics queue. The row goes to the thread that feeds the card when there are 32 lists in it, not before. On the console, where a frame's lists are
//! recorded long before the card wants them, that is as good as at once. Here a frame begins as late as it can, for the player's sake, and the card had nothing left to do for 1.4 to 2.9 ms of
//! every frame while the lists it could have gone on with lay in the row: the render thread stood for a job that took long.
//!
//! So when the next job is not recorded yet, what is in the row goes, by the engine's own function for that. Order, waits and signals stay as they are: only the row is cut in more places, and where it is
//! cut was always a matter of how many lists there are.
//!
//! **When** is what matters. The row has no lock. The engine is safe because only one thread at a time may touch it: the render thread gives each job its *turn* (+0x55ACF10 adds 0x2000000 to a word of the
//! job's record and wakes who sleeps on it), and sleeps then until the job is over. From the turn to the end the thread that records the job may put lists into the row and let it go itself: a pass that kicks
//! its context (+0x56F60, +0x57300), or one that has no page left (+0x49B0, +0x1A85220). So ours lets the row go right *before* the turn is given, when the job before is over and this one's thread still waits
//! for its turn: that is where the render thread itself puts the lists of the job before into the row. (A first form did it behind the turn. A review found that.)
//!
//! Only where the title draws alone, with more recording threads than it was built with ([`super::super::threads::expanded`]): the scheduler of its other
//! queues (+0x133150) may reach this row from threads of its own. And not while the end of a frame runs beside the next one, which was never tried with
//! it. `SHI8_HAND_OVER=0`: as the engine has it. In 44,000 turns of traffic nobody but the render thread touched the row at all (LarpSandwich's count).
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

/// The engine's loop: give the job its turn (+0x55ACF10), wait for the job's event (+0x1784D0, an event that is taken by who waited), say what is to be done when its lists are gone,
/// put them into the row (+0x51706A0), and so on.
const LOOP: usize = 0x43C_3D41;
const LOOP_IS: [u8; 54] = [
    0x4C, 0x8D, 0x35, 0x40, 0x81, 0x87, 0x05, 0x4C, 0x89, 0xF1, 0x49, 0x8D, 0x6E, 0xD8, 0xE8, 0xBC, 0x91, 0x1E, 0x01, 0x49, 0x8B, 0x4E, 0xF0, 0xE8, 0x73, 0x47, 0xDB, 0xFB, 0x49, 0x8B, 0x4E, 0xE8, 0x4C, 0x89,
    0x79, 0x18, 0x48, 0x89, 0x69, 0x20, 0xE8, 0x32, 0xC9, 0xDA, 0x00, 0x49, 0x83, 0xC6, 0x30, 0x49, 0xFF, 0xCC, 0x75, 0xD1,
];
/// Its call that gives the turn, with the address of the word in the job's record.
const TURNS: usize = 0x43C_3D4F;
const TURNS_IS: [u8; 5] = [0xE8, 0xBC, 0x91, 0x1E, 0x01];
/// `lock xadd [rcx], 2000000h; cmp; jae` who sleeps is woken.
const TURN: (usize, [u8; 16]) = (0x55A_CF10, [0xB8, 0x00, 0x00, 0x00, 0x02, 0xF0, 0x0F, 0xC1, 0x01, 0x3D, 0x00, 0x00, 0x00, 0x10, 0x0F, 0x83]);
/// Where that word is in the record, and the byte that says that the job is over: cleared as the job is queued, set under the engine's lock when it is done.
const WORD_AT: usize = 0x28;
const OVER_AT: usize = 0x20;
const CLEARED: (usize, [u8; 4]) = (0x55C_C04D, [0xC6, 0x41, 0x20, 0x00]);
const DONE: (usize, [u8; 4]) = (0x4DE_B5B6, [0xC6, 0x46, 0x20, 0x01]);
/// The wait: `mov edx, -1; jmp WaitForSingleObject`.
const WAIT: (usize, [u8; 8]) = (0x17_84D0, [0xBA, 0xFF, 0xFF, 0xFF, 0xFF, 0x48, 0xFF, 0x25]);
/// How such events are made: `CreateEvent` with nothing but noughts, so whoever waited for one takes it.
const EVENT: (usize, [u8; 13]) = (0x19E_CD00, [0x31, 0xC9, 0x31, 0xD2, 0x45, 0x31, 0xC0, 0x45, 0x31, 0xC9, 0x48, 0xFF, 0x25]);
/// `(row, out: the number of its signal)`: all that is in the row goes to the thread that feeds the card. The render thread itself calls it in the function below when the row is long enough.
const GOES: usize = 0x50B_B280;
/// Its beginning: `mov ebp, [rcx+503Ch]; mov eax, [rcx+5038h]` are the two ends of the row.
const GOES_IS: [u8; 28] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x58, 0x8B, 0xA9, 0x3C, 0x50, 0x00, 0x00, 0x8B, 0x81, 0x38, 0x50, 0x00, 0x00, 0x48, 0x89, 0xCE, 0x45,
];
/// Where the function that puts lists into the row calls it: `lea rcx, [row]; lea rdx, [rsp+30h]; call`, behind `test al, al; je`.
const PUTS: (usize, [u8; 21]) = (0x2A_4576, [0x84, 0xC0, 0x74, 0x11, 0x48, 0x8D, 0x0D, 0x17, 0xC9, 0x33, 0x07, 0x48, 0x8D, 0x54, 0x24, 0x30, 0xE8, 0xF5, 0x6C, 0xE1, 0x04]);
/// The graphics queue's row, and in it where the next entry to go and the next free one stand, of so many.
const ROW: usize = 0x75E_0E98;
const FIRST: usize = 0x5038;
const NEXT: usize = 0x503C;
const PLACES: u32 = 0x100;

static BASE: AtomicUsize = AtomicUsize::new(0);
/// How often lists went ahead since the last line.
static WENT: AtomicU64 = AtomicU64::new(0);

/// So many entries are worth a call of their own. (With one at least it is two calls more in a frame, and no faster.)
const WORTH: u32 = 8;

fn waiting(first: u32, next: u32) -> u32 {
    next.wrapping_sub(first) % PLACES
}

fn goes(over: bool, waiting: u32, beside: bool) -> bool {
    !over && waiting >= WORTH && !beside
}

/// In place of the call that gives a job its turn: what is in the row goes before that, if the job is not over yet.
extern "system" fn gives_turn(word: usize) {
    let (base, record) = (BASE.load(Relaxed), word - WORD_AT);
    let row = base + ROW;
    // SAFETY: the engine's record of the job, and its row, which nobody else touches between the end of one job and the turn of the next.
    let (over, n) = unsafe { (((record + OVER_AT) as *const u8).read_volatile() != 0, waiting(((row + FIRST) as *const u32).read_volatile(), ((row + NEXT) as *const u32).read_volatile())) };
    if goes(over, n, crate::render::ends_beside()) {
        let mut signal = 0u64;
        // SAFETY: the engine's function, on its thread and in the state in which it put the lists of the job before into the row, which lets it go itself when it is long enough.
        unsafe { std::mem::transmute::<usize, extern "system" fn(usize, *mut u64)>(base + GOES)(row, &mut signal) };
        WENT.fetch_add(1, Relaxed);
    }
    // SAFETY: the function the call was to, with its argument.
    unsafe { std::mem::transmute::<usize, extern "system" fn(usize)>(base + TURN.0)(word) };
}

/// For the log.
pub(super) fn line() -> Option<String> {
    let went = WENT.swap(0, Relaxed);
    (went > 0).then(|| format!("handing on: finished lists went to the card {went} times before the next job was recorded"))
}

/// # Safety
/// The program of this build is mapped at `base`, nothing of it runs yet, and the recording threads are chosen.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    if !super::super::threads::expanded() || super::super::split::active() {
        return Err("the title keeps its own queues, or its lighting is recorded in parts".into());
    }
    let all: [(usize, &[u8]); 8] =
        [(LOOP, &LOOP_IS), (TURN.0, &TURN.1), (CLEARED.0, &CLEARED.1), (DONE.0, &DONE.1), (WAIT.0, &WAIT.1), (EVENT.0, &EVENT.1), (GOES, &GOES_IS), (PUTS.0, &PUTS.1)];
    // SAFETY: in the mapped program.
    if let Some((at, _)) = all.iter().find(|(at, is)| unsafe { std::slice::from_raw_parts((base + at) as *const u8, is.len()) } != *is) {
        return Err(format!("another code at +{at:#x}"));
    }
    BASE.store(base, Relaxed);
    // SAFETY: by contract; compared just now.
    unsafe { larp_loader::call_site(base + TURNS, &TURNS_IS, gives_turn as *const () as usize) }.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_goes_round() {
        assert_eq!([waiting(3, 3), waiting(3, 10), waiting(250, 4), waiting(0, 255)], [0, 7, 10, 255]);
    }

    #[test]
    fn only_a_job_that_is_not_done_lets_the_row_go() {
        assert!(goes(false, 8, false) && goes(false, 31, false));
        assert!(!goes(true, 31, false) && !goes(false, 7, false) && !goes(false, 31, true));
    }

    /// The call is where the loop has it.
    #[test]
    fn the_call_stands_in_the_loop() {
        assert_eq!(LOOP_IS[TURNS - LOOP..][..5], TURNS_IS);
        let to = i32::from_le_bytes(TURNS_IS[1..].try_into().unwrap()) as isize;
        assert_eq!((TURNS + 5).wrapping_add_signed(to), TURN.0);
    }
}
