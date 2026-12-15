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
//! the same size class, or, where that class has none left, of a smaller one
//! down to half of it ([`LARGER`]), zeroed in place over the read's length:
//! the read sees exactly what a new zeroed block gives (a stream that ends
//! short of its destination leaves zeros, never the bytes of an earlier
//! read), without the page faults.
//!
//! **What the pool may hold.** The cap bounds the kept blocks together with
//! what the blocks handed out hold beyond their reads' own classes
//! ([`Kept::slack`]): a block is kept only where that sum stays under the
//! cap, and handing one out lowers it. So the memory committed for these
//! buffers is never more than the reads under way take with no pool, plus
//! the cap. The cap follows the PC's memory ([`cap_for`]): nothing is kept
//! while physical memory or commit runs out, no more than
//! [`DEFAULT_CAP_MB`] while either is near that. It is looked at as blocks
//! come back and once a second ([`line`]), so the pool shrinks with no read
//! under way too; what goes then is freed on the layer's reaper thread, and
//! until that has run it is still committed, though no longer counted here.
//!
//! `COGNAC_MIP_POOL_MB` sets the cap in MiB (default [`default_cap_mb`]); 0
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
/// What the pool may hold by default, and on a PC with [`LARGE_RAM`] of
/// memory or more. With 128 MiB the recorded drives found it full: 9 to 25 %
/// of the reads' blocks were made new, each faulting its pages in on the
/// title's thread that hands textures out, while as many came back to a full
/// pool (a city run: 524 made beside 2,644 from the kept ones, 390 freed over
/// the cap).
const DEFAULT_CAP_MB: usize = 128;
const LARGE_CAP_MB: usize = 256;
const LARGE_RAM: u64 = 24 << 30;
/// A read takes a kept block of up to this many times its own class.
const LARGER: usize = 2;
/// Alignment of every block (a cache line).
const ALIGN: usize = 64;
/// Kept blocks are let go, and none kept, while the PC has less physical
/// memory available than this, or less commit left.
const LOW_PHYSICAL: u64 = 2 << 30;
const LOW_COMMIT: u64 = 2 << 30;
/// Below this much of either the pool holds [`DEFAULT_CAP_MB`] at most.
const NEAR_LOW: u64 = 4 << 30;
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
    /// Free blocks by size class, the last freed last; no class without one.
    free: BTreeMap<usize, Vec<usize>>,
    /// Bytes they hold.
    bytes: usize,
    /// What the blocks handed out hold beyond the classes of their reads
    /// (module comment, "What the pool may hold").
    slack: usize,
}

impl Kept {
    const fn new() -> Kept {
        Kept { free: BTreeMap::new(), bytes: 0, slack: 0 }
    }

    /// A kept block for a read of the class `size`, and its own size: of
    /// that class, else of the smallest larger one there is up to [`LARGER`]
    /// times it.
    fn pop(&mut self, size: usize) -> Option<(usize, usize)> {
        let (&held, blocks) = self.free.range_mut(size..=size * LARGER).next()?;
        let at = blocks.pop()?;
        if blocks.is_empty() {
            self.free.remove(&held);
        }
        self.bytes -= held;
        self.slack += held - size;
        Some((at, held))
    }

    /// The block `at` of `size` bytes is back from a read of the class
    /// `own`: whether it is kept, under `cap`.
    fn push(&mut self, at: usize, size: usize, own: usize, cap: usize) -> bool {
        self.slack -= size - own;
        let fits = self.bytes + self.slack + size <= cap;
        if fits {
            self.bytes += size;
            self.free.entry(size).or_default().push(at);
        }
        fits
    }

    /// Takes blocks out, the largest first, until the pool is under `cap`
    /// or empty: each with its size.
    fn shrink(&mut self, cap: usize) -> Vec<(usize, usize)> {
        let mut going = Vec::new();
        while self.bytes + self.slack > cap
            && let Some(mut largest) = self.free.last_entry()
        {
            let size = *largest.key();
            if let Some(at) = largest.get_mut().pop() {
                self.bytes -= size;
                going.push((at, size));
            }
            if largest.get().is_empty() {
                largest.remove();
            }
        }
        going
    }
}

/// The kept blocks (one for the process; the tests make their own).
struct Pool(Mutex<Kept>);

impl Pool {
    const fn new() -> Pool {
        Pool(Mutex::new(Kept::new()))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

static KEPT: Pool = Pool::new();

/// Blocks taken out of the pool ([`Kept::shrink`]), freed with it.
struct Going(Vec<(usize, usize)>);

impl Going {
    /// Frees them on the layer's reaper thread (here, where that is off):
    /// the thread that finds the PC short of memory is one a frame waits
    /// for, and the pool's blocks together are up to its cap of pages.
    fn away(self) {
        if !self.0.is_empty() {
            crate::host::reap_now(0, self);
        }
    }
}

impl Drop for Going {
    fn drop(&mut self) {
        LET_GO.fetch_add(self.0.len() as u64, Relaxed);
        for &(at, size) in &self.0 {
            // SAFETY: blocks `take` made with their class size, taken out of
            // the pool under its lock: no one else holds them.
            unsafe { dealloc(at as *mut u8, layout(size)) };
        }
    }
}

/// Counts since the start: blocks handed out from the pool, of them those
/// of a larger class than the read's, blocks made new (a size the pool
/// keeps), kept on free, freed for the cap, let go for want of memory; and
/// the most the pool held.
static FROM_POOL: AtomicU64 = AtomicU64::new(0);
static FROM_LARGER: AtomicU64 = AtomicU64::new(0);
static MADE: AtomicU64 = AtomicU64::new(0);
static KEPT_ON_FREE: AtomicU64 = AtomicU64::new(0);
static OVER_CAP: AtomicU64 = AtomicU64::new(0);
static LET_GO: AtomicU64 = AtomicU64::new(0);
static PEAK: AtomicU64 = AtomicU64::new(0);

/// The cap asked for, in bytes (`COGNAC_MIP_POOL_MB`): what the pool may
/// hold while the PC has memory to spare ([`cap_now`]).
fn cap() -> usize {
    static CAP: OnceLock<usize> = OnceLock::new();
    *CAP.get_or_init(|| {
        let default = default_cap_mb(crate::host::physical_ram().map(|(_, total)| total));
        let mb = parse_cap_mb(std::env::var("COGNAC_MIP_POOL_MB").ok().as_deref(), default);
        tracing::info!(cap_mb = mb, "mip read buffers: freed ones are kept for the next reads (COGNAC_MIP_POOL_MB, 0 keeps none)");
        mb << 20
    })
}

/// The default cap in MiB for a PC with `total` bytes of physical memory.
fn default_cap_mb(total: Option<u64>) -> usize {
    if total.is_some_and(|bytes| bytes >= LARGE_RAM) { LARGE_CAP_MB } else { DEFAULT_CAP_MB }
}

pub(super) fn parse_cap_mb(raw: Option<&str>, default: usize) -> usize {
    match raw.map(str::trim) {
        None | Some("") => default,
        Some(v) => v.parse::<usize>().map_or(default, |mb| mb.min(4096)),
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
        let found = pool.lock().pop(size);
        if let Some((at, held)) = found {
            FROM_POOL.fetch_add(1, Relaxed);
            if held != size {
                FROM_LARGER.fetch_add(1, Relaxed);
            }
            let at = at as *mut u8;
            // SAFETY: a block of `held >= len` bytes this module made and no
            // one holds; its pages are in, so this writes without faults.
            unsafe { std::ptr::write_bytes(at, 0, len) };
            return (at, held);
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

/// Takes back a block [`take`] made with `size` for a read of `len`: kept
/// for the next read if the pool may hold it now ([`cap_now`]), else freed.
///
/// # Safety
/// `at` and `size` are a pair [`take`] returned for `len`, and nothing uses
/// the block any more.
pub(super) unsafe fn give(at: *mut u8, size: usize, len: usize) {
    // SAFETY: the caller's.
    unsafe { give_with(&KEPT, at, size, len, cap_now()) }.away();
}

/// [`give`] to `pool`, which may hold `cap` bytes now: the blocks that go
/// because it holds more.
unsafe fn give_with(pool: &Pool, at: *mut u8, size: usize, len: usize, cap: usize) -> Going {
    let mut going = Going(Vec::new());
    if (MIN..=MAX).contains(&len) {
        let mut kept = pool.lock();
        if kept.push(at as usize, size, class(len), cap) {
            PEAK.fetch_max(kept.bytes as u64, Relaxed);
            KEPT_ON_FREE.fetch_add(1, Relaxed);
            return going;
        }
        if cap != 0 {
            OVER_CAP.fetch_add(1, Relaxed);
        }
        going.0 = kept.shrink(cap);
    }
    // SAFETY: made by `take` with this size (the caller's).
    unsafe { dealloc(at, layout(size)) };
    going
}

/// What the pool may hold now ([`cap_for`]), the PC's memory read at most
/// once every [`LOOK_EVERY`].
fn cap_now() -> usize {
    static LAST: Mutex<Option<(Instant, usize)>> = Mutex::new(None);
    let asked = cap();
    if asked == 0 {
        return 0;
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, cap)) = *last
        && at.elapsed() < LOOK_EVERY
    {
        return cap;
    }
    let cap = cap_for(asked, read_memory());
    *last = Some((Instant::now(), cap));
    cap
}

/// Of the `asked` bytes, what the pool may hold with that much physical
/// memory available and commit left: nothing while the PC is short of
/// either, [`DEFAULT_CAP_MB`] at most while one is under [`NEAR_LOW`]. All
/// of them where the system does not say.
fn cap_for(asked: usize, memory: Option<(u64, u64)>) -> usize {
    if short_of(memory) {
        return 0;
    }
    match memory {
        Some((physical, commit)) if physical.min(commit) < NEAR_LOW => asked.min(DEFAULT_CAP_MB << 20),
        _ => asked,
    }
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

fn short_of(memory: Option<(u64, u64)>) -> bool {
    memory.is_some_and(|(physical, commit)| physical < LOW_PHYSICAL || commit < LOW_COMMIT)
}

/// Bytes the pool holds and may hold now, and blocks handed out from the
/// kept ones and made new since the start.
pub(super) fn figures() -> [u64; 4] {
    let held = KEPT.lock().bytes;
    [held as u64, cap_now() as u64, FROM_POOL.load(Relaxed), MADE.load(Relaxed)]
}

/// The pool brought under what it may hold now, as blocks coming back do
/// ([`give`]): called once a second, for a PC that runs short of memory
/// while nothing streams.
fn tend() {
    let cap = cap_now();
    let going = Going(KEPT.lock().shrink(cap));
    going.away();
}

/// Once a second ([`tend`]); the pool's line beside the mip handles'
/// (`super::line`), once a minute at most and only when it was used.
pub(super) fn line() {
    static SAID: Mutex<Option<Instant>> = Mutex::new(None);
    tend();
    {
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if said.is_some_and(|at| at.elapsed() < Duration::from_secs(60)) {
            return;
        }
        *said = Some(Instant::now());
    }
    let [held, now, from_pool, made] = figures();
    if from_pool + made == 0 {
        return;
    }
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    tracing::info!(
        "mip read buffers of 256 KB to 32 MB since the start: from the kept ones {from_pool}, made {made} ({:.1}% kept \
         ones); kept on free {}, freed over the cap {}, let go for want of memory {}; held now {:.1} MB, at most {:.1} MB \
         (cap {:.0} MB, COGNAC_MIP_POOL_MB; {:.0} MB with the memory the PC has now); {} of the kept ones were of a \
         larger size than the read's own",
        from_pool as f64 * 100.0 / (from_pool + made) as f64,
        KEPT_ON_FREE.load(Relaxed),
        OVER_CAP.load(Relaxed),
        LET_GO.load(Relaxed),
        mb(held),
        mb(PEAK.load(Relaxed)),
        mb(cap() as u64),
        mb(now),
        FROM_LARGER.load(Relaxed),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes a pool keeps and its slack, read under one lock: two
    /// `pool.lock()` in one expression wait for each other for ever.
    fn sums(pool: &Pool) -> (usize, usize) {
        let kept = pool.lock();
        (kept.bytes, kept.slack)
    }

    /// Frees what a test's own pool kept.
    fn reset(pool: &Pool) {
        drop(Going(pool.lock().shrink(0)));
        assert_eq!(pool.lock().bytes, 0);
        assert!(pool.lock().free.is_empty());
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
        for default in [DEFAULT_CAP_MB, LARGE_CAP_MB] {
            assert_eq!(parse_cap_mb(None, default), default);
            assert_eq!(parse_cap_mb(Some(""), default), default);
            assert_eq!(parse_cap_mb(Some("0"), default), 0);
            assert_eq!(parse_cap_mb(Some(" 64 "), default), 64);
            assert_eq!(parse_cap_mb(Some("many"), default), default);
            assert_eq!(parse_cap_mb(Some("1000000"), default), 4096);
        }
        assert_eq!(default_cap_mb(None), DEFAULT_CAP_MB);
        assert_eq!(default_cap_mb(Some(16 << 30)), DEFAULT_CAP_MB);
        assert_eq!(default_cap_mb(Some(LARGE_RAM - 1)), DEFAULT_CAP_MB);
        assert_eq!(default_cap_mb(Some(LARGE_RAM)), LARGE_CAP_MB);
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
        drop(unsafe { give_with(&pool, a, size, len, cap) });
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
        drop(unsafe { give_with(&pool, b, size_b, shorter, cap) });
        reset(&pool);
    }

    /// A class with no block left: the read takes the smallest larger one
    /// kept, zeroed over its length, and gives it back as what it is.
    #[test]
    fn a_miss_takes_the_next_larger_kept_class_zeroed_over_the_read() {
        let pool = Pool::new();
        let cap = 64 << 20;
        let larger = [1280 << 10, 1 << 20].map(|len: usize| {
            let (at, size) = take_with(&pool, len, cap);
            assert_eq!(size, len);
            // SAFETY: `size` bytes of a live block.
            unsafe { std::ptr::write_bytes(at, 0xAB, size) };
            (at, size, len)
        });
        for (at, size, len) in larger {
            // SAFETY: from `take_with`, no longer used.
            drop(unsafe { give_with(&pool, at, size, len, cap) });
        }
        let len = 700 << 10;
        let own = class(len);
        assert_eq!(own, 768 << 10);
        let (at, size) = take_with(&pool, len, cap);
        assert_eq!((at, size), (larger[1].0, 1 << 20), "the smallest of the larger ones");
        assert_eq!(sums(&pool), (1280 << 10, size - own));
        // SAFETY: `size` bytes of a live block.
        let bytes = unsafe { std::slice::from_raw_parts(at, size) };
        assert!(bytes[..len].iter().all(|&x| x == 0), "zero over the read's length");
        assert!(bytes[len..].iter().all(|&x| x == 0xAB), "and nothing written behind it");
        // The next one takes the other, and the third is made new.
        let (next, next_size) = take_with(&pool, len, cap);
        assert_eq!((next, next_size), (larger[0].0, 1280 << 10));
        let (new, new_size) = take_with(&pool, len, cap);
        assert_eq!(new_size, own);
        assert_eq!(sums(&pool), (0, (size - own) + (next_size - own)));
        for (at, size) in [(at, size), (next, next_size), (new, new_size)] {
            // SAFETY: from `take_with`, no longer used.
            drop(unsafe { give_with(&pool, at, size, len, cap) });
        }
        assert_eq!(sums(&pool), (size + next_size + new_size, 0));
        // All three classes are there again: each read takes its own.
        for (len, want) in [(len, own), (1 << 20, 1 << 20), (1280 << 10, 1280 << 10)] {
            let (at, size) = take_with(&pool, len, cap);
            assert_eq!(size, want);
            assert_eq!(pool.lock().slack, 0);
            // SAFETY: as above.
            drop(unsafe { give_with(&pool, at, size, len, cap) });
        }
        reset(&pool);
    }

    #[test]
    fn a_block_more_than_twice_the_reads_class_is_left() {
        let mut kept = Kept::new();
        let own = class(700 << 10);
        let over = class(2 * own + 1);
        assert!(kept.push(1, over, over, usize::MAX));
        assert_eq!(kept.pop(own), None);
        assert!(kept.push(2, 2 * own, 2 * own, usize::MAX));
        assert_eq!(kept.pop(own), Some((2, 2 * own)));
        assert_eq!(kept.slack, own);
        // The largest class has no larger one.
        assert!(kept.push(3, MAX, MAX, usize::MAX));
        assert_eq!(kept.pop(MAX), Some((3, MAX)));
        assert_eq!(kept.pop(MAX), None);
    }

    /// Whatever the order of reads, returns and memory running out: the
    /// blocks out and kept together hold no more than the reads under way
    /// take with no pool, plus the cap.
    #[test]
    fn the_pool_never_holds_more_than_its_cap_beyond_the_reads_under_way() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let asked = LARGE_CAP_MB << 20;
        let mut cap = asked;
        let mut kept = Kept::new();
        // Blocks are told apart by a number here: no memory is needed.
        let mut made = 0;
        let mut out: Vec<(usize, usize, usize)> = Vec::new();
        let (mut larger, mut refused, mut gone) = (0, 0, 0);
        for step in 0..20_000 {
            match next(100) {
                0..50 if out.len() < 64 => {
                    let most = [1 << 20, 6 << 20, MAX - MIN][next(3)];
                    let len = MIN + next(most);
                    let own = class(len);
                    let before = kept.bytes + kept.slack;
                    let (at, size) = match kept.pop(own) {
                        Some((at, size)) => {
                            assert!(size >= own && size <= LARGER * own);
                            assert!(kept.bytes + kept.slack < before, "handing one out lowers the sum");
                            larger += usize::from(size != own);
                            (at, size)
                        }
                        None => {
                            made += 1;
                            (made, own)
                        }
                    };
                    assert!(out.iter().all(|&(other, ..)| other != at), "step {step}: a block is out once");
                    out.push((at, size, own));
                }
                0..99 if !out.is_empty() => {
                    let (at, size, own) = out.swap_remove(next(out.len()));
                    if !kept.push(at, size, own, cap) {
                        refused += 1;
                        gone += kept.shrink(cap).len();
                    }
                }
                _ => {
                    // The PC's memory changes; the look once a second.
                    cap = [asked, DEFAULT_CAP_MB << 20, 0][next(3)];
                    gone += kept.shrink(cap).len();
                }
            }
            let held: usize = out.iter().map(|&(_, size, _)| size).sum();
            let reads: usize = out.iter().map(|&(.., own)| own).sum();
            assert_eq!(kept.slack, held - reads, "step {step}");
            assert_eq!(kept.bytes, kept.free.iter().map(|(size, ats)| size * ats.len()).sum::<usize>(), "step {step}");
            assert!(kept.free.values().all(|ats| !ats.is_empty()));
            assert!(held + kept.bytes <= reads + asked, "step {step}");
            // What is out cannot be called back; all else is under the cap
            // the PC's memory allows now.
            assert!(kept.bytes == 0 || kept.bytes + kept.slack <= cap, "step {step}");
        }
        assert!(larger > 100 && refused > 100 && gone > 100, "{larger} larger, {refused} refused, {gone} let go");
    }

    #[test]
    fn nothing_is_kept_past_the_cap_nor_with_the_pool_off_nor_when_memory_is_short() {
        let pool = Pool::new();
        let len = 1 << 20;
        let cap = 2 * class(len);
        let blocks: Vec<_> = (0..3).map(|_| take_with(&pool, len, cap)).collect();
        for &(at, size) in &blocks {
            // SAFETY: from `take_with`, no longer used.
            drop(unsafe { give_with(&pool, at, size, len, cap) });
        }
        assert_eq!(pool.lock().bytes, cap, "two kept, the third freed");
        // Short of memory: every kept block goes, and the freed one too.
        let (at, size) = take_with(&pool, len, cap);
        // SAFETY: as above.
        let going = unsafe { give_with(&pool, at, size, len, cap_for(cap, Some((LOW_PHYSICAL - 1, 20 << 30)))) };
        assert_eq!(going.0.len(), 1);
        drop(going);
        assert_eq!(pool.lock().bytes, 0);
        assert!(pool.lock().free.is_empty());
        // The pool off (cap 0): made zeroed, freed on give.
        let (at, size) = take_with(&pool, len, 0);
        // SAFETY: `len` bytes of a live block.
        assert!(unsafe { std::slice::from_raw_parts(at, len) }.iter().all(|&x| x == 0));
        // SAFETY: as above.
        drop(unsafe { give_with(&pool, at, size, len, 0) });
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
            drop(unsafe { give_with(&pool, at, size, len, cap) });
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
                held.push((at, size, len));
            }
            // Distinct blocks while held together.
            let mut ats: Vec<_> = held.iter().map(|&(at, ..)| at as usize).collect();
            ats.sort_unstable();
            ats.dedup();
            assert_eq!(ats.len(), sizes.len());
            for (at, size, len) in held {
                // SAFETY: from `take_with`, no longer used.
                drop(unsafe { give_with(&pool, at, size, len, cap) });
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
                        drop(unsafe { give_with(pool, at, size, len, cap) });
                    }
                });
            }
        });
        assert!(pool.lock().bytes <= cap);
        reset(&pool);
    }

    #[test]
    fn memory_is_short_below_either_floor() {
        assert!(!short_of(None));
        assert!(!short_of(Some((8 << 30, 20 << 30))));
        assert!(short_of(Some((LOW_PHYSICAL - 1, 20 << 30))));
        assert!(short_of(Some((8 << 30, LOW_COMMIT - 1))));
    }

    /// The cap falls with the PC's physical memory or its commit, whichever
    /// is shorter, and never rises over what was asked for.
    #[test]
    fn the_cap_shrinks_as_memory_or_commit_runs_out() {
        let (asked, plenty) = (LARGE_CAP_MB << 20, 20 << 30);
        assert_eq!(cap_for(asked, None), asked);
        assert_eq!(cap_for(asked, Some((plenty, plenty))), asked);
        assert_eq!(cap_for(asked, Some((NEAR_LOW, NEAR_LOW))), asked);
        for tight in [NEAR_LOW - 1, LOW_COMMIT] {
            assert_eq!(cap_for(asked, Some((plenty, tight))), DEFAULT_CAP_MB << 20, "commit near its limit");
            assert_eq!(cap_for(asked, Some((tight, plenty))), DEFAULT_CAP_MB << 20, "little physical memory left");
            assert_eq!(cap_for(64 << 20, Some((tight, tight))), 64 << 20, "no more than was asked for");
            assert_eq!(cap_for(0, Some((tight, tight))), 0);
        }
        assert_eq!(cap_for(asked, Some((plenty, LOW_COMMIT - 1))), 0);
        assert_eq!(cap_for(asked, Some((LOW_PHYSICAL - 1, plenty))), 0);
        // Blocks kept under the larger cap go as it falls, the largest
        // first; the rest stay.
        let mut kept = Kept::new();
        for (at, size) in [(1, 64 << 20), (2, 96 << 20), (3, 80 << 20)] {
            assert!(kept.push(at, size, size, asked));
        }
        assert!(kept.shrink(asked).is_empty());
        assert_eq!(kept.shrink(cap_for(asked, Some((plenty, NEAR_LOW - 1)))), [(2, 96 << 20), (3, 80 << 20)]);
        assert_eq!(kept.bytes, 64 << 20);
        assert_eq!(kept.shrink(cap_for(asked, Some((plenty, 0)))), [(1, 64 << 20)]);
        assert!(kept.free.is_empty() && kept.bytes == 0);
    }
}
