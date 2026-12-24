//! After the title's frame reset, the host slots that still show what the
//! reset released let it go.
//!
//! A host slot holds the resource it shows until it is written again
//! (`crate::descriptor` `HostHeap::kept`): a shader may still pick it. The
//! title's single view slots are made null as they go back to its pool
//! (`crate::slotfree`), but the slots of its descriptor tables are only
//! written over, table by table, as its rings come round. At a change of
//! its settings the title releases every render-size target and makes new
//! ones, and the old ones stayed on the card behind such slots: in the run
//! of 23 December one change took the card from 7.7 to 9.2 GB and three to
//! 9.9, past what Windows then allowed, with frames of 600 ms.
//!
//! So a thread looks through the slots once [`SETTLE`] frames have begun
//! since the reset: a slot that keeps a target (a texture the card writes)
//! and whose record names no view any more is noted, and [`LATER`] frames
//! and every submission started by then later, if its record is still the
//! same, it is made from that record: null. That is what any making of the
//! slot does with such a record; the sweep only does it without waiting for
//! the title to come round.
//!
//! `COGNAC_SLOT_SWEEP=0` leaves the slots as they are.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Frames after the reset until the slots are looked through.
const SETTLE: u64 = 20;
/// Frames between a slot's noting and its end: the title's lists of three
/// frames can name a slot (`crate::slotfree`).
const LATER: u64 = 6;
/// Slots looked at under one hold of the heaps' lock.
const AT_ONCE: u32 = 8192;
/// How long the frames are waited for at most.
const MOST: Duration = Duration::from_secs(60);

static RUNNING: AtomicBool = AtomicBool::new(false);
/// Resets so far: one during a sweep has it begin again.
static RESETS: AtomicU64 = AtomicU64::new(0);

/// A noted slot: its handle, and its record's words.
pub(crate) struct Noted {
    pub(crate) handle: u64,
    pub(crate) record: [u32; 3],
}

fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !matches!(std::env::var("COGNAC_SLOT_SWEEP").as_deref(), Ok("0" | "off" | "false" | "no")))
}

/// The title's frame reset begins.
pub(crate) fn frame_reset() {
    if !on() {
        return;
    }
    RESETS.fetch_add(1, Relaxed);
    if RUNNING.swap(true, Relaxed) {
        return;
    }
    let made = std::thread::Builder::new().name("larp-slot-sweep".into()).spawn(|| {
        loop {
            let resets = RESETS.load(Relaxed);
            sweep();
            if RESETS.load(Relaxed) == resets {
                break;
            }
        }
        RUNNING.store(false, Relaxed);
    });
    if made.is_err() {
        RUNNING.store(false, Relaxed);
    }
}

/// Waits until `frames` more frames have begun and what was started before
/// has finished; whether they did.
fn pass(frames: u64) -> bool {
    let (from, began) = (crate::frame::current(), Instant::now());
    let mut started = None;
    while began.elapsed() < MOST {
        std::thread::sleep(Duration::from_millis(40));
        if crate::frame::current() < from + frames {
            continue;
        }
        let started = *started.get_or_insert_with(crate::host::started);
        if crate::host::finished() >= started {
            return true;
        }
    }
    false
}

fn sweep() {
    if !pass(SETTLE) {
        return;
    }
    let mut noted = Vec::new();
    let mut from = Some((0, 0));
    while let Some(at) = from {
        from = crate::descriptor::note_ended(at, AT_ONCE, &mut noted);
    }
    if noted.is_empty() || !pass(LATER) {
        return;
    }
    let mut ended = 0u64;
    for slots in noted.chunks(256) {
        ended += crate::descriptor::end_noted(slots);
    }
    tracing::info!(
        "frame reset: {ended} view slots that still showed targets the title released let them go (of {} noted; \
         COGNAC_SLOT_SWEEP=0 leaves them)",
        noted.len()
    );
}
