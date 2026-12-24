//! When each thread of the title's frame reached its next step, for the last columns of `frames.csv`
//! ([`crate::frametimes`]): with neither the card nor any one thread full, only that says who waited for whom.
//!
//! The title's frame goes through three threads. Its update thread runs a tick, waits in it for the render thread to end
//! the frame before, flips the frame heaps ([`Step::Built`]) and lists the draws. The render thread begins the frame by
//! posting its token ([`Step::Posted`]). The submit thread takes it at the origin event ([`Step::Origin`]), sends the
//! frame's lists and presents.
//!
//! Always counted: a look at the clock and a relaxed store at some twenty places of a frame.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum Step {
    /// The update thread begins a tick (after the sleep before it).
    Tick,
    /// It has waited for the render thread and flips the frame heaps.
    Built,
    /// The tick has returned.
    TickEnd,
    /// The render thread begins a frame.
    Posted,
    /// The submit thread begins one (after the wait for the frame cap).
    Origin,
    /// The first and the last lists since then that went to the graphics queue.
    FirstSend,
    LastSend,
}

pub(crate) const STEPS: usize = 7;

/// Nanoseconds since [`epoch`] and one, 0: never.
static AT: [AtomicU64; STEPS] = [const { AtomicU64::new(0) }; STEPS];
/// Since the start: microseconds the submit thread waited for the frame cap, those the update thread slept before its
/// ticks, and sends that found the graphics queue run out.
static SUMS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

fn now() -> u64 {
    epoch().elapsed().as_nanos() as u64 + 1
}

pub(crate) fn at(step: Step) {
    let now = now();
    if matches!(step, Step::Origin) {
        AT[Step::FirstSend as usize].store(0, Relaxed);
    }
    AT[step as usize].store(now, Relaxed);
}

/// Lists are about to go to the graphics queue, which had run out (`dry`) or not.
pub(crate) fn sent(dry: bool) {
    let now = now();
    let _ = AT[Step::FirstSend as usize].compare_exchange(0, now, Relaxed, Relaxed);
    AT[Step::LastSend as usize].store(now, Relaxed);
    SUMS[2].fetch_add(u64::from(dry), Relaxed);
}

/// The submit thread waited `us` microseconds for the frame cap.
pub(crate) fn capped(us: u64) {
    SUMS[0].fetch_add(us, Relaxed);
}

/// The update thread slept `us` microseconds before a tick.
pub(crate) fn slept(us: u64) {
    SUMS[1].fetch_add(us, Relaxed);
}

/// The sums so far.
pub(crate) fn sums() -> [u64; 3] {
    SUMS.each_ref().map(|s| s.load(Relaxed))
}

/// The last time of each step in microseconds since `first`; none for one that has not come since then.
pub(crate) fn times(first: Instant) -> [Option<u64>; STEPS] {
    AT.each_ref().map(|a| since(a.load(Relaxed), epoch(), first))
}

fn since(at: u64, epoch: Instant, first: Instant) -> Option<u64> {
    let at = epoch + std::time::Duration::from_nanos(at.checked_sub(1)?);
    at.checked_duration_since(first).map(|d| d.as_micros() as u64)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_step_is_told_from_the_first_present_on() {
        let epoch = Instant::now();
        let first = epoch + Duration::from_millis(5);
        assert_eq!(since(0, epoch, first), None, "never came");
        assert_eq!(since(1 + 4_000_000, epoch, first), None, "came before the first present");
        assert_eq!(since(1 + 7_250_000, epoch, first), Some(2_250));
    }
}
