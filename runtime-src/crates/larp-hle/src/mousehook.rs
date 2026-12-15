//! Direct 1:1 mouse camera (`COGNAC_MOUSE_CAMERA=direct`, default on when MnK is
//! active), for build 1.0.2.1 (RVAs from the preferred base `0x140000000`). Set
//! `COGNAC_MOUSE_CAMERA=stick` (or `0`/`off`) to restore emulated right-stick
//! camera control (`gameinput::mouse`).
//!
//! Ported from Darner (`crates/darner-hle/src/mousehook.rs`, GPL-3.0,
//! TrustNo1, git.gtahub.st/trustno1/Darner): the look hook and the radial
//! wheel check.
//!
//! Hooks `look_pull` (`0x140e4e3d0`), the one consumer that fills the
//! `LookInputBlock` `(dHeading, dPitch)` radian deltas for both of the
//! title's look cameras. When it returns, the raw mouse motion since the last
//! call, times the sensitivity and the title's own zoom scale (`[block +
//! 0x30]`, `[block + 0x34]`), is added to the deltas `[block + 0x00]`
//! (heading) and `[block + 0x04]` (pitch): no stick, no dead zone, no
//! smoothing, no acceleration. The motion is gathered as the mouse reports it
//! (`gameinput::mouse::reports`), not once a pass of the title's window
//! messages. While the weapon / radio wheel is open, or
//! the title has not asked for the camera lately (menus, the map), the mouse
//! goes to the right stick as before. Nothing is hooked unless the hook's
//! prologue matches that build's bytes.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

use larp_loader::callhook::{self, Regs};

use crate::modules::gameinput::mouse;

const PREFERRED: usize = 0x1_4000_0000;
const LOOK_PULL: usize = 0x00e4_e3d0;
const LOOK_PULL_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53];

const ENGINE_TIME_MS: usize = 0x0abb_ef40;
const UI_FRONTEND_ACTIVE: usize = 0x0984_8c01;
const USER_PAUSE: usize = 0x0abb_e2e0;
const MENU_PAUSE: usize = 0x0abb_e2e1;
const SYS_PAUSE: usize = 0x0744_6278;
const LOCAL_PLAYER: usize = 0x0ab5_6e38;
const UI_HUD_MGR: usize = 0x0999_abd8;
const HUD_STD_STATE_VFN: usize = 0x04df_8430;

const HUD_QUICK_SELECT: u32 = 0x2c79_0e9c; // joaat("hud_quick_select"): weapon / equipment / radio wheel
const HUD_PAUSE_MENU: u32 = 0x01c4_6ad2; // joaat("pause_menu")
const HUD_SHOP_MENU: u32 = 0x4ce0_2008; // joaat("shop_menu")

/// Radians per mouse count at `sensitivity = 1.0` (Darner's default).
const DEFAULT_CAMERA_SENS: f32 = 0.0015;
/// The camera counts as live while the title asked for it this recently,
/// or began fewer than [`GAP_FRAMES`] frames since ([`not_asked`]).
const LIVE_US: u64 = 100_000;
/// Frames the title begins without asking for the camera before it counts
/// as not asked for (menus, the map and loading screens go on beginning
/// frames; the world asks once a tick, so one long frame of the world, a
/// page-fault storm's 100 ms and more, begins one or two between asks).
const GAP_FRAMES: u64 = 3;
/// Not asked for this long counts as not asked for, whatever the frames.
const STALE_US: u64 = 1_000_000;
/// A second look camera that asks within this time gets the same motion.
const BLEND_US: u64 = 1_500;
/// So does one that asks within this time while the title's clock stands
/// where it stood: still the same tick ([`same_tick`]).
const TICK_US: u64 = 50_000;
/// Counts in one ask from which the hand turns the view fast enough for the
/// asks before and after to find some too ([`Evenness`]): slower motion leaves
/// an ask without any by itself.
const TURNS: u32 = 8;
/// Asks further apart than this are no motion going on: a menu, a loading
/// screen.
const BREAK_US: u64 = 250_000;
/// Degrees a second from which the log calls a turn fast; it ends below half.
const FAST: f32 = 120.0;
/// The time the speed of a turn is evened out over (µs), so that motion which
/// comes in steps makes no fast turn of a slow one.
const FAST_OVER_US: f32 = 50_000.0;
/// The least time between two marks of a fast turn in the log.
const MARK_US: u64 = 5_000_000;
/// How often the log says how evenly the motion came ([`log_motion`]).
const MINUTE_US: u64 = 60_000_000;
/// Maximum age of the cached radial-wheel hint before falling back to a live HUD check.
const RADIAL_HINT_MAX_AGE_US: u64 = 50_000;

/// The image, once the look hook is in (0: not hooked).
static BASE: AtomicUsize = AtomicUsize::new(0);
static AFTER: AtomicUsize = AtomicUsize::new(0);
/// Cached radial-wheel flag refreshed on the 8 ms poll so `look_returned` avoids
/// walking the HUD table on the camera thread.
static RADIAL_WHEEL_CACHED: AtomicBool = AtomicBool::new(false);
static RADIAL_WHEEL_CACHED_US: AtomicU64 = AtomicU64::new(0);
/// Mouse counts not yet given to the camera.
static CAM: Counts = Counts::new();
/// When the title last asked for the camera (µs since [`START`]; 0: never).
static LAST_LOOK_US: AtomicU64 = AtomicU64::new(0);
/// Frames the title had begun ([`larp_gpu::frame::current`]) at that ask.
static LAST_LOOK_FRAME: AtomicU64 = AtomicU64::new(0);
/// When those were reported, for the log.
static REPORTED: Reported = Reported::new();
/// What the look cameras' asks leave behind.
static LOOK: Mutex<Look> = Mutex::new(Look::NEW);
/// A fast turn that began and is not in the log yet: the frame, and in the low
/// 16 bits the degrees a second (0: none).
static FAST_TURN: AtomicU64 = AtomicU64::new(0);
/// When [`log_motion`] last told of a minute (µs since [`START`]).
static TOLD_US: AtomicU64 = AtomicU64::new(0);
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Two signed sums in one word: a report that comes while the camera takes
/// them goes to one ask whole, not its `dx` to this one and its `dy` to the
/// next. (After VODKA v0.7.4's `AtomicPair`, skuza-oss/vodka,
/// GPL-3.0-or-later, crates/larp-hle/src/mouselook.rs.)
struct Counts(AtomicU64);

impl Counts {
    const fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    const fn join(dx: i32, dy: i32) -> u64 {
        dx as u32 as u64 | (dy as u32 as u64) << 32
    }

    const fn split(both: u64) -> (i32, i32) {
        (both as u32 as i32, (both >> 32) as u32 as i32)
    }

    fn add(&self, dx: i32, dy: i32) {
        let mut was = self.0.load(Ordering::Relaxed);
        loop {
            let (x, y) = Self::split(was);
            let sum = Self::join(x.wrapping_add(dx), y.wrapping_add(dy));
            match self.0.compare_exchange_weak(was, sum, Ordering::AcqRel, Ordering::Relaxed) {
                Ok(_) => return,
                Err(now) => was = now,
            }
        }
    }

    fn take(&self) -> (i32, i32) {
        Self::split(self.0.swap(0, Ordering::AcqRel))
    }

    fn clear(&self) {
        self.0.store(0, Ordering::Release);
    }
}

/// Whether two asks `apart` (µs) are of one tick: at once, or later while the
/// title's `clock` stands where it stood at the other one (`then`).
/// The clock's part after VODKA v0.7.4's `share_latched` (mouselook.rs).
fn same_tick(apart: u64, clock: u32, then: u32) -> bool {
    apart < BLEND_US || (clock != 0 && clock == then && apart < TICK_US)
}

/// A hand-out of motion to a look camera. Two of them ask in one tick while
/// the title blends from one to the other, and both must turn by the same
/// motion, or the blend turns by less than the hand.
struct HandOut {
    /// When (µs since [`START`]), and the title's clock then (ms; 0: not read).
    at: u64,
    clock: u32,
    motion: (i32, i32),
    /// The cameras that have it, the one it was taken for first (0: none).
    cameras: [usize; 4],
}

impl HandOut {
    const NONE: Self = Self { at: 0, clock: 0, motion: (0, 0), cameras: [0; 4] };

    /// The motion again for `camera`, if it is another one's and the ask at
    /// `now` is of the same tick ([`same_tick`]). (The mouse's reports come at
    /// any moment now, also between the two asks: before, they came with the
    /// window's messages, seldom there.) Once a camera: one that has it and asks
    /// again gets what came since, so that nothing turns it twice.
    fn share(&mut self, camera: usize, now: u64, clock: u32) -> Option<(i32, i32)> {
        let same_tick = same_tick(now.saturating_sub(self.at), clock, self.clock);
        if self.cameras[0] == 0 || !same_tick || self.cameras.contains(&camera) {
            return None;
        }
        *self.cameras.iter_mut().find(|c| **c == 0)? = camera;
        Some(self.motion)
    }

    /// What `camera` turns by at its ask: the motion of the tick's hand-out
    /// again ([`HandOut::share`]), else all that is `gathered` since the last
    /// one, which is `dropped` after a menu or the map ([`motion_dropped`]).
    fn ask(&mut self, gathered: &Counts, camera: usize, now: u64, clock: u32, dropped: bool) -> (i32, i32) {
        if let Some(motion) = self.share(camera, now, clock) {
            return motion;
        }
        let taken = gathered.take();
        let motion = if dropped { (0, 0) } else { taken };
        *self = Self { at: now, clock, motion, cameras: [camera, 0, 0, 0] };
        motion
    }
}

/// When motion was reported: the longest time between two reports since the
/// camera last took it. Two relaxed atomics a report.
struct Reported {
    /// The last one (µs since [`START`]).
    last: AtomicU64,
    longest: AtomicU64,
}

impl Reported {
    const fn new() -> Self {
        Self { last: AtomicU64::new(0), longest: AtomicU64::new(0) }
    }

    fn at(&self, now: u64) {
        let apart = now.saturating_sub(self.last.swap(now, Ordering::Relaxed));
        self.longest.fetch_max(apart, Ordering::Relaxed);
    }

    fn take_longest(&self) -> u64 {
        self.longest.swap(0, Ordering::Relaxed)
    }
}

/// How evenly the mouse's motion comes to the look cameras, for the log. While
/// the hand turns the view every ask finds motion, so one that finds none
/// between two that do is a step in the picture: the reports came late, or the
/// hand stood still for just that moment. Nothing here tells the two apart; a
/// few a minute are the hand's, one in every few asks is the reports'.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Evenness {
    /// Asks that found [`TURNS`] counts or more.
    turns: u32,
    /// Asks without motion, each alone between two of those.
    empty: u32,
    /// The longest time between two reports while the view turned (µs).
    gap: u64,
    before: Before,
}

/// What the ask before found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Before {
    /// A turn.
    Turn,
    /// Nothing, after a turn.
    Empty,
    Other,
}

impl Evenness {
    const NEW: Self = Self { turns: 0, empty: 0, gap: 0, before: Before::Other };

    /// An ask that found `motion`, `apart` after the one before, with `gap` the
    /// longest time between two reports since then.
    fn ask(&mut self, (dx, dy): (i32, i32), apart: u64, gap: u64) {
        let before = if apart > BREAK_US { Before::Other } else { self.before };
        let counts = dx.unsigned_abs().saturating_add(dy.unsigned_abs());
        self.before = match before {
            _ if counts >= TURNS => Before::Turn,
            Before::Turn if counts == 0 => Before::Empty,
            _ => Before::Other,
        };
        if self.before == Before::Turn {
            self.turns += 1;
            self.empty += u32::from(before == Before::Empty);
            if before != Before::Other {
                self.gap = self.gap.max(gap);
            }
        }
    }

    /// The numbers so far, which start again.
    fn take(&mut self) -> Self {
        std::mem::replace(self, Self { before: self.before, ..Self::NEW })
    }

    /// The log's line for a minute with these numbers, if the mouse turned the
    /// view in it.
    fn line(&self) -> Option<String> {
        let Self { turns, empty, gap, .. } = *self;
        (turns != 0).then(|| {
            format!(
                "mouse camera: the view turned in {turns} looks over the last minute, {empty} between two of them \
                 found no motion; longest time between two reports while it turned {:.1} ms",
                gap as f32 / 1000.0
            )
        })
    }
}

/// How fast the player turns the view, for the mark in the log where a fast
/// turn begins: what a hitch is looked for after.
struct Turning {
    /// The last ask (µs since [`START`]; 0: none), and the title's clock then.
    at: u64,
    clock: u32,
    /// Degrees a second, evened out over [`FAST_OVER_US`].
    speed: f32,
    fast: bool,
    /// When a turn was last marked (0: never).
    marked: u64,
}

impl Turning {
    const NEW: Self = Self { at: 0, clock: 0, speed: 0.0, fast: false, marked: 0 };

    /// An ask at `now` that turns the view by `degrees`: the degrees a second
    /// of it, if a fast turn begins with it and is to be marked.
    fn ask(&mut self, now: u64, clock: u32, degrees: f32) -> Option<f32> {
        let first = self.at == 0;
        let apart = now.saturating_sub(self.at);
        // The second camera of a blend turns by the same.
        if !first && same_tick(apart, clock, self.clock) {
            return None;
        }
        (self.at, self.clock) = (now, clock);
        // There is nothing to take its time from.
        if first {
            return None;
        }
        let apart = apart as f32;
        let speed = degrees * 1e6 / apart;
        self.speed += (speed - self.speed) * apart / (apart + FAST_OVER_US);
        let was_fast = self.fast;
        self.fast = self.speed >= if was_fast { FAST / 2.0 } else { FAST };
        let begins = self.fast && !was_fast;
        if !begins || (self.marked != 0 && now.saturating_sub(self.marked) < MARK_US) {
            return None;
        }
        self.marked = now;
        Some(speed)
    }
}

/// A fast turn that begins in `frame` with `speed` degrees a second, in one
/// word ([`FAST_TURN`]).
fn mark(frame: u64, speed: f32) -> u64 {
    frame << 16 | u64::from(speed as u16)
}

/// The log's line for a [`mark`] (0: none). A tool finds a turn's frames by it:
/// by the frame, not by the line's time, which is later.
fn mark_line(mark: u64) -> Option<String> {
    let (frame, speed) = (mark >> 16, mark & 0xffff);
    (mark != 0).then(|| format!("camera: fast turn begins, frame {frame}, {speed} degrees per second"))
}

/// What the look cameras' asks leave behind: for each other, and for the log.
struct Look {
    handed: HandOut,
    evenness: Evenness,
    turning: Turning,
}

impl Look {
    const NEW: Self = Self { handed: HandOut::NONE, evenness: Evenness::NEW, turning: Turning::NEW };

    /// [`HandOut::ask`], counted.
    fn ask(
        &mut self,
        gathered: &Counts,
        reported: &Reported,
        camera: usize,
        now: u64,
        clock: u32,
        dropped: bool,
    ) -> (i32, i32) {
        let before = self.handed.at;
        let motion = self.handed.ask(gathered, camera, now, clock, dropped);
        // Not for a second camera, which has the motion of the first.
        if self.handed.at != before {
            self.evenness.ask(motion, now.saturating_sub(before), reported.take_longest());
        }
        motion
    }
}

fn parse_direct_camera(value: Option<&str>) -> bool {
    match value.map(|v| v.trim().to_ascii_lowercase()) {
        None => true,
        Some(v) if v.is_empty() => true,
        Some(v) => !matches!(v.as_str(), "0" | "off" | "false" | "no" | "stick" | "emulated"),
    }
}

/// Direct 1:1 mouse camera is on by default when mouse and keyboard are active,
/// unless opted out via `COGNAC_MOUSE_CAMERA=stick|0|off|false|emulated`.
static WANTED: LazyLock<bool> = LazyLock::new(|| {
    mouse::mnk_enabled() && parse_direct_camera(std::env::var("COGNAC_MOUSE_CAMERA").ok().as_deref())
});
/// Radians per count at `sensitivity = 1.0` (`COGNAC_MOUSE_CAMERA_SENS`).
static CAMERA_SENS: LazyLock<f32> = LazyLock::new(|| {
    std::env::var("COGNAC_MOUSE_CAMERA_SENS")
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite() && (0.00005..=0.05).contains(v))
        .unwrap_or(DEFAULT_CAMERA_SENS)
});

thread_local! {
    /// Calls of `look_pull` under way on this thread: `(real_ret, block)`.
    static LOOK_CALLS: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

fn now_us() -> u64 {
    START.elapsed().as_micros() as u64 + 1
}

fn ptr_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

/// The mapped image's size, from its headers.
fn image_size(base: usize) -> usize {
    // SAFETY: a mapped image keeps its headers: `e_lfanew` at 0x3c, and the
    // 64-bit optional header's `SizeOfImage` at NT headers + 0x50.
    unsafe {
        let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        ((nt + 0x50) as *const u32).read_unaligned() as usize
    }
}

fn bytes(base: usize, rva: usize, n: usize) -> Vec<u8> {
    if rva.saturating_add(n) > image_size(base) {
        return Vec::new();
    }
    // SAFETY: inside the mapped image, whose headers gave its size.
    unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) }.to_vec()
}

/// Whether the direct 1:1 mouse camera hook is installed (`COGNAC_MOUSE_CAMERA=direct`).
pub fn active() -> bool {
    BASE.load(Ordering::Acquire) != 0
}

/// Refreshes the cached radial-wheel state from the 8 ms input poll thread.
pub fn refresh_radial_wheel_cache() -> bool {
    let open = is_radial_wheel_active();
    RADIAL_WHEEL_CACHED.store(open, Ordering::Relaxed);
    RADIAL_WHEEL_CACHED_US.store(now_us(), Ordering::Release);
    open
}

fn cached_radial_wheel_active() -> bool {
    let last = RADIAL_WHEEL_CACHED_US.load(Ordering::Acquire);
    if last != 0 && now_us().saturating_sub(last) <= RADIAL_HINT_MAX_AGE_US {
        RADIAL_WHEEL_CACHED.load(Ordering::Relaxed)
    } else {
        is_radial_wheel_active()
    }
}

/// Raw mouse motion (counts), from `WM_INPUT` while the mouse is captured.
pub fn add_motion(dx: i32, dy: i32) {
    if (dx == 0 && dy == 0) || BASE.load(Ordering::Relaxed) == 0 {
        return;
    }
    CAM.add(dx, dy);
    REPORTED.at(now_us());
}

/// Drops motion not yet given to the camera (the mouse was let go).
pub fn clear_motion() {
    CAM.clear();
}

/// Whether the title has stopped asking for the camera, `elapsed_us` and
/// `frames` begun since its last ask: [`LIVE_US`] or more with
/// [`GAP_FRAMES`] or more frames begun (a menu, the map), or [`STALE_US`] or
/// more. A long frame of the world alone is not that: its time once counted
/// as a menu's, so a page-fault storm's 100 ms frame dropped the mouse's
/// motion and sent the next to the right stick.
fn not_asked(elapsed_us: u64, frames: u64) -> bool {
    elapsed_us >= STALE_US || (elapsed_us >= LIVE_US && frames >= GAP_FRAMES)
}

/// The title asks for the camera now ([`LAST_LOOK_US`], [`LAST_LOOK_FRAME`]).
fn asked(now: u64) {
    LAST_LOOK_FRAME.store(larp_gpu::frame::current(), Ordering::Relaxed);
    LAST_LOOK_US.store(now, Ordering::Relaxed);
}

/// Whether the mouse turns the camera directly now: the hook is in, the
/// title asked for the camera lately ([`not_asked`]), and no weapon / radio
/// wheel is open. Otherwise the mouse goes to the right stick.
pub fn camera_live() -> bool {
    if BASE.load(Ordering::Relaxed) == 0 || mouse::right_stick_mouse_active() {
        return false;
    }
    let last = LAST_LOOK_US.load(Ordering::Relaxed);
    let frames = larp_gpu::frame::current().saturating_sub(LAST_LOOK_FRAME.load(Ordering::Relaxed));
    last != 0 && !not_asked(now_us().saturating_sub(last), frames) && !cached_radial_wheel_active()
}

/// The motion since the last hand-out; repeated for the second camera that
/// asks in the same tick ([`HandOut::share`]; `clock` is the title's, in ms).
/// Motion gathered while the camera was not asked for (menus, the map:
/// [`not_asked`]) is dropped, so the view does not jump afterwards.
fn take_motion(block: usize, clock: u32) -> (i32, i32) {
    take_motion_at(block, now_us(), larp_gpu::frame::current(), clock)
}

/// Whether the motion gathered since the ask at `last_us` (0: none yet),
/// with `last_frame` frames begun then, is dropped at an ask at `now` with
/// `frame` frames begun: [`not_asked`] between the two.
fn motion_dropped(last_us: u64, last_frame: u64, now: u64, frame: u64) -> bool {
    last_us == 0 || not_asked(now.saturating_sub(last_us), frame.saturating_sub(last_frame))
}

/// [`take_motion`] at `now` (µs since [`START`]) with `frame` frames begun.
fn take_motion_at(block: usize, now: u64, frame: u64, clock: u32) -> (i32, i32) {
    let last = LAST_LOOK_US.swap(now, Ordering::Relaxed);
    let last_frame = LAST_LOOK_FRAME.swap(frame, Ordering::Relaxed);
    let dropped = motion_dropped(last, last_frame, now, frame);
    look().ask(&CAM, &REPORTED, block, now, clock, dropped)
}

fn look() -> std::sync::MutexGuard<'static, Look> {
    LOOK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Writes what the asks left for the log: where a fast turn began, and once a
/// minute, if the mouse turned the view, how evenly its motion came. No thread
/// of the title's waits for the log: the 8 ms poll calls it, and now and then
/// the thread of the mouse's reports, for when the poll has no use for the mouse
/// (a controller turns the view).
pub fn log_motion() {
    if let Some(line) = mark_line(FAST_TURN.swap(0, Ordering::Relaxed)) {
        tracing::info!("{line}");
    }
    let now = now_us();
    if now.saturating_sub(TOLD_US.load(Ordering::Relaxed)) < MINUTE_US {
        return;
    }
    TOLD_US.store(now, Ordering::Relaxed);
    let minute = look().evenness.take();
    if let Some(line) = minute.line() {
        tracing::info!("{line}");
    }
}

unsafe extern "C" fn look_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved volatile registers and stack return slot.
    let regs = unsafe { &mut *regs };
    let block = regs.rcx;
    if !ptr_ok(block) {
        return;
    }
    LOOK_CALLS.with(|c| c.borrow_mut().push((regs.ret, block)));
    regs.ret = AFTER.load(Ordering::Relaxed) as u64;
}

unsafe extern "C" fn look_returned(_rax: u64, slot: *mut u64) {
    let Some((ret, block)) = LOOK_CALLS.with(|c| c.borrow_mut().pop()) else {
        crate::hook_return_lost("the mouse look hook (mousehook)");
    };
    // SAFETY: `after_code`'s return-address slot on the stack.
    unsafe { *slot = ret };

    // SAFETY: the hook is in, so `BASE` is the known build's image and
    // `ENGINE_TIME_MS` lies inside its mapped `.data`.
    let now_ms = unsafe {
        ((BASE.load(Ordering::Relaxed) + ENGINE_TIME_MS) as *const u32).read_unaligned()
    };
    turn_by_the_mouse(block, now_ms);
    note_turn(block, now_ms);
}

/// Notes how far this ask turns the view, by the stick and by the mouse, for
/// the mark where a fast turn begins ([`Turning`]). What the title turns by
/// itself, behind a vehicle or in a scene, does not pass through `block`.
fn note_turn(block: u64, now_ms: u32) {
    // SAFETY: as in [`turn_by_the_mouse`].
    let (heading, pitch) = unsafe {
        let deltas = block as *const f32;
        (deltas.read_unaligned(), deltas.add(1).read_unaligned())
    };
    let degrees = heading.hypot(pitch).to_degrees();
    let degrees = if degrees.is_finite() { degrees } else { 0.0 };
    if let Some(speed) = look().turning.ask(now_us(), now_ms, degrees) {
        FAST_TURN.store(mark(larp_gpu::frame::current(), speed), Ordering::Relaxed);
    }
}

/// Adds the mouse's motion since the last ask to the turn in the look camera's
/// `block`.
fn turn_by_the_mouse(block: u64, now_ms: u32) {
    if !mouse::mouse_captured() {
        clear_motion();
        asked(now_us());
        return;
    }
    if cached_radial_wheel_active() || mouse::right_stick_mouse_active() {
        clear_motion();
        // Keep `LAST_LOOK_US` fresh while the title is actively calling `look_pull`
        // so releasing Alt / drag / radial wheel hands back directly to `camera_live()`
        // without a 1-poll fallback into `smooth_mouse_stick`.
        asked(now_us());
        return;
    }
    let (dx, dy) = take_motion(block as usize, now_ms);
    if dx == 0 && dy == 0 {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        let sens = *CAMERA_SENS * mouse::camera_look_sensitivity();
        let invert_y = mouse::look_invert_y();
        // SAFETY: `block` is the live `LookInputBlock` whose callee just
        // filled `+0x00..+0x38`.
        unsafe {
            let zoom_x = (block as *const u8).add(0x30).cast::<f32>().read_unaligned();
            let zoom_y = (block as *const u8).add(0x34).cast::<f32>().read_unaligned();
            let sx = if zoom_x.is_finite() && (0.02..=2.0).contains(&zoom_x) { zoom_x } else { 1.0 };
            let sy = if zoom_y.is_finite() && (0.02..=2.0).contains(&zoom_y) { zoom_y } else { 1.0 };
            // Z up, right handed: the mouse right (+dx) turns clockwise
            // (-heading), the mouse up (-dy) raises the pitch.
            let dh = -(dx as f32) * sens * sx;
            let dp = if invert_y { dy as f32 } else { -(dy as f32) } * sens * sy;
            let heading_ptr = (block as *mut u8).cast::<f32>();
            let pitch_ptr = (block as *mut u8).add(0x04).cast::<f32>();
            let cur_h = heading_ptr.read_unaligned();
            let cur_p = pitch_ptr.read_unaligned();
            heading_ptr.write_unaligned(if cur_h.is_finite() { cur_h + dh } else { dh });
            pitch_ptr.write_unaligned(if cur_p.is_finite() { cur_p + dp } else { dp });
            // The block's "looked lately" fields, as a stick that moved.
            (block as *mut u8).add(0x8c).cast::<f32>().write_unaligned(1.0);
            (block as *mut u8).add(0x90).cast::<u32>().write_unaligned(now_ms);
            (block as *mut u8).add(0x94).write(1);
        }
    });
}

/// Whether the HUD component `hash` is shown, from the HUD manager's sorted
/// table (`count` entries at `entries`).
unsafe fn hud_comp_visible(base: usize, entries: u64, count: usize, hash: u32) -> bool {
    let (mut lo, mut hi) = (0usize, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let entry = entries + (mid * 16) as u64;
        // SAFETY: the caller checked `entries` points at a table of `count` entries.
        let entry_hash = unsafe { (entry as *const u32).read_unaligned() };
        match entry_hash.cmp(&hash) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => {
                // SAFETY: each pointer is checked before it is read through.
                unsafe {
                    let comp = ((entry + 8) as *const u64).read_unaligned();
                    if !ptr_ok(comp) {
                        return false;
                    }
                    let vtbl = (comp as *const u64).read_unaligned();
                    if !ptr_ok(vtbl)
                        || ((vtbl + 0x28) as *const u64).read_unaligned()
                            != (base + HUD_STD_STATE_VFN) as u64
                    {
                        return false;
                    }
                    if ((comp + 0x3a) as *const u8).read() != 2
                        || ((comp + 0x38) as *const u16).read_unaligned() != 0
                    {
                        return false;
                    }
                    let vis = ((comp + 0x34) as *const u32).read_unaligned();
                    return (vis & 2) != 0 || (vis & 1) == 0;
                }
            }
        }
    }
    false
}

/// The HUD table, when it is there: `(entries, count)`.
unsafe fn hud_table(base: usize) -> Option<(u64, usize)> {
    // SAFETY: `base + UI_HUD_MGR` lies in the known build's `.data`; the
    // manager is checked before it is read through.
    unsafe {
        let mgr = ((base + UI_HUD_MGR) as *const u64).read_unaligned();
        if !ptr_ok(mgr) {
            return None;
        }
        let entries = ((mgr + 0x20) as *const u64).read_unaligned();
        let count = ((mgr + 0x28) as *const u16).read_unaligned() as usize;
        ((1..=4096).contains(&count) && ptr_ok(entries)).then_some((entries, count))
    }
}

/// Whether the title shows its weapon / equipment / radio wheel
/// (`hud_quick_select`), and no pause or shop menu.
pub fn is_radial_wheel_active() -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return false;
    }
    // SAFETY: `BASE` is set only for the known build; the RVAs lie in its `.data`.
    unsafe {
        if *((base + UI_FRONTEND_ACTIVE) as *const u8) != 0
            || *((base + USER_PAUSE) as *const u8) != 0
            || *((base + MENU_PAUSE) as *const u8) != 0
            || *((base + SYS_PAUSE) as *const u8) != 0
            || ((base + LOCAL_PLAYER) as *const u64).read_unaligned() == 0
        {
            return false;
        }
        if let Some((entries, count)) = hud_table(base) {
            if hud_comp_visible(base, entries, count, HUD_PAUSE_MENU)
                || hud_comp_visible(base, entries, count, HUD_SHOP_MENU)
            {
                return false;
            }
            return hud_comp_visible(base, entries, count, HUD_QUICK_SELECT);
        }
    }
    false
}

/// Places the look hook when `COGNAC_MOUSE_CAMERA=direct` and the image is
/// build 1.0.2.1 (its hook's prologue matches).
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(base: usize) {
    if !*WANTED {
        return;
    }
    let found = bytes(base, LOOK_PULL, LOOK_PULL_PROLOGUE.len());
    if found != LOOK_PULL_PROLOGUE {
        tracing::warn!(
            ?found,
            "mouse camera: the title's look function differs (another build?): the mouse stays on the right stick"
        );
        return;
    }
    let stub = match callhook::after_stub(look_returned) {
        Ok(stub) => stub,
        Err(e) => {
            tracing::warn!(error = %e, "mouse camera: no direct camera (after_stub failed)");
            return;
        }
    };
    AFTER.store(stub, Ordering::Relaxed);
    BASE.store(base, Ordering::Release);
    // SAFETY: the caller's promise; `hook_entry` checks the 8-byte prologue again.
    match unsafe { callhook::hook_entry(base + LOOK_PULL, &LOOK_PULL_PROLOGUE, look_entered) } {
        Ok(()) => {
            tracing::info!(
                at = format_args!("{:#x}", PREFERRED + LOOK_PULL),
                radians_per_count = *CAMERA_SENS,
                "mouse camera: direct 1:1 camera hook installed (COGNAC_MOUSE_CAMERA=direct)"
            );
            // Only with this camera: the right stick's filter (`smooth_mouse_stick`)
            // turns by another amount when the same motion comes evenly.
            #[cfg(windows)]
            mouse::reports::start();
        }
        Err(e) => {
            BASE.store(0, Ordering::Release);
            tracing::warn!(error = %e, "mouse camera: hook not placed; the mouse stays on the right stick");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Counts, Evenness, HandOut, Look, Reported, Turning, parse_direct_camera};

    #[test]
    fn both_counts_keep_their_signs_in_one_word() {
        let counts = Counts::new();
        assert_eq!(counts.take(), (0, 0));
        counts.add(-12, 7);
        counts.add(-3, -20);
        counts.add(5, 1);
        assert_eq!(counts.take(), (-10, -12));
        assert_eq!(counts.take(), (0, 0));
        counts.add(i32::MIN, i32::MAX);
        assert_eq!(counts.take(), (i32::MIN, i32::MAX));
        counts.add(42, -99);
        counts.clear();
        assert_eq!(counts.take(), (0, 0));
    }

    /// The mouse's thread adds while the camera's takes: every count reaches
    /// the camera once, and a report's two counts reach it together.
    #[test]
    fn no_count_is_lost_doubled_or_split_between_the_mouse_and_the_camera() {
        use std::sync::atomic::{AtomicBool, Ordering};
        const REPORTS: i32 = 200_000;
        let counts = Counts::new();
        let done = AtomicBool::new(false);
        let mut taken = (0i64, 0i64);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..REPORTS {
                    counts.add(3, -5);
                }
                done.store(true, Ordering::Release);
            });
            loop {
                let last = done.load(Ordering::Acquire);
                let (dx, dy) = counts.take();
                // Whole reports only.
                assert_eq!((dx % 3, dy), (0, -5 * (dx / 3)));
                taken = (taken.0 + i64::from(dx), taken.1 + i64::from(dy));
                if last {
                    break;
                }
            }
        });
        assert_eq!(taken, (3 * i64::from(REPORTS), -5 * i64::from(REPORTS)));
    }

    /// Two look cameras in a blend, A and B, ask one after the other in every
    /// tick while the mouse reports all the time: both turn by all of it, and by
    /// the same in each tick.
    #[test]
    fn the_cameras_of_one_tick_turn_by_the_same_motion_and_by_all_of_it() {
        const A: usize = 0x1000;
        const B: usize = 0x2000;
        let gathered = Counts::new();
        let mut handed = HandOut::NONE;
        let (mut by_a, mut by_b) = (0, 0);
        for tick in 1..=100u64 {
            // 20 ticks a second; B asks 9 ms after A, with reports between.
            let (us, ms) = (tick * 50_000, tick as u32 * 50);
            gathered.add(40, 0);
            let a = handed.ask(&gathered, A, us, ms, false);
            gathered.add(9, 0);
            let b = handed.ask(&gathered, B, us + 9_000, ms, false);
            assert_eq!(a, b, "tick {tick}");
            by_a += a.0;
            by_b += b.0;
        }
        // All but what came after the last ask of A.
        assert_eq!((by_a, by_b), (100 * 49 - 9, 100 * 49 - 9));
    }

    /// Ten seconds of a hand that turns the view steadily, with 1000 reports a
    /// second of 4 counts, and a camera that asks 60 times a second. The
    /// reports arrive as they are made, or (`pumped`) at the passes of a message
    /// loop, 60 a second too, which come now before the ask and now after it.
    fn steady_turn(pumped: bool) -> (Evenness, i32) {
        let ask = |n: u64| n * 16_667;
        let pass = |n: u64| (ask(n) as f64 + 3_000.0 * (n as f64 / 1.5).sin()) as u64;
        let (gathered, reported, mut look) = (Counts::new(), Reported::new(), Look::NEW);
        let (mut made, mut passes, mut found) = (1_000, 1, 0);
        for n in 1..=600 {
            let now = ask(n);
            while made <= now {
                let mut arrives = made;
                if pumped {
                    while pass(passes) < made {
                        passes += 1;
                    }
                    arrives = pass(passes);
                }
                if arrives > now {
                    break;
                }
                gathered.add(4, 0);
                reported.at(arrives);
                made += 1_000;
            }
            found += look.ask(&gathered, &reported, 0x1000, now, (now / 1_000) as u32, false).0;
        }
        (look.evenness.take(), found)
    }

    #[test]
    fn the_minute_tells_late_reports_from_even_ones() {
        let (even, all) = steady_turn(false);
        assert_eq!((even.turns, even.empty, even.gap), (600, 0, 1_000));
        assert_eq!(all, 4 * 10_000);
        // The same motion by a message loop: the view turns as far, in steps.
        let (late, as_many) = steady_turn(true);
        assert!(late.empty > 30, "{late:?}");
        assert!((15_000..=23_000).contains(&late.gap), "{late:?}");
        assert!(all - as_many < 4 * 25, "{as_many} of {all}");
    }

    #[test]
    fn rests_and_slow_motion_are_no_late_reports() {
        const ASK: u64 = 16_667;
        let minute = |asks: &[(i32, u64, u64)]| {
            let mut evenness = Evenness::NEW;
            for &(dx, apart, gap) in asks {
                evenness.ask((dx, 0), apart, gap);
            }
            evenness.take()
        };
        // Turn, rest, turn: two asks and more without motion are the hand's, and
        // so is the time they took.
        let rest = minute(&[(40, ASK, 1_000), (0, ASK, 0), (0, ASK, 0), (-40, ASK, 34_000), (-40, ASK, 900)]);
        assert_eq!((rest.turns, rest.empty, rest.gap), (3, 0, 900));
        // One alone between two turns counts, with the time between its reports.
        let step = minute(&[(40, ASK, 1_000), (0, ASK, 0), (80, ASK, 17_000)]);
        assert_eq!((step.turns, step.empty, step.gap), (2, 1, 17_000));
        // A few counts an ask: there is nothing to find in some.
        let slow = minute(&[(3, ASK, 5_000), (0, ASK, 0), (3, ASK, 20_000), (0, ASK, 0), (40, ASK, 30_000)]);
        assert_eq!((slow.turns, slow.empty, slow.gap), (1, 0, 0));
        // The camera was not asked for between two of them (a menu).
        let menu = minute(&[(40, ASK, 1_000), (0, ASK, 0), (40, 900_000, 900_000)]);
        assert_eq!((menu.turns, menu.empty, menu.gap), (2, 0, 0));
        // Each minute starts with nothing, and goes on where the last stopped.
        let mut evenness = Evenness::NEW;
        evenness.ask((40, 0), ASK, 1_000);
        evenness.ask((0, 0), ASK, 0);
        assert_eq!(evenness.take().turns, 1);
        evenness.ask((40, 0), ASK, 17_000);
        assert_eq!((evenness.turns, evenness.empty), (1, 1));
    }

    /// The marks a camera's asks make: `(asks, µs between them, degrees each)`,
    /// one after the other, as `(ask, degrees a second)`.
    fn marks(parts: &[(u32, u64, f32)]) -> Vec<(u32, u32)> {
        let (mut turning, mut now, mut n, mut found) = (Turning::NEW, 1, 0, Vec::new());
        for &(asks, apart, degrees) in parts {
            for _ in 0..asks {
                now += apart;
                n += 1;
                if let Some(speed) = turning.ask(now, (now / 1_000) as u32, degrees) {
                    found.push((n, speed.round() as u32));
                }
            }
        }
        found
    }

    #[test]
    fn a_fast_turn_is_marked_where_it_begins() {
        const FRAME: u64 = 50_000; // 20 a second
        // A second of rest, half a second at 400 degrees a second, rest.
        let flick = [(20, FRAME, 0.0), (10, FRAME, 20.0), (20, FRAME, 0.0)];
        assert_eq!(marks(&flick), [(21, 400)]);
        // At 120 frames a second the few that go by before it is one are 25 ms.
        let flick = [(120, 8_333, 0.0), (60, 8_333, 3.333), (120, 8_333, 0.0)];
        assert_eq!(marks(&flick), [(123, 400)]);
        // One mark for a long turn, whatever a slow frame in it does, and though
        // it slows down to 80 for longer than marks are apart.
        let long = [(20, FRAME, 0.0), (40, FRAME, 10.0), (1, 300_000, 60.0), (120, FRAME, 4.0), (40, FRAME, 10.0)];
        assert_eq!(marks(&long), [(22, 200)]);
    }

    #[test]
    fn slow_turns_rests_and_menus_make_no_mark() {
        const FRAME: u64 = 16_667;
        assert_eq!(marks(&[(6_000, FRAME, 0.0)]), []);
        // 70 degrees a second, and the same in steps of two frames' motion.
        assert_eq!(marks(&[(600, FRAME, 1.167)]), []);
        let steps = [(1, FRAME, 2.333), (1, FRAME, 0.0)];
        let steps: Vec<_> = std::iter::repeat_n(steps, 300).flatten().collect();
        assert_eq!(marks(&steps), []);
        // The first ask after a menu: much at once, but over a long time.
        let menu = [(60, FRAME, 0.0), (1, 4_000_000, 90.0), (60, FRAME, 0.0)];
        assert_eq!(marks(&menu), []);
        // The very first one, over no known time.
        assert_eq!(marks(&[(1, 900_000, 900.0)]), []);
    }

    #[test]
    fn marks_are_five_seconds_apart() {
        const FRAME: u64 = 50_000;
        // A flick every second for 20 seconds.
        let second = [(4, FRAME, 20.0), (16, FRAME, 0.0)];
        let many: Vec<_> = std::iter::repeat_n(second, 20).flatten().collect();
        let found = marks(&many);
        // (The very first ask has no speed yet.)
        assert_eq!(found, [(2, 400), (121, 400), (221, 400), (321, 400)]);
    }

    /// The words a tool looks for in play.log.
    #[test]
    fn the_logs_lines_name_the_frame_and_the_numbers() {
        use super::{mark, mark_line};
        assert_eq!(
            mark_line(mark(123_456, 400.7)).unwrap(),
            "camera: fast turn begins, frame 123456, 400 degrees per second"
        );
        assert_eq!(mark_line(0), None);
        let minute = Evenness { turns: 536, empty: 63, gap: 18_630, ..Evenness::NEW };
        assert_eq!(
            minute.line().unwrap(),
            "mouse camera: the view turned in 536 looks over the last minute, 63 between two of them found no \
             motion; longest time between two reports while it turned 18.6 ms"
        );
        assert_eq!(Evenness { gap: 900, ..Evenness::NEW }.line(), None);
    }

    /// Both cameras of a blend turn by the same: 70 degrees a second are not 140.
    #[test]
    fn the_second_camera_of_a_tick_does_not_make_a_turn_faster() {
        let mut turning = Turning::NEW;
        for tick in 1..=200u64 {
            let (now, clock) = (tick * 50_000, tick as u32 * 50);
            assert_eq!(turning.ask(now, clock, 3.5), None, "tick {tick}");
            assert_eq!(turning.ask(now + 9_000, clock, 3.5), None, "tick {tick}");
        }
        assert!((69.0..71.0).contains(&turning.speed), "{}", turning.speed);
    }

    #[test]
    fn a_second_camera_of_the_tick_is_not_counted() {
        let (gathered, reported, mut look) = (Counts::new(), Reported::new(), Look::NEW);
        for tick in 1..=10u64 {
            gathered.add(40, 0);
            let (now, clock) = (tick * 50_000, tick as u32 * 50);
            assert_eq!(look.ask(&gathered, &reported, 0x1000, now, clock, false), (40, 0));
            assert_eq!(look.ask(&gathered, &reported, 0x2000, now + 9_000, clock, false), (40, 0));
        }
        assert_eq!((look.evenness.turns, look.evenness.empty), (10, 0));
    }

    #[test]
    fn a_hand_out_goes_to_each_camera_once_and_to_no_later_tick() {
        const A: usize = 0x1000;
        const B: usize = 0x2000;
        const C: usize = 0x3000;
        let handed = |at, clock| HandOut { at, clock, motion: (7, -3), cameras: [A, 0, 0, 0] };
        // Another camera within 1.5 ms, whatever the title's clock says.
        assert_eq!(handed(10_000, 0).share(B, 11_000, 0), Some((7, -3)));
        assert_eq!(handed(10_000, 500).share(B, 11_000, 501), Some((7, -3)));
        // Later, while that clock stands; not once it moved, and not without it.
        assert_eq!(handed(10_000, 500).share(B, 18_000, 500), Some((7, -3)));
        assert_eq!(handed(10_000, 500).share(B, 43_333, 533), None);
        assert_eq!(handed(10_000, 0).share(B, 18_000, 0), None);
        // A clock that stands for good (a pause) is no tick of 50 ms and more.
        assert_eq!(handed(10_000, 500).share(B, 60_000, 500), None);
        // The camera it was made for, and one that has it, get what is new.
        let mut h = handed(10_000, 500);
        assert_eq!(h.share(A, 10_500, 500), None);
        assert_eq!(h.share(B, 12_000, 500), Some((7, -3)));
        assert_eq!(h.share(B, 12_500, 500), None);
        assert_eq!(h.share(C, 13_000, 500), Some((7, -3)));
        // Before the first hand-out there is none to repeat.
        let mut none = HandOut::NONE;
        assert_eq!(none.share(B, 100, 0), None);
        // What a menu gathered is dropped, once, and not left for later.
        let gathered = Counts::new();
        gathered.add(900, 900);
        assert_eq!(h.ask(&gathered, A, 2_000_000, 900, true), (0, 0));
        gathered.add(1, 2);
        assert_eq!(h.ask(&gathered, A, 2_050_000, 950, false), (1, 2));
    }

    #[test]
    fn a_long_frame_of_the_world_is_not_a_menu() {
        use super::not_asked;
        // One long frame (a page-fault storm) begins one or two frames.
        assert!(!not_asked(150_000, 1));
        assert!(!not_asked(150_000, 2));
        assert!(!not_asked(999_999, 2));
        // A menu or the map begins frames without asking.
        assert!(not_asked(150_000, 3));
        assert!(not_asked(100_000, 10));
        // Recent asks are live, however many frames.
        assert!(!not_asked(50_000, 10));
        // A stall of a second or more counts as not asked for.
        assert!(not_asked(1_000_000, 0));
        assert!(not_asked(1_200_000, 1));
    }

    #[test]
    fn motion_is_kept_across_a_long_frame_and_dropped_after_a_menu() {
        // The decision alone: the motion's accumulators are shared with the
        // mouse's tests, which clear them at any moment.
        use super::motion_dropped as dropped;
        // The first ask: nothing before it counts.
        assert!(dropped(0, 0, 1_000_000, 100));
        // A 150 ms frame of the world (one frame begun): kept.
        assert!(!dropped(1_000_000, 100, 1_150_000, 101));
        // 150 ms in which five frames began without an ask (a menu): dropped.
        assert!(dropped(1_150_000, 101, 1_300_000, 106));
        // A second and more with no frame begun (a stall): dropped.
        assert!(dropped(1_300_000, 106, 2_500_000, 106));
        // An ordinary frame: kept.
        assert!(!dropped(2_500_000, 106, 2_545_000, 107));
    }

    #[test]
    fn direct_camera_defaults_on_with_stick_opt_out() {
        assert!(parse_direct_camera(None));
        assert!(parse_direct_camera(Some("")));
        assert!(parse_direct_camera(Some("direct")));
        assert!(parse_direct_camera(Some("1")));
        assert!(parse_direct_camera(Some("native")));
        assert!(!parse_direct_camera(Some("stick")));
        assert!(!parse_direct_camera(Some("emulated")));
        assert!(!parse_direct_camera(Some("0")));
        assert!(!parse_direct_camera(Some("off")));
        assert!(!parse_direct_camera(Some("false")));
        assert!(!parse_direct_camera(Some(" OFF ")));
    }

    #[test]
    fn camera_live_is_true_immediately_after_fresh_last_look() {
        // The mouse's tests set the right stick's mouse flag, which takes
        // the camera off, and clear the motion: not while this one runs.
        let _one = crate::modules::gameinput::mouse::MOUSE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev_frame = super::LAST_LOOK_FRAME.swap(larp_gpu::frame::current(), std::sync::atomic::Ordering::SeqCst);
        let prev_base = super::BASE.swap(0x1000, std::sync::atomic::Ordering::SeqCst);
        let prev_last = super::LAST_LOOK_US.swap(super::now_us(), std::sync::atomic::Ordering::SeqCst);
        let prev_wheel = super::RADIAL_WHEEL_CACHED.swap(false, std::sync::atomic::Ordering::SeqCst);
        let prev_wheel_us = super::RADIAL_WHEEL_CACHED_US.swap(super::now_us(), std::sync::atomic::Ordering::SeqCst);
        let live = super::camera_live();
        super::BASE.store(prev_base, std::sync::atomic::Ordering::SeqCst);
        super::LAST_LOOK_US.store(prev_last, std::sync::atomic::Ordering::SeqCst);
        super::RADIAL_WHEEL_CACHED.store(prev_wheel, std::sync::atomic::Ordering::SeqCst);
        super::RADIAL_WHEEL_CACHED_US.store(prev_wheel_us, std::sync::atomic::Ordering::SeqCst);
        super::LAST_LOOK_FRAME.store(prev_frame, std::sync::atomic::Ordering::SeqCst);
        assert!(live);
    }
}
