//! The submit path's zones in the profiler (builds that are its client,
//! `larp_tracy::ON`; nothing otherwise): the title's queue calls and
//! present, the frame event wait, the layer's places around a submission
//! ([`enter`]), the stages of a submission one after another inside it
//! ([`submission`], [`to`]), and the waits and host calls inside those
//! ([`within`], [`host`]).
//!
//! A place entered is a zone until its guard goes; a stage is a zone from
//! its [`to`] until the next one or the end of the place it is in. A place
//! entered inside a stage is a zone inside the stage's, its own stages end
//! with it, and the stage goes on after it: zones end in the order they
//! began.
//! A reader of the trace finds the frames by "the title's present".
//!
//! The same places, stages, waits and host calls are timed without a
//! profiler, in any build, when `COGNAC_SUBMIT_STAGES` is set and not 0 (the
//! clock, [`clocked`]): each report ([`report`]) says the milliseconds per
//! frame spent in each and its longest single stretch. A place entered
//! inside a stage counts for itself, not for the stage; waits and host
//! calls count both for themselves and for the place they are in.

use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use larp_tracy::Zone;

/// A place or stage that has a zone. [`Place::FrameWait`] stays the last:
/// the clock counts the places by it ([`PLACES`]).
#[derive(Clone, Copy)]
pub(crate) enum Place {
    // `Host::submit`, stage by stage.
    /// Waiting for the submission lock.
    Lock,
    /// `plan_card_order`.
    Plan,
    /// `late_blocked` and the settle or wait it asks for.
    Blocked,
    /// The sweep, with the settle made for it.
    Sweep,
    /// `make_waiting`, `shadow::preparing`.
    Begin,
    /// The one write-watch asking, its rechecks and the settles they ask for.
    AskOnce,
    /// `run_deferred` of each list (with its planned fills' wait).
    Steps,
    /// `prelude` of each list.
    Preludes,
    /// `Batch::flush`.
    Flush,
    /// `ask_once_end`, `take_snapshots`, the settle for card results.
    Snapshots,
    PiecesSend,
    TextureSend,
    SmallSend,
    CardBefore,
    /// The host's `ExecuteCommandLists` of the lists, its `Signal`, the
    /// card clock's signal.
    Execute,
    /// After the send: the ranges the flight declares, until the return.
    After,
    /// A submission that is waited for: from its execute to the return.
    Sync,
    // Outside `Host::submit`.
    /// The title's `ExecuteCommandLists`, outside what is below.
    Queue,
    /// `execute_late` around its submission: joining the line of flights.
    Join,
    /// `execute_late` after the join: the settle or wait it asks for
    /// (fewer than 256 lists in the air; bottom-of-pipe writes).
    Most,
    /// `land`: landed flights' lists reset and kept.
    Land,
    /// `queue::release_held`, outside the submissions it makes.
    Release,
    /// The title's present, outside the above.
    Present,
    /// The title's queue `Signal`.
    Signal,
    /// The title's queue `Wait`.
    Wait,
    /// The frame event wait (`frame::wait`, sleeping to the tick).
    FrameWait,
}

/// A wait or host call inside a place ([`within`]).
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    /// Waiting for flights to land, or for the card.
    Landings,
    /// Waiting for the submission lock outside a submission.
    Lock,
    /// A host call of the layer's own: list resets and closes,
    /// `ExecuteCommandLists`, `UpdateTileMappings`, signals.
    Host,
}

thread_local! {
    /// The zone of the stage this thread is in.
    static STAGE: RefCell<Option<Zone>> = const { RefCell::new(None) };
    /// For the clock: the place or stage this thread is in, and since when.
    static NOW_IN: Cell<Option<(Place, Instant)>> = const { Cell::new(None) };
}

/// Whether the places are timed without a profiler (`COGNAC_SUBMIT_STAGES`
/// set and not 0 or `off`): the clock.
#[inline]
pub(crate) fn clocked() -> bool {
    #[cfg(test)]
    if CLOCK_FORCED.load(Ordering::Relaxed) {
        return true;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("COGNAC_SUBMIT_STAGES").is_ok_and(|value| {
            let value = value.trim();
            !value.is_empty() && value != "0" && !value.eq_ignore_ascii_case("off")
        });
        if on {
            tracing::info!("submission stages are timed (COGNAC_SUBMIT_STAGES)");
        }
        on
    })
}

/// Tests turn the clock on with this.
#[cfg(test)]
static CLOCK_FORCED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// How many places there are.
const PLACES: usize = Place::FrameWait as usize + 1;

/// Every place, in the order of the enum (the order of a submission's
/// stages, then the places outside it): the order of the report.
const ALL: [Place; PLACES] = [
    Place::Lock,
    Place::Plan,
    Place::Blocked,
    Place::Sweep,
    Place::Begin,
    Place::AskOnce,
    Place::Steps,
    Place::Preludes,
    Place::Flush,
    Place::Snapshots,
    Place::PiecesSend,
    Place::TextureSend,
    Place::SmallSend,
    Place::CardBefore,
    Place::Execute,
    Place::After,
    Place::Sync,
    Place::Queue,
    Place::Join,
    Place::Most,
    Place::Land,
    Place::Release,
    Place::Present,
    Place::Signal,
    Place::Wait,
    Place::FrameWait,
];

/// A place's name in the clock's report.
fn short(place: Place) -> &'static str {
    match place {
        Place::Lock => "lock",
        Place::Plan => "plan",
        Place::Blocked => "blocked",
        Place::Sweep => "sweep",
        Place::Begin => "begin",
        Place::AskOnce => "ask",
        Place::Steps => "steps",
        Place::Preludes => "preludes",
        Place::Flush => "flush",
        Place::Snapshots => "snapshots",
        Place::PiecesSend => "pieces_send",
        Place::TextureSend => "texture_send",
        Place::SmallSend => "small_send",
        Place::CardBefore => "card_before",
        Place::Execute => "execute",
        Place::After => "after",
        Place::Sync => "sync",
        Place::Queue => "title_ecl",
        Place::Join => "join",
        Place::Most => "most",
        Place::Land => "land",
        Place::Release => "release",
        Place::Present => "present",
        Place::Signal => "signal",
        Place::Wait => "wait",
        Place::FrameWait => "frame_wait",
    }
}

/// Per place since the last report: nanoseconds in it, and its longest
/// single stretch.
static SPENT: [AtomicU64; PLACES] = [const { AtomicU64::new(0) }; PLACES];
static LONGEST: [AtomicU64; PLACES] = [const { AtomicU64::new(0) }; PLACES];
/// The same per [`Kind`].
static WAITED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static WAITED_LONGEST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
/// Submissions since the last report: how many, their nanoseconds, the
/// longest.
static SUBMISSIONS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
/// Frames presented since the last report.
static CLOCK_FRAMES: AtomicU64 = AtomicU64::new(0);

fn nanos(since: Instant, now: Instant) -> u64 {
    u64::try_from(now.saturating_duration_since(since).as_nanos()).unwrap_or(u64::MAX)
}

/// Ends this thread's stretch in the place it is in, at `now`: which
/// place that was.
fn stop_clock(now: Instant) -> Option<Place> {
    let (place, since) = NOW_IN.take()?;
    let ns = nanos(since, now);
    SPENT[place as usize].fetch_add(ns, Ordering::Relaxed);
    LONGEST[place as usize].fetch_max(ns, Ordering::Relaxed);
    Some(place)
}

/// What a place or submission entered keeps for the clock.
struct Clock {
    /// The place it interrupted: that one's stretch goes on after it.
    outer: Option<Place>,
    began: Instant,
    submission: bool,
}

/// The clock's part of entering `place` (`None` with the clock off).
fn start_clock(place: Place, submission: bool) -> Option<Clock> {
    if !clocked() {
        return None;
    }
    let now = Instant::now();
    let outer = stop_clock(now);
    NOW_IN.set(Some((place, now)));
    Some(Clock { outer, began: now, submission })
}

/// At each frame presented: what the clock's sums are divided by.
#[inline]
pub(crate) fn frame() {
    if clocked() {
        CLOCK_FRAMES.fetch_add(1, Ordering::Relaxed);
    }
}

/// The clock's line, at each report: per frame, the submissions' count and
/// milliseconds, then each place's milliseconds (with its longest single
/// stretch in brackets), then the waits and host calls inside them.
pub(crate) fn report() {
    if !clocked() {
        return;
    }
    let frames = CLOCK_FRAMES.swap(0, Ordering::Relaxed).max(1) as f64;
    let ms = |ns: u64| ns as f64 / 1e6;
    let mut places = String::new();
    for place in ALL {
        let spent = SPENT[place as usize].swap(0, Ordering::Relaxed);
        let longest = LONGEST[place as usize].swap(0, Ordering::Relaxed);
        if spent == 0 {
            continue;
        }
        if !places.is_empty() {
            places.push_str(", ");
        }
        let _ = write!(places, "{} {:.2} ({:.1})", short(place), ms(spent) / frames, ms(longest));
    }
    let waits = [Kind::Landings, Kind::Lock, Kind::Host].map(|kind| {
        let spent = WAITED[kind as usize].swap(0, Ordering::Relaxed);
        let longest = WAITED_LONGEST[kind as usize].swap(0, Ordering::Relaxed);
        (ms(spent) / frames, ms(longest))
    });
    let [count, total, longest] = [0, 1, 2].map(|i| SUBMISSIONS[i].swap(0, Ordering::Relaxed));
    tracing::info!(
        "submission stages, ms per frame (longest single stretch): {:.1} submissions a frame, {:.2} ms in them \
         (longest {:.1}); {places}; inside those: waits for landings or the card {:.2} ({:.1}), for the \
         submission lock {:.2} ({:.1}), the layer's host calls {:.2} ({:.1})",
        count as f64 / frames,
        ms(total) / frames,
        ms(longest),
        waits[0].0,
        waits[0].1,
        waits[1].0,
        waits[1].1,
        waits[2].0,
        waits[2].1,
    );
}

fn of(place: Place) -> Zone {
    use larp_tracy::location as at;
    if !larp_tracy::connected() {
        return Zone::off();
    }
    Zone::at(match place {
        Place::Lock => at!("submit: the submission lock"),
        Place::Plan => at!("submit: plan_card_order"),
        Place::Blocked => at!("submit: late_blocked"),
        Place::Sweep => at!("submit: sweep"),
        Place::Begin => at!("submit: make_waiting"),
        Place::AskOnce => at!("submit: the write-watch asking"),
        Place::Steps => at!("submit: steps (copies, refreshes, fills)"),
        Place::Preludes => at!("submit: preludes"),
        Place::Flush => at!("submit: flushes"),
        Place::Snapshots => at!("submit: snapshots"),
        Place::PiecesSend => at!("submit: pieces_send"),
        Place::TextureSend => at!("submit: texture_send"),
        Place::SmallSend => at!("submit: small_send"),
        Place::CardBefore => at!("submit: card_before"),
        Place::Execute => at!("submit: execute and signal"),
        Place::After => at!("submit: after the send"),
        Place::Sync => at!("submit: waited-for submission"),
        Place::Queue => at!("the title's ExecuteCommandLists"),
        Place::Join => at!("execute_late: join the line"),
        Place::Most => at!("execute_late: the wait under 256 lists"),
        Place::Land => at!("land: lists reset"),
        Place::Release => at!("release_held"),
        Place::Present => at!("the title's present"),
        Place::Signal => at!("the title's queue Signal"),
        Place::Wait => at!("the title's queue Wait"),
        Place::FrameWait => at!("frame event wait"),
    })
}

/// A place's zone and the stage it interrupts, until the guard goes.
#[must_use]
pub(crate) struct Opened {
    zone: Option<Zone>,
    outer: Option<Zone>,
    clock: Option<Clock>,
}

/// In `place` until the guard goes.
pub(crate) fn enter(place: Place) -> Opened {
    let clock = start_clock(place, false);
    if !larp_tracy::ON {
        return Opened { zone: None, outer: None, clock };
    }
    let zone = of(place);
    let outer = STAGE.with(|s| s.take());
    Opened { zone: Some(zone), outer, clock }
}

/// `Host::submit` until the guard goes: its first stage is the lock.
pub(crate) fn submission() -> Opened {
    let clock = start_clock(Place::Lock, true);
    if !larp_tracy::ON {
        return Opened { zone: None, outer: None, clock };
    }
    let zone = larp_tracy::zone!("submission");
    let outer = STAGE.with(|s| s.replace(Some(of(Place::Lock))));
    Opened { zone: Some(zone), outer, clock }
}

impl Drop for Opened {
    fn drop(&mut self) {
        if let Some(clock) = self.clock.take() {
            // Its last stage (or itself) ends, and the place it
            // interrupted goes on from now.
            let now = Instant::now();
            stop_clock(now);
            NOW_IN.set(clock.outer.map(|place| (place, now)));
            if clock.submission {
                let ns = nanos(clock.began, now);
                SUBMISSIONS[0].fetch_add(1, Ordering::Relaxed);
                SUBMISSIONS[1].fetch_add(ns, Ordering::Relaxed);
                SUBMISSIONS[2].fetch_max(ns, Ordering::Relaxed);
            }
        }
        if !larp_tracy::ON {
            return;
        }
        // Its last stage, then itself, then the stage it interrupted
        // goes on: zones end in the order they began.
        drop(STAGE.with(|s| s.take()));
        drop(self.zone.take());
        let outer = self.outer.take();
        STAGE.with(|s| *s.borrow_mut() = outer);
    }
}

/// The next stage of a submission (or the next part of a place).
pub(crate) fn to(place: Place) {
    if clocked() {
        // Only inside a place or submission entered (one is timed).
        let now = Instant::now();
        if stop_clock(now).is_some() {
            NOW_IN.set(Some((place, now)));
        }
    }
    if !larp_tracy::ON {
        return;
    }
    drop(STAGE.with(|s| s.take()));
    let next = of(place);
    STAGE.with(|s| *s.borrow_mut() = Some(next));
}

/// A wait or host call until the guard goes: its zone, and its time for
/// the clock.
#[must_use]
pub(crate) struct Within {
    _zone: Zone,
    clock: Option<(Kind, Instant)>,
}

impl Drop for Within {
    fn drop(&mut self) {
        if let Some((kind, since)) = self.clock {
            let ns = nanos(since, Instant::now());
            WAITED[kind as usize].fetch_add(ns, Ordering::Relaxed);
            WAITED_LONGEST[kind as usize].fetch_max(ns, Ordering::Relaxed);
        }
    }
}

/// A wait or host call, a zone until it goes.
pub(crate) fn within(kind: Kind) -> Within {
    use larp_tracy::location as at;
    let clock = clocked().then(|| (kind, Instant::now()));
    let zone = if larp_tracy::connected() {
        Zone::at(match kind {
            Kind::Landings => at!("wait: landings or the card"),
            Kind::Lock => at!("wait: the submission lock"),
            Kind::Host => at!("host call"),
        })
    } else {
        Zone::off()
    };
    Within { _zone: zone, clock }
}

/// `f`, a host call of the layer's own ([`Kind::Host`]).
pub(crate) fn host<R>(f: impl FnOnce() -> R) -> R {
    let _host = within(Kind::Host);
    f()
}

#[cfg(test)]
mod clock_tests {
    use super::*;

    #[test]
    fn every_place_is_listed_once_in_its_order() {
        for (i, place) in ALL.into_iter().enumerate() {
            assert_eq!(place as usize, i, "{}", short(place));
        }
    }

    #[test]
    fn a_submission_times_its_stages_and_the_place_it_interrupted_goes_on() {
        CLOCK_FORCED.store(true, Ordering::Relaxed);
        let before = SUBMISSIONS[0].load(Ordering::Relaxed);
        let released = SPENT[Place::Release as usize].load(Ordering::Relaxed);
        {
            let _queue = enter(Place::Queue);
            assert!(matches!(NOW_IN.get(), Some((Place::Queue, _))));
            {
                let _submission = submission();
                assert!(matches!(NOW_IN.get(), Some((Place::Lock, _))));
                to(Place::Steps);
                {
                    let _release = enter(Place::Release);
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                // The stage goes on after the place inside it.
                assert!(matches!(NOW_IN.get(), Some((Place::Steps, _))));
                let _host = within(Kind::Host);
            }
            assert!(matches!(NOW_IN.get(), Some((Place::Queue, _))));
        }
        assert!(NOW_IN.get().is_none());
        // A stage outside any place is not timed.
        to(Place::Plan);
        assert!(NOW_IN.get().is_none());
        assert!(SUBMISSIONS[0].load(Ordering::Relaxed) > before);
        assert!(SPENT[Place::Release as usize].load(Ordering::Relaxed) >= released + 2_000_000);
        CLOCK_FORCED.store(false, Ordering::Relaxed);
    }
}
