//! Fresh memory by where it comes from, for the frame times' lines of
//! frames with many page faults (`crate::frametimes`). In a city run
//! (907d28b8) a frame of 20,000 to 30,000 page faults took 100 to 128 ms
//! where its neighbours took 47, about 2.7 µs a fault, with the working set
//! and the private commit grown by some 100 MB each and none of it in what
//! that line read (the streaming arena, the write-combined heap, title
//! memory views, the PC's memory made for the card): memory made and
//! touched in the frame somewhere uncounted. These are the counts that
//! tell where:
//!
//! - [`Source::Layer`]: blocks of the layer's own heap (the `larp`
//!   binary's global allocator wraps its allocator in [`Big`]);
//! - [`Source::TitleVirtual`]: the title's `VirtualAlloc` commits (its
//!   import, `larp_hle`'s xmem);
//! - [`Source::TitleXmem`]: the title's `XMemVirtualAlloc` commits;
//! - [`Source::TitleHeap`]: the title's CRT `malloc`, `calloc` and
//!   `realloc`.
//!
//! Only blocks of [`BIG`] or more are counted, each by two relaxed
//! additions and one store; a smaller block costs one comparison. The last
//! [`RING`] of them are kept with the thread that made them, so a line
//! about a frame says which threads made its memory. A count is what was
//! asked for: a commit of pages already committed, or a block the
//! allocator gives from memory it kept, counts as well (a `realloc` counts
//! its whole new size), so a count names a candidate, the page faults and
//! the commit's growth tell whether it was fresh memory.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Blocks of this size or more are counted.
pub const BIG: usize = 256 << 10;
/// Blocks kept with their thread.
const RING: usize = 1024;

/// Where a block came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Source {
    Layer = 0,
    TitleVirtual = 1,
    TitleXmem = 2,
    TitleHeap = 3,
}

const SOURCES: usize = 4;

// Windowed at present by the optional fault-site watch. These count
// requested output sizes at completion, not page faults or physical IO.
static WATCHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ACTIVITY: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

pub fn storage_output(bytes: u64, mip: bool, cached: bool) {
    if WATCHING.load(Relaxed) {
        ACTIVITY[usize::from(mip)].fetch_add(bytes, Relaxed);
        if cached {
            ACTIVITY[2].fetch_add(bytes, Relaxed);
        }
    }
}

pub fn save_write(bytes: usize) {
    if WATCHING.load(Relaxed) {
        ACTIVITY[3].fetch_add(bytes as u64, Relaxed);
    }
}

#[cfg(windows)]
pub(crate) fn activity() -> [u64; 4] {
    if !WATCHING.load(Relaxed) {
        WATCHING.store(true, Relaxed);
    }
    std::array::from_fn(|i| ACTIVITY[i].swap(0, Relaxed))
}

impl Source {
    fn from_bits(bits: u64) -> Source {
        match bits & 3 {
            0 => Source::Layer,
            1 => Source::TitleVirtual,
            2 => Source::TitleXmem,
            _ => Source::TitleHeap,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Source::Layer => "the layer's heap",
            Source::TitleVirtual => "the title's VirtualAlloc",
            Source::TitleXmem => "the title's XMemVirtualAlloc",
            Source::TitleHeap => "the title's CRT heap",
        }
    }
}

static MADE: [AtomicU64; SOURCES] = [const { AtomicU64::new(0) }; SOURCES];
static BLOCKS: [AtomicU64; SOURCES] = [const { AtomicU64::new(0) }; SOURCES];
/// Bytes of the layer's counted blocks freed (a `realloc` frees its old
/// block's whole size).
static LAYER_FREED: AtomicU64 = AtomicU64::new(0);
/// Blocks ever put in the ring; the next one goes at this modulo [`RING`].
static RING_NEXT: AtomicU64 = AtomicU64::new(0);
/// Source (2 bits), thread id / 4 (30 bits), KiB (32 bits); 0 is empty.
static RING_SLOTS: [AtomicU64; RING] = [const { AtomicU64::new(0) }; RING];

fn pack(source: Source, thread: u32, bytes: usize) -> u64 {
    let kib = (bytes as u64 >> 10).min(u64::from(u32::MAX));
    (source as u64) << 62 | (u64::from(thread >> 2) & 0x3fff_ffff) << 32 | kib
}

fn unpack(entry: u64) -> (Source, u32, u64) {
    (Source::from_bits(entry >> 62), ((entry >> 32 & 0x3fff_ffff) as u32) << 2, (entry & 0xffff_ffff) << 10)
}

#[cfg(windows)]
fn thread_id() -> u32 {
    // SAFETY: reads the calling thread's id; no other effect.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

#[cfg(not(windows))]
fn thread_id() -> u32 {
    0
}

/// A block of `bytes` made by `source` on the calling thread. Allocates
/// nothing and takes no lock: the global allocator calls it.
#[inline]
pub fn made(source: Source, bytes: usize) {
    if bytes < BIG {
        return;
    }
    let s = source as usize;
    MADE[s].fetch_add(bytes as u64, Relaxed);
    BLOCKS[s].fetch_add(1, Relaxed);
    let n = RING_NEXT.fetch_add(1, Relaxed);
    RING_SLOTS[(n % RING as u64) as usize].store(pack(source, thread_id(), bytes), Relaxed);
}

#[inline]
fn freed(bytes: usize) {
    if bytes >= BIG {
        LAYER_FREED.fetch_add(bytes as u64, Relaxed);
    }
}

/// Bytes of blocks counted for `source` since the start.
pub fn made_bytes(source: Source) -> u64 {
    MADE[source as usize].load(Relaxed)
}

/// The running totals: bytes made by each source, the layer's bytes freed,
/// and blocks put in the ring so far.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct Totals {
    pub(crate) made: [u64; SOURCES],
    pub(crate) blocks: [u64; SOURCES],
    pub(crate) layer_freed: u64,
    pub(crate) ring: u64,
}

impl Totals {
    pub(crate) fn now() -> Totals {
        Totals {
            made: std::array::from_fn(|i| MADE[i].load(Relaxed)),
            blocks: std::array::from_fn(|i| BLOCKS[i].load(Relaxed)),
            layer_freed: LAYER_FREED.load(Relaxed),
            ring: RING_NEXT.load(Relaxed),
        }
    }

    pub(crate) fn since(self, before: Totals) -> Totals {
        Totals {
            made: std::array::from_fn(|i| self.made[i].saturating_sub(before.made[i])),
            blocks: std::array::from_fn(|i| self.blocks[i].saturating_sub(before.blocks[i])),
            layer_freed: self.layer_freed.saturating_sub(before.layer_freed),
            ring: self.ring.saturating_sub(before.ring),
        }
    }

    pub(crate) fn of(&self, source: Source) -> u64 {
        self.made[source as usize]
    }
}

/// The blocks put in the ring from `from` (a [`Totals::ring`]) to now, by
/// source and thread, largest first: (source, thread id, bytes, blocks),
/// and whether older ones of them were overwritten already.
pub(crate) fn by_thread(from: u64) -> (Vec<(Source, u32, u64, u32)>, bool) {
    let to = RING_NEXT.load(Relaxed);
    let lost = to.saturating_sub(from) > RING as u64;
    let first = from.max(to.saturating_sub(RING as u64));
    let mut out: Vec<(Source, u32, u64, u32)> = Vec::new();
    for n in first..to {
        let entry = RING_SLOTS[(n % RING as u64) as usize].load(Relaxed);
        if entry == 0 {
            continue;
        }
        let (source, thread, bytes) = unpack(entry);
        match out.iter_mut().find(|e| e.0 == source && e.1 == thread) {
            Some(e) => {
                e.2 += bytes;
                e.3 += 1;
            }
            None => out.push((source, thread, bytes, 1)),
        }
    }
    out.sort_unstable_by(|a, b| b.2.cmp(&a.2));
    (out, lost)
}

/// `by_thread`'s largest `most`, as text with the threads' names.
pub(crate) fn threads_text(from: u64, most: usize) -> String {
    let (list, lost) = by_thread(from);
    if list.is_empty() {
        return "none".into();
    }
    let me = thread_id();
    let mut parts: Vec<String> = list
        .iter()
        .take(most)
        .map(|&(source, thread, bytes, blocks)| {
            let name = crate::stall::name_of(thread);
            let who = match (name.is_empty(), thread == me) {
                (_, true) => format!("thread {thread} (this present's)"),
                (true, false) => format!("thread {thread}"),
                (false, false) => format!("thread {thread} \"{name}\""),
            };
            format!("{who}, {}: {:.1} MB in {blocks}", source.name(), bytes as f64 / (1 << 20) as f64)
        })
        .collect();
    if list.len() > most {
        parts.push(format!("{} more", list.len() - most));
    }
    if lost {
        parts.push(format!("(of the last {RING} blocks only)"));
    }
    parts.join("; ")
}

/// The layer's allocator with its blocks of [`BIG`] or more counted
/// ([`Source::Layer`]); every call goes to `A` unchanged.
pub struct Big<A>(pub A);

// SAFETY: every call goes to the inner allocator with its own arguments;
// only counters are kept beside it, and counting allocates nothing.
unsafe impl<A: std::alloc::GlobalAlloc> std::alloc::GlobalAlloc for Big<A> {
    #[inline]
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        // SAFETY: the caller's contract, passed on.
        let at = unsafe { self.0.alloc(layout) };
        if !at.is_null() {
            made(Source::Layer, layout.size());
        }
        at
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
        // SAFETY: the caller's contract, passed on.
        let at = unsafe { self.0.alloc_zeroed(layout) };
        if !at.is_null() {
            made(Source::Layer, layout.size());
        }
        at
    }

    #[inline]
    unsafe fn dealloc(&self, at: *mut u8, layout: std::alloc::Layout) {
        freed(layout.size());
        // SAFETY: the caller's contract, passed on.
        unsafe { self.0.dealloc(at, layout) };
    }

    #[inline]
    unsafe fn realloc(&self, at: *mut u8, layout: std::alloc::Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller's contract, passed on.
        let moved = unsafe { self.0.realloc(at, layout, size) };
        if !moved.is_null() {
            freed(layout.size());
            made(Source::Layer, size);
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests share the statics; those that read the ring run one at a time.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn an_entry_keeps_its_source_thread_and_size() {
        for (source, thread, bytes) in [
            (Source::Layer, 4, BIG),
            (Source::TitleVirtual, 0xffff_fffc, 64 << 20),
            (Source::TitleXmem, 1234 * 4, 3 << 30),
            (Source::TitleHeap, 8, (1usize << 42) + 4096),
        ] {
            let (s, t, b) = unpack(pack(source, thread, bytes));
            assert_eq!((s, t), (source, thread));
            // KiB, saturating at 4 TiB.
            assert_eq!(b, (bytes as u64 >> 10).min(u64::from(u32::MAX)) << 10);
            assert_ne!(pack(source, thread, bytes), 0);
        }
    }

    #[test]
    fn small_blocks_are_not_counted_and_big_ones_are_by_thread() {
        let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // Tests share the statics: look only at this thread's own entries
        // and at changes of the totals that only this test makes.
        let before = Totals::now();
        made(Source::TitleXmem, BIG - 1);
        let after_small = Totals::now();
        assert_eq!(after_small.since(before).of(Source::TitleXmem), 0);
        made(Source::TitleXmem, BIG);
        made(Source::TitleXmem, 2 * BIG);
        let d = Totals::now().since(before);
        assert!(d.of(Source::TitleXmem) >= 3 * BIG as u64);
        let (list, _) = by_thread(before.ring);
        let me = thread_id();
        let mine = list.iter().find(|e| e.0 == Source::TitleXmem && e.1 == me).expect("this thread's blocks");
        assert_eq!((mine.2, mine.3), (3 * BIG as u64, 2));
    }

    #[test]
    fn the_wrapper_counts_big_blocks_and_their_release() {
        let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        use std::alloc::{GlobalAlloc, Layout, System};
        let heap = Big(System);
        let before = Totals::now();
        let layout = Layout::from_size_align(BIG, 16).unwrap();
        // SAFETY: a non-zero layout, freed below with the same layout.
        unsafe {
            let at = heap.alloc(layout);
            assert!(!at.is_null());
            let grown = heap.realloc(at, layout, 2 * BIG);
            assert!(!grown.is_null());
            heap.dealloc(grown, Layout::from_size_align(2 * BIG, 16).unwrap());
        }
        let d = Totals::now().since(before);
        assert!(d.of(Source::Layer) >= 3 * BIG as u64);
        assert!(d.layer_freed >= 3 * BIG as u64);
    }

    #[test]
    fn a_ring_overrun_reports_only_the_last_blocks() {
        let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = Totals::now();
        for _ in 0..RING + 8 {
            made(Source::TitleHeap, BIG);
        }
        let (list, lost) = by_thread(before.ring);
        assert!(lost);
        let total: u32 = list.iter().map(|e| e.3).sum();
        assert_eq!(total as usize, RING);
    }
}
