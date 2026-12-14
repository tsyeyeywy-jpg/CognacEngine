//! The title's write-combined heap, committed as it is used.
//!
//! The title commits the whole heap at start (`xmem_init_memtype_heaps`,
//! the console's size for it) and its allocator hands out ranges of it;
//! an allocation that finds no room stops the title at a break. The
//! allocator keeps its books beside the heap, not in it, and takes and
//! frees through two entries of its class (`xmem_extheap_alloc_vfn`,
//! `xmem_extheap_free_vfn`).
//! Nothing of the title's needs a byte of the heap
//! outside a live allocation, and none relies on an allocation's memory
//! being cleared.
//!
//! So the heap is only reserved here ([`on_demand`], asked by
//! `XMemVirtualAlloc`), at a size no quality option reaches, and the two
//! entries are detoured: an allocation's pages are committed when the
//! allocator hands it out ([`allocated`]), and when it is freed the pages
//! no neighbour shares are given back ([`freeing`]). The process then
//! holds what the title has allocated, not the console's worst case.
//!
//! The pages are given back before the allocator hears of the free: until
//! then no other allocation can be handed their range, and one handed a
//! neighbouring range meanwhile commits its own pages again before its
//! caller has the address.
//!
//! Up to a budget (`COGNAC_WC_WARM_MB`, [`warm_budget`]) a free's pages stay
//! committed instead ([`Warm`]): the title allocates and frees in this heap
//! every frame, and a page given back costs a decommit (which flushes its
//! translation on every processor that runs a thread of the process), a
//! commit at the next allocation that lands on it and a demand-zero fault
//! at its first write. A warm page is handed out as it is, which the title
//! allows (above).
//!
//! On the console a freed range stays readable. A read or write of the
//! heap outside a live allocation (the title's after a free, or one of
//! ours of a buffer just released) faults here; the handler commits the
//! page and has the instruction run again, and the count is in the memory
//! line ([`figures`]).

use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_DECOMMIT, VirtualAlloc, VirtualFree};

/// The host's page.
const PAGE: usize = 4096;

/// The title's allocator object for the heap, 0 until [`arm`].
static ALLOCATOR: AtomicUsize = AtomicUsize::new(0);
/// The heap's reservation and the protection its pages are committed with,
/// zeros until [`reserved`].
static RANGE: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static PROTECT: AtomicUsize = AtomicUsize::new(0);
/// Live allocations by address (their lengths), and the pages kept
/// committed with no live allocation on them.
static HEAP: Mutex<Heap> = Mutex::new(Heap { live: BTreeMap::new(), warm: Warm::new() });

struct Heap {
    live: BTreeMap<usize, usize>,
    warm: Warm,
}

/// Pages of the heap a free left committed for the next allocation that
/// lands on them, as runs `start -> end` (page addresses, apart and not
/// touching), [`Warm::bytes`] in all, at most [`warm_budget`]: a free whose
/// pages would pass it gives them back as before.
struct Warm {
    runs: BTreeMap<usize, usize>,
    bytes: usize,
}

impl Warm {
    const fn new() -> Warm {
        Warm { runs: BTreeMap::new(), bytes: 0 }
    }

    /// `[from, to)` (page addresses) becomes warm.
    fn add(&mut self, from: usize, to: usize) {
        if from >= to {
            return;
        }
        let (mut start, mut end) = (from, to);
        if let Some((&s, &e)) = self.runs.range(..=from).next_back()
            && e >= from
        {
            self.runs.remove(&s);
            self.bytes -= e - s;
            start = s;
            end = end.max(e);
        }
        while let Some((&s, &e)) = self.runs.range(start..=end).next() {
            self.runs.remove(&s);
            self.bytes -= e - s;
            end = end.max(e);
        }
        self.runs.insert(start, end);
        self.bytes += end - start;
    }

    /// `[from, to)` (page addresses) is handed out: it stops being warm, and
    /// the runs of it that were not warm (the pages to commit) are returned,
    /// lowest first.
    fn take(&mut self, from: usize, to: usize) -> Vec<(usize, usize)> {
        let mut hits: Vec<(usize, usize)> = Vec::new();
        if let Some((&s, &e)) = self.runs.range(..from).next_back()
            && e > from
        {
            hits.push((s, e));
        }
        hits.extend(self.runs.range(from..to).map(|(&s, &e)| (s, e)));
        let mut cold = Vec::new();
        let mut at = from;
        for (s, e) in hits {
            self.runs.remove(&s);
            self.bytes -= e - s;
            if s < from {
                self.runs.insert(s, from);
                self.bytes += from - s;
            }
            if e > to {
                self.runs.insert(to, e);
                self.bytes += e - to;
            }
            let (a, b) = (s.max(from), e.min(to));
            if a > at {
                cold.push((at, a));
            }
            at = at.max(b);
        }
        if at < to {
            cold.push((at, to));
        }
        cold
    }
}

/// The most bytes of freed pages kept committed (`COGNAC_WC_WARM_MB`, read
/// once; `0` or `off`: none, every free gives its pages back as before;
/// unset or unreadable: 256 MB; at most 4 GiB).
fn warm_budget() -> usize {
    static BUDGET: OnceLock<usize> = OnceLock::new();
    *BUDGET.get_or_init(|| parse_warm_mb(std::env::var("COGNAC_WC_WARM_MB").ok().as_deref()) << 20)
}

/// [`warm_budget`]'s variable read, in MiB.
fn parse_warm_mb(value: Option<&str>) -> usize {
    const DEFAULT: usize = 256;
    match value.map(str::trim) {
        None | Some("") => DEFAULT,
        Some(s) if s.eq_ignore_ascii_case("off") => 0,
        Some(s) => s.parse::<usize>().map_or(DEFAULT, |mb| mb.min(4 << 10)),
    }
}
/// Bytes committed now and at most, pages committed by the handler, and
/// commits the host refused; then, since [`figures`] last took them, the
/// commits of [`allocated`], nanoseconds in them, the decommits of
/// [`freeing`] and nanoseconds in them (each under the live allocations'
/// lock, in every build).
static COUNTS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];
/// Bytes the heap's allocations committed since the start (decommits not
/// taken off), for the long frames' memory line (`crate::frametimes`).
static COMMITTED_EVER: AtomicU64 = AtomicU64::new(0);

/// [`COMMITTED_EVER`].
pub(crate) fn committed_ever() -> u64 {
    COMMITTED_EVER.load(Relaxed)
}
const COMMITS: usize = 4;
const COMMIT_NS: usize = 5;
const DECOMMITS: usize = 6;
const DECOMMIT_NS: usize = 7;
/// Bytes kept warm now ([`Warm`]), and since [`figures`] last took them the
/// allocations that landed on warm pages only (nothing committed).
const WARM_NOW: usize = 8;
const WARM_HITS: usize = 9;
/// Frames presented when [`figures`] last took the per-frame counts.
static FIGURES_FRAME: AtomicU64 = AtomicU64::new(0);

/// The detours on the allocator's entries are in place for the allocator
/// object at `allocator`: from now on the heap's reservation is not
/// committed. Call before the title runs.
pub fn arm(allocator: usize) {
    ALLOCATOR.store(allocator, Relaxed);
}

/// Whether a reservation with these arguments of `XMemVirtualAlloc` is the
/// heap's and is to be made without its commit.
pub fn on_demand(kind: u32, flags: u64, protect: u32) -> bool {
    ALLOCATOR.load(Relaxed) != 0 && crate::regions::is_wc_heap(kind, flags, protect)
}

/// The heap was reserved at `[base, base + len)`, its pages to be
/// committed with the host protection `protect`.
pub fn reserved(base: usize, len: usize, protect: u32) {
    PROTECT.store(protect as usize, Relaxed);
    RANGE[1].store(base + len, Relaxed);
    RANGE[0].store(base, Relaxed);
    install();
}

fn in_range(at: usize) -> bool {
    let base = RANGE[0].load(Relaxed);
    base != 0 && base <= at && at < RANGE[1].load(Relaxed)
}

fn heap() -> std::sync::MutexGuard<'static, Heap> {
    HEAP.lock().unwrap_or_else(|e| e.into_inner())
}

/// The allocator object `allocator` handed out `[at, at + len)`: its pages
/// are committed before the caller has the address.
pub fn allocated(allocator: usize, at: usize, len: usize) {
    if at == 0 || allocator != ALLOCATOR.load(Relaxed) || !in_range(at) {
        return;
    }
    let len = len.max(1);
    let (from, to) = (at & !(PAGE - 1), (at + len).next_multiple_of(PAGE));
    let mut heap = heap();
    heap.live.insert(at, len);
    let cold = heap.warm.take(from, to);
    COUNTS[WARM_NOW].store(heap.warm.bytes as u64, Relaxed);
    if cold.is_empty() {
        COUNTS[WARM_HITS].fetch_add(1, Relaxed);
    }
    for (a, b) in cold {
        let started = std::time::Instant::now();
        // SAFETY: pages of the heap's reservation; committing a committed
        // page (one a live neighbour shares) leaves it as it is.
        let done = unsafe { VirtualAlloc(a as *const _, b - a, MEM_COMMIT, PROTECT.load(Relaxed) as u32) };
        COUNTS[COMMIT_NS].fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
        COUNTS[COMMITS].fetch_add(1, Relaxed);
        if !done.is_null() {
            COMMITTED_EVER.fetch_add((b - a) as u64, Relaxed);
        }
        if done.is_null() {
            let error = std::io::Error::last_os_error();
            COUNTS[3].fetch_add(1, Relaxed);
            tracing::error!(at = format_args!("{at:#x}"), len, %error, "write-combined heap: an allocation's pages could not be committed");
            return;
        }
    }
    let now = COUNTS[0].fetch_add((to - from) as u64, Relaxed) + (to - from) as u64;
    COUNTS[1].fetch_max(now, Relaxed);
}

/// The allocator object `allocator` is about to free the allocation at
/// `at`: the pages no live neighbour shares are given back.
pub fn freeing(allocator: usize, at: usize) {
    if at == 0 || allocator != ALLOCATOR.load(Relaxed) || !in_range(at) {
        return;
    }
    let mut heap = heap();
    let Some(len) = heap.live.remove(&at) else {
        return;
    };
    let below = heap.live.range(..at).next_back().map_or(0, |(&a, &n)| a + n);
    let above = heap.live.range(at..).next().map_or(usize::MAX, |(&a, _)| a);
    let from = (at & !(PAGE - 1)).max(below.next_multiple_of(PAGE));
    let to = (at + len).next_multiple_of(PAGE).min(above & !(PAGE - 1));
    // What the commit counted and this does not give back stays counted
    // with the neighbours that share it: the figure is pages, not bytes
    // asked for, and a page two allocations share was counted by each.
    COUNTS[0].fetch_sub(((at + len).next_multiple_of(PAGE) - (at & !(PAGE - 1))) as u64, Relaxed);
    if from < to && heap.warm.bytes + (to - from) <= warm_budget() {
        heap.warm.add(from, to);
        COUNTS[WARM_NOW].store(heap.warm.bytes as u64, Relaxed);
    } else if from < to {
        let started = std::time::Instant::now();
        // SAFETY: whole pages of the heap's reservation that no live
        // allocation reaches; the allocator has not freed the range yet,
        // so none is handed it meanwhile.
        unsafe { VirtualFree(from as *mut _, to - from, MEM_DECOMMIT) };
        COUNTS[DECOMMIT_NS].fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
        COUNTS[DECOMMITS].fetch_add(1, Relaxed);
    }
}

/// Bytes of the heap committed for live allocations now and at most (a
/// page two allocations share counted for each), pages the handler
/// committed for an access outside a live allocation, commits the host
/// refused, and bytes of freed pages kept committed ([`Warm`]); then per
/// frame since the last call, commits, milliseconds in them, decommits,
/// milliseconds in them, and allocations that found all their pages warm. `None` while the heap is the
/// title's own commit.
pub(crate) fn figures() -> Option<([u64; 5], [f64; 5])> {
    if RANGE[0].load(Relaxed) == 0 {
        return None;
    }
    let now = crate::queue::presented();
    let frames = now.saturating_sub(FIGURES_FRAME.swap(now, Relaxed)).max(1) as f64;
    let per_frame = [COMMITS, COMMIT_NS, DECOMMITS, DECOMMIT_NS, WARM_HITS].map(|i| {
        let n = COUNTS[i].swap(0, Relaxed) as f64 / frames;
        if i == COMMIT_NS || i == DECOMMIT_NS { n / 1e6 } else { n }
    });
    let now = [0, 1, 2, 3, WARM_NOW].map(|i| COUNTS[i].load(Relaxed));
    Some((now, per_frame))
}

/// Installs the handler for an access of the heap outside a live
/// allocation, once.
fn install() {
    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, NTSTATUS};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    };
    unsafe extern "system" fn outside(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system passes the exception being dispatched.
        let r = unsafe { &*(*info).ExceptionRecord };
        if r.ExceptionCode != EXCEPTION_ACCESS_VIOLATION as NTSTATUS || r.NumberParameters < 2 {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let (what, at) = (r.ExceptionInformation[0], r.ExceptionInformation[1]);
        if what > 1 || !in_range(at) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let page = at & !(PAGE - 1);
        // SAFETY: a page of the heap's reservation. No lock is taken: a
        // free giving the same page back at this moment leaves it to fault
        // once more.
        if unsafe { VirtualAlloc(page as *const _, PAGE, MEM_COMMIT, PROTECT.load(Relaxed) as u32) }.is_null() {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        if COUNTS[2].fetch_add(1, Relaxed) < 8 {
            tracing::warn!(
                at = format_args!("{at:#x}"),
                code = format_args!("{:#x}", r.ExceptionAddress as usize),
                write = what == 1,
                "write-combined heap: an access outside a live allocation, its page committed"
            );
        }
        EXCEPTION_CONTINUE_EXECUTION
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: a handler that reads the record it is given and commits
    // memory of ours.
    ONCE.call_once(|| unsafe {
        AddVectoredExceptionHandler(1, Some(outside));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: usize = PAGE;

    fn runs(w: &Warm) -> Vec<(usize, usize)> {
        w.runs.iter().map(|(&s, &e)| (s, e)).collect()
    }

    /// The runs hold exactly `bytes` and none touches the next.
    fn sound(w: &Warm) {
        let r = runs(w);
        assert_eq!(r.iter().map(|&(s, e)| e - s).sum::<usize>(), w.bytes);
        assert!(r.iter().all(|&(s, e)| s < e));
        assert!(r.windows(2).all(|p| p[0].1 < p[1].0), "{r:?}");
    }

    #[test]
    fn warm_pages_merge_and_split() {
        let mut w = Warm::new();
        w.add(10 * P, 12 * P);
        w.add(14 * P, 16 * P);
        assert_eq!(runs(&w), vec![(10 * P, 12 * P), (14 * P, 16 * P)]);
        // Touching on both sides: one run.
        w.add(12 * P, 14 * P);
        assert_eq!(runs(&w), vec![(10 * P, 16 * P)]);
        sound(&w);
        // An allocation inside: the run splits around it, nothing to commit.
        assert_eq!(w.take(12 * P, 13 * P), vec![]);
        assert_eq!(runs(&w), vec![(10 * P, 12 * P), (13 * P, 16 * P)]);
        sound(&w);
        // One over a warm run and cold pages on both sides: the cold runs to commit.
        assert_eq!(w.take(8 * P, 18 * P), vec![(8 * P, 10 * P), (12 * P, 13 * P), (16 * P, 18 * P)]);
        assert!(runs(&w).is_empty());
        assert_eq!(w.bytes, 0);
        // Nothing warm: the whole range is cold.
        assert_eq!(w.take(0, 3 * P), vec![(0, 3 * P)]);
        // Overlapping adds count each page once.
        w.add(0, 4 * P);
        w.add(2 * P, 6 * P);
        assert_eq!(runs(&w), vec![(0, 6 * P)]);
        sound(&w);
        // An allocation reaching into a run from below and one from above.
        assert_eq!(w.take(5 * P, 7 * P), vec![(6 * P, 7 * P)]);
        assert_eq!(w.take(0, P), vec![]);
        assert_eq!(runs(&w), vec![(P, 5 * P)]);
        sound(&w);
    }

    #[test]
    fn warm_pages_against_a_page_model() {
        // Random adds of cold ranges and takes, checked against one flag per page.
        let mut model = [false; 64];
        let mut w = Warm::new();
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % n) as usize
        };
        for _ in 0..20_000 {
            let a = next(64);
            let b = (a + 1 + next(8)).min(64);
            if next(2) == 0 {
                w.add(a * P, b * P);
                model[a..b].iter_mut().for_each(|m| *m = true);
            } else {
                let cold = w.take(a * P, b * P);
                let want: Vec<usize> = (a..b).filter(|&p| !model[p]).collect();
                let got: Vec<usize> = cold.iter().flat_map(|&(s, e)| s / P..e / P).collect();
                assert_eq!(got, want);
                model[a..b].iter_mut().for_each(|m| *m = false);
            }
            sound(&w);
            let warm: Vec<usize> = runs(&w).iter().flat_map(|&(s, e)| s / P..e / P).collect();
            let want: Vec<usize> = (0..64).filter(|&p| model[p]).collect();
            assert_eq!(warm, want);
        }
    }

    #[test]
    fn warm_budget_from_the_variable() {
        assert_eq!(parse_warm_mb(None), 256);
        assert_eq!(parse_warm_mb(Some("")), 256);
        assert_eq!(parse_warm_mb(Some("0")), 0);
        assert_eq!(parse_warm_mb(Some("off")), 0);
        assert_eq!(parse_warm_mb(Some(" 64 ")), 64);
        assert_eq!(parse_warm_mb(Some("999999")), 4 << 10);
        assert_eq!(parse_warm_mb(Some("lots")), 256);
    }
}
