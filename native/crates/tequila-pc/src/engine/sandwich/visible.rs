// SPDX-License-Identifier: GPL-3.0-or-later
// From LarpSandwich Native 0.2.0 by MochaMishu (hustler-pc/src/engine/visible.rs, GPL-3.0-or-later); what its head says of others' work stands. Brought to SHI8 on 2026-12-28.
//! The engine's list of all that a frame sees, kept within its room.
//!
//! The list is an array of 47,500 records of 32 bytes, in the program's own data, and beside it one of 5,500 batches the records came in. Two functions add
//! to them, from many threads at once, and neither looks whether there is room: the setup writes both sizes down (`+0x80D5C3`), and nobody reads them. Right
//! behind the last record lies the pointer to the next free one. So the record after the last is written over that pointer, the one after it goes
//! wherever a thing of the world happens to be, and the sorting that follows runs through the game's memory. Behind the last batch lies their count: a job
//! that comes later looks for a free place there and never finds one. The more is drawn, and the farther out, the nearer that is.
//!
//! Here both functions are asked first. A single thing that finds no room is left out, a job's batch (up to 320) is cut to the room there is: that is not drawn
//! in this frame, and nothing else happens. With room nothing changes.
//!
//! After Darner (`engine/instance_list.rs`, GPL-3.0-or-later), who has it from Vodka: pull request 96 by grosterr, on the guard for the first
//! function by sanleesam (larp 3217). Other than there both arrays are looked after with one word, so that a batch costs two locked steps and not four; and
//! the log says how full the list was.
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*};

use larp_game::hooks::Function;

use super::helped;

/// `(thing) -> its record`: adds one. Both who call it look at nothing it gives back. `push rsi, rdi, rbx; mov eax, 20h`.
const ONE: Function = Function { rva: 0x25E_6310, entry: &[0x56, 0x57, 0x53, 0xB8, 0x20, 0, 0, 0], rip_relative: &[] };
/// `(job, batch)`: adds what a job found: how many is at 4 of the batch, and the records are from 0x10 on. `push rsi, rdi, rbx; sub rsp, 20h`.
const MANY: Function = Function { rva: 0x4F2_AAD0, entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20], rip_relative: &[] };
/// Where what the job's first word names has the address of the list's [`NEXT`]. (There are jobs for other lists.)
const LIST_OF_JOB: usize = 0x2_8578;
/// The batches (16 bytes each), their count, the records, the place of the next one.
const BATCHES: usize = 0x93F_6820;
const BATCHES_USED: usize = 0x940_BFE0;
const RECORDS: usize = 0x940_BFF0;
const NEXT: usize = 0x957_F170;
const RECORD: usize = 32;

const MOST_RECORDS: usize = (NEXT - RECORDS) / RECORD;
const MOST_BATCHES: usize = (BATCHES_USED - BATCHES) / 16;

static BASE: AtomicUsize = AtomicUsize::new(0);
static ENGINES_ONE: AtomicUsize = AtomicUsize::new(0);
static ENGINES_MANY: AtomicUsize = AtomicUsize::new(0);
/// The room that calls under way have taken: records, and above 32 bits batches.
static UNDER_WAY: AtomicU64 = AtomicU64::new(0);

const BATCH: u64 = 1 << 32;

/// Room for one call, until that is through. Each takes it before it looks how full the list is. So whichever of several looks last counts all the
/// others: those that are through are in the list, the rest are here. (Or in both, and then something is left out a little early.)
struct Room<'a> {
    all: &'a AtomicU64,
    taken: u64,
}

impl Drop for Room<'_> {
    fn drop(&mut self) {
        self.all.fetch_sub(self.taken, SeqCst);
    }
}

impl<'a> Room<'a> {
    /// For up to `wanted` records and so many `batches` (as [`BATCH`]es), of what is `used` (records, batches) already.
    fn take(all: &'a AtomicU64, wanted: u32, batches: u64, used: impl Fn() -> [usize; 2]) -> Option<Room<'a>> {
        let mut records = wanted;
        while records != 0 {
            let taken = u64::from(records) + batches;
            let others = all.fetch_add(taken, SeqCst);
            let room = Room { all, taken };
            let [r, b] = used();
            if batches != 0 && b + (others >> 32) as usize >= MOST_BATCHES {
                return None;
            }
            let free = MOST_RECORDS.saturating_sub(r + others as u32 as usize);
            if free >= records as usize {
                return Some(room);
            }
            // (Less than was asked for just now.)
            records = free as u32;
        }
        None
    }

    fn records(&self) -> u32 {
        self.taken as u32
    }
}

/// How many records there are if the next one goes to `next`. (What is no place of the list's was written over: then it is full.)
fn records(base: usize, next: usize) -> usize {
    match next.checked_sub(base + RECORDS) {
        Some(bytes) if bytes.is_multiple_of(RECORD) => (bytes / RECORD).min(MOST_RECORDS),
        _ => MOST_RECORDS,
    }
}

/// Records and batches there are.
fn used(base: usize) -> [usize; 2] {
    // SAFETY: variables of the program's, aligned; the engine changes them by whole words and locked steps.
    let (next, batches) = unsafe { (AtomicUsize::from_ptr((base + NEXT) as *mut usize), AtomicU32::from_ptr((base + BATCHES_USED) as *mut u32)) };
    [records(base, next.load(SeqCst)), batches.load(SeqCst) as usize]
}

/// Says when the list was fuller than ever, in eighths from the half on.
fn how_full(records: usize) {
    static MOST: AtomicUsize = AtomicUsize::new(3);
    let eighths = records * 8 / MOST_RECORDS;
    if eighths > MOST.load(Relaxed) && eighths > MOST.fetch_max(eighths, Relaxed) {
        tracing::info!("the engine: a frame saw {records} things; there is room for {MOST_RECORDS}");
    }
}

fn left_out(things: u32) {
    static THINGS: AtomicU64 = AtomicU64::new(0);
    static TIMES: AtomicU64 = AtomicU64::new(0);
    let all = THINGS.fetch_add(things.into(), Relaxed) + u64::from(things);
    if let Some(n) = helped(&TIMES) {
        tracing::warn!("the engine: a frame saw more than its list has room for, and {things} things were not drawn in it ({all} in {n} times so far); a shorter draw distance has fewer");
    }
}

extern "system" fn one(thing: usize) -> usize {
    let base = BASE.load(Relaxed);
    let Some(_room) = Room::take(&UNDER_WAY, 1, 0, || used(base)) else {
        left_out(1);
        return 0;
    };
    // SAFETY: the function whose place this took, with its own argument.
    let engine: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(ENGINES_ONE.load(Acquire)) };
    engine(thing)
}

extern "system" fn many(job: *const usize, batch: *mut u32) -> usize {
    let base = BASE.load(Relaxed);
    // SAFETY: as in `one`.
    let engine: extern "system" fn(*const usize, *mut u32) -> usize = unsafe { std::mem::transmute(ENGINES_MANY.load(Acquire)) };
    // SAFETY: the engine's job and what it found, on its own stack; the function reads the same words.
    let (next, found) = unsafe { (((*job + LIST_OF_JOB) as *const usize).read(), batch.add(1).read()) };
    if found == 0 || next != base + NEXT {
        return engine(job, batch);
    }
    let room = Room::take(&UNDER_WAY, found, BATCH, || {
        let used = used(base);
        how_full(used[0]);
        used
    });
    let fit = room.as_ref().map_or(0, Room::records);
    if fit < found {
        left_out(found - fit);
        // SAFETY: as above. (With none the function does nothing.)
        unsafe { batch.add(1).write(fit) };
    }
    engine(job, batch)
}

/// # Safety
/// The program of this build is mapped at `base`, and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    BASE.store(base, Relaxed);
    let both = [(&ONE, one as *const () as usize, &ENGINES_ONE), (&MANY, many as *const () as usize, &ENGINES_MANY)];
    for (f, ..) in both {
        // SAFETY: in the mapped program.
        if unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } != f.entry {
            return Err(format!("another code at +{:#x}", f.rva));
        }
    }
    for (f, ours, engines) in both {
        // SAFETY: by contract; each does without the other.
        unsafe { super::before(base, f, ours, engines, "the list of what a frame sees")? };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_that_is_none_of_the_lists_means_it_is_full() {
        const BASE: usize = 0x1_4000_0000;
        let first = BASE + RECORDS;
        assert_eq!((MOST_RECORDS, MOST_BATCHES), (47_500, 5_500));
        assert_eq!([first, first + 96, BASE + NEXT].map(|next| records(BASE, next)), [0, 3, 47_500]);
        // (A thing's address, as the record after the last leaves it.)
        assert_eq!([0, 0x2_6728_2200, first - 32, first + 1, BASE + NEXT + 32, usize::MAX].map(|next| records(BASE, next)), [47_500; 6]);
    }

    #[test]
    fn a_call_gets_what_is_left_and_gives_it_back() {
        let all = AtomicU64::new(0);
        let take = |wanted, batches, r, b| Room::take(&all, wanted, batches, move || [r, b]);
        let fits = |wanted, r, b| take(wanted, BATCH, r, b).map(|room| room.records());
        assert_eq!([fits(320, 47_180, 0), fits(320, 47_181, 0), fits(320, 47_500, 0)], [Some(320), Some(319), None]);
        // The batches have an end of their own, which a single thing does not come near.
        assert_eq!([fits(1, 0, 5_499), fits(1, 0, 5_500)], [Some(1), None]);
        assert!(take(1, 0, 0, 5_500).is_some());
        // Whoever is not through yet counts.
        let (first, second) = (take(320, BATCH, 47_000, 5_498).unwrap(), take(320, BATCH, 47_000, 5_498).unwrap());
        assert_eq!((first.records(), second.records()), (320, 180));
        assert!(take(1, 0, 47_000, 0).is_none() && take(1, BATCH, 0, 5_498).is_none());
        drop((first, second));
        assert_eq!(all.load(SeqCst), 0);
    }
}
