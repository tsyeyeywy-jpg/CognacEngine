//! The memory of transient mip buffers (`super::Memory`), kept for the next
//! reads.
//!
//! Each read of a mip handle's open change gets real memory of its length
//! (`super::read_into`), on the title's thread that issues the read. It was
//! `vec![0u8; len]` every time: the allocator gives the pages of large blocks
//! back to the system soon after they are freed, so each read's pages were
//! faulted in and zeroed by the system again. In the 13 December city run
//! (frame 12916) one title thread asked for 115 such blocks, 79.7 MB, in one
//! frame: 21,139 page faults and a 66 ms frame beside frames of 47 ms.
//!
//! A block freed here is kept, up to a cap, and handed to the next read of
//! the same size class. Clear the used bytes before returning a block to
//! the pool, normally on a storage worker, outside both locks. The read sees
//! exactly what a new zeroed block gives (a stream that ends short of its
//! destination leaves zeros, never the bytes of an earlier read), without
//! the page faults. The cap bounds what the kept blocks hold; it is a third
//! while the PC is short of memory or of commit, and none only when it is all
//! but out ([`cap_with`]). Letting every block go at 2 GiB free made the
//! shortage worse: on a 32 GB PC with 1 to 1.9 GB free through a whole run, 9
//! reads in 10 made their block anew, 25,000 of them, 30 GB faulted in and
//! zeroed on the title's thread for the 128 MiB that were not kept.
//!
//! `COGNAC_MIP_POOL_MB` sets the cap in MiB (default [`DEFAULT_CAP_MB`]); 0
//! keeps nothing, the earlier behaviour.

use std::alloc::{Layout, alloc_zeroed, dealloc};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Smaller blocks are left to the allocator, whose small pages stay in.
pub(super) const MIN: usize = 256 << 10;
/// Larger blocks are made and freed each time.
pub(super) const MAX: usize = 32 << 20;
/// What the kept blocks may hold together by default.
const DEFAULT_CAP_MB: usize = 192;
/// Alignment of every block (a cache line).
const ALIGN: usize = 64;
/// With less physical memory available than this, or less commit left, a
/// third of the cap is kept; with less than [`OUT`] of either, nothing.
const LOW: u64 = 1 << 30;
const OUT: u64 = 192 << 20;
/// How long a reading of the PC's memory stands.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// The size a block of `len` bytes is made with: `len` itself below
/// [`MIN`] or above [`MAX`] (not kept), else `len` rounded up to an eighth of
/// its power of two, so blocks of nearby sizes share a class (at most a
/// quarter more than asked for).
pub(super) fn class(len: usize) -> usize {
    if !(MIN..=MAX).contains(&len) {
        return len.max(1);
    }
    let step = len.next_power_of_two() / 8;
    len.div_ceil(step) * step
}

struct Kept {
    /// Free blocks by size class, the last freed last.
    free: BTreeMap<usize, Vec<usize>>,
    /// Bytes they hold.
    bytes: usize,
}

/// The kept blocks (one for the process; the tests make their own).
struct Pool(Mutex<Kept>);

impl Kept {
    /// A block of the class, out of the pool.
    fn pop(&mut self, class: usize) -> Option<usize> {
        let blocks = self.free.get_mut(&class)?;
        let at = blocks.pop()?;
        // There are only a few dozen possible classes. Retain the empty
        // vector for the next return instead of rebuilding it on every hit.
        self.bytes -= class;
        Some(at)
    }

    /// Blocks out of the pool until `room` more bytes fit under `cap`, of the
    /// class that holds the most each time: what the reads ask for changes
    /// with the place, and blocks of the last one's sizes would hold the cap.
    fn make_room(&mut self, room: usize, cap: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        while self.bytes + room > cap {
            let Some(class) = self.free.iter().max_by_key(|(class, blocks)| **class * blocks.len()).map(|(&class, _)| class)
            else {
                break;
            };
            match self.pop(class) {
                Some(at) => out.push((at, class)),
                None => break,
            }
        }
        out
    }
}

impl Pool {
    const fn new() -> Pool {
        Pool(Mutex::new(Kept { free: BTreeMap::new(), bytes: 0 }))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

static KEPT: Pool = Pool::new();

/// Counts since the start: blocks handed out from the pool, made new (a
/// size the pool keeps), kept on free, freed for the cap, let go for want
/// of memory; and the most the pool held.
static FROM_POOL: AtomicU64 = AtomicU64::new(0);
static MADE: AtomicU64 = AtomicU64::new(0);
static KEPT_ON_FREE: AtomicU64 = AtomicU64::new(0);
static OVER_CAP: AtomicU64 = AtomicU64::new(0);
static LET_GO: AtomicU64 = AtomicU64::new(0);
static PEAK: AtomicU64 = AtomicU64::new(0);

/// The cap in bytes (`COGNAC_MIP_POOL_MB`).
fn cap() -> usize {
    static CAP: OnceLock<usize> = OnceLock::new();
    *CAP.get_or_init(|| {
        let mb = parse_cap_mb(std::env::var("COGNAC_MIP_POOL_MB").ok().as_deref());
        tracing::info!(cap_mb = mb, "mip read buffers: freed ones are kept for the next reads (COGNAC_MIP_POOL_MB, 0 keeps none)");
        mb << 20
    })
}

pub(super) fn parse_cap_mb(raw: Option<&str>) -> usize {
    match raw.map(str::trim) {
        None | Some("") => DEFAULT_CAP_MB,
        Some(v) => v.parse::<usize>().map_or(DEFAULT_CAP_MB, |mb| mb.min(4096)),
    }
}

fn layout(size: usize) -> Layout {
    // A size of at most MAX rounded to 64 bytes cannot overflow.
    Layout::from_size_align(size.max(1), ALIGN).expect("a block's layout")
}

/// A block of at least `len` zeroed bytes and the size it was made with
/// (what [`give`] takes back).
pub(super) fn take(len: usize) -> (*mut u8, usize) {
    take_with(&KEPT, len, cap())
}

fn take_with(pool: &Pool, len: usize, cap: usize) -> (*mut u8, usize) {
    let size = class(len);
    if cap != 0 && (MIN..=MAX).contains(&len) {
        let found = {
            let mut kept = pool.lock();
            // Of its class, or the next larger one kept, up to twice it.
            let class = kept.free.range(size..=size * 2).find(|(_, blocks)| !blocks.is_empty()).map(|(&class, _)| class);
            class.and_then(|class| Some((kept.pop(class)?, class)))
        };
        if let Some((at, size)) = found {
            FROM_POOL.fetch_add(1, Relaxed);
            // Every cached block is already zero over its full size.
            return (at as *mut u8, size);
        }
        MADE.fetch_add(1, Relaxed);
    }
    // SAFETY: a nonzero size.
    let at = unsafe { alloc_zeroed(layout(size)) };
    if at.is_null() {
        std::alloc::handle_alloc_error(layout(size));
    }
    (at, size)
}

/// Takes back a block [`take`] made with `size`: kept for the next read if
/// it fits under the cap and the PC has memory to spare, else freed.
///
/// # Safety
/// `at` and `size` are a pair [`take`] returned, nothing uses the block
/// any more, and only its first `used <= size` bytes may have changed.
pub(super) unsafe fn give(at: *mut u8, size: usize, used: usize) {
    // Small and oversized blocks never enter the pool.
    if !(MIN..=MAX).contains(&size) {
        // SAFETY: same layout used by take_with.
        unsafe { dealloc(at, layout(size)) };
        return;
    }
    // SAFETY: the caller's.
    unsafe { recycle(&KEPT, at, size, used, cap_with(cap(), memory())) }
}

#[cfg(test)]
unsafe fn give_with(pool: &Pool, at: *mut u8, size: usize, cap: usize) {
    // SAFETY: tests can write the entire block, including padding.
    unsafe { recycle(pool, at, size, size, cap) }
}

unsafe fn recycle(pool: &Pool, at: *mut u8, size: usize, used: usize, cap: usize) {
    if cap == 0 {
        let_go_all(pool);
    } else if (MIN..=MAX).contains(&size) && size <= cap && class(size) == size {
        // SAFETY: uniquely owned. The remainder was zero at allocation
        // and only the used prefix was exposed to the last request.
        debug_assert!(used <= size);
        unsafe { std::ptr::write_bytes(at, 0, used) };
        let out = {
            let mut kept = pool.lock();
            let out = kept.make_room(size, cap);
            kept.bytes += size;
            kept.free.entry(size).or_default().push(at as usize);
            PEAK.fetch_max(kept.bytes as u64, Relaxed);
            out
        };
        KEPT_ON_FREE.fetch_add(1, Relaxed);
        for (at, size) in out {
            OVER_CAP.fetch_add(1, Relaxed);
            // SAFETY: as in `let_go_all`.
            unsafe { dealloc(at as *mut u8, layout(size)) };
        }
        return;
    }
    // SAFETY: made by `take` with this size (the caller's).
    unsafe { dealloc(at, layout(size)) };
}

/// Frees every kept block.
fn let_go_all(pool: &Pool) {
    let blocks = {
        let mut kept = pool.lock();
        kept.bytes = 0;
        std::mem::take(&mut kept.free)
    };
    for (size, ats) in blocks {
        for at in ats {
            LET_GO.fetch_add(1, Relaxed);
            // SAFETY: kept blocks are blocks `take` made with their class
            // size, and no one holds them.
            unsafe { dealloc(at as *mut u8, layout(size)) };
        }
    }
}

/// The PC's memory ([`read_memory`]), read at most once every [`LOOK_EVERY`].
fn memory() -> Option<(u64, u64)> {
    type Reading = (Instant, Option<(u64, u64)>);
    static LAST: Mutex<Option<Reading>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, memory)) = *last
        && at.elapsed() < LOOK_EVERY
    {
        return memory;
    }
    let memory = read_memory();
    *last = Some((Instant::now(), memory));
    memory
}

/// Available physical memory and commit left, in bytes.
fn read_memory() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: plain data the call fills in.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: a sized structure.
    let ok = unsafe { GlobalMemoryStatusEx(&mut m) } != 0;
    ok.then_some((m.ullAvailPhys, m.ullAvailPageFile))
}

/// What the kept blocks may hold of `cap` with this much physical memory
/// available and commit left.
fn cap_with(cap: usize, memory: Option<(u64, u64)>) -> usize {
    match memory.map(|(physical, commit)| physical.min(commit)) {
        Some(left) if left < OUT => 0,
        Some(left) if left < LOW => cap / 3,
        _ => cap,
    }
}

/// The pool's line beside the mip handles' (`super::line`), once a minute
/// at most and only when it was used.
pub(super) fn line() {
    static SAID: Mutex<Option<Instant>> = Mutex::new(None);
    {
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if said.is_some_and(|at| at.elapsed() < Duration::from_secs(60)) {
            return;
        }
        *said = Some(Instant::now());
    }
    let (from_pool, made) = (FROM_POOL.load(Relaxed), MADE.load(Relaxed));
    if from_pool + made == 0 {
        return;
    }
    let held = KEPT.lock().bytes;
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    tracing::info!(
        "mip read buffers of 256 KB to 32 MB since the start: from the kept ones {from_pool}, made {made} ({:.1}% kept \
         ones); kept on free {}, freed over the cap {}, let go for want of memory {}; held now {:.1} MB, at most {:.1} MB \
         (cap {:.0} MB, COGNAC_MIP_POOL_MB)",
        from_pool as f64 * 100.0 / (from_pool + made) as f64,
        KEPT_ON_FREE.load(Relaxed),
        OVER_CAP.load(Relaxed),
        LET_GO.load(Relaxed),
        mb(held as u64),
        mb(PEAK.load(Relaxed)),
        mb(cap() as u64),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frees what a test's own pool kept.
    fn reset(pool: &Pool) {
        let_go_all(pool);
    }

    #[test]
    fn classes_round_up_by_at_most_a_quarter_and_leave_other_sizes_alone() {
        assert_eq!(class(0), 1);
        assert_eq!(class(4096), 4096);
        assert_eq!(class(MIN - 1), MIN - 1);
        assert_eq!(class(MAX + 1), MAX + 1);
        for len in [MIN, MIN + 1, 300 << 10, 700 << 10, (1 << 20) + 1, 5 << 20, 13 << 20, MAX - 1, MAX] {
            let c = class(len);
            assert!(c >= len, "{len}");
            assert!(c as f64 <= len as f64 * 1.25 + 1.0, "{len} -> {c}");
            assert_eq!(class(c), c, "a class is its own class ({len})");
            assert_eq!(c % ALIGN, 0);
        }
    }

    #[test]
    fn the_cap_reads_from_the_switch() {
        assert_eq!(parse_cap_mb(None), DEFAULT_CAP_MB);
        assert_eq!(parse_cap_mb(Some("")), DEFAULT_CAP_MB);
        assert_eq!(parse_cap_mb(Some("0")), 0);
        assert_eq!(parse_cap_mb(Some(" 64 ")), 64);
        assert_eq!(parse_cap_mb(Some("many")), DEFAULT_CAP_MB);
        assert_eq!(parse_cap_mb(Some("1000000")), 4096);
    }

    #[test]
    fn a_kept_block_comes_back_zeroed_over_the_new_read() {
        let pool = Pool::new();
        let cap = 64 << 20;
        let len = 600 << 10;
        let (a, size) = take_with(&pool, len, cap);
        // SAFETY: `size >= len` bytes of a live block.
        unsafe { std::ptr::write_bytes(a, 0xAB, size) };
        // SAFETY: from `take_with`, no longer used.
        unsafe { give_with(&pool, a, size, cap) };
        // A shorter read of the same class gets the same block, zeroed over
        // its length: nothing of the earlier read shows through.
        let shorter = len - 4096;
        assert_eq!(class(shorter), size);
        let (b, size_b) = take_with(&pool, shorter, cap);
        assert_eq!((b, size_b), (a, size), "the kept block is handed out again");
        // SAFETY: `shorter` bytes of a live block.
        let bytes = unsafe { std::slice::from_raw_parts(b, shorter) };
        assert!(bytes.iter().all(|&x| x == 0), "a kept block is zero over the read's length");
        // SAFETY: as above.
        unsafe { give_with(&pool, b, size_b, cap) };
        reset(&pool);
    }

    #[test]
    fn a_longer_read_after_a_short_one_gets_clean_padding() {
        let pool = Pool::new();
        let cap = 8 << 20;
        let n = 1 << 20;
        let (at, size) = take_with(&pool, n, cap);
        // SAFETY: each block is returned once with its exact dirty prefix.
        unsafe {
            std::ptr::write_bytes(at, 0x4a, n);
            recycle(&pool, at, size, n, cap);
            let (short, class) = take_with(&pool, n / 2, cap);
            assert_eq!(short, at);
            std::ptr::write_bytes(short, 0xab, n / 2);
            recycle(&pool, short, class, n / 2, cap);
            let (again, class) = take_with(&pool, n, cap);
            assert_eq!(again, at);
            assert!(std::slice::from_raw_parts(again, n).iter().all(|&b| b == 0));
            recycle(&pool, again, class, n, 0);
        }
    }

    #[test]
    fn nothing_is_kept_past_the_cap_nor_with_the_pool_off_nor_when_memory_is_short() {
        let pool = Pool::new();
        let len = 1 << 20;
        let cap = 2 * class(len);
        let blocks: Vec<_> = (0..3).map(|_| take_with(&pool, len, cap)).collect();
        for &(at, size) in &blocks {
            // SAFETY: from `take_with`, no longer used.
            unsafe { give_with(&pool, at, size, cap) };
        }
        assert_eq!(pool.lock().bytes, cap, "two kept, one freed");
        // All but out of memory: every kept block goes, and the freed one too.
        let (at, size) = take_with(&pool, len, cap);
        // SAFETY: as above.
        unsafe { give_with(&pool, at, size, 0) };
        assert_eq!(pool.lock().bytes, 0);
        assert!(pool.lock().free.is_empty());
        // The pool off (cap 0): made zeroed, freed on give.
        let (at, size) = take_with(&pool, len, 0);
        // SAFETY: `len` bytes of a live block.
        assert!(unsafe { std::slice::from_raw_parts(at, len) }.iter().all(|&x| x == 0));
        // SAFETY: as above.
        unsafe { give_with(&pool, at, size, 0) };
        assert_eq!(pool.lock().bytes, 0);
        reset(&pool);
    }

    #[test]
    fn small_and_huge_reads_are_not_kept() {
        let pool = Pool::new();
        let cap = 256 << 20;
        for len in [1usize, 4096, MIN - 1, MAX + 1] {
            let (at, size) = take_with(&pool, len, cap);
            assert_eq!(size, len.max(1));
            // SAFETY: from `take_with`, no longer used.
            unsafe { give_with(&pool, at, size, cap) };
            assert_eq!(pool.lock().bytes, 0, "{len}");
        }
        reset(&pool);
    }

    #[test]
    fn sizes_that_alternate_get_their_own_blocks_and_stay_zero() {
        let pool = Pool::new();
        let cap = 128 << 20;
        let sizes = [300 << 10, 5 << 20, 700 << 10, 300 << 10, 5 << 20, (5 << 20) - 12345, 700 << 10];
        for round in 0..4u8 {
            let mut held = Vec::new();
            for &len in &sizes {
                let (at, size) = take_with(&pool, len, cap);
                assert!(size >= len);
                // SAFETY: `len` bytes of a live block.
                let bytes = unsafe { std::slice::from_raw_parts_mut(at, len) };
                assert!(bytes.iter().all(|&x| x == 0), "round {round}, {len}: zero when handed out");
                bytes.fill(0xC0 | round);
                held.push((at, size));
            }
            // Distinct blocks while held together.
            let mut ats: Vec<_> = held.iter().map(|&(at, _)| at as usize).collect();
            ats.sort_unstable();
            ats.dedup();
            assert_eq!(ats.len(), sizes.len());
            for (at, size) in held {
                // SAFETY: from `take_with`, no longer used.
                unsafe { give_with(&pool, at, size, cap) };
            }
        }
        assert!(pool.lock().bytes <= cap);
        reset(&pool);
    }

    #[test]
    fn threads_taking_and_giving_never_share_a_block() {
        let pool = Pool::new();
        let cap = 64 << 20;
        let pool = &pool;
        std::thread::scope(|s| {
            for t in 0..8u8 {
                s.spawn(move || {
                    for i in 0..200usize {
                        let len = [300 << 10, 1 << 20, 2 << 20][(i + t as usize) % 3];
                        let (at, size) = take_with(pool, len, cap);
                        // SAFETY: `len` bytes of a live block this thread alone holds.
                        let bytes = unsafe { std::slice::from_raw_parts_mut(at, len) };
                        assert!(bytes.iter().step_by(4096).all(|&x| x == 0));
                        bytes.iter_mut().step_by(4096).for_each(|x| *x = t + 1);
                        std::thread::yield_now();
                        assert!(bytes.iter().step_by(4096).all(|&x| x == t + 1), "another thread wrote this block");
                        // SAFETY: from `take_with`, no longer used.
                        unsafe { give_with(pool, at, size, cap) };
                    }
                });
            }
        });
        assert!(pool.lock().bytes <= cap);
        reset(&pool);
    }

    #[test]
    fn a_short_pc_keeps_a_third_and_one_all_but_out_nothing() {
        let of = |physical, commit| cap_with(192 << 20, Some((physical, commit)));
        assert_eq!(cap_with(192 << 20, None), 192 << 20);
        assert_eq!(of(8 << 30, 20 << 30), 192 << 20);
        // What a 32 GB PC had free through a whole run.
        assert_eq!(of(1300 << 20, 2 << 30), 192 << 20);
        assert_eq!(of(1300 << 20, 400 << 20), 64 << 20);
        assert_eq!(of(LOW - 1, 20 << 30), 64 << 20);
        assert_eq!(of(8 << 30, OUT - 1), 0);
    }

    #[test]
    fn a_larger_kept_block_serves_a_read_and_the_sizes_of_the_last_place_make_room() {
        let pool = Pool::new();
        let cap = 8 << 20;
        let held: Vec<_> = (0..4).map(|_| take_with(&pool, 2 << 20, cap)).collect();
        for (at, size) in held {
            // SAFETY: from `take_with`, no longer used.
            unsafe { give_with(&pool, at, size, cap) };
        }
        assert_eq!(pool.lock().bytes, cap);
        // Up to twice the size asked for, and given back as what it is.
        let (at, size) = take_with(&pool, 1200 << 10, cap);
        assert_eq!(size, 2 << 20);
        // SAFETY: as above.
        unsafe { give_with(&pool, at, size, cap) };
        let (at, size) = take_with(&pool, 600 << 10, cap);
        assert!(size < 1 << 20, "not one three times as large");
        // SAFETY: as above.
        unsafe { give_with(&pool, at, size, cap) };
        assert!(pool.lock().free.contains_key(&size), "the block just used is kept, an older one went");
        assert!(pool.lock().bytes <= cap);
        reset(&pool);
    }
}
