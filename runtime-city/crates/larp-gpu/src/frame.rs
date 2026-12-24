//! Frame pacing: the title sets a frame interval and waits for each frame
//! to begin. Ours is a clock started by the first interval set, ticking
//! once per interval; the token is the frame number. Each event kind
//! (origin, vblank, flip) happens once per tick, so two waits for the same
//! kind never end on the same tick: the title polls the origin
//! with "token on time-out" (starting its next frame at once) and is paced
//! by a blocking wait for the flip before each present.
//!
//! shortcut: event offsets are ignored (every event is at the tick); tie
//! the clock to presentation if a title paces by them.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::object::{HRESULT, S_FALSE, S_OK, This};

/// What a wait returns when its time is up first.
const TIMEOUT: HRESULT = S_FALSE;
/// The frame-origin event: the one that starts frames and makes tokens.
const ORIGIN: u32 = 0;
/// Make the frame's token even if the wait times out (the title starts the
/// frame early).
const TOKEN_ON_TIMEOUT: u32 = 2;
const SIXTIETH: Duration = Duration::from_micros(16_667);

struct Clock {
    start: Instant,
    interval: Duration,
    /// The tick number at `start` (ticks go on across interval changes).
    first: u64,
}

static CLOCK: Mutex<Option<Clock>> = Mutex::new(None);
static FRAME: AtomicU64 = AtomicU64::new(0);
/// When the last frame began, for even pacing ([`even_pacing`]).
static LAST_BEGIN: Mutex<Option<Instant>> = Mutex::new(None);

/// `COGNAC_EVEN_PACING=1`: frames begin at least one interval apart, never
/// sooner to catch up (see [`wait`]). Off unless set. (Zelbrad/VIda-LARP 6426a77.)
fn even_pacing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("COGNAC_EVEN_PACING").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("frame pacing: even (a frame begins at least one interval after the last, never sooner to catch up)");
        }
        on
    })
}

fn clock() -> std::sync::MutexGuard<'static, Option<Clock>> {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title's frame-rate cap as its settings last had it, in frames a
/// second (0: none seen, or no cap), and the interval the title last asked
/// for. Both are read and written only with the clock locked, so that a
/// change of one is never overwritten by what was computed before it.
static CAP: AtomicU32 = AtomicU32::new(0);
static ASKED_NS: AtomicU64 = AtomicU64::new(SIXTIETH.as_nanos() as u64);

/// The interval to pace by: the cap's where there is one, else `asked`.
/// After a change of the cap in a run, the title goes on asking for the
/// interval it had (#3556). The title asks for a 60 Hz device clock even
/// with a cap of 120 or 240, so those need the cap's faster clock; but a
/// longer interval asked for under such a cap (a 30 Hz sequence) is kept,
/// as is any asked interval with a cap above 1000 (release line).
fn paced(asked: Duration, cap: u32) -> Duration {
    match cap {
        0 => asked,
        1001.. => asked,
        61.. if asked > SIXTIETH => asked,
        fps => Duration::from_nanos(1_000_000_000 / u64::from(fps)),
    }
}

/// [`paced`] with what is kept; the caller holds the clock's lock.
fn current_interval() -> Duration {
    let asked = Duration::from_nanos(ASKED_NS.load(Ordering::Relaxed));
    paced(asked, CAP.load(Ordering::Relaxed))
}

/// The title's settings are about to be applied with this cap.
pub fn set_cap(fps: u32) {
    let mut clock = clock();
    if CAP.swap(fps, Ordering::Relaxed) == fps {
        return;
    }
    if let Some(c) = clock.as_mut() {
        let interval = current_interval();
        tracing::info!(?interval, "frame interval: the title's new cap");
        restart(c, interval);
    }
}

/// A new interval starts from now, after the last tick handed out.
fn restart(c: &mut Clock, interval: Duration) {
    c.first = LAST.iter().map(|t| t.load(Ordering::Relaxed)).max().unwrap_or(0);
    c.start = Instant::now();
    c.interval = interval;
}

/// Device method: a frame every `length` microseconds. The period is how
/// many intervals a frame may take to reach the display (pipeline depth),
/// not part of the rate.
pub(crate) extern "system" fn set_interval(
    _: This,
    _output: This,
    length: u32,
    _period: u32,
    _flags: u32,
) -> HRESULT {
    let interval = match length {
        0 => SIXTIETH,
        us => Duration::from_micros(u64::from(us)),
    };
    tracing::info!(?interval, "frame interval: asked by the title");
    let mut clock = clock();
    ASKED_NS.store(interval.as_nanos() as u64, Ordering::Relaxed);
    let interval = current_interval();
    let c = clock.get_or_insert_with(|| Clock {
        start: Instant::now(),
        interval,
        first: 0,
    });
    restart(c, interval);
    S_OK
}

/// The clock's interval now (a sixtieth before the title set one).
fn clock_interval() -> Duration {
    clock().as_ref().map_or(SIXTIETH, |c| c.interval)
}

/// Device method: events are scheduled at every tick.
pub(crate) extern "system" fn schedule(
    _: This,
    _kind: u32,
    _offset: u32,
    _list: *const u8,
    _flags: u32,
) -> HRESULT {
    S_OK
}

/// Frames begun so far (frame waits that ended).
pub fn current() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

/// Per event kind (origin, vblank, flip and later kinds): the last tick a
/// wait for it ended on.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn last(kind: u32) -> &'static AtomicU64 {
    &LAST[(kind as usize).min(LAST.len() - 1)]
}

/// The next tick after now and after the last one a wait for `kind` ended
/// on (an event happens once per tick: a wait woken a little early must not
/// let the next one end on the same tick), and how long until it.
fn next_tick(kind: u32) -> (u64, Duration, Duration) {
    let mut clock = clock();
    let c = clock.get_or_insert_with(|| Clock {
        start: Instant::now(),
        interval: current_interval(),
        first: 0,
    });
    let elapsed = c.start.elapsed().as_nanos();
    let interval = c.interval;
    let interval_ns = interval.as_nanos().max(1);
    let tick =
        (c.first + (elapsed / interval_ns + 1) as u64).max(last(kind).load(Ordering::Relaxed) + 1);
    let at = u128::from(tick - c.first) * interval_ns;
    (
        tick,
        Duration::from_nanos(at.saturating_sub(elapsed) as u64),
        interval,
    )
}
/// Device method: blocks until the next tick (or the time-out); an origin
/// wait then hands out the new frame's token. Other events keep the token
/// the title passes. Ticks are absolute (start plus whole intervals), so
/// lateness never accumulates.
pub(crate) extern "system" fn wait(
    _: This,
    kind: u32,
    timeout_ms: u32,
    _list: *const u8,
    flags: u32,
    token: *mut u64,
) -> HRESULT {
    larp_tracy::title_thread_name("title: waits for frame events");
    let _zones = crate::submitzones::enter(crate::submitzones::Place::FrameWait);
    let origin = kind == ORIGIN;
    let (mut tick, mut wait, interval) = next_tick(kind);
    let limit = Duration::from_millis(u64::from(timeout_ms));
    // A poll: its time is up before the clock's next tick can come.
    let _timed = crate::framewaits::call(if limit < interval {
        crate::framewaits::Call::EventPoll
    } else {
        crate::framewaits::Call::EventWait
    });
    // A blocking wait for an event that has happened since the last wait
    // for it ended (a frame took longer than a tick) ends at once, on the
    // tick that passed: sleeping on to the next one cost 17 ms of every
    // 730 ms frame (one run: "2.0 frame waits sleeping 16.8 ms"). Polls (a
    // time-out shorter than a tick) answer as before.
    let even = origin && even_pacing() && limit >= clock_interval();
    if even {
        // Even pacing (`COGNAC_EVEN_PACING=1`): a frame begins one interval after the last one
        // began, or at once if it is late, but never sooner. On the grid a late frame is
        // followed by one begun at once to catch up (presents 14 ms apart after 45 ms ones at a
        // 33 ms cap), which frame generation shows as a judder.
        let begun = *LAST_BEGIN.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        wait = begun.map_or(Duration::ZERO, |b| (b + clock_interval()).saturating_duration_since(now));
    } else if limit >= wait
        && tick > last(kind).load(Ordering::Relaxed) + 1
    {
        tick -= 1;
        wait = Duration::ZERO;
    }
    crate::framewaits::slept(wait.min(limit).as_micros() as u64);
    if origin {
        crate::framechain::capped(wait.min(limit).as_micros() as u64);
    }
    let hr = if wait > limit {
        std::thread::sleep(limit);
        TIMEOUT
    } else {
        std::thread::sleep(wait);
        last(kind).fetch_max(tick, Ordering::Relaxed);
        if even {
            // The begin kept on the even schedule when on time (the sleep's few hundred
            // microseconds over do not add up), moved to now when late.
            let now = Instant::now();
            let mut begun = LAST_BEGIN.lock().unwrap_or_else(|e| e.into_inner());
            let target = begun.map_or(now, |b| b + clock_interval());
            *begun = Some(if now.saturating_duration_since(target) < Duration::from_millis(2) { target } else { now });
        }
        S_OK
    };
    #[cfg(feature = "diagnostics")]
    {
        use crate::copystat::{C, add};
        add(C::PaceWaits, 1);
        add(C::PaceUs, wait.min(limit).as_micros() as u64);
    }
    // A frame begun on a time-out takes no tick: its flip still does.
    if origin && (hr == S_OK || flags & TOKEN_ON_TIMEOUT != 0) {
        // Tokens count frames (consecutive), not ticks.
        let frame = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
        // The title's frame as it begins one: the origin event's new token.
        larp_tracy::frame_mark_named!("title frame (origin event)");
        crate::host::tick();
        crate::stall::start();
        crate::reflex::submit_begin();
        if !token.is_null() {
            // SAFETY: checked non-null; the title passes its token.
            unsafe { token.write(frame) };
        }
    }
    #[cfg(feature = "diagnostics")]
    tracing::trace!(
        kind,
        timeout_ms,
        flags,
        hr,
        tick,
        wait_us = wait.as_micros() as u64,
        frame = current(),
        "frame wait: returned"
    );
    hr
}

/// Device method: no statistics are kept, so none are returned.
pub(crate) extern "system" fn statistics(
    _: This,
    _token: u64,
    _kinds: u32,
    count: *mut u32,
    _out: *mut u8,
) -> HRESULT {
    if !count.is_null() {
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
    }
    S_OK
}

// The existing meter supplies one sample per second of real title frames.
static QUALITY: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn quality_step() -> u8 {
    let level = QUALITY.load(Ordering::Relaxed);
    if cinematic() { level.min(3) } else { level }
}

// Do not mistake a fast loading screen for headroom for the neural pass.
static WORLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn rendered_world() -> bool {
    WORLD.load(Ordering::Relaxed)
}

static CINEMATIC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Set by the input layer from the title's existing camera state.
pub fn set_cinematic(active: bool) {
    let was_active = CINEMATIC.swap(active, Ordering::Relaxed);
    if active && !was_active && crate::cardmem::governed_profile() {
        // Existing heap maker, pressure checks and spare limits.
        crate::heaps::warm_upload();
    }
}

pub fn cinematic() -> bool {
    CINEMATIC.load(Ordering::Relaxed)
}

/// Fast samples in a row (seconds) before a step is given back, and the most
/// that wait grows to while giving back keeps turning out too early.
const EASY: u8 = 7;
const EASY_MOST: u8 = 28;
/// A step taken again within this many samples of giving it back was given
/// back too early.
const TOO_EARLY: u8 = 20;

/// The longest second's mean that is a scene and not a load. (At 100, as it
/// was, the heaviest scenes, 104 to 108 ms a frame, counted as loads and
/// were never made lighter.)
const SCENE_MOST: f64 = 170.0;

/// The step a pace asks for, in ms a frame against a budget of 55: up to 59
/// nothing is taken, to 70 a little, to 85 a lot, past that all there is.
fn asked_step(ms: f64) -> u8 {
    match ms {
        ms if ms > 85.0 => 4,
        ms if ms > 70.0 => 3,
        ms if ms > 59.0 => 2,
        _ => 0,
    }
}

/// `COGNAC_FIXED_QUALITY=1`: no step is taken, for a comparison of two runs
/// that must draw the same (bin\Compare-RT-NR.ps1).
fn fixed_quality() -> bool {
    static FIXED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FIXED.get_or_init(|| std::env::var("COGNAC_FIXED_QUALITY").is_ok_and(|v| v.trim() == "1"))
}

/// Under what pace a step may be given back: the last one, which is for
/// the slowest scenes alone, as soon as the scene is not one of them, the
/// others under 50 ms.
fn eased(level: u8) -> f64 {
    if level >= 4 { 70.0 } else { 50.0 }
}

/// What a second's pace is measured against.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Budget {
    /// 55 ms a frame, the Series X Performance profile's.
    #[default]
    Performance,
    /// 40 ms, the ray-traced profile's: 25 frames a second, which its cap
    /// holds from above.
    RayTraced,
}

impl Budget {
    fn asked_step(self, ms: f64) -> u8 {
        match self {
            Budget::Performance => asked_step(ms),
            Budget::RayTraced => match ms {
                ms if ms > 60.0 => 4,
                ms if ms > 52.0 => 3,
                ms if ms > 46.0 => 2,
                ms if ms > 42.5 => 1,
                _ => 0,
            },
        }
    }

    /// With the cap at 25 a scene with room to spare takes 40.0 ms and never
    /// less, so a step is given back while the cap is what holds the pace.
    fn eased(self, level: u8) -> f64 {
        match self {
            Budget::Performance => eased(level),
            Budget::RayTraced if level >= 4 => 50.0,
            Budget::RayTraced => 40.8,
        }
    }

    /// A pace that takes the first step after one second, and one that takes
    /// the later ones so.
    fn at_once(self) -> [f64; 2] {
        match self {
            Budget::Performance => [65.0, 70.0],
            Budget::RayTraced => [48.0, 52.0],
        }
    }
}

/// The wait before a step is given back doubles each time the step had to be
/// taken again at once: detail that goes and comes every ten seconds is seen,
/// detail that stays away is not. It is back to [`EASY`] when a step given
/// back has held.
#[derive(Default)]
pub(crate) struct Quality {
    mean: f64,
    level: u8,
    since: i8,
    /// Added to [`EASY`].
    patience: u8,
    /// Samples since a step was given back, while that is being judged.
    given_back: Option<u8>,
    budget: Budget,
}

impl Quality {
    pub(crate) fn update(&mut self, ms: f64, draws: f64) {
        let cut = cinematic();
        if crate::cardmem::ray_traced_profile() {
            self.budget = Budget::RayTraced;
        }
        WORLD.store(draws >= 1000.0 && !cut && (5.0..=100.0).contains(&ms), Ordering::Relaxed);
        self.sample(ms, draws, cut);
        let fixed = fixed_quality() || crate::cardmem::optimized_profile();
        QUALITY.store(if fixed { 0 } else { self.level }, Ordering::Relaxed);
    }

    #[cfg(test)]
    fn step(&mut self, ms: f64, draws: f64) {
        self.sample(ms, draws, false);
    }

    fn sample(&mut self, ms: f64, draws: f64, cinematic: bool) {
        // Apply the close-up ceiling even during blank frames at a cut.
        let most = if cinematic { 3 } else { 4 };
        self.level = self.level.min(most);
        let min_draws = if cinematic { 500.0 } else { 1000.0 };
        if draws < min_draws || !(5.0..=SCENE_MOST).contains(&ms) {
            self.mean = 0.0;
            self.since = 0;
            return;
        }
        self.mean = if self.mean == 0.0 { ms } else { self.mean * 0.65 + ms * 0.35 };
        let asked = self.budget.asked_step(self.mean).min(most);
        self.since = if asked > self.level {
            self.since.max(0) + 1
        } else if self.mean < self.budget.eased(self.level) && self.level > 0 {
            self.since.min(0) - 1
        } else {
            0
        };
        if let Some(n) = &mut self.given_back {
            *n += 1;
            if *n > TOO_EARLY {
                self.given_back = None;
                self.patience = 0;
            }
        }
        // At most one step per sample. Keep the two-sample guard for
        // the second step before reacting to sustained heavy scenes.
        let [first, later] = self.budget.at_once();
        let early = (self.level == 0 && (cinematic || self.mean > first))
            || (self.level >= 2 && self.mean > later);
        let easy = EASY + self.patience;
        if self.since >= 2 || (early && self.since > 0) {
            self.level += 1;
            self.since = 0;
            if self.given_back.take().is_some() {
                self.patience = (easy * 2).min(EASY_MOST) - EASY;
            }
        } else if self.since <= -(easy as i8) {
            self.level -= 1;
            self.since = 0;
            self.given_back = Some(0);
        }
    }
}

#[test]
fn quality_cinematic_reacts_only_to_rendered_scenes() {
    let mut q = Quality::default();
    q.sample(62.0, 700.0, false);
    q.sample(62.0, 250.0, true);
    q.sample(180.0, 1800.0, true);
    assert_eq!(q.level, 0);
    q.sample(63.0, 700.0, true);
    assert_eq!(q.level, 1);
    q.sample(63.0, 700.0, true);
    assert_eq!(q.level, 1);
    q.sample(63.0, 700.0, true);
    assert_eq!(q.level, 2);
    q.sample(180.0, 1800.0, false);
    for _ in 0..12 { q.step(54.0, 3200.0); }
    assert_eq!(q.level, 2);
    for _ in 0..20 { q.step(32.0, 3200.0); }
    assert_eq!(q.level, 0);
}

/// Under 50 ms detail comes back, from 50 to 59 nothing changes, past that
/// each band has its step and no more than it.
#[test]
fn quality_follows_the_budget_bands() {
    let settled = |ms: f64| {
        let mut q = Quality::default();
        for _ in 0..30 { q.step(ms, 3200.0); }
        q.level
    };
    assert_eq!([45.0, 53.5, 58.9, 60.5, 69.0, 72.0, 84.0, 87.0, 130.0].map(settled), [0, 0, 0, 2, 2, 3, 3, 4, 4]);
    // A band's step holds in the band under it, down to 50 ms.
    let mut q = Quality::default();
    for _ in 0..4 { q.step(75.0, 3200.0); }
    assert_eq!(q.level, 3);
    for _ in 0..60 { q.step(54.0, 3200.0); }
    assert_eq!(q.level, 3);
    // The last step is for the slowest scenes alone.
    for _ in 0..4 { q.step(110.0, 3200.0); }
    assert_eq!(q.level, 4);
    for _ in 0..60 { q.step(64.0, 3200.0); }
    assert_eq!(q.level, 3);
}

/// Held to 25 frames a second the pace never falls under 40 ms: that is the
/// room a step is given back in, and 41 to 42 ms are left alone.
#[test]
fn quality_of_the_ray_traced_profile_follows_forty_ms() {
    let new = || Quality { budget: Budget::RayTraced, ..Default::default() };
    let settled = |ms: f64| {
        let mut q = new();
        for _ in 0..30 { q.step(ms, 3200.0); }
        q.level
    };
    assert_eq!([33.0, 40.0, 42.0, 44.0, 48.0, 55.0, 64.0].map(settled), [0, 0, 0, 1, 2, 3, 4]);
    let mut q = new();
    for _ in 0..4 { q.step(50.0, 3200.0); }
    assert_eq!(q.level, 2);
    for _ in 0..60 { q.step(41.6, 3200.0); }
    assert_eq!(q.level, 2);
    for _ in 0..40 { q.step(40.02, 3200.0); }
    assert_eq!(q.level, 0);
}

#[test]
fn quality_keeps_the_last_step_out_of_cut_scenes() {
    let mut q = Quality::default();
    for _ in 0..10 { q.sample(110.0, 5000.0, true); }
    assert_eq!(q.level, 3);
    for _ in 0..3 { q.sample(110.0, 5000.0, false); }
    assert_eq!(q.level, 4);
    q.sample(240.0, 0.0, true);
    assert_eq!(q.level, 3);
    q.sample(110.0, 5000.0, true);
    assert_eq!(q.level, 3);
}

/// A scene far over the budget is lighter within two seconds, and gets its
/// detail back over more than twenty.
#[test]
fn quality_is_taken_faster_than_it_is_given_back() {
    let mut q = Quality::default();
    for expected in [1, 1, 2, 3, 4] {
        q.step(95.0, 5000.0);
        assert_eq!(q.level, expected);
    }
    let mut given = 0;
    while q.level > 0 { q.step(40.0, 3000.0); given += 1; }
    assert!(given >= 24, "{given}");
}

#[test]
fn quality_native_holds_at_target_and_responds_to_heavy_world() {
    let mut q = Quality::default();
    for _ in 0..15 { q.step(53.5, 3200.0); }
    assert_eq!(q.level, 0);
    q.step(250.0, 3200.0);
    q.step(66.0, 3200.0);
    assert_eq!(q.level, 1);
    q.step(250.0, 3200.0);
    for _ in 0..6 { q.step(47.0, 3200.0); }
    assert_eq!(q.level, 1);
    q.step(47.0, 3200.0);
    assert_eq!(q.level, 0);
}

/// A scene that runs fast only without the detail: each time the detail
/// comes back it is slow again. The detail comes back ever more seldom, and
/// as soon as before once the scene is over.
#[test]
fn quality_does_not_swing_with_its_own_steps() {
    let mut q = Quality::default();
    let mut swings = Vec::new();
    let mut last = 0;
    for second in 0..240 {
        q.step(if q.level >= 1 { 46.0 } else { 64.0 }, 3200.0);
        if q.level < last {
            swings.push(second);
        }
        last = q.level;
    }
    let apart: Vec<i32> = swings.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(apart.windows(2).all(|w| w[1] >= w[0]), "{apart:?}");
    assert!(*apart.last().unwrap() >= i32::from(EASY_MOST), "{apart:?}");
    assert!(swings.len() <= 9, "{swings:?}");
    for _ in 0..90 { q.step(32.0, 3200.0); }
    assert_eq!((q.level, q.patience), (0, 0));
}

#[test]
fn quality_ignores_loads_and_returns_slowly() {
    let mut q = Quality::default();
    for _ in 0..20 { q.step(60.0, 200.0); }
    assert_eq!(q.level, 0);
    for _ in 0..12 { q.step(105.0, 3400.0); }
    assert_eq!(q.level, 4);
    q.step(200.0, 3400.0);
    for _ in 0..20 { q.step(72.0, 3400.0); }
    assert_eq!(q.level, 4);
    for _ in 0..60 { q.step(32.0, 3400.0); }
    assert_eq!(q.level, 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cap_paces_in_place_of_a_stale_interval() {
        let sixtieth = SIXTIETH;
        assert_eq!(paced(sixtieth, 30), Duration::from_nanos(33_333_333));
        assert_eq!(paced(sixtieth, 25), Duration::from_millis(40));
        assert_eq!(paced(sixtieth, 40), Duration::from_millis(25));
        // No cap seen: the title's own.
        assert_eq!(paced(sixtieth, 0), sixtieth);
        // 120 and 240 need a faster clock than the 60 Hz the title asks for.
        assert_eq!(paced(sixtieth, 120), Duration::from_nanos(8_333_333));
        // A 30 Hz sequence under a cap above 60 is kept.
        let thirtieth = Duration::from_micros(33_333);
        assert_eq!(paced(thirtieth, 240), thirtieth);
    }

    #[test]
    fn the_clock_keeps_to_the_cap_and_to_the_title_without_one() {
        let interval = || clock().as_ref().map(|c| c.interval);
        // A cap seen before the clock is made by a wait.
        set_cap(40);
        next_tick(ORIGIN);
        assert_eq!(interval(), Some(Duration::from_millis(25)));
        // The title asking for another interval does not undo it.
        set_interval(std::ptr::null_mut(), std::ptr::null_mut(), 33_333, 0, 0);
        assert_eq!(interval(), Some(Duration::from_millis(25)));
        // The cap taken away: the title's last interval again.
        set_cap(0);
        assert_eq!(interval(), Some(Duration::from_micros(33_333)));
        *clock() = None;
    }
}
