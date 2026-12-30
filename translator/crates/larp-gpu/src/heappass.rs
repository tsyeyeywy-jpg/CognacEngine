//! Helpers for the heap buffer views pass (`crate::draw`'s `heap_buffers`).
//!
//! When the title writes thousands of buffer views at once (e.g. weapon draw /
//! firefight), the pass remakes each slot under its lock. When a pass names 64
//! or more slots, [`premake`] makes them ahead of the pass's own loop on a
//! small persistent helper pool plus this thread so the loop finds them ready.
//!
//! `CONGAC_HEAP_PASS_HELPERS=0` turns it off; a number sets the thread count (max 16).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// Below this many named slots the pass makes them itself.
pub(crate) const MIN_SLOTS: usize = 64;
/// Slots a thread takes at a time.
const CHUNK: usize = 8;

/// One pass's slots to make, for the helpers and the pass's thread.
struct Job {
    /// `*const crate::descriptor::Heap`, live until [`premake`] returns.
    heap: usize,
    /// `*const crate::descriptor::host::HostHeap`, as long.
    host: usize,
    slots: Box<[u32]>,
    /// The next slot not yet taken.
    next: AtomicUsize,
    /// Slots made (or passed over): the job is over at `slots.len()`.
    done: AtomicUsize,
}

impl Job {
    /// Takes chunks and makes their slots until none is left.
    fn work(&self) {
        loop {
            let start = self.next.fetch_add(CHUNK, Ordering::AcqRel);
            if start >= self.slots.len() {
                return;
            }
            // SAFETY: `premake` keeps both alive until `done` reaches the
            // slots' count, and this chunk, taken below it, is not counted
            // in `done` yet.
            let (heap, host) = unsafe {
                (
                    &*(self.heap as *const crate::descriptor::Heap),
                    &*(self.host as *const crate::descriptor::host::HostHeap),
                )
            };
            let end = (start + CHUNK).min(self.slots.len());
            for &index in &self.slots[start..end] {
                if let Some(handle) = heap.handle(index) {
                    let _ = host.mirror(index, handle, true);
                }
            }
            if self.done.fetch_add(end - start, Ordering::AcqRel) + (end - start)
                == self.slots.len()
            {
                let pool = pool();
                let _g = pool.lock.lock().unwrap_or_else(|e| e.into_inner());
                pool.finished.notify_all();
            }
        }
    }
}

struct Pool {
    lock: Mutex<Option<Arc<Job>>>,
    posted: Condvar,
    finished: Condvar,
    threads: usize,
}

fn helpers() -> usize {
    static N: OnceLock<usize> = OnceLock::new();
    *N.get_or_init(|| {
        let asked = std::env::var("CONGAC_HEAP_PASS_HELPERS")
            .or_else(|_| std::env::var("LARP_HEAP_PASS_HELPERS"))
            .ok();
        match asked.as_deref().map(str::trim) {
            Some("0" | "off" | "false" | "no") => 0,
            Some(n) if n.parse::<usize>().is_ok() => n.parse::<usize>().unwrap_or(0).min(16),
            _ => {
                let cpus = std::thread::available_parallelism().map_or(8, |n| n.get());
                (cpus / 2).clamp(2, 6)
            }
        }
    })
}

fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| {
        let threads = helpers();
        tracing::info!(
            threads,
            "heap buffer views pass: helper threads (CONGAC_HEAP_PASS_HELPERS)"
        );
        Pool {
            lock: Mutex::new(None),
            posted: Condvar::new(),
            finished: Condvar::new(),
            threads,
        }
    })
}

fn start_helpers() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        for n in 0..pool().threads {
            let spawned = std::thread::Builder::new().name(format!("heap pass helper {n}")).spawn(|| {
                larp_tracy::thread_name("heap pass helper");
                crate::host::disable_thread_power_throttling();
                let pool = pool();
                loop {
                    let job = {
                        let mut g = pool.lock.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            if let Some(job) = g.as_ref()
                                && job.next.load(Ordering::Acquire) < job.slots.len()
                            {
                                break job.clone();
                            }
                            g = pool.posted.wait(g).unwrap_or_else(|e| e.into_inner());
                        }
                    };
                    let _zone = larp_tracy::zone!("heap pass helper: make slots");
                    job.work();
                }
            });
            if let Err(e) = spawned {
                tracing::warn!(error = %e, "heap buffer views pass: a helper thread could not start");
            }
        }
    });
}

/// Makes the buffer views of `slots` of `host` (the host side of `heap`)
/// on the helpers and this thread, and returns once all are made.
pub(crate) fn premake(
    heap: &crate::descriptor::Heap,
    host: &crate::descriptor::host::HostHeap,
    slots: &[u32],
) {
    if slots.len() < MIN_SLOTS || helpers() == 0 {
        return;
    }
    let _zone = larp_tracy::zone!("draw: heap pass premake", "{} slots", slots.len());
    start_helpers();
    let pool = pool();
    let job = Arc::new(Job {
        heap: std::ptr::from_ref(heap) as usize,
        host: std::ptr::from_ref(host) as usize,
        slots: slots.into(),
        next: AtomicUsize::new(0),
        done: AtomicUsize::new(0),
    });
    {
        let mut g = pool.lock.lock().unwrap_or_else(|e| e.into_inner());
        *g = Some(job.clone());
        pool.posted.notify_all();
    }
    job.work();
    let mut g = pool.lock.lock().unwrap_or_else(|e| e.into_inner());
    while job.done.load(Ordering::Acquire) < job.slots.len() {
        g = pool
            .finished
            .wait_timeout(g, std::time::Duration::from_millis(2))
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
    *g = None;
}
