//! Native 1:1 mouse aiming for retail b99f876b, ported from Darner's
//! `mousehook.rs` (v2026.12.04.01; RVAs from the preferred base
//! `0x140000000`).
//!
//! `look_pull` (`0x140e4e3d0`) fills the `LookInputBlock` both cameras read
//! (`camOrbitAimRigNode::Update`, `camFirstPersonOrFreeCam::Update`) with
//! their heading and pitch deltas in radians. Its entry is hooked
//! (`larp_loader::callhook`) to take its return; when it returns, the raw
//! mouse counts gathered since (`WM_INPUT`) are scaled by the sensitivity
//! and the camera's own zoom scale (`+0x30`, `+0x34`; finer through a
//! scope, [`look_scale`]) and added to its heading (`+0x00`) and pitch (`+0x04`).
//!
//! The mouse is captured (hidden, held in the client area, its counts
//! taken) while the window has the focus, F10 is closed and the title is
//! in the world and not on a pause, frontend, shop or modal screen (its
//! globals, as Darner reads them). The weapon wheel gives the mouse back to
//! the right stick (`gameinput::mnk`).
//!
//! On the title's menus and map the cursor shows and points (Darner's map
//! and fwui hooks, below; the input side is `gameinput::menumouse`): the
//! menu item under it is selected, and the map's cursor follows it, a drag
//! pans the map and the wheel zooms about it. Not ported: the vehicle
//! camera's auto-centre.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use larp_loader::callhook::{self, Regs};

pub mod phone;
mod sides;

/// The build these offsets are of.
pub const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

const PREFERRED: usize = 0x1_4000_0000;
const LOOK_PULL: usize = 0x00e4_e3d0;
const LOOK_PULL_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53];
/// The engine's millisecond clock (u32), as `look_pull` reads it.
const ENGINE_TIME_MS: usize = 0x0abb_ef40;
const UI_FRONTEND_ACTIVE: usize = 0x0984_8c01;
const USER_PAUSE: usize = 0x0abb_e2e0;
const MENU_PAUSE: usize = 0x0abb_e2e1;
const SYS_PAUSE: usize = 0x0744_6278;
const EXTRA_PAUSE: usize = 0x0745_3ed0;
const UI_MODAL_MGR: usize = 0x09e2_4df8;
const LOCAL_PLAYER: usize = 0x0ab5_6e38;
const UI_HUD_MGR: usize = 0x0999_abd8;
const HUD_STD_STATE_VFN: usize = 0x04df_8430;
/// `joaat` hashes of HUD components.
const HUD_QUICK_SELECT: u32 = 0x2c79_0e9c;
const HUD_PAUSE_MENU: u32 = 0x01c4_6ad2;
const HUD_SHOP_MENU: u32 = 0x4ce0_2008;

/// Radians per mouse count at a zoom scale of 1 (Darner's default).
const DEFAULT_SENS: f32 = 0.0015;
/// Discard an inactive burst of mouse motion after 100 ms. This is an
/// input freshness limit, not a minimum camera frame rate.
const STALE_US: u64 = 100_000;
/// If `look_pull` has not run for this long while captured in-world, the title
/// has locked the gameplay camera (e.g. hotwiring, lockpicking, fishing).
const MINIGAME_LOCK_US: u64 = 250_000;

/// Two `i32` mouse counters packed into one `AtomicU64` so `(dx, dy)` are
/// always accumulated and drained as an indivisible pair without diagonal tearing.
struct AtomicPair(AtomicU64);

impl AtomicPair {
    const fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    #[inline]
    fn pack(dx: i32, dy: i32) -> u64 {
        u64::from(dx as u32) | (u64::from(dy as u32) << 32)
    }

    #[inline]
    fn unpack(bits: u64) -> (i32, i32) {
        (bits as u32 as i32, (bits >> 32) as u32 as i32)
    }

    fn add(&self, dx: i32, dy: i32) {
        if dx == 0 && dy == 0 {
            return;
        }
        let mut cur = self.0.load(Ordering::Relaxed);
        loop {
            let (cx, cy) = Self::unpack(cur);
            let next = Self::pack(cx.wrapping_add(dx), cy.wrapping_add(dy));
            match self.0.compare_exchange_weak(cur, next, Ordering::Release, Ordering::Relaxed) {
                Ok(_) => return,
                Err(actual) => cur = actual,
            }
        }
    }

    fn take(&self) -> (i32, i32) {
        Self::unpack(self.0.swap(0, Ordering::AcqRel))
    }

    fn clear(&self) {
        self.0.store(0, Ordering::Relaxed);
    }
}

/// A slow render frame can outlast STALE_US even with continuous raw input
/// (#824). Use the last motion packet to distinguish that from an idle mouse.
/// The camera's existing minigame timeout still bounds accumulated movement.
struct LookMotion {
    counts: AtomicPair,
    last_motion_us: AtomicU64,
}

impl LookMotion {
    const fn new() -> Self {
        Self { counts: AtomicPair::new(), last_motion_us: AtomicU64::new(0) }
    }

    fn add(&self, dx: i32, dy: i32, now: u64) {
        if dx != 0 || dy != 0 {
            // Publish before the release on the counts. A drain that takes
            // this packet sees a timestamp at least as recent as the packet.
            self.last_motion_us.store(now, Ordering::Relaxed);
            self.counts.add(dx, dy);
        }
    }

    fn take(&self, last_look: u64, now: u64) -> Option<(i32, i32)> {
        let counts = self.counts.take();
        let gap = now.saturating_sub(last_look);
        if gap >= MINIGAME_LOCK_US
            || (gap > STALE_US && now.saturating_sub(self.last_motion_us.load(Ordering::Relaxed)) > STALE_US)
        {
            return None;
        }
        Some(counts)
    }

    fn clear(&self) {
        // A timestamp without counts cannot move the camera. Avoid erasing
        // the timestamp of a new packet racing this clear.
        self.counts.clear();
    }
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static AFTER: AtomicUsize = AtomicUsize::new(0);
static SENS_BITS: AtomicU32 = AtomicU32::new(0);
static INVERT_Y: AtomicBool = AtomicBool::new(false);
static CAPTURED: AtomicBool = AtomicBool::new(false);
static RIGHT_STICK_OVERRIDE: AtomicBool = AtomicBool::new(false);
static STICK_ROUTED: AtomicBool = AtomicBool::new(false);
/// Only a tick in which every camera block disabled look routes the mouse
/// to the stick. A live block unlocks it immediately (see TickLock).
static LOOK_LOCKED_BY_BLOCK: AtomicBool = AtomicBool::new(false);
static RAW_DELTA: LookMotion = LookMotion::new();
static STICK_DELTA: AtomicPair = AtomicPair::new();
/// When the look last ran (µs since start), and the block, engine tick (ms),
/// and counts it took: a second camera blending in during the same engine tick
/// (or within 1.5 ms) gets the same counts.
static LAST_LOOK_US: AtomicU64 = AtomicU64::new(0);
static LATCH: std::sync::Mutex<(usize, u64, u32, i32, i32)> = std::sync::Mutex::new((0, 0, 0, 0, 0));
/// The window raw input was registered for (fallback path when dedicated raw thread is off).
static RAW_WINDOW: AtomicUsize = AtomicUsize::new(0);
/// True while the dedicated `HWND_MESSAGE` raw-input thread has registered mouse
/// `WM_INPUT` (`RIDEV_INPUTSINK`), decoupling mouse sampling from the title's
/// once-per-frame `PeekMessageA` pump. Cleared for good if another component
/// takes the mouse's raw input from it (see [`raw_mouse_still_ours`]).
static RAW_THREAD_ACTIVE: AtomicBool = AtomicBool::new(false);
/// The raw-input thread's timer (on its own window) and period for checking it
/// still owns the mouse's raw input.
const RAW_OWNER_TIMER: usize = 1;
const RAW_OWNER_CHECK_MS: u32 = 1000;

thread_local! {
    /// Active `look_pull` calls on this thread: (real return, block).
    static LOOK_CALLS: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

/// Whether the title's look function is the one this hook is written for. Native input
/// (`LARP_NATIVE_INPUT=1`) has no other camera, so it is not placed without it. Asked before
/// [`install`].
pub fn fits(base: usize) -> bool {
    // SAFETY: the mapped title image, as the caller promises for `install`.
    unsafe { std::slice::from_raw_parts((base + LOOK_PULL) as *const u8, LOOK_PULL_PROLOGUE.len()) == LOOK_PULL_PROLOGUE }
}

/// Whether the title shows a menu or is paused (front end, a pause, a modal dialog, no local
/// player, the pause or shop menu, the map). False unless the look hook is in.
pub(crate) fn game_menu() -> bool {
    menu_or_paused().is_some()
}

/// When the mouse last moved (µs since start) and its direction (a unit vector, x right, y
/// down), for [`look_push`].
static MOVED_US: AtomicU64 = AtomicU64::new(0);
static MOVED_DIR: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// How long after the mouse moved the title sees the stick pushed.
const PUSH_US: u64 = 100_000;
/// The stick last sent to the title was [`look_push`]'s. Asking the clock again when the look is
/// computed is not enough: the push could end in between, and its whole turn went through (the
/// camera jumped a few degrees as the mouse stopped).
pub(crate) static PUSH_SENT: AtomicBool = AtomicBool::new(false);

/// Native input, mouse look: the stick push the title sees while the mouse turns the camera,
/// as the stick's direction. The title's assists (the pull toward a marker) let go when the
/// stick is pushed; the look itself is the mouse's, the title's own is dropped.
pub fn look_push() -> Option<[f32; 2]> {
    if !crate::native::enabled() {
        return None;
    }
    let at = MOVED_US.load(Ordering::Relaxed);
    (at != 0 && now_us().saturating_sub(at) < PUSH_US)
        .then(|| std::array::from_fn(|n| f32::from_bits(MOVED_DIR[n].load(Ordering::Relaxed))))
}

fn note_moved(dx: i32, dy: i32) {
    // Only [`look_push`] reads these, and only with native input.
    let len = if crate::native::enabled() { (dx as f32).hypot(dy as f32) } else { 0.0 };
    if len > 0.0 {
        MOVED_DIR[0].store((dx as f32 / len).to_bits(), Ordering::Relaxed);
        MOVED_DIR[1].store((dy as f32 / len).to_bits(), Ordering::Relaxed);
        MOVED_US.store(now_us(), Ordering::Relaxed);
    }
}

/// The title's cached camera frame: the camera that was last picked, whichever it is, its
/// forward vector at `+0x10`.
const CAMERA_FRAME: usize = 0x0a02_cf40;

/// That camera's vertical field of view, degrees.
const CAMERA_FRAME_FOV: usize = CAMERA_FRAME + 0x50;

/// The title's own look scale (`+0x30`) does not follow the zoom, so through a scope one mouse
/// count, a fixed angle, became a step of many pixels (14 at 1440p in the closest rifle scope).
/// Below [`SCOPE_FOV_FULL`] a count moves the picture as far as it does in the normal view
/// ([`NORMAL_FOV`]), however far the scope is zoomed; from [`SCOPE_FOV_START`] the change comes in
/// gradually. Vertical degrees: the rifle scopes go from about 18 to 9, aiming without one stays
/// above 30.
const SCOPE_FOV_START: f32 = 30.0;
const SCOPE_FOV_FULL: f32 = 20.0;
const NORMAL_FOV: f32 = 50.0;
/// The close aim (down the sights, an optic) and everything narrower is zoomed in: a pistol's plain aim
/// rests at 39.3 degrees, its optic at 32.4; other plain aims are wider. The scope's own sensitivity
/// and the steady aim are for these.
const ZOOMED_FOV: f32 = 37.0;

/// The scope's own sensitivity, radians per count in the normal view; 0: the mouse's.
static SCOPE_SENS: AtomicU32 = AtomicU32::new(0);
/// What is left of the scope's sensitivity while the steady aim's key is held.
pub(crate) const DEFAULT_STEADY: f32 = 0.3;
static STEADY_SHARE: AtomicU32 = AtomicU32::new(DEFAULT_STEADY.to_bits());
static STEADY_HELD: AtomicBool = AtomicBool::new(false);

/// Mouse counts one move of the phone's selection takes, the phone by mouse.
pub(crate) const DEFAULT_PHONE_STEP: f32 = 70.0;
static PHONE_STEP: AtomicU32 = AtomicU32::new(DEFAULT_PHONE_STEP.to_bits());

pub(crate) fn set_phone_step(counts: f32) {
    PHONE_STEP.store(counts.to_bits(), Ordering::Relaxed);
}

pub(crate) fn phone_step() -> i32 {
    f32::from_bits(PHONE_STEP.load(Ordering::Relaxed)) as i32
}

/// Sets the scope's sensitivity (`None`: the mouse's) and the steady aim's share of it.
pub(crate) fn set_scope(sensitivity: Option<f32>, steady: f32) {
    SCOPE_SENS.store(sensitivity.map_or(0, |s| s.clamp(0.00005, 0.05).to_bits()), Ordering::Relaxed);
    STEADY_SHARE.store(steady.clamp(0.05, 1.0).to_bits(), Ordering::Relaxed);
}

/// The steady aim's key is held. It does nothing unless the view is zoomed in.
pub(crate) fn set_steady(held: bool) {
    if STEADY_HELD.swap(held, Ordering::Relaxed) != held && held && zoomed() {
        // For a report that it did nothing: whether its key got here.
        let share = f32::from_bits(STEADY_SHARE.load(Ordering::Relaxed));
        tracing::info!(share, fov = camera_fov(), "steady aim");
    }
}

/// Whether the view is zoomed in: down the sights, through an optic, a scope or binoculars.
pub(crate) fn zoomed() -> bool {
    is_zoomed(camera_fov())
}

fn is_zoomed(fov: f32) -> bool {
    // Also leaves out a field of view that is not a number.
    (0.5..ZOOMED_FOV).contains(&fov)
}

fn camera_fov() -> f32 {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return NORMAL_FOV;
    }
    // SAFETY: a global in the mapped title image.
    unsafe { ((base + CAMERA_FRAME_FOV) as *const f32).read_unaligned() }
}

/// How much of a scope a vertical field of view is: 0 for none, 1 from [`SCOPE_FOV_FULL`] down.
fn scope_weight(fov: f32) -> f32 {
    if !(0.5..SCOPE_FOV_START).contains(&fov) {
        return 0.0;
    }
    ((SCOPE_FOV_START - fov) / (SCOPE_FOV_START - SCOPE_FOV_FULL)).min(1.0)
}

/// The scale of the mouse's sensitivity for a camera of vertical field of view `fov`: the title's
/// own unless zoomed in. `scope`: the scope's sensitivity as a share of the mouse's; `steady`: what
/// the steady aim leaves of it.
fn look_scale(title: f32, fov: f32, scope: f32, steady: f32) -> f32 {
    if !is_zoomed(fov) {
        return title;
    }
    let weight = scope_weight(fov);
    let half_tan = |degrees: f32| (degrees.to_radians() * 0.5).tan();
    let same_step = half_tan(fov) / half_tan(NORMAL_FOV);
    let step = if weight > 0.0 { title.min(1.0 + (same_step - 1.0) * weight) } else { title };
    step * scope * steady
}

/// The way the camera must face again: after it left first person (the view it goes to is made
/// anew, facing north), or after a look with the phone out ([`phone_look`]).
struct Turn {
    heading: f32,
    /// Also up and down, for the phone's look.
    pitch: Option<f32>,
    /// A share of what is left each frame, instead of all of it as soon as the frame shows the last.
    glide: bool,
    since: u64,
    last: u64,
}

static TURN: std::sync::Mutex<Option<Turn>> = std::sync::Mutex::new(None);
/// Time for the new camera to be the one the cached frame shows.
const TURN_AFTER_US: u64 = 100_000;
/// Between two turns, so the last one is in the frame before it is measured.
const TURN_AGAIN_US: u64 = 100_000;
const TURN_GIVE_UP_US: u64 = 1_000_000;
/// A glide gives up after this: a pitch the camera cannot reach is never near enough.
const GLIDE_GIVE_UP_US: u64 = 2_000_000;
/// The share of what is left a glide turns each frame.
const GLIDE_SHARE: f32 = 0.15;
/// Near enough, radians.
const TURN_DONE: f32 = 0.03;

/// The cached camera's forward vector, if the title has one.
fn camera_forward() -> Option<[f32; 3]> {
    let base = BASE.load(Ordering::Relaxed);
    if base == 0 {
        return None;
    }
    // SAFETY: the known build's `.data`, a camera frame of four-float vectors.
    Some(unsafe { ((base + CAMERA_FRAME + 0x10) as *const [f32; 3]).read_unaligned() })
}

/// The cached camera's heading (radians about +Z, 0 facing +Y, counter-clockwise positive), if
/// the title has one.
fn camera_heading() -> Option<f32> {
    let [x, y, _] = camera_forward()?;
    heading_of(x, y)
}

/// The cached camera's pitch (radians, up positive), if the title has one.
fn camera_pitch() -> Option<f32> {
    let [x, y, z] = camera_forward()?;
    pitch_of(x, y, z)
}

fn heading_of(x: f32, y: f32) -> Option<f32> {
    let length = x.hypot(y);
    (length.is_finite() && (1e-3..=1.5).contains(&length)).then(|| (-x).atan2(y))
}

fn pitch_of(x: f32, y: f32, z: f32) -> Option<f32> {
    let flat = x.hypot(y);
    (flat.is_finite() && z.is_finite() && flat.hypot(z) > 1e-3).then(|| z.atan2(flat))
}

/// The shortest turn from `from` to `to`, radians.
fn turn_between(from: f32, to: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (to - from + PI).rem_euclid(TAU) - PI
}

/// Called as the view leaves first person, before the next camera is picked: keeps the way the
/// player is looking.
pub(crate) fn keep_heading() {
    if let Some(heading) = camera_heading() {
        let now = now_us();
        *TURN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Turn { heading, pitch: None, glide: false, since: now, last: now });
    }
}

/// Where the camera faced (heading, pitch) when a look with the phone out began ([`phone_look`]).
static LOOK_FROM: std::sync::Mutex<Option<(f32, Option<f32>)>> = std::sync::Mutex::new(None);

/// The phone's look key is held (`true`) or not, every frame: on release the camera glides back the
/// way it faced when the key went down, up and down too.
pub fn phone_look(on: bool) {
    let mut from = LOOK_FROM.lock().unwrap_or_else(|e| e.into_inner());
    match (on, from.is_some()) {
        (true, false) => {
            *from = camera_heading().map(|h| (h, camera_pitch()));
            // Held again during a glide back: the player looks from here.
            let mut turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
            if turn.as_ref().is_some_and(|t| t.glide) {
                *turn = None;
            }
        }
        (false, true) => {
            if let Some((heading, pitch)) = from.take() {
                let now = now_us();
                *TURN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Turn { heading, pitch, glide: true, since: now, last: now });
            }
        }
        _ => {}
    }
}

/// The heading and pitch changes to add to this look call, if one is due.
fn due_turn() -> Option<(f32, f32)> {
    let mut slot = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let turn = slot.as_mut()?;
    let now = now_us();
    if !turn.glide && (now.saturating_sub(turn.since) < TURN_AFTER_US || now.saturating_sub(turn.last) < TURN_AGAIN_US) {
        return None;
    }
    let facing = camera_heading()?;
    let by = turn_between(facing, turn.heading);
    let by_pitch = match (turn.pitch, camera_pitch()) {
        (Some(wanted), Some(now)) => wanted - now,
        _ => 0.0,
    };
    let give_up = if turn.glide { GLIDE_GIVE_UP_US } else { TURN_GIVE_UP_US };
    if (by.abs() < TURN_DONE && by_pitch.abs() < TURN_DONE) || now.saturating_sub(turn.since) > give_up {
        tracing::info!(wanted = turn.heading, facing, by_pitch, glide = turn.glide, "camera turned back");
        *slot = None;
        return None;
    }
    turn.last = now;
    if turn.glide {
        return Some((by * GLIDE_SHARE, by_pitch * GLIDE_SHARE));
    }
    tracing::info!(wanted = turn.heading, facing, by, "turning the camera back");
    Some((by, by_pitch))
}

/// Adds the due turn to the look block, as a stick that moved.
///
/// # Safety
/// `block` is the live look block whose callee just returned.
unsafe fn turn_back(block: u64) {
    let Some((by, by_pitch)) = due_turn() else { return };
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the caller's block; the engine time is in the known build's `.data`.
    unsafe {
        let add = |at: u64, by: f32| {
            let value = at as *mut f32;
            let now = value.read_unaligned();
            value.write_unaligned(if now.is_finite() { now + by } else { by });
        };
        add(block, by);
        if by_pitch != 0.0 {
            add(block + 0x04, by_pitch);
        }
        let now_ms = ((base + ENGINE_TIME_MS) as *const u32).read_unaligned();
        ((block + 0x8c) as *mut f32).write_unaligned(1.0);
        ((block + 0x90) as *mut u32).write_unaligned(now_ms);
        ((block + 0x94) as *mut u8).write(1);
    }
}

fn now_us() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64 + 1
}

fn ptr_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

/// The look hook is in: the mouse aims 1:1.
pub fn installed() -> bool {
    BASE.load(Ordering::Acquire) != 0
}

/// Installs the look hook if mouse and keyboard is on (`bindings.ini`), its
/// `NativeAim` not off and the image (`blake3_hex`) is [`BUILD`]. Call
/// before the title runs.
pub fn install_for(blake3_hex: &str, base: usize) {
    let Some(aim) = crate::modules::gameinput::aim_settings() else { return };
    // Native input has no stick camera to fall back on: the direct look is always on with it.
    if !aim.native && !crate::native::requested() {
        tracing::info!("mouse aiming: through the right stick (NativeAim = 0)");
        return;
    }
    if blake3_hex != BUILD {
        tracing::info!("mouse aiming: through the right stick (no look hook for this build)");
        return;
    }
    set_scope(aim.scope, aim.steady);
    set_phone_step(aim.phone_step);
    crate::steering::set(aim.steer);
    crate::throttle::set(aim.throttle);
    phone::set_colour(aim.phone_dot);
    phone::set_opacity(aim.phone_opacity);
    phone::set_touch(aim.phone_touch);
    // SAFETY: the image of [`BUILD`] at `base`, before the title runs.
    unsafe { install(base, aim.sensitivity, aim.invert_y, aim.menus) };
}

/// The phone's touch by itself, with neither the look nor the menus' mouse: for the mod's `PhoneOnly`. `base` is the
/// title's image, of [`BUILD`]. Call before the title runs.
pub fn install_phone(base: usize) {
    let Some(aim) = crate::modules::gameinput::aim_settings() else { return };
    set_phone_step(aim.phone_step);
    phone::set_colour(aim.phone_dot);
    phone::set_opacity(aim.phone_opacity);
    phone::set_touch(true);
    BASE.store(base, Ordering::Release);
    // SAFETY: the mapped image before the title runs.
    unsafe { phone::install(base) };
}

/// Installs the look hook: `base` the title's image, of [`BUILD`];
/// `sensitivity` radians per count (`None`: the default), `invert_y` up and
/// down swapped.
///
/// # Safety
/// `base` is the mapped title image of [`BUILD`], and no title thread runs.
pub unsafe fn install(base: usize, sensitivity: Option<f32>, invert_y: bool, menus: bool) {
    let sens = sensitivity.filter(|s| s.is_finite() && *s > 0.0).unwrap_or(DEFAULT_SENS).clamp(0.00005, 0.05);
    SENS_BITS.store(sens.to_bits(), Ordering::Relaxed);
    INVERT_Y.store(invert_y, Ordering::Relaxed);
    let stub = match callhook::after_stub(look_returned) {
        Ok(stub) => stub,
        Err(e) => {
            tracing::warn!("mouse aiming: not in, its return stub was not made: {e}");
            return;
        }
    };
    AFTER.store(stub, Ordering::Relaxed);
    BASE.store(base, Ordering::Release);
    // SAFETY: the caller's promise; `hook_entry` compares the prologue first.
    match unsafe { callhook::hook_entry(base + LOOK_PULL, &LOOK_PULL_PROLOGUE, look_entered) } {
        Ok(()) => {
            tracing::info!(
                at = format_args!("{:#x}", PREFERRED + LOOK_PULL),
                sensitivity = sens,
                invert_y,
                "mouse aiming: 1:1 through the title's look (released on its menus, F10 and the weapon wheel)"
            );
            start_raw_input_thread();
            // SAFETY: as this function.
            if menus {
                unsafe { install_menus(base) };
            }
        }
        Err(e) => {
            BASE.store(0, Ordering::Release);
            tracing::warn!("mouse aiming: not in, the look's entry is not the code expected: {e}");
        }
    }
}

unsafe extern "C" fn look_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers and return slot.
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
        std::process::abort();
    };
    // SAFETY: the stub's return-address slot.
    unsafe { *slot = ret };
    if crate::native::enabled() {
        // Native input points the wheel with the right stick's own sources, which the title's
        // look reads too: no look while the wheel is up.
        if radial_wheel_active() {
            // SAFETY: the look block the function just filled.
            unsafe { (block as *mut [f32; 2]).write_unaligned([0.0; 2]) };
        }
        // Only native input asks for a turn ([`keep_heading`]).
        // SAFETY: the look block the function just filled.
        unsafe { turn_back(block) };
        // The tuner garage's camera circles the car on the stick the mouse pushes. The mouse's own counts here
        // mark the look fresh mouse input, and the camera then dropped the stick until the mouse stopped.
        if crate::native::shop_menu() && crate::steering::driven().is_some() {
            discard_raw();
            return;
        }
        // A race drone turns with this look: dropped for the mouse's push below, a held yaw key only turned it in the
        // moments the mouse stood still (issue #28).
        if crate::native::drone_yaw() {
            discard_raw();
            return;
        }
    }
    // Check if Title's own `look_pull` disabled camera look on this block:
    // `0x140a050a6` zeroes heading/pitch when `[block + 0x34c] == 0`, and
    // `0x140e4e51a`/`0x140e4e52c` multiply heading/pitch by `[block + 0x20..+0x28]`
    // and `[block + 0x30..+0x38]`. When disabled, never inject 1:1 mouse deltas
    // into this block.
    let block_locked = unsafe {
        let count = (block as *const u8).add(0x34c).cast::<u32>().read_unaligned();
        let s20 = (block as *const u8).add(0x20).cast::<f32>().read_unaligned();
        let s24 = (block as *const u8).add(0x24).cast::<f32>().read_unaligned();
        let s30 = (block as *const u8).add(0x30).cast::<f32>().read_unaligned();
        let s34 = (block as *const u8).add(0x34).cast::<f32>().read_unaligned();
        count == 0 || (s20 == 0.0 && s24 == 0.0) || (s30 == 0.0 && s34 == 0.0)
    };
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: `ENGINE_TIME_MS` lies in the mapped title image when `base != 0`.
    let now_ms = if base != 0 {
        unsafe { ((base + ENGINE_TIME_MS) as *const u32).read_unaligned() }
    } else {
        0
    };
    // A secondary camera can be idle while the live camera still needs
    // this tick's counts. Publish the same decision to routing and FrameWarp.
    let mut tick = TICK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let locked = tick.record(now_us(), now_ms, block_locked);
    let changed = LOOK_LOCKED_BY_BLOCK.swap(locked, Ordering::Relaxed) != locked;
    if changed {
        larp_gpu::framewarp::set_look_locked(locked);
    }
    drop(tick);
    if changed {
        tracing::info!(locked, "mouse aiming: LookInputBlock camera-look lock state changed");
    }
    if block_locked {
        if locked {
            discard_raw();
        }
        return;
    }

    // The stick pushed for the title's assists ([`look_push`]) turns nothing: the mouse does.
    if crate::native::enabled() && !crate::native::photo_mode() && (PUSH_SENT.load(Ordering::Relaxed) || look_push().is_some()) {
        // SAFETY: the look block the function just filled.
        unsafe { (block as *mut [f32; 2]).write_unaligned([0.0; 2]) };
    }

    let sens = f32::from_bits(SENS_BITS.load(Ordering::Relaxed));
    // SAFETY: these are the two look scales in the live LookInputBlock.
    let zoom = |at: usize| {
        let z = unsafe { (block as *const u8).add(at).cast::<f32>().read_unaligned() };
        if z.is_finite() && (0.02..=2.0).contains(&z) { z } else { 1.0 }
    };
    let fov = camera_fov();
    let scope = match f32::from_bits(SCOPE_SENS.load(Ordering::Relaxed)) {
        own if own > 0.0 && sens > 0.0 => own / sens,
        _ => 1.0,
    };
    let steady = if STEADY_HELD.load(Ordering::Relaxed) { f32::from_bits(STEADY_SHARE.load(Ordering::Relaxed)) } else { 1.0 };
    let (sx, sy) = (look_scale(zoom(0x30), fov, scope, steady), look_scale(zoom(0x34), fov, scope, steady));
    let inv_y = INVERT_Y.load(Ordering::Relaxed);
    let scale = [sens * sx, if inv_y { sens * sy } else { -sens * sy }];
    let (dx, dy) = take_delta(block as usize, now_ms, scale);
    if dx == 0 && dy == 0 {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: `block` is the live `LookInputBlock` the look just filled.
        unsafe {
            // RAGE axes: mouse right turns clockwise (heading down), mouse
            // up (dy < 0) raises the pitch.
            let dh = -(dx as f32) * sens * sx;
            let dp = if inv_y { dy as f32 } else { -(dy as f32) } * sens * sy;
            let heading = (block as *mut u8).cast::<f32>();
            let pitch = (block as *mut u8).add(0x04).cast::<f32>();
            let (h, p) = (heading.read_unaligned(), pitch.read_unaligned());
            heading.write_unaligned(if h.is_finite() { h + dh } else { dh });
            pitch.write_unaligned(if p.is_finite() { p + dp } else { dp });
            // As a pad's look would leave it: the input fresh, now.
            (block as *mut u8).add(0x8c).cast::<f32>().write_unaligned(1.0);
            (block as *mut u8).add(0x90).cast::<u32>().write_unaligned(now_ms);
            (block as *mut u8).add(0x94).write(1);
        }
    });
}

/// Decides whether a secondary camera block should reuse the latched delta from
/// the same engine tick (or within 1.5 ms if `engine_ms` is unavailable).
#[inline]
fn share_latched(
    last_block: usize,
    block: usize,
    last_us: u64,
    now: u64,
    last_ms: u32,
    engine_ms: u32,
) -> bool {
    if last_block == 0 || block == last_block {
        return false;
    }
    same_tick(last_us, now, last_ms, engine_ms)
}

#[inline]
fn same_tick(last_us: u64, now: u64, last_ms: u32, engine_ms: u32) -> bool {
    let dt = now.saturating_sub(last_us);
    dt < 1_500 || (engine_ms != 0 && engine_ms == last_ms && dt < 50_000)
}

/// Track whether every block in the current tick has disabled camera look.
/// The first block of the next tick confirms a lock. Any live block cancels it.
struct TickLock {
    start_us: u64,
    start_ms: u32,
    all_locked: bool,
    locked: bool,
}

static TICK_LOCK: std::sync::Mutex<TickLock> = std::sync::Mutex::new(TickLock::NEW);

impl TickLock {
    const NEW: Self = Self { start_us: 0, start_ms: 0, all_locked: false, locked: false };

    fn record(&mut self, now: u64, engine_ms: u32, block_locked: bool) -> bool {
        if self.start_us == 0 || !same_tick(self.start_us, now, self.start_ms, engine_ms) {
            self.locked = self.all_locked;
            self.start_us = now;
            self.start_ms = engine_ms;
            self.all_locked = true;
        }
        self.all_locked &= block_locked;
        self.locked &= block_locked;
        self.locked
    }
}

/// The counts for one run of the look on `block`.
fn take_delta(block: usize, engine_ms: u32, scale: [f32; 2]) -> (i32, i32) {
    let now = now_us();
    let last = LAST_LOOK_US.swap(now, Ordering::Relaxed);
    if !CAPTURED.load(Ordering::Relaxed)
        || RIGHT_STICK_OVERRIDE.load(Ordering::Relaxed)
        || STICK_ROUTED.load(Ordering::Relaxed)
        || radial_wheel_active()
        || crate::native::delta_pointing()
    {
        discard_raw();
        return (0, 0);
    }
    let mut latch = LATCH.lock().unwrap_or_else(|e| e.into_inner());
    let (last_block, last_us, last_ms, last_dx, last_dy) = *latch;
    if share_latched(last_block, block, last_us, now, last_ms, engine_ms) {
        return (last_dx, last_dy);
    }
    let Some((dx, dy)) = RAW_DELTA.take(last, now) else {
        *latch = (0, 0, 0, 0, 0);
        larp_gpu::framewarp::discard_mouse();
        return (0, 0);
    };
    // Only a fresh drain advances the watermark. A second camera can reuse
    // this latch while new raw packets are already queued for the next tick.
    larp_gpu::framewarp::mark_input_consumed(scale);
    *latch = (block, now, engine_ms, dx, dy);
    (dx, dy)
}

/// Temporarily yields 1:1 mouse camera look to the analog right stick
/// (e.g. while holding `RightStickMouse` for carjacking/lockpicking/fishing).
pub(crate) fn set_right_stick_override(on: bool) {
    if RIGHT_STICK_OVERRIDE.swap(on, Ordering::Relaxed) != on {
        clear_motion();
    }
}

/// Routes raw `WM_INPUT` mouse deltas to the positional right stick (Weapon Wheel,
/// `Alt` RightStickMouse, or locked-camera minigames) instead of 1:1 camera look.
pub(crate) fn set_stick_routed(on: bool) {
    if STICK_ROUTED.swap(on, Ordering::Relaxed) != on {
        clear_motion();
    }
}

/// Returns and clears raw mouse deltas accumulated while [`set_stick_routed`] is active.
pub(crate) fn take_stick_delta() -> [i32; 2] {
    let (dx, dy) = STICK_DELTA.take();
    [dx, dy]
}

/// True when the gameplay look camera (`look_pull`) has gone idle or had its
/// look inputs locked on `LookInputBlock` while the mouse is captured in-world,
/// indicating a locked-camera minigame (hotwiring, car hijack, lockpicking, fishing).
pub(crate) fn camera_locked_for_minigame() -> bool {
    if !installed() || !CAPTURED.load(Ordering::Relaxed) {
        return false;
    }
    if LOOK_LOCKED_BY_BLOCK.load(Ordering::Relaxed) {
        return true;
    }
    let last = LAST_LOOK_US.load(Ordering::Relaxed);
    last != 0 && now_us().saturating_sub(last) >= MINIGAME_LOCK_US
}

fn discard_raw() {
    let mut latch = LATCH.lock().unwrap_or_else(|e| e.into_inner());
    *latch = (0, 0, 0, 0, 0);
    RAW_DELTA.clear();
    larp_gpu::framewarp::discard_mouse();
}

/// Discards accumulated raw mouse counts so camera transitions do not jump.
pub(crate) fn clear_motion() {
    discard_raw();
    STICK_DELTA.clear();
    if crate::native::enabled() {
        crate::native::clear_motion();
    }
}

/// Returns the current live 1:1 `AimSensitivity` (radians per mouse count).
pub(crate) fn sensitivity() -> f32 {
    let bits = SENS_BITS.load(Ordering::Relaxed);
    if bits == 0 { DEFAULT_SENS } else { f32::from_bits(bits) }
}

/// Sets the live 1:1 `AimSensitivity` (clamped to `0.00005..=0.05` rad/count).
pub(crate) fn set_sensitivity(rad: f32) -> f32 {
    let clamped = if rad.is_finite() { rad } else { DEFAULT_SENS }.clamp(0.00005, 0.05);
    SENS_BITS.store(clamped.to_bits(), Ordering::Relaxed);
    clamped
}

/// Updates live vertical look inversion (`InvertY`).
pub(crate) fn set_invert_y(on: bool) {
    INVERT_Y.store(on, Ordering::Relaxed);
}

/// Whether the mouse is captured for the look now.
pub fn captured() -> bool {
    CAPTURED.load(Ordering::Relaxed)
}

/// Captures the mouse (`on`) for the look in `hwnd`, or lets it go: held in
/// the client area while captured. Called every poll; the counts gathered
/// while not captured are dropped.
pub fn set_captured(hwnd: *mut std::ffi::c_void, on: bool) {
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::{ClipCursor, GetClientRect};
    let was = CAPTURED.swap(on, Ordering::Relaxed);
    if !on {
        discard_raw();
        STICK_DELTA.clear();
        if was {
            // SAFETY: releases the clip.
            unsafe { ClipCursor(std::ptr::null()) };
        }
        return;
    }
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: a window of this process; plain queries and a clip.
    unsafe {
        if GetClientRect(hwnd, &mut rect) == 0 {
            return;
        }
        let mut tl = POINT { x: rect.left, y: rect.top };
        let mut br = POINT { x: rect.right, y: rect.bottom };
        if ClientToScreen(hwnd, &mut tl) == 0 || ClientToScreen(hwnd, &mut br) == 0 || br.x - tl.x <= 4 || br.y - tl.y <= 4 {
            return;
        }
        let clip = RECT { left: tl.x + 1, top: tl.y + 1, right: br.x - 1, bottom: br.y - 1 };
        ClipCursor(&clip);
    }
}

fn raw_thread_enabled() -> bool {
    !matches!(
        std::env::var("LARP_MOUSE_RAW_THREAD").ok().as_deref().map(str::trim),
        Some("0" | "off" | "OFF" | "false" | "FALSE" | "no" | "NO")
    )
}

unsafe extern "system" fn raw_wndproc(
    hwnd: *mut std::ffi::c_void,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{DefWindowProcW, WM_INPUT};
    if msg == WM_INPUT && CAPTURED.load(Ordering::Relaxed) {
        raw_input(lparam);
    }
    // SAFETY: Win32 requires DefWindowProcW on WM_INPUT so the system frees the input buffer.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Spawns a dedicated `HWND_MESSAGE` thread receiving mouse `WM_INPUT` via
/// `RIDEV_INPUTSINK` so raw mouse reports accumulate in real time (1000 Hz+)
/// instead of being batched behind the title's once-per-frame `PeekMessageA`
/// pump (which caused periodic zero-delta stalls and double-delta camera jumps
/// at locked frame rates). About once a second it checks the mouse is still
/// registered to its window, and hands back to the game window path and exits
/// if another component registered it later.
fn start_raw_input_thread() {
    static STARTED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    if !raw_thread_enabled() {
        tracing::info!("mouse aiming: dedicated raw-input thread disabled (LARP_MOUSE_RAW_THREAD=0); using game window pump");
        return;
    }
    STARTED.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);
        let spawned = std::thread::Builder::new()
            .name("vodka-raw-mouse".into())
            .spawn(move || {
                use windows_sys::Win32::Foundation::ERROR_CLASS_ALREADY_EXISTS;
                use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
                use windows_sys::Win32::System::Threading::{
                    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
                };
                use windows_sys::Win32::UI::Input::{
                    RAWINPUTDEVICE, RIDEV_INPUTSINK, RegisterRawInputDevices,
                };
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_MESSAGE,
                    KillTimer, MSG, RegisterClassExW, SetTimer, WM_TIMER, WNDCLASSEXW,
                };
                // SAFETY: raising this lightweight I/O thread avoids mouse jitter under heavy CPU load.
                unsafe {
                    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
                }
                let class_name = if crate::standalone::on() { "NativeInputRawMouse\0" } else { "VodkaRawMouseInput\0" };
                let class_name: Vec<u16> = class_name.encode_utf16().collect();
                // SAFETY: null requests the current executable's HMODULE.
                let hinstance = unsafe { GetModuleHandleW(std::ptr::null()) };
                let wc = WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    style: 0,
                    lpfnWndProc: Some(raw_wndproc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinstance,
                    hIcon: std::ptr::null_mut(),
                    hCursor: std::ptr::null_mut(),
                    hbrBackground: std::ptr::null_mut(),
                    lpszMenuName: std::ptr::null(),
                    lpszClassName: class_name.as_ptr(),
                    hIconSm: std::ptr::null_mut(),
                };
                // SAFETY: valid WNDCLASSEXW with static wndproc and NUL-terminated class name.
                if unsafe { RegisterClassExW(&wc) } == 0 {
                    let err = std::io::Error::last_os_error();
                    if err.raw_os_error() != Some(ERROR_CLASS_ALREADY_EXISTS as i32) {
                        let _ = tx.send(Err(format!("RegisterClassExW failed: {err}")));
                        return;
                    }
                }
                // SAFETY: creates a hidden message-only window owned by this thread.
                let hwnd = unsafe {
                    CreateWindowExW(
                        0,
                        class_name.as_ptr(),
                        std::ptr::null(),
                        0,
                        0,
                        0,
                        0,
                        0,
                        HWND_MESSAGE,
                        std::ptr::null_mut(),
                        hinstance,
                        std::ptr::null(),
                    )
                };
                if hwnd.is_null() {
                    let err = std::io::Error::last_os_error();
                    let _ = tx.send(Err(format!("CreateWindowExW(HWND_MESSAGE) failed: {err}")));
                    return;
                }
                // SAFETY: the timer posts WM_TIMER to this thread's own window.
                if unsafe { SetTimer(hwnd, RAW_OWNER_TIMER, RAW_OWNER_CHECK_MS, None) } == 0 {
                    let err = std::io::Error::last_os_error();
                    // SAFETY: the window belongs to this thread.
                    unsafe { DestroyWindow(hwnd) };
                    let _ = tx.send(Err(format!("SetTimer failed: {err}")));
                    return;
                }
                let rid = RAWINPUTDEVICE {
                    usUsagePage: 0x01,
                    usUsage: 0x02,
                    dwFlags: RIDEV_INPUTSINK,
                    hwndTarget: hwnd,
                };
                // SAFETY: registers mouse raw input for this thread's message-only window.
                if unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 {
                    let err = std::io::Error::last_os_error();
                    // SAFETY: this thread owns the timer and window.
                    unsafe {
                        KillTimer(hwnd, RAW_OWNER_TIMER);
                        DestroyWindow(hwnd);
                    }
                    let _ = tx.send(Err(format!("RegisterRawInputDevices failed: {err}")));
                    return;
                }
                RAW_THREAD_ACTIVE.store(true, Ordering::Release);
                let _ = tx.send(Ok(()));
                let mut msg: MSG = unsafe { std::mem::zeroed() };
                // SAFETY: blocking message loop dedicated solely to our hidden raw-input window.
                while unsafe { GetMessageW(&mut msg, hwnd, 0, 0) } > 0 {
                    if msg.message == WM_TIMER && msg.wParam == RAW_OWNER_TIMER {
                        if !raw_mouse_still_ours(hwnd) {
                            break;
                        }
                        continue;
                    }
                    unsafe { DispatchMessageW(&msg) };
                }
                // Force registration even if the game window had already taken
                // over during a slow startup of the dedicated thread.
                RAW_WINDOW.store(0, Ordering::Relaxed);
                RAW_THREAD_ACTIVE.store(false, Ordering::Release);
                // SAFETY: our own timer and window, on the thread that made them. Here
                // another component took the mouse (or GetMessageW failed); either way
                // `window_message` now registers it on the game window as needed.
                unsafe {
                    KillTimer(hwnd, RAW_OWNER_TIMER);
                    DestroyWindow(hwnd);
                }
            });
        match spawned {
            // The mod places its hooks under the loader's lock, where the new thread cannot start.
            Ok(_) if crate::standalone::on() => {}
            Ok(_) => match rx.recv_timeout(std::time::Duration::from_millis(500)) {
                Ok(Ok(())) => {
                    tracing::info!(
                        "mouse aiming: dedicated raw-input thread active (decoupled from game window pump)"
                    );
                }
                Ok(Err(why)) => {
                    tracing::warn!(
                        why,
                        "mouse aiming: dedicated raw-input thread unavailable; falling back to game window pump"
                    );
                }
                Err(_) => {
                    tracing::warn!(
                        "mouse aiming: dedicated raw-input thread timed out starting; falling back to game window pump"
                    );
                }
            },
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "mouse aiming: could not spawn raw-input thread; falling back to game window pump"
                );
            }
        }
    });
}

/// Where the process's mouse raw input (generic desktop page 1, usage 2) goes,
/// relative to the raw-input thread's window.
#[derive(Debug, PartialEq, Eq)]
enum MouseOwner {
    Ours,
    /// Another window (its handle; 0: no target, the input follows the focus).
    Other(usize),
    /// No registration for the mouse at all.
    Unregistered,
}

fn mouse_owner(devices: &[windows_sys::Win32::UI::Input::RAWINPUTDEVICE], ours: *mut std::ffi::c_void) -> MouseOwner {
    match devices.iter().find(|d| d.usUsagePage == 0x01 && d.usUsage == 0x02) {
        Some(d) if d.hwndTarget == ours => MouseOwner::Ours,
        Some(d) => MouseOwner::Other(d.hwndTarget as usize),
        None => MouseOwner::Unregistered,
    }
}

/// The process's raw-input registrations (`None`: could not be read).
fn registered_raw_devices() -> Option<Vec<windows_sys::Win32::UI::Input::RAWINPUTDEVICE>> {
    use windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
    use windows_sys::Win32::UI::Input::{GetRegisteredRawInputDevices, RAWINPUTDEVICE};
    let mut list = vec![RAWINPUTDEVICE::default(); 8];
    for _ in 0..3 {
        let mut count = list.len() as u32;
        // SAFETY: `list` has room for `count` entries of the size given.
        let got = unsafe { GetRegisteredRawInputDevices(list.as_mut_ptr(), &mut count, size_of::<RAWINPUTDEVICE>() as u32) };
        if got != u32::MAX {
            list.truncate(got as usize);
            return Some(list);
        }
        let short = std::io::Error::last_os_error().raw_os_error() == Some(ERROR_INSUFFICIENT_BUFFER as i32);
        if !short || count as usize <= list.len() {
            return None;
        }
        list.resize(count as usize, RAWINPUTDEVICE::default());
    }
    None
}

fn window_class(hwnd: usize) -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;
    let mut buf = [0u16; 128];
    // SAFETY: a plain query into a local buffer; a stale handle just fails (0).
    let n = unsafe { GetClassNameW(hwnd as *mut std::ffi::c_void, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Windows keeps one raw mouse target per process. Only stop the thread
/// after a successful query confirms the registration changed. The game
/// window can then take over without a registration fight on every timer.
fn raw_mouse_still_ours(ours: *mut std::ffi::c_void) -> bool {
    let Some(devices) = registered_raw_devices() else { return true };
    match mouse_owner(&devices, ours) {
        MouseOwner::Ours => return true,
        MouseOwner::Other(0) => tracing::warn!(
            "mouse aiming: another component took the raw mouse input (registered without a target window); the dedicated raw-input thread stops, falling back to game window pump"
        ),
        MouseOwner::Other(hwnd) => tracing::warn!(
            target_window = format_args!("{hwnd:#x}"),
            class = %window_class(hwnd),
            "mouse aiming: another component took the raw mouse input; the dedicated raw-input thread stops, falling back to game window pump"
        ),
        MouseOwner::Unregistered => tracing::warn!(
            "mouse aiming: the raw mouse input was unregistered by another component; the dedicated raw-input thread stops, falling back to game window pump"
        ),
    }
    false
}

/// A window message for the look: when the dedicated raw-input thread is not
/// active, raw input is registered on the game window and `WM_INPUT` counts are
/// gathered while captured. Every message goes on to the window.
pub fn window_message(hwnd: *mut std::ffi::c_void, message: u32, lparam: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::WM_INPUT;
    if !installed() || hwnd.is_null() || RAW_THREAD_ACTIVE.load(Ordering::Acquire) {
        return;
    }
    // The window with the focus (the title's or the one shown in), on its
    // own thread; again only when the focus moves to another of ours.
    // SAFETY: a plain query.
    let foreground = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    if foreground == hwnd && RAW_WINDOW.swap(hwnd as usize, Ordering::Relaxed) != hwnd as usize {
        register_raw(hwnd);
    }
    if message == WM_INPUT && CAPTURED.load(Ordering::Relaxed) {
        raw_input(lparam);
    }
}

fn register_raw(hwnd: *mut std::ffi::c_void) {
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RegisterRawInputDevices};
    // The mouse (generic desktop page, usage 2), its messages to `hwnd`.
    let rid = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x02, dwFlags: 0, hwndTarget: hwnd };
    // SAFETY: one device entry for a window of this process, on its thread.
    if unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 {
        tracing::warn!(error = %std::io::Error::last_os_error(), "mouse aiming: raw mouse input not registered");
    } else {
        tracing::info!("mouse aiming: raw mouse input registered on the game window");
    }
}

fn raw_input(lparam: isize) {
    use windows_sys::Win32::UI::Input::{
        GetRawInputData, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTHEADER, RID_INPUT, RIM_TYPEMOUSE,
    };
    let mut buf = [0u64; 8];
    let mut size = size_of_val(&buf) as u32;
    // SAFETY: a buffer as large as a mouse's RAWINPUT (48 bytes on x64).
    let read = unsafe {
        GetRawInputData(lparam as HRAWINPUT, RID_INPUT, buf.as_mut_ptr().cast(), &mut size, size_of::<RAWINPUTHEADER>() as u32)
    };
    if read == u32::MAX || (read as usize) < size_of::<RAWINPUTHEADER>() {
        return;
    }
    // SAFETY: aligned, and at least the header was read.
    let raw = unsafe { &*(buf.as_ptr() as *const RAWINPUT) };
    if raw.header.dwType != RIM_TYPEMOUSE {
        return;
    }
    // SAFETY: a mouse's input.
    let mouse = unsafe { &raw.data.mouse };
    // Relative motion only (a tablet's absolute positions are left out).
    if mouse.usFlags & MOUSE_MOVE_ABSOLUTE as u16 == 0 {
        if mouse.lLastX != 0 || mouse.lLastY != 0 {
            crate::vehicle::note_mouse_motion();
        }
        // Require at least 4 raw counts in a single packet so nudging the desk
        // does not switch live prompts back to keyboard/mouse.
        if mouse.lLastX.saturating_abs().saturating_add(mouse.lLastY.saturating_abs()) >= 4 {
            crate::modules::gameinput::note_input(crate::modules::gameinput::LastInput::KeyboardMouse);
        }
        note_moved(mouse.lLastX, mouse.lLastY);
        crate::native::add_motion(mouse.lLastX, mouse.lLastY);
        if STICK_ROUTED.load(Ordering::Relaxed) {
            STICK_DELTA.add(mouse.lLastX, mouse.lLastY);
        } else {
            // Serialize the pair of writes with the drain in take_delta.
            let _guard = larp_gpu::framewarp::active()
                .then(|| LATCH.lock().unwrap_or_else(|e| e.into_inner()));
            RAW_DELTA.add(mouse.lLastX, mouse.lLastY, now_us());
            larp_gpu::framewarp::record_mouse_counts(mouse.lLastX, mouse.lLastY);
        }
    }
}

/// Whether a HUD component of `hash` shows, in the HUD manager's sorted
/// table (`entries`, `count` 16-byte entries), as the title's
/// `0x1452295a0` judges it.
///
/// # Safety
/// `entries` points at `count` entries of the live table.
unsafe fn hud_comp_visible(base: usize, entries: u64, count: usize, hash: u32) -> bool {
    let (mut lo, mut hi) = (0usize, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let entry = entries + (mid * 16) as u64;
        // SAFETY: inside the table (the caller).
        let entry_hash = unsafe { (entry as *const u32).read_unaligned() };
        match entry_hash.cmp(&hash) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => {
                // SAFETY: pointers checked before each read.
                unsafe {
                    let comp = ((entry + 8) as *const u64).read_unaligned();
                    if !ptr_ok(comp) {
                        return false;
                    }
                    let vtbl = (comp as *const u64).read_unaligned();
                    if !ptr_ok(vtbl) || ((vtbl + 0x28) as *const u64).read_unaligned() != (base + HUD_STD_STATE_VFN) as u64 {
                        return false;
                    }
                    if ((comp + 0x3a) as *const u8).read() != 2 || ((comp + 0x38) as *const u16).read_unaligned() != 0 {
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

/// The HUD manager's table: (entries, count), where it reads.
///
/// # Safety
/// `base` is the title's image of [`BUILD`].
unsafe fn hud_table(base: usize) -> Option<(u64, usize)> {
    // SAFETY: the image's data (the caller), pointers checked.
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

/// The weapon / equipment / radio wheel shows (and no pause or shop menu).
pub fn radial_wheel_active() -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || map_active() {
        return false;
    }
    // SAFETY: `BASE` is set only for the image of [`BUILD`].
    unsafe {
        let byte = |rva: usize| *((base + rva) as *const u8);
        if byte(UI_FRONTEND_ACTIVE) != 0
            || byte(USER_PAUSE) != 0
            || byte(MENU_PAUSE) != 0
            || byte(SYS_PAUSE) != 0
            || ((base + LOCAL_PLAYER) as *const u64).read_unaligned() == 0
        {
            return false;
        }
        let Some((entries, count)) = hud_table(base) else { return false };
        if hud_comp_visible(base, entries, count, HUD_PAUSE_MENU) || hud_comp_visible(base, entries, count, HUD_SHOP_MENU) {
            return false;
        }
        hud_comp_visible(base, entries, count, HUD_QUICK_SELECT)
    }
}

/// Why the mouse is not the look's now, of the title's screens: frontend,
/// pause, no player yet, the pause or shop menu, a modal; `None` in the
/// world (the weapon wheel included).
pub fn menu_or_paused() -> Option<&'static str> {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return None;
    }
    if map_active() {
        return Some("map");
    }
    // SAFETY: `BASE` is set only for the image of [`BUILD`].
    unsafe {
        let byte = |rva: usize| *((base + rva) as *const u8);
        if byte(UI_FRONTEND_ACTIVE) != 0 {
            return Some("frontend");
        }
        if byte(USER_PAUSE) != 0 {
            return Some("user_pause");
        }
        if byte(MENU_PAUSE) != 0 {
            return Some("menu_pause");
        }
        if byte(SYS_PAUSE) != 0 {
            return Some("sys_pause");
        }
        if ((base + LOCAL_PLAYER) as *const u64).read_unaligned() == 0 {
            return Some("no_local_player");
        }
        if let Some((entries, count)) = hud_table(base) {
            if hud_comp_visible(base, entries, count, HUD_PAUSE_MENU) {
                return Some("pause_menu");
            }
            if hud_comp_visible(base, entries, count, HUD_SHOP_MENU) {
                return Some("shop_menu");
            }
            if hud_comp_visible(base, entries, count, HUD_QUICK_SELECT) {
                return None;
            }
        }
        if ((base + EXTRA_PAUSE) as *const u32).read_unaligned() != 0 {
            return Some("extra_pause");
        }
        let modal = ((base + UI_MODAL_MGR) as *const u64).read_unaligned();
        if ptr_ok(modal) && ((modal + 0x14) as *const u32).read_unaligned() != 0 {
            return Some("modal");
        }
    }
    None
}

// ---- The map and the menus (Darner's map and fwui hooks) ----

const MAP_MGR: usize = 0x074f_c260;
const MAP_INPUT_HANDLER_VTABLE: usize = 0x061b_ae50;
const MAP_UPDATE_ENTRY: usize = 0x0232_2ea0;
const MAP_UPDATE_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
const MAP_BIND_INPUT: usize = 0x0232_3df0;
const MAP_BIND_PROLOGUE: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x40];
const MAP_UNBIND_INPUT: usize = 0x0232_2a20;
const MAP_UNBIND_PROLOGUE: [u8; 5] = [0x56, 0x48, 0x83, 0xec, 0x20];
const MAP_UNBIND_CHECK: [u8; 10] = [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x83, 0x79, 0x48, 0x00];
const MAP_DTOR_ENTRY: usize = 0x0232_2dc0;
const MAP_DTOR_PROLOGUE: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28];
const MAP_GET_CAM_SITE: usize = 0x0232_2ec3;
const MAP_GET_CAM_TARGET: usize = 0x0232_4020;
const MAP_CENTER_CURSOR_SITE: usize = 0x0232_3392;
/// The places the look's and the map's hooks go, with the title's own code there ([`crate::builtin`]).
pub(crate) const ENTRIES: [crate::builtin::Entry; 5] = [
    (LOOK_PULL, &LOOK_PULL_PROLOGUE),
    (MAP_UPDATE_ENTRY, &MAP_UPDATE_PROLOGUE),
    (MAP_BIND_INPUT, &MAP_BIND_PROLOGUE),
    (MAP_UNBIND_INPUT, &MAP_UNBIND_CHECK),
    (MAP_DTOR_ENTRY, &MAP_DTOR_PROLOGUE),
];
pub(crate) const CALLS: [crate::builtin::Call; 2] =
    [(MAP_GET_CAM_SITE, MAP_GET_CAM_TARGET), (MAP_CENTER_CURSOR_SITE, MAP_SET_CURSOR_NORM)];
const MAP_ADD_TARGET_DELTA: usize = 0x022d_aac0;
const MAP_ADD_TARGET_DELTA_PROLOGUE: [u8; 5] = [0x56, 0x48, 0x83, 0xec, 0x60];
const MAP_ZOOM_STEP_PIVOT: usize = 0x022d_af20;
const MAP_ZOOM_STEP_PIVOT_PROLOGUE: [u8; 12] = [0x48, 0x83, 0xec, 0x28, 0x48, 0x83, 0xb9, 0xc0, 0x01, 0x00, 0x00, 0x00];
const MAP_SCREEN_NORM_TO_WORLD: usize = 0x022d_a8c0;
const MAP_SCREEN_NORM_TO_WORLD_PROLOGUE: [u8; 8] = [0x56, 0x48, 0x83, 0xec, 0x30, 0x48, 0x89, 0xce];
const MAP_SET_INTERIOR_MODE: usize = 0x022d_a980;
const MAP_SET_INTERIOR_MODE_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x48];
const MAP_ON_DRAG_POST: usize = 0x022c_9be0;
const MAP_ON_DRAG_POST_PROLOGUE: [u8; 8] = [0x56, 0x48, 0x83, 0xec, 0x40, 0xc4, 0xe2, 0x79];
const MAP_SET_CURSOR_NORM: usize = 0x0232_46d0;
const MAP_SET_CURSOR_NORM_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x50, 0xc5];
const MAP_INIT_CURSOR: usize = 0x0232_4060;
const MAP_INIT_CURSOR_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x48, 0x48, 0x89];
const MAP_SET_CURSOR_ACTIVE: usize = 0x0232_40c0;
const MAP_SET_CURSOR_ACTIVE_PROLOGUE: [u8; 8] = [0x48, 0x81, 0xc1, 0x59, 0x01, 0x00, 0x00, 0x45];
const MAP_MARK_PANNED: usize = 0x0232_4120;
const MAP_MARK_PANNED_PROLOGUE: [u8; 8] = [0x38, 0x91, 0x5b, 0x01, 0x00, 0x00, 0x75, 0x01];
const MAP_MGR_RESET_IDLE: usize = 0x022d_dfc0;
const MAP_MGR_RESET_IDLE_PROLOGUE: [u8; 8] = [0xc7, 0x81, 0xb8, 0x04, 0x00, 0x00, 0x00, 0x00];
/// Turns the map by so many degrees (camera, degrees), within its limits for the zoom, and not while
/// it is locked to the north: the right stick's own way in.
const MAP_ADD_HEADING: usize = 0x022d_adb0;
const MAP_ADD_HEADING_PROLOGUE: [u8; 16] = [0xc5, 0xf2, 0x58, 0x89, 0x38, 0x02, 0x00, 0x00, 0x41, 0xb0, 0x01, 0xe9, 0x00, 0xc4, 0xfe, 0xff];
/// Tilts the map while the stick is up or down (camera, the stick); it goes back on its own.
const MAP_TILT: usize = 0x022d_adc0;
const MAP_TILT_PROLOGUE: [u8; 16] = [0x48, 0x83, 0xec, 0x18, 0xc5, 0xf8, 0x29, 0x34, 0x24, 0x80, 0xb9, 0x6d, 0x04, 0x00, 0x00, 0x00];
/// The map counts as open this long after its handler last updated.
const MAP_UPDATE_STALE_US: u64 = 250_000;
/// Map drag: Darner's default 2.5, at which the map follows the cursor 1:1.
const MAP_DRAG_SENS: f32 = 2.5;

const UI_SCREENS_LOOP: usize = 0x022b_f310;
const UI_SCREENS_LOOP_PROLOGUE: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20];
/// The tab bar of Settings and of the map's pages, and one of its tabs.
const TAB_BAR_VTABLE: u64 = 0x0631_49a0;
const TAB_VTABLE: u64 = 0x0631_4590;
/// A tab bar goes to a tab: `rcx` the bar, `edx` the tab's index, `r8b` whether
/// it lies to the right. The title calls it for each press of a bumper.
const TAB_BAR_SELECT: usize = 0x02a2_eb70;
/// `push r14; push rsi; push rdi; push rbx`.
const TAB_BAR_SELECT_PROLOGUE: [u8; 5] = [0x41, 0x56, 0x56, 0x57, 0x53];
static TAB_BAR_SELECT_OK: AtomicBool = AtomicBool::new(false);
const FWUI_GET_BOUNDS: usize = 0x0108_abf0;
const FWUI_GET_BOUNDS_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x40, 0x48];
const FWUI_IS_FOCUSABLE_1: usize = 0x0232_f250;
const FWUI_IS_FOCUSABLE_1_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d];
const FWUI_IS_FOCUSABLE_2: usize = 0x02a2_95f0;
const FWUI_IS_FOCUSABLE_2_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d];
const FWUI_DYN_LIST_WIDGET: usize = 0x008e_84e0;
const FWUI_DYN_LIST_WIDGET_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d];
const FWUI_LIST_ITEM_ID0: usize = 0x02a2_bc50;
const FWUI_LIST_ITEM_ID0_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x89, 0xd6];
const FWUI_CTRL_PROCESS_FOCUS: usize = 0x0232_e580;
const FWUI_CTRL_PROCESS_FOCUS_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57];
const FWUI_CTRL_SET_TARGET: usize = 0x0232_f300;
const FWUI_CTRL_SET_TARGET_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
/// A box that scrolls its one child: lists, galleries, the cards of Progress.
/// Its position (x, y: how far the child is pushed out) is at `SCROLL_AT`.
const SCROLL_BOX_VTABLE: u64 = 0x0631_1fe0;
const SCROLL_AT: u64 = 0x3b0;
/// Scrolls a box to a position (`rcx` the box, `rdx` x and y, `r8b` whether it
/// glides there); it also drops a scroll the box still had to do.
const SCROLL_TO: usize = 0x02a3_c3c0;
const SCROLL_TO_PROLOGUE: [u8; 10] = [0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x30];
static SCROLL_TO_OK: AtomicBool = AtomicBool::new(false);
/// `box -> bool`: a box is at its top at 0. Else (Brief's text) 0 is its bottom, and its top is at
/// minus what it can scroll (the title's clamp, `0x585ea80`).
const SCROLL_FROM_TOP: usize = 0x0585_eaf0;
const SCROLL_FROM_TOP_PROLOGUE: [u8; 11] = [0x48, 0x83, 0xec, 0x28, 0x48, 0x8b, 0x89, 0xe8, 0x00, 0x00, 0x00];
static SCROLL_FROM_TOP_OK: AtomicBool = AtomicBool::new(false);
/// Scrolls a box (`rcx`) until an item shows (`rdx`: its path, the ids' address and their count), or has a later
/// frame do it. With no item of that path it only forgets the one it waits for.
const SCROLL_TO_ITEM: usize = 0x02a3_f3b0;
const SCROLL_TO_ITEM_PROLOGUE: [u8; 12] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28];
static SCROLL_TO_ITEM_OK: AtomicBool = AtomicBool::new(false);
/// The thread on which the mouse gives a row the focus now, 0 for none.
static MOUSE_FOCUSES: AtomicU32 = AtomicU32::new(0);

/// The title scrolls a box to the row that takes the focus. Not when the mouse gave it: the row is already
/// under the cursor, and the list would move away from there.
unsafe extern "C" fn scroll_to_item(regs: *mut Regs) {
    static NO_ITEM: [u64; 2] = [0; 2];
    if MOUSE_FOCUSES.load(Ordering::Relaxed) == this_thread() {
        // SAFETY: `callhook`'s saved registers; a path of no ids.
        unsafe { (*regs).rdx = NO_ITEM.as_ptr() as u64 };
    }
    // One function can be hooked only once: the phone's lists have their say here.
    // SAFETY: the same registers.
    unsafe { phone::on_show_item(regs) };
}
const FWUI_MGR_PROCESS_FOCUS: usize = 0x02a2_8670;
const FWUI_MGR_PROCESS_FOCUS_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53];
const FWUI_MGR_SET_TARGET: usize = 0x02a2_8820;
const FWUI_MGR_SET_TARGET_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57];

static MAP_CAM_AFTER: AtomicUsize = AtomicUsize::new(0);
static LIVE_MAP_HANDLER: AtomicUsize = AtomicUsize::new(0);
static LIVE_MAP_CAM: AtomicUsize = AtomicUsize::new(0);
static LAST_MAP_UPDATE_US: AtomicU64 = AtomicU64::new(0);
static MAP_HOOKED: AtomicBool = AtomicBool::new(false);
static MAP_ZOOM_HOOKED: AtomicBool = AtomicBool::new(false);
static MAP_HELPERS_OK: AtomicBool = AtomicBool::new(false);
/// The map's own turn and tilt are the code expected.
static MAP_TURN_OK: AtomicBool = AtomicBool::new(false);
static MAP_RAYCAST_OK: AtomicBool = AtomicBool::new(false);
static LOGGED_MAP: AtomicBool = AtomicBool::new(false);
/// The menus' and the map's mouse is on (`MenuMouse`, its hooks tried).
static MENUS_ON: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Active `get_map_cam` calls from the map's update on this thread: the real return.
    static MAP_CAM_CALLS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

use crate::modules::gameinput::menumouse::{self as mm, UiMode};

/// What the mouse is for now: the map, a menu, or the world (also with F10
/// open, or without the hooks).
pub fn ui_mode() -> UiMode {
    if !MENUS_ON.load(Ordering::Relaxed) || crate::modules::gameinput::f10_open() {
        return UiMode::None;
    }
    // Photo mode's menu is worked with the keys: the mouse is its camera's.
    if crate::native::photo_mode() {
        return UiMode::None;
    }
    // A shop's menu likewise: the mouse turns its camera, its keys work the menu.
    if crate::native::shop_menu() {
        return UiMode::None;
    }
    if map_active() {
        return UiMode::Map;
    }
    if menu_or_paused().is_some() { UiMode::Menu } else { UiMode::None }
}

/// The wheel zooms the map about the cursor (else the triggers zoom it).
pub fn map_zoom_hooked() -> bool {
    MAP_ZOOM_HOOKED.load(Ordering::Relaxed)
}

fn image_bytes(base: usize, rva: usize, n: usize) -> &'static [u8] {
    // SAFETY: inside the image of [`BUILD`] (its offsets).
    unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) }
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct Vec4([f32; 4]);

#[repr(C)]
struct HitTarget {
    widget: u64,
    slot_idx: i32,
    sub_idx: i32,
    item_id0: i32,
    item_id1: i32,
}

impl HitTarget {
    fn widget(widget: u64) -> Self {
        Self { widget, slot_idx: -1, sub_idx: -1, item_id0: -1, item_id1: -1 }
    }
}

unsafe fn widget_from_holder(holder: u64) -> Option<u64> {
    if !ptr_ok(holder) {
        return None;
    }
    // SAFETY: a widget holder (`0x14530dc70` reads `+0x10`).
    let w = unsafe { ((holder + 0x10) as *const u64).read_unaligned() };
    ptr_ok(w).then_some(w)
}

unsafe fn widget_visible(w: u64) -> bool {
    if !ptr_ok(w) {
        return false;
    }
    // SAFETY: an `fwuiWidget`; as `0x14530e200` reads its visibility.
    unsafe {
        ptr_ok((w as *const u64).read_unaligned())
            && ((w + 0x148) as *const u32).read_unaligned() & 0x400 == 0
            && ((w + 0x153) as *const u8).read() == 1
            && ((w + 0x155) as *const u8).read() == 1
    }
}

unsafe fn map_handler_bound(base: usize, handler: u64) -> bool {
    if base == 0 || !ptr_ok(handler) {
        return false;
    }
    // SAFETY: checked pointer; the handler's vtable, its behaviour active
    // (`+0x3c`) and its input bound (`+0x48`).
    unsafe {
        (handler as *const u64).read_unaligned() == (base + MAP_INPUT_HANDLER_VTABLE) as u64
            && ((handler + 0x3c) as *const u8).read() != 0
            && ptr_ok(((handler + 0x48) as *const u64).read_unaligned())
    }
}

unsafe fn map_active_at(base: usize, handler: u64, cam: u64, recent: bool) -> bool {
    // SAFETY: the handler checked first; the camera a visible widget with a viewport.
    unsafe {
        if !recent || !map_handler_bound(base, handler) {
            return false;
        }
        let cam = if ptr_ok(cam) && cam & 0x0f == 0 {
            cam
        } else {
            match widget_from_holder(((handler + 0x30) as *const u64).read_unaligned()) {
                Some(c) => c,
                None => return false,
            }
        };
        widget_visible(cam) && ptr_ok(((cam + 0x1c0) as *const u64).read_unaligned())
    }
}

/// The title's map is open and updating.
pub fn map_active() -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !MAP_HOOKED.load(Ordering::Relaxed) {
        return false;
    }
    let last = LAST_MAP_UPDATE_US.load(Ordering::Acquire);
    let recent = last != 0 && now_us().saturating_sub(last) <= MAP_UPDATE_STALE_US;
    // SAFETY: the image of [`BUILD`].
    unsafe {
        map_active_at(
            base,
            LIVE_MAP_HANDLER.load(Ordering::Acquire) as u64,
            LIVE_MAP_CAM.load(Ordering::Acquire) as u64,
            recent,
        )
    }
}

fn forget_map() {
    LIVE_MAP_HANDLER.store(0, Ordering::Release);
    LIVE_MAP_CAM.store(0, Ordering::Release);
    LAST_MAP_UPDATE_US.store(0, Ordering::Release);
    mm::set_map_cursor_active(false);
}

unsafe extern "C" fn map_update_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers.
    let handler = unsafe { (*regs).rcx };
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: checked pointers.
    unsafe {
        if base == 0
            || !ptr_ok(handler)
            || (handler as *const u64).read_unaligned() != (base + MAP_INPUT_HANDLER_VTABLE) as u64
        {
            return;
        }
        if map_handler_bound(base, handler) {
            LIVE_MAP_HANDLER.store(handler as usize, Ordering::Release);
            LAST_MAP_UPDATE_US.store(now_us().max(1), Ordering::Release);
        } else if LIVE_MAP_HANDLER.load(Ordering::Relaxed) == handler as usize {
            forget_map();
        }
    }
}

unsafe extern "C" fn map_bind_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers.
    let handler = unsafe { (*regs).rcx };
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: checked pointers.
    unsafe {
        if !map_handler_bound(base, handler) {
            return;
        }
        LIVE_MAP_HANDLER.store(handler as usize, Ordering::Release);
        LAST_MAP_UPDATE_US.store(now_us().max(1), Ordering::Release);
        if let Some(cam) = widget_from_holder(((handler + 0x30) as *const u64).read_unaligned())
            && cam & 0x0f == 0
        {
            LIVE_MAP_CAM.store(cam as usize, Ordering::Release);
        }
    }
}

unsafe extern "C" fn map_unbound(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers.
    let handler = unsafe { (*regs).rcx as usize };
    if handler != 0 && LIVE_MAP_HANDLER.load(Ordering::Acquire) == handler {
        forget_map();
    }
}

/// Where the map's own cursor does not show, for the arrow on the bar of the tabs.
const OFF_SCREEN: [f32; 2] = [-1.0, -1.0];

/// Where the title centres its map's cursor (x and y, `f32` bits), 0 until it did.
static MAP_MIDDLE: AtomicU64 = AtomicU64::new(0);

/// The map re-centres its cursor (`call MAP_SET_CURSOR_NORM` at
/// `0x142323392`): to the mouse's, while the mouse has the map.
unsafe extern "C" fn map_center_cursor_before(regs: *mut Regs) {
    if ui_mode() != UiMode::Map || !mm::map_cursor_active() {
        return;
    }
    // SAFETY: `callhook`'s saved registers.
    let regs = unsafe { &*regs };
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !ptr_ok(regs.rcx) || !ptr_ok(regs.rdx) {
        return;
    }
    // SAFETY: `rdx` the call's cursor buffer (`[f32; 4]` on its stack).
    unsafe {
        let middle = (regs.rdx as *const [f32; 2]).read_unaligned();
        MAP_MIDDLE.store(u64::from(middle[0].to_bits()) | u64::from(middle[1].to_bits()) << 32, Ordering::Relaxed);
        // On the lists: the title's own place, where the location picked there is.
        if over_map_list(mm::cursor_norm()) {
            return;
        }
        if on_tab_bar(mm::cursor_norm()[1]) {
            (regs.rdx as *mut [f32; 2]).write_unaligned(OFF_SCREEN);
            return;
        }
        (regs.rdx as *mut [f32; 2]).write_unaligned(mm::cursor_norm());
        if MAP_HELPERS_OK.load(Ordering::Relaxed) && ((regs.rcx + 0x159) as *const u8).read() == 0 {
            let set_active: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
            set_active(regs.rcx, 1);
        }
    }
}

unsafe extern "C" fn map_get_cam_before(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers and return slot.
    let regs = unsafe { &mut *regs };
    MAP_CAM_CALLS.with(|c| c.borrow_mut().push(regs.ret));
    regs.ret = MAP_CAM_AFTER.load(Ordering::Relaxed) as u64;
}

unsafe fn ensure_map_cursor(base: usize, handler: u64) {
    if !MAP_HELPERS_OK.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: a live handler on the map's thread; as `0x1423237a6` starts its cursor.
    unsafe {
        if ((handler + 0x159) as *const u8).read() == 0 {
            let init: unsafe extern "C" fn(u64) = std::mem::transmute(base + MAP_INIT_CURSOR);
            let set_active: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
            init(handler);
            set_active(handler, 1);
        }
    }
}

unsafe fn after_pan_or_zoom(base: usize, handler: u64, cam: u64) {
    if !MAP_HELPERS_OK.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: live handler and camera; the helpers' prologues checked.
    unsafe {
        ((cam + 0x48b) as *mut u8).write(2);
        let on_drag_post: unsafe extern "C" fn(u64) = std::mem::transmute(base + MAP_ON_DRAG_POST);
        on_drag_post(cam);
        let mgr = ((base + MAP_MGR) as *const u64).read_unaligned();
        if ptr_ok(mgr) {
            let reset_idle: unsafe extern "C" fn(u64) = std::mem::transmute(base + MAP_MGR_RESET_IDLE);
            reset_idle(mgr);
        }
        let mark_panned: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + MAP_MARK_PANNED);
        mark_panned(handler, 1);
    }
}

unsafe fn cancel_pan_lerp(cam: u64) {
    // SAFETY: a live camera.
    unsafe {
        if ((cam + 0x350) as *const u32).read_unaligned() != 0 {
            ((cam + 0x350) as *mut u32).write_unaligned(0);
            ((cam + 0x478) as *mut u32).write_unaligned(0);
        }
    }
}

/// A drag as the world's motion under the cursor: both cursor points cast
/// onto the map's plane.
unsafe fn drag_world_delta(base: usize, cam: u64, step: mm::DragStep) -> Option<[f32; 2]> {
    if !MAP_RAYCAST_OK.load(Ordering::Relaxed) || step.prev_norm == step.cur_norm {
        return None;
    }
    let safe = |p: [f32; 2]| (0.02..=0.98).contains(&p[0]) && (0.12..=0.98).contains(&p[1]);
    let (a, b) = if safe(step.prev_norm) && safe(step.cur_norm) {
        (step.prev_norm, step.cur_norm)
    } else {
        let dx = (step.cur_norm[0] - step.prev_norm[0]).clamp(-0.8, 0.8);
        let dy = (step.cur_norm[1] - step.prev_norm[1]).clamp(-0.7, 0.7);
        ([0.5 - 0.5 * dx, 0.5 - 0.5 * dy], [0.5 + 0.5 * dx, 0.5 + 0.5 * dy])
    };
    // SAFETY: a live camera; the cast's prologue checked.
    unsafe {
        let viewport = ((cam + 0x1c0) as *const u64).read_unaligned();
        let plane = ((cam + 0x308) as *const f32).read_unaligned();
        if !ptr_ok(viewport) || !plane.is_finite() {
            return None;
        }
        let to_world: unsafe extern "C" fn(u64, *const [f32; 4], f32, *mut [f32; 4]) -> u8 =
            std::mem::transmute(base + MAP_SCREEN_NORM_TO_WORLD);
        let (pa, pb) = (Vec4([a[0], a[1], 0.0, 0.0]), Vec4([b[0], b[1], 0.0, 0.0]));
        let (mut wa, mut wb) = (Vec4([f32::NAN; 4]), Vec4([f32::NAN; 4]));
        if to_world(viewport, &pa.0, plane, &mut wa.0) == 0 || to_world(viewport, &pb.0, plane, &mut wb.0) == 0 {
            return None;
        }
        let k = MAP_DRAG_SENS / 2.5;
        let (dx, dy) = ((wa.0[0] - wb.0[0]) * k, (wa.0[1] - wb.0[1]) * k);
        (dx.is_finite() && dy.is_finite() && (dx != 0.0 || dy != 0.0) && dx.hypot(dy) <= 8_000.0).then_some([dx, dy])
    }
}

/// Without the cast: pixels rotated by the map's heading over its zoom.
fn drag_pixels_delta(dx: i32, dy: i32, heading_deg: f32, zoom: f32) -> [f32; 2] {
    let (u, v) = (-(dx as f32), dy as f32);
    let zoom = if zoom.is_finite() && zoom > 0.05 { zoom } else { 1.0 };
    let (s, c) = if heading_deg.is_finite() { heading_deg.to_radians().sin_cos() } else { (0.0, 1.0) };
    let k = MAP_DRAG_SENS / zoom;
    [(u * c + v * s) * k, (v * c - u * s) * k]
}

unsafe extern "C" fn map_cam_returned(rax: u64, slot: *mut u64) {
    let Some(ret) = MAP_CAM_CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    // SAFETY: the stub's return-address slot.
    unsafe { *slot = ret };
    let base = BASE.load(Ordering::Acquire);
    let handler = LIVE_MAP_HANDLER.load(Ordering::Acquire) as u64;
    let cam = rax;
    // SAFETY: pointers checked before the map's state is read.
    if base == 0 || !ptr_ok(cam) || cam & 0x0f != 0 || !unsafe { map_active_at(base, handler, cam, true) } {
        let _ = (mm::take_drag(), mm::take_zoom_wheel(), mm::take_turn());
        return;
    }
    LIVE_MAP_CAM.store(cam as usize, Ordering::Release);
    LAST_MAP_UPDATE_US.store(now_us().max(1), Ordering::Release);
    if !LOGGED_MAP.swap(true, Ordering::Relaxed) {
        tracing::info!("menu mouse: the map is open, its cursor follows the mouse");
    }
    if ui_mode() != UiMode::Map {
        let _ = (mm::take_drag(), mm::take_zoom_wheel(), mm::take_turn());
        return;
    }
    // Opening: what is queued waits.
    // SAFETY: a live camera.
    if unsafe { ((cam + 0x450) as *const u32).read_unaligned() } != 0 {
        return;
    }
    let drag = mm::take_drag();
    let wheel = mm::take_zoom_wheel();
    let turn = mm::take_turn();
    let turns = turn != mm::Turn::default() && MAP_TURN_OK.load(Ordering::Relaxed);
    let on_list = over_map_list(mm::cursor_norm());
    // On the lists at the left the click is theirs: the map's own cursor does not come along under them, it
    // goes back to the middle, where the title brings the location picked there. A click pins what is under it.
    static WAS_ON_LIST: AtomicBool = AtomicBool::new(false);
    if !WAS_ON_LIST.swap(on_list, Ordering::Relaxed) && on_list && mm::map_cursor_active() && MAP_HELPERS_OK.load(Ordering::Relaxed) {
        let middle = MAP_MIDDLE.load(Ordering::Relaxed);
        let middle = if middle == 0 { [0.5, 0.5] } else { [f32::from_bits(middle as u32), f32::from_bits((middle >> 32) as u32)] };
        tracing::debug!(?middle, "menu mouse: on the map's lists, its own cursor goes to the middle");
        // SAFETY: a live handler on the map's thread; the prologue checked at install.
        unsafe {
            let set_norm: unsafe extern "C" fn(u64, *const [f32; 2]) = std::mem::transmute(base + MAP_SET_CURSOR_NORM);
            set_norm(handler, &middle);
        }
    }
    let on_bar = on_tab_bar(mm::cursor_norm()[1]);
    if on_bar && mm::map_cursor_active() && MAP_HELPERS_OK.load(Ordering::Relaxed) {
        // SAFETY: a live handler on the map's thread; the prologue checked at install. The place the map
        // reads (+0xa8) stays the last one on it.
        unsafe {
            let place = (handler + 0xa8) as *mut [f32; 2];
            let was = place.read_unaligned();
            let set_norm: unsafe extern "C" fn(u64, *const [f32; 2]) = std::mem::transmute(base + MAP_SET_CURSOR_NORM);
            set_norm(handler, &OFF_SCREEN);
            place.write_unaligned(if was[0] >= 0.0 { was } else { [0.5, 0.5] });
        }
    }
    let follow = mm::map_cursor_active() && !on_list && !on_bar;
    if !follow && drag.is_none() && wheel == 0 && !turns {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: handler and camera live on this, the map's, thread; every
        // function called had its prologue checked at install.
        unsafe {
            if follow && MAP_HELPERS_OK.load(Ordering::Relaxed) {
                ensure_map_cursor(base, handler);
                // Not locked onto a blip or pulled toward one while the mouse points.
                ((cam + 0x48b) as *mut u8).write(2);
                let norm = mm::cursor_norm();
                let set_norm: unsafe extern "C" fn(u64, *const [f32; 2]) =
                    std::mem::transmute(base + MAP_SET_CURSOR_NORM);
                let set_active: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
                set_norm(handler, &norm);
                set_active(handler, 1);
            }
            if let Some(step) = drag {
                ensure_map_cursor(base, handler);
                cancel_pan_lerp(cam);
                let delta = drag_world_delta(base, cam, step).unwrap_or_else(|| {
                    let heading = ((cam + 0x238) as *const f32).read_unaligned();
                    let zoom = ((cam + 0x314) as *const f32).read_unaligned();
                    drag_pixels_delta(step.dx_px, step.dy_px, heading, zoom)
                });
                if delta.iter().all(|d| d.is_finite()) && delta != [0.0, 0.0] {
                    let d = Vec4([delta[0], delta[1], 0.0, 0.0]);
                    let add: unsafe extern "C" fn(u64, *const [f32; 4]) -> u8 =
                        std::mem::transmute(base + MAP_ADD_TARGET_DELTA);
                    let _ = add(cam, &d.0);
                    after_pan_or_zoom(base, handler, cam);
                }
            }
            if turns {
                // As the title does with the right stick (`0x142323941`).
                if turn.degrees != 0.0 {
                    static LOGGED: AtomicBool = AtomicBool::new(false);
                    let add: unsafe extern "C" fn(u64, f32) -> u8 = std::mem::transmute(base + MAP_ADD_HEADING);
                    let moved = add(cam, turn.degrees) != 0;
                    if moved && MAP_HELPERS_OK.load(Ordering::Relaxed) {
                        let mark_panned: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + MAP_MARK_PANNED);
                        mark_panned(handler, 1);
                    }
                    if !LOGGED.swap(true, Ordering::Relaxed) {
                        tracing::info!(moved, degrees = turn.degrees, "menu mouse: the right button turns the map");
                    }
                }
                if turn.tilt != 0.0 {
                    let tilt: unsafe extern "C" fn(u64, f32) -> u8 = std::mem::transmute(base + MAP_TILT);
                    tilt(cam, turn.tilt);
                    // Where the stick's up / down is kept for the update, which tilts back once it is 0.
                    ((handler + 0x8c) as *mut f32).write_unaligned(turn.tilt);
                }
            }
            if wheel != 0 && MAP_ZOOM_HOOKED.load(Ordering::Relaxed) {
                ensure_map_cursor(base, handler);
                cancel_pan_lerp(cam);
                if ((cam + 0x3cc) as *const u8).read() != 0 {
                    // An interior's map: out of it on a wheel down (unless the title locks it).
                    let mgr = ((base + MAP_MGR) as *const u64).read_unaligned();
                    let locked = ptr_ok(mgr) && ((mgr + 0x486) as *const u8).read() != 0;
                    if wheel < 0 && !locked && MAP_HELPERS_OK.load(Ordering::Relaxed) {
                        let set_interior: unsafe extern "C" fn(u64, u8, u8) =
                            std::mem::transmute(base + MAP_SET_INTERIOR_MODE);
                        let set_active: unsafe extern "C" fn(u64, u8) =
                            std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
                        set_interior(cam, 0, 1);
                        set_active(handler, 1);
                        after_pan_or_zoom(base, handler, cam);
                    }
                } else {
                    let factor = 1.24_f32.powf((wheel as f32 / 120.0).clamp(-12.0, 12.0));
                    if factor.is_finite() && factor > 0.0 {
                        let [x, y] = mm::cursor_norm();
                        let pivot = Vec4([x, y, 0.0, 0.0]);
                        let zoom: unsafe extern "C" fn(u64, f32, *const [f32; 4]) -> u8 =
                            std::mem::transmute(base + MAP_ZOOM_STEP_PIVOT);
                        let _ = zoom(cam, factor, &pivot.0);
                        after_pan_or_zoom(base, handler, cam);
                    }
                }
            }
        }
    });
}

unsafe fn focus_input_active(node: u64) -> bool {
    // SAFETY: checked pointers; as `0x14232f2f0`.
    unsafe {
        ptr_ok(node) && {
            let p = ((node + 0x48) as *const u64).read_unaligned();
            ptr_ok(p) && ((p + 0x20) as *const u8).read() != 0
        }
    }
}

unsafe fn top_root_widget(mut w: u64) -> u64 {
    for _ in 0..16 {
        // SAFETY: checked pointers; the parent at `+0x70`.
        let parent = unsafe { ((w + 0x70) as *const u64).read_unaligned() };
        if !ptr_ok(parent) || parent == w {
            break;
        }
        w = parent;
    }
    w
}

unsafe fn widget_bounds(base: usize, w: u64) -> Option<[f32; 4]> {
    let mut rect = Vec4::default();
    // SAFETY: a live widget; the prologue checked.
    unsafe {
        let get: unsafe extern "C" fn(u64, *mut [f32; 4]) = std::mem::transmute(base + FWUI_GET_BOUNDS);
        get(w, &mut rect.0);
    }
    (rect.0.iter().all(|v| v.is_finite()) && rect.0[2] > 1e-4 && rect.0[3] > 1e-4).then_some(rect.0)
}

/// The area of `rect` (x, y, w, h) if it holds the point.
fn rect_area_at(rect: [f32; 4], px: f32, py: f32) -> Option<f32> {
    let [x, y, w, h] = rect;
    const EPS: f32 = 0.001;
    (w > 0.0 && h > 0.0 && px >= x - EPS && px <= x + w + EPS && py >= y - EPS && py <= y + h + EPS)
        .then_some(w * h)
}

#[derive(Clone, Copy)]
enum Hover {
    /// A focus controller's (`mgr == false`) or a focus manager's widget.
    Widget { mgr: bool, root: u64, widget: u64 },
    /// An item of a list.
    ListItem { mgr: bool, root: u64, list: u64, list_widget: u64, id0: i32 },
}

/// The smallest under the cursor wins.
fn consider(best: &mut Option<(f32, Hover)>, area: f32, hover: Hover) {
    if area > 0.0 && best.is_none_or(|(a, _)| area < a) {
        *best = Some((area, hover));
    }
}

/// Highlight background vtable present as a direct child of selectable Pause and
/// Settings list rows on build `1.0.2.1` (Settings group headers and separators
/// omit it; focusing a header snaps list selection back to item 0).
const ROW_HIGHLIGHT_VTABLE: u64 = 0x061a_0f90;

/// Whether `r` lies entirely inside `clip` (with a 2 px tolerance); no clip = yes.
/// Prevents hovering a partially scrolled row at a list's edge from causing the
/// game to auto-scroll and oscillate between two rows under a still cursor.
fn rect_inside(r: [f32; 4], clip: Option<[f32; 4]>) -> bool {
    let Some([cx, cy, cw, ch]) = clip else { return true };
    let [x, y, w, h] = r;
    const SLACK: f32 = 2.0;
    x >= cx - SLACK && y >= cy - SLACK && x + w <= cx + cw + SLACK && y + h <= cy + ch + SLACK
}

unsafe fn row_has_highlight(base: usize, row: u64) -> bool {
    if !ptr_ok(row) {
        return false;
    }
    let target = (base as u64).wrapping_add(ROW_HIGHLIGHT_VTABLE);
    // SAFETY: live widget checked with `ptr_ok`; child count/array at +0x16c/+0x170.
    unsafe {
        let count = ((row + 0x16c) as *const i32).read_unaligned();
        let children = ((row + 0x170) as *const u64).read_unaligned();
        if !(1..=64).contains(&count) || !ptr_ok(children) {
            return false;
        }
        for i in 0..count as usize {
            let child = ((children + (i * 8) as u64) as *const u64).read_unaligned();
            if ptr_ok(child) && (child as *const u64).read_unaligned() == target {
                return true;
            }
        }
        false
    }
}

unsafe fn hovered_list_item(
    base: usize,
    root: u64,
    px: f32,
    py: f32,
    depth: usize,
    clip: Option<[f32; 4]>,
) -> Option<(i32, f32)> {
    // SAFETY: live widgets; the prologues checked.
    unsafe {
        if depth > 5 || !widget_visible(root) {
            return None;
        }
        let count = ((root + 0x16c) as *const i32).read_unaligned();
        let children = ((root + 0x170) as *const u64).read_unaligned();
        if !(1..=512).contains(&count) || !ptr_ok(children) {
            return None;
        }
        let dyn_list: unsafe extern "C" fn(u64) -> u64 = std::mem::transmute(base + FWUI_DYN_LIST_WIDGET);
        let item_id0: unsafe extern "C" fn(u64, i32) -> i32 = std::mem::transmute(base + FWUI_LIST_ITEM_ID0);
        let is_list = dyn_list(root) != 0;
        // Only filter out non-highlight rows (Settings headers/separators) when the
        // list actually uses the selectable highlight child vtable; other lists keep
        // normal fallback hover behavior.
        let filter_highlight = is_list
            && (0..count as usize).any(|i| {
                let c = ((children + (i * 8) as u64) as *const u64).read_unaligned();
                widget_visible(c) && row_has_highlight(base, c)
            });
        let mut best: Option<(i32, f32)> = None;
        for i in 0..count as usize {
            let child = ((children + (i * 8) as u64) as *const u64).read_unaligned();
            if !widget_visible(child) {
                continue;
            }
            if let Some((id, area)) = hovered_list_item(base, child, px, py, depth + 1, clip)
                && best.is_none_or(|(_, a)| area < a)
            {
                best = Some((id, area));
            }
            if is_list
                && (!filter_highlight || row_has_highlight(base, child))
                && let Some(bounds) = widget_bounds(base, child)
                && rect_inside(bounds, clip)
                && let Some(area) = rect_area_at(bounds, px, py)
                && best.is_none_or(|(_, a)| area < a)
            {
                let id = item_id0(root, i as i32);
                if id != -1 {
                    best = Some((id, area));
                }
            }
        }
        best
    }
}

/// Walks a focus controller's (`mgr == false`) or a sibling focus
/// manager's tree for what is under the cursor; their layouts differ by a
/// few offsets.
#[allow(clippy::too_many_arguments)]
unsafe fn walk_focus(
    base: usize,
    mgr: bool,
    root: u64,
    node: u64,
    px: f32,
    py: f32,
    depth: usize,
    best: &mut Option<(f32, Hover)>,
) {
    let (children_at, count_at, list_at, focusable) =
        if mgr { (0x58, 0x60, 0x198, base + FWUI_IS_FOCUSABLE_2) } else { (0x60, 0x68, 0x1a8, base + FWUI_IS_FOCUSABLE_1) };
    // SAFETY: live focus nodes (checked as they are reached); prologues checked.
    unsafe {
        if depth > 6 || !focus_input_active(node) {
            return;
        }
        let focusable: unsafe extern "C" fn(u64) -> u8 = std::mem::transmute(focusable);
        let count = ((node + count_at) as *const u16).read_unaligned() as usize;
        let children = ((node + children_at) as *const u64).read_unaligned();
        if (1..=256).contains(&count) && ptr_ok(children) {
            for i in 0..count {
                let child = ((children + (i * 8) as u64) as *const u64).read_unaligned();
                if !focus_input_active(child) {
                    continue;
                }
                let Some(w) = widget_from_holder(((child + 0x30) as *const u64).read_unaligned()) else { continue };
                if !widget_visible(w) {
                    continue;
                }
                let sub = ((child + count_at) as *const u16).read_unaligned();
                if sub > 0 {
                    walk_focus(base, mgr, root, child, px, py, depth + 1, best);
                }
                if focusable(child) == 0 {
                    continue;
                }
                if ((child + list_at) as *const u32).read_unaligned() != 0 {
                    let clip = widget_bounds(base, w);
                    if let Some((id0, area)) = hovered_list_item(base, w, px, py, 0, clip) {
                        consider(best, area, Hover::ListItem { mgr, root, list: child, list_widget: w, id0 });
                    }
                } else if sub == 0
                    && let Some(bounds) = widget_bounds(base, w)
                    && let Some(area) = rect_area_at(bounds, px, py)
                {
                    consider(best, area, Hover::Widget { mgr, root, widget: w });
                }
            }
        } else if ((node + list_at) as *const u32).read_unaligned() != 0
            && focusable(node) != 0
            && let Some(w) = widget_from_holder(((node + 0x30) as *const u64).read_unaligned())
            && let Some((id0, area)) = hovered_list_item(base, w, px, py, 0, widget_bounds(base, w))
        {
            consider(best, area, Hover::ListItem { mgr, root, list: node, list_widget: w, id0 });
        }
    }
}

/// The title's screens take their focus (`0x1422bf310`, `ecx` the count,
/// `rdx` the screens): first, what the cursor moved onto is selected.
unsafe extern "C" fn ui_screens_before(regs: *mut Regs) {
    if ui_mode() != UiMode::Menu {
        return;
    }
    let Some([nx, ny]) = mm::take_hover_if_moved() else { return };
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: `callhook`'s saved registers.
    let regs = unsafe { &*regs };
    let count = regs.rcx as u32 as usize;
    let screens = regs.rdx;
    if base == 0 || !(1..=64).contains(&count) || !ptr_ok(screens) {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: the screens' live focus objects, checked as read; every
        // function called had its prologue checked at install.
        unsafe {
            let mut best = None;
            for i in 0..count {
                let wrapper = ((screens + (i * 8) as u64) as *const u64).read_unaligned();
                if !ptr_ok(wrapper) {
                    continue;
                }
                let kind = ((wrapper + 8) as *const u8).read();
                let obj = (wrapper as *const u64).read_unaligned();
                if kind > 1 || !focus_input_active(obj) {
                    continue;
                }
                let Some(root_w) = widget_from_holder(((obj + 0x30) as *const u64).read_unaligned()) else {
                    continue;
                };
                if !widget_visible(root_w) {
                    continue;
                }
                let (px, py) = match widget_bounds(base, top_root_widget(root_w)) {
                    Some([rx, ry, rw, rh]) => {
                        mm::note_picture(rw, rh);
                        (rx + nx * rw, ry + ny * rh)
                    }
                    None => (nx, ny),
                };
                walk_focus(base, kind == 1, obj, obj, px, py, 0, &mut best);
            }
            let Some((_, hover)) = best else { return };
            let set_target = |mgr: bool, root: u64, widget: u64| {
                let (at, how) = if mgr { (FWUI_MGR_SET_TARGET, 2) } else { (FWUI_CTRL_SET_TARGET, 3) };
                let f: unsafe extern "C" fn(u64, *const HitTarget, u32) = std::mem::transmute(base + at);
                let target = HitTarget::widget(widget);
                f(root, &target, how);
            };
            match hover {
                Hover::Widget { mgr, root, widget } => set_target(mgr, root, widget),
                Hover::ListItem { mgr, root, list, list_widget, id0 } => {
                    if list != root {
                        set_target(mgr, root, list_widget);
                    }
                    let (current, wanted, how, process) =
                        if mgr { (0x190, 0x178, 2, FWUI_MGR_PROCESS_FOCUS) } else { (0x19c, 0x180, 3, FWUI_CTRL_PROCESS_FOCUS) };
                    if ((list + current) as *const i32).read_unaligned() != id0 {
                        ((list + wanted) as *mut u32).write_unaligned(id0 as u32);
                        ((list + wanted + 4) as *mut u32).write_unaligned(u32::MAX);
                        let f: unsafe extern "C" fn(u64, u32, u8) = std::mem::transmute(base + process);
                        f(list, how, 1);
                    }
                }
            }
        }
    });
}

/// The map's and the menus' hooks, after the look's.
///
/// # Safety
/// As [`install`].
unsafe fn install_menus(base: usize) {
    MENUS_ON.store(true, Ordering::Release);
    let same = |rva: usize, bytes: &[u8]| image_bytes(base, rva, bytes.len()) == bytes;
    // SAFETY (each hook below): the image of [`BUILD`] before the title
    // runs; each entry's prologue (or call site's target) is compared first.
    match unsafe { callhook::hook_entry(base + MAP_UPDATE_ENTRY, &MAP_UPDATE_PROLOGUE, map_update_entered) } {
        Ok(()) => {
            let bind = unsafe { callhook::hook_entry(base + MAP_BIND_INPUT, &MAP_BIND_PROLOGUE, map_bind_entered) };
            let unbind = if same(MAP_UNBIND_INPUT, &MAP_UNBIND_CHECK) {
                unsafe { callhook::hook_entry(base + MAP_UNBIND_INPUT, &MAP_UNBIND_PROLOGUE, map_unbound) }
            } else {
                Ok(())
            };
            let dtor = unsafe { callhook::hook_entry(base + MAP_DTOR_ENTRY, &MAP_DTOR_PROLOGUE, map_unbound) };
            if let Err(e) = bind.and(unbind).and(dtor) {
                tracing::warn!("menu mouse: a map hook is not in ({e}); the map may keep the mouse a moment longer");
            }
            MAP_HOOKED.store(true, Ordering::Release);
        }
        Err(e) => tracing::warn!("menu mouse: no map (its update is not the code expected: {e})"),
    }
    if MAP_HOOKED.load(Ordering::Relaxed) && same(MAP_ADD_TARGET_DELTA, &MAP_ADD_TARGET_DELTA_PROLOGUE) {
        match callhook::after_stub(map_cam_returned) {
            Ok(stub) => {
                MAP_CAM_AFTER.store(stub, Ordering::Relaxed);
                match unsafe {
                    callhook::redirect_call(base + MAP_GET_CAM_SITE, base + MAP_GET_CAM_TARGET, map_get_cam_before)
                } {
                    Ok(()) => {
                        MAP_ZOOM_HOOKED
                            .store(same(MAP_ZOOM_STEP_PIVOT, &MAP_ZOOM_STEP_PIVOT_PROLOGUE), Ordering::Release);
                        MAP_RAYCAST_OK.store(
                            same(MAP_SCREEN_NORM_TO_WORLD, &MAP_SCREEN_NORM_TO_WORLD_PROLOGUE),
                            Ordering::Release,
                        );
                        MAP_TURN_OK.store(
                            same(MAP_ADD_HEADING, &MAP_ADD_HEADING_PROLOGUE) && same(MAP_TILT, &MAP_TILT_PROLOGUE),
                            Ordering::Release,
                        );
                        let helpers = same(MAP_SET_INTERIOR_MODE, &MAP_SET_INTERIOR_MODE_PROLOGUE)
                            && same(MAP_ON_DRAG_POST, &MAP_ON_DRAG_POST_PROLOGUE)
                            && same(MAP_SET_CURSOR_NORM, &MAP_SET_CURSOR_NORM_PROLOGUE)
                            && same(MAP_INIT_CURSOR, &MAP_INIT_CURSOR_PROLOGUE)
                            && same(MAP_SET_CURSOR_ACTIVE, &MAP_SET_CURSOR_ACTIVE_PROLOGUE)
                            && same(MAP_MARK_PANNED, &MAP_MARK_PANNED_PROLOGUE)
                            && same(MAP_MGR_RESET_IDLE, &MAP_MGR_RESET_IDLE_PROLOGUE);
                        MAP_HELPERS_OK.store(helpers, Ordering::Release);
                        if helpers
                            && let Err(e) = unsafe {
                                callhook::redirect_call(
                                    base + MAP_CENTER_CURSOR_SITE,
                                    base + MAP_SET_CURSOR_NORM,
                                    map_center_cursor_before,
                                )
                            }
                        {
                            tracing::warn!("menu mouse: the map's cursor re-centring is not hooked ({e})");
                        }
                        tracing::info!(
                            zoom = map_zoom_hooked(),
                            raycast = MAP_RAYCAST_OK.load(Ordering::Relaxed),
                            helpers,
                            "menu mouse: map cursor, drag and wheel zoom hooked"
                        );
                    }
                    Err(e) => tracing::warn!("menu mouse: no map drag (its call is not the code expected: {e})"),
                }
            }
            Err(e) => tracing::warn!("menu mouse: no map drag (no return stub: {e})"),
        }
    }
    let fwui = same(FWUI_GET_BOUNDS, &FWUI_GET_BOUNDS_PROLOGUE)
        && same(FWUI_IS_FOCUSABLE_1, &FWUI_IS_FOCUSABLE_1_PROLOGUE)
        && same(FWUI_IS_FOCUSABLE_2, &FWUI_IS_FOCUSABLE_2_PROLOGUE)
        && same(FWUI_DYN_LIST_WIDGET, &FWUI_DYN_LIST_WIDGET_PROLOGUE)
        && same(FWUI_LIST_ITEM_ID0, &FWUI_LIST_ITEM_ID0_PROLOGUE)
        && same(FWUI_CTRL_PROCESS_FOCUS, &FWUI_CTRL_PROCESS_FOCUS_PROLOGUE)
        && same(FWUI_CTRL_SET_TARGET, &FWUI_CTRL_SET_TARGET_PROLOGUE)
        && same(FWUI_MGR_PROCESS_FOCUS, &FWUI_MGR_PROCESS_FOCUS_PROLOGUE)
        && same(FWUI_MGR_SET_TARGET, &FWUI_MGR_SET_TARGET_PROLOGUE);
    SCROLL_FROM_TOP_OK.store(fwui && same(SCROLL_FROM_TOP, &SCROLL_FROM_TOP_PROLOGUE), Ordering::Release);
    SCROLL_TO_OK.store(fwui && same(SCROLL_TO, &SCROLL_TO_PROLOGUE), Ordering::Release);
    if fwui {
        // SAFETY: the function's first bytes are compared by the hook.
        match unsafe { callhook::hook_entry(base + SCROLL_TO_ITEM, &SCROLL_TO_ITEM_PROLOGUE, scroll_to_item) } {
            Ok(()) => SCROLL_TO_ITEM_OK.store(true, Ordering::Release),
            Err(e) => tracing::warn!("menu mouse: a list can move as a row of it is pointed at ({e})"),
        }
        match unsafe { callhook::hook_entry(base + TAB_BAR_SELECT, &TAB_BAR_SELECT_PROLOGUE, tab_bar_select) } {
            Ok(()) => TAB_BAR_SELECT_OK.store(true, Ordering::Release),
            Err(e) => tracing::warn!("menu mouse: a click walks the tabs one by one ({e})"),
        }
    }
    if !fwui {
        tracing::warn!("menu mouse: no hover-to-select (the menus' code is not as expected)");
    } else {
        match unsafe { callhook::hook_entry(base + UI_SCREENS_LOOP, &UI_SCREENS_LOOP_PROLOGUE, ui_screens_before) } {
            Ok(()) => tracing::info!("menu mouse: hover-to-select on the title's menus hooked"),
            Err(e) => tracing::warn!("menu mouse: no hover-to-select ({e})"),
        }
        // SAFETY: the image before the title runs.
        unsafe { phone::install(base) };
        // `UI_SCREENS_LOOP` is never reached on this build (#3818): the hover
        // runs from the input poll instead, over the lists under the root of
        // the last focus list that took focus.
        match unsafe { callhook::hook_entry(base + FOCUS_LIST_TAKE, &FOCUS_LIST_TAKE_PROLOGUE, focus_list_taken) } {
            Ok(()) => tracing::info!("menu mouse: hover follows the menus' lists on the input poll"),
            Err(e) => tracing::warn!("menu mouse: no list hover ({e})"),
        }
        if let Err(e) = unsafe { callhook::hook_entry(base + FOCUS_LIST_COUNT, &FOCUS_LIST_COUNT_PROLOGUE, focus_list_counted) } {
            tracing::warn!("menu mouse: no hover on a page's first opening ({e})");
        }
        // The hover runs in the menus' own frame, so it can set the focus
        // directly.
        match unsafe { callhook::hook_entry(base + UI_FRAME_JOB, &UI_FRAME_JOB_PROLOGUE, ui_frame_job) } {
            Ok(()) => {
                FRAME_HOOKED.store(true, Ordering::Release);
                tracing::info!("menu mouse: hover runs on the menus' frame");
            }
            Err(e) => tracing::warn!("menu mouse: no menus' frame hook ({e}); hover steps with the d-pad"),
        }
    }
}

/// Called with `rcx` = a focus list as it takes focus (when a menu or page
/// opens).
const FOCUS_LIST_TAKE: usize = 0x0232_e970;
/// `push r14; push rsi; push rdi; push rbp; push rbx`.
const FOCUS_LIST_TAKE_PROLOGUE: [u8; 6] = [0x41, 0x56, 0x56, 0x57, 0x55, 0x53];
/// The state hash a focused row's highlight carries at `+0x12c`; the same in
/// the pause menu, its pages and Settings. Unfocused rows carry another.
const ROW_STATE_FOCUSED: u32 = 0x4f96_f920;
/// The top widget above the last focus list that took focus.
static MENU_ROOT: AtomicU64 = AtomicU64::new(0);
/// That widget even while `MENU_ROOT` is one searched for.
static TAKEN_ROOT: AtomicU64 = AtomicU64::new(0);
/// When `MENU_ROOT` last showed a list.
static ROOT_SHOWED: AtomicU64 = AtomicU64::new(0);
/// A page is without its lists for a moment as a row takes the focus: only after
/// this long (ms) is another page looked for.
const ROOT_EMPTY_MS: u64 = 300;

/// The focus lists that took focus lately, newest last: (controller, its widget).
static FOCUS_LISTS: std::sync::Mutex<Vec<(u64, u64)>> = std::sync::Mutex::new(Vec::new());
/// The thread in the menus' frame right now, 0 between frames: the direct
/// focus only runs there.
static FRAME_THREAD: AtomicU32 = AtomicU32::new(0);

fn this_thread() -> u32 {
    // SAFETY: no arguments.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

unsafe extern "C" fn focus_list_taken(regs: *mut Regs) {
    // SAFETY: callhook's saved registers; checked pointers.
    unsafe {
        let list = (*regs).rcx;
        if ptr_ok(list)
            && let Some(w) = widget_from_holder(((list + 0x30) as *const u64).read_unaligned())
        {
            let root = top_root_widget(w);
            TAKEN_ROOT.store(root, Ordering::Relaxed);
            MENU_ROOT.store(root, Ordering::Relaxed);
            remember_list(list, w);
        }
    }
}

fn remember_list(list: u64, widget: u64) {
    let mut lists = FOCUS_LISTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    lists.retain(|&(c, _)| c != list);
    if lists.len() >= MOST_LISTS {
        let base = BASE.load(Ordering::Acquire);
        // SAFETY: `list_widget` checks each pointer before it is read.
        forget_lists(&mut lists, |&(ctrl, widget)| unsafe { list_widget(base, ctrl) } == Some(widget));
    }
    lists.push((list, widget));
}

/// The most focus lists remembered.
const MOST_LISTS: usize = 256;

/// Makes room among the remembered lists: those the title has freed go first. A page
/// may name its list only once, so one that still lives goes only when too many do, oldest first.
fn forget_lists(lists: &mut Vec<(u64, u64)>, alive: impl Fn(&(u64, u64)) -> bool) {
    lists.retain(alive);
    let over = lists.len().saturating_sub(MOST_LISTS * 3 / 4);
    lists.drain(..over);
}

/// Called with `rcx` = a focus list as the title counts its rows: when the list
/// is filled and as rows come and go. A page's list may never pass
/// `FOCUS_LIST_TAKE` the first time the page opens (Game, Save).
const FOCUS_LIST_COUNT: usize = 0x01a3_f090;
/// `push rsi; sub rsp, 0x20; mov rsi, rcx`.
const FOCUS_LIST_COUNT_PROLOGUE: [u8; 8] = [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xce];

unsafe extern "C" fn focus_list_counted(regs: *mut Regs) {
    // SAFETY: callhook's saved registers; checked pointers.
    unsafe {
        let list = (*regs).rcx;
        if !readable_now(list, 0x1b0) {
            return;
        }
        let holder = ((list + 0x30) as *const u64).read_unaligned();
        if readable_now(holder, 0x18)
            && let Some(w) = widget_from_holder(holder)
        {
            remember_list(list, w);
        }
    }
}

/// The top widget of the menu on screen: that of the last list that took focus
/// while it shows any lists, else that of the newest known list that shows.
fn menu_root(base: usize) -> u64 {
    let last = MENU_ROOT.load(Ordering::Relaxed);
    // SAFETY: sane widgets only.
    unsafe {
        let taken = TAKEN_ROOT.load(Ordering::Relaxed);
        for root in [taken, last] {
            if root != 0 && !menu_lists(base, root).is_empty() {
                MENU_ROOT.store(root, Ordering::Relaxed);
                ROOT_SHOWED.store(now_ms(), Ordering::Relaxed);
                UNKNOWN_SINCE.store(0, Ordering::Relaxed);
                return root;
            }
        }
        if last != 0 && now_ms().saturating_sub(ROOT_SHOWED.load(Ordering::Relaxed)) < ROOT_EMPTY_MS {
            return last;
        }
        let known = FOCUS_LISTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let shown = known.iter().rev().find_map(|&(ctrl, widget)| {
            let live = list_widget(base, ctrl) == Some(widget)
                && focus_input_active(ctrl)
                && shown_on_screen(base, widget);
            let root = live.then(|| top_root_widget(widget))?;
            (root != last && !menu_lists(base, root).is_empty()).then_some(root)
        });
        if let Some(root) = shown {
            MENU_ROOT.store(root, Ordering::Relaxed);
            return root;
        }
        note_unknown_menu(base, last, &known);
    }
    last
}

/// Since when (ms) the menu on screen has had no list known for it; 0 when it has, `u64::MAX` once logged.
static UNKNOWN_SINCE: AtomicU64 = AtomicU64::new(0);

/// Logs once per menu, after three seconds (a page of saves takes two to load), that none of the
/// `known` lists is the one on screen: the mouse does nothing there but on the prompts. `last` is
/// the page before. In the menus' frame.
unsafe fn note_unknown_menu(base: usize, last: u64, known: &[(u64, u64)]) {
    let (since, now) = (UNKNOWN_SINCE.load(Ordering::Relaxed), now_ms());
    if since == 0 {
        UNKNOWN_SINCE.store(now, Ordering::Relaxed);
    }
    if since == 0 || now.saturating_sub(since) < 3000 {
        return;
    }
    UNKNOWN_SINCE.store(u64::MAX, Ordering::Relaxed);
    // SAFETY: a controller and its widget, checked by `list_widget`.
    let (mut alive, mut active, mut shown) = (0, 0, 0);
    for &(ctrl, widget) in known {
        unsafe {
            if list_widget(base, ctrl) == Some(widget) {
                alive += 1;
                active += u32::from(focus_input_active(ctrl));
                shown += u32::from(shown_on_screen(base, widget));
            }
        }
    }
    // Which buttons it offers tells a question or a message from a page without its rows.
    let prompts: Vec<_> = PROMPTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).1.iter().map(|p| p.controls).collect();
    tracing::info!(known = known.len(), alive, active, shown, after_page = last != 0, ?prompts, mode = ?ui_mode(), "menu mouse: no list found for the menu on screen, its rows do not take the mouse");
}

/// `w` and every widget above it are visible.
unsafe fn shown_on_screen(base: usize, mut w: u64) -> bool {
    for _ in 0..24 {
        // SAFETY: a sane widget; the parent at +0x70.
        unsafe {
            if !widget_sane(base, w) || !widget_visible(w) {
                return false;
            }
            let parent = ((w + 0x70) as *const u64).read_unaligned();
            if parent == w || !widget_sane(base, parent) {
                return true;
            }
            w = parent;
        }
    }
    false
}

/// The menus' per-frame input job (Night6767's 22p hooks it for its hover).
const UI_FRAME_JOB: usize = 0x00ca_b350;
/// `push rsi; push rdi; sub rsp, 0x28`.
const UI_FRAME_JOB_PROLOGUE: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28];
/// When the frame job last ran the hover (ms, `GetTickCount64`).
static FRAME_HOVER_AT: AtomicU64 = AtomicU64::new(0);
static FRAME_BUSY: AtomicBool = AtomicBool::new(false);
/// The hover is in the menus' frame: no other thread may walk the menus.
static FRAME_HOOKED: AtomicBool = AtomicBool::new(false);

fn now_ms() -> u64 {
    // SAFETY: no arguments.
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

unsafe extern "C" fn ui_frame_job(_regs: *mut Regs) {
    if FRAME_BUSY.swap(true, Ordering::Acquire) {
        return;
    }
    // Any of the title's workers may run the frame; this one does for now.
    FRAME_THREAD.store(this_thread(), Ordering::Release);
    let now = now_ms();
    FRAME_HOVER_AT.store(now, Ordering::Relaxed);
    let _ = std::panic::catch_unwind(|| {
        static PROMPTS_AT: AtomicU64 = AtomicU64::new(0);
        if now.saturating_sub(PROMPTS_AT.load(Ordering::Relaxed)) >= 50 {
            PROMPTS_AT.store(now, Ordering::Relaxed);
            find_prompts();
            note_sections();
        }
        hover_now();
        look();
    });
    FRAME_THREAD.store(0, Ordering::Release);
    FRAME_BUSY.store(false, Ordering::Release);
}

/// The widget of a remembered focus list; `None` once the title has freed it.
unsafe fn list_widget(base: usize, ctrl: u64) -> Option<u64> {
    // SAFETY: each pointer is checked right before it is read.
    unsafe {
        if !readable_now(ctrl, 0x1b0) {
            return None;
        }
        let vt = (ctrl as *const u64).read_unaligned();
        let holder = ((ctrl + 0x30) as *const u64).read_unaligned();
        let input = ((ctrl + 0x48) as *const u64).read_unaligned();
        ((base as u64..base as u64 + 0x0c00_0000).contains(&vt) && readable_now(holder, 0x18) && readable_now(input, 0x28))
            .then(|| widget_from_holder(holder))
            .flatten()
            .filter(|&w| readable_now(w, 0x200))
    }
}

/// The focus controller of list widget `l`: the one whose widget is `l` or
/// holds it (three levels), and still does.
unsafe fn list_controller(base: usize, l: u64) -> Option<u64> {
    let lists = FOCUS_LISTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (ctrl, widget) = lists.iter().rev().copied().find(|&(_, cw)| {
        let mut w = l;
        for _ in 0..4 {
            if w == cw {
                return true;
            }
            // SAFETY: sane widgets; the parent at +0x70.
            let p = unsafe { ((w + 0x70) as *const u64).read_unaligned() };
            if !unsafe { widget_sane(base, p) } {
                break;
            }
            w = p;
        }
        false
    })?;
    (unsafe { list_widget(base, ctrl) } == Some(widget)).then_some(ctrl)
}

/// Focuses row `row` (a child of the list widget `l`) at once, through the
/// game's own focus request on the list's controller, as Night6767's
/// NativeKeyboardandMouse 22p and the Darner hover (TrustNo1) do: no d-pad
/// steps. False when `l` has no known controller or this isn't in the menus'
/// frame.
unsafe fn focus_row_now(base: usize, l: u64, row: u64) -> bool {
    if this_thread() != FRAME_THREAD.load(Ordering::Acquire) {
        return false;
    }
    // SAFETY: a sane list widget.
    let ctrl = unsafe { list_controller(base, l) };
    let Some(ctrl) = ctrl else {
        tracing::debug!(list = format_args!("{l:#x}"), "menu mouse: no focus controller for this list");
        return false;
    };
    // SAFETY: a controller that took focus, its widget still holding `l`; the
    // prologues checked at install.
    unsafe {
        if !readable(ctrl, 0x1b0) || !focus_input_active(ctrl) {
            return false;
        }
        let count = ((l + 0x16c) as *const i32).read_unaligned();
        let children = ((l + 0x170) as *const u64).read_unaligned();
        if !(1..=512).contains(&count) || !readable(children, count as u64 * 8) {
            return false;
        }
        let Some(idx) = (0..count as usize).find(|&i| ((children + (i * 8) as u64) as *const u64).read_unaligned() == row)
        else {
            return false;
        };
        let dyn_list: unsafe extern "C" fn(u64) -> u64 = std::mem::transmute(base + FWUI_DYN_LIST_WIDGET);
        let item_id0: unsafe extern "C" fn(u64, i32) -> i32 = std::mem::transmute(base + FWUI_LIST_ITEM_ID0);
        let id0 = if dyn_list(l) != 0 { item_id0(l, idx as i32) } else { idx as i32 };
        if id0 == -1 {
            return false;
        }
        let scroll = scroll_box_of(base, l).map(|b| (b, scroll_at(b)));
        ((ctrl + 0x180) as *mut u32).write_unaligned(id0 as u32);
        ((ctrl + 0x184) as *mut u32).write_unaligned(u32::MAX);
        let process: unsafe extern "C" fn(u64, u32, u8) = std::mem::transmute(base + FWUI_CTRL_PROCESS_FOCUS);
        MOUSE_FOCUSES.store(this_thread(), Ordering::Relaxed);
        process(ctrl, 3, 1);
        MOUSE_FOCUSES.store(0, Ordering::Relaxed);
        // The title scrolls a row it focuses into view. The mouse is already on
        // it: the list must not move under the cursor, now or in a later frame.
        if let Some((b, at)) = scroll.filter(|_| !SCROLL_TO_ITEM_OK.load(Ordering::Acquire)) {
            scroll_to(base, b, at, now_ms().saturating_sub(WHEELED_AT.load(Ordering::Relaxed)) < 400);
            drop_waiting_scroll(b);
        }
        FOCUS_SET_AT.store(now_ms(), Ordering::Relaxed);
        true
    }
}

/// `len` bytes at `at` are committed and readable. The widget walks below
/// meet stale child pointers (the map's tree has some), so each is checked
/// before it is read. Remembers the last regions found readable.
fn readable(at: u64, len: u64) -> bool {
    /// Pages found readable, each at its number's place.
    const PAGES: usize = 4096;
    thread_local! {
        static SEEN: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let Some(mut pages) = pages_of(at, len) else { return false };
    SEEN.with(|s| {
        let mut s = s.borrow_mut();
        if s.is_empty() {
            s.resize(PAGES, 0);
        }
        pages.all(|page| {
            let place = &mut s[page as usize % PAGES];
            *place == page || {
                let ok = page_readable(page);
                if ok {
                    *place = page;
                }
                ok
            }
        })
    })
}

/// `readable` without its memory, for what the title may have freed since.
fn readable_now(at: u64, len: u64) -> bool {
    pages_of(at, len).is_some_and(|mut pages| pages.all(page_readable))
}

/// The numbers of the pages that hold `len` bytes at `at`, `None` for no pointer or no sane length.
fn pages_of(at: u64, len: u64) -> Option<std::ops::RangeInclusive<u64>> {
    let last = at.checked_add(len.max(1) - 1)?;
    (ptr_ok(at) && len <= 0x10_0000).then_some(at >> 12..=last >> 12)
}

/// Whether a page can be read, by a byte of it. Not by `VirtualQuery`: that one measures the whole region
/// the page is in, which in the title's heap takes milliseconds each time.
fn page_readable(page: u64) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let (mut byte, mut done) = (0u8, 0usize);
    // SAFETY: a copy of a byte of our own process's memory; a page that is not there makes the call fail.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), (page << 12) as *const _, (&raw mut byte).cast(), 1, &mut done) };
    ok != 0 && done == 1
}

/// A readable widget whose vtable lies in the title's image: guards walks
/// over widget trees against stale or foreign child pointers.
unsafe fn widget_sane(base: usize, w: u64) -> bool {
    // SAFETY: checked readable.
    // Not in the image itself: a pointer into its tables would pass for a widget.
    !(base as u64..base as u64 + 0x0c00_0000).contains(&w) && readable(w, 0x200) && {
        let vt = unsafe { (w as *const u64).read_unaligned() };
        vt >= base as u64 && vt < base as u64 + 0x0c00_0000
    }
}

/// A sane widget with the row highlight among its children.
unsafe fn has_row_highlight(base: usize, w: u64) -> bool {
    let hl = (base as u64).wrapping_add(ROW_HIGHLIGHT_VTABLE);
    // SAFETY: sane children only.
    unsafe { widget_kids(base, w).iter().any(|&k| (k as *const u64).read_unaligned() == hl) }
}

unsafe fn widget_kids(base: usize, w: u64) -> Vec<u64> {
    // SAFETY: a sane widget; child count/array at +0x16c/+0x170.
    unsafe {
        let count = ((w + 0x16c) as *const i32).read_unaligned();
        let children = ((w + 0x170) as *const u64).read_unaligned();
        if !(1..=64).contains(&count) || !readable(children, count as u64 * 8) {
            return Vec::new();
        }
        (0..count as usize)
            .map(|i| ((children + (i * 8) as u64) as *const u64).read_unaligned())
            // A child names its parent. A widget of a kind without children (a
            // picture, a highlight) has other things where the array would be.
            .filter(|&c| widget_sane(base, c) && ((c + 0x70) as *const u64).read_unaligned() == w)
            .collect()
    }
}

/// Shown, whether or not it can be used now (a locked row can be focused).
unsafe fn widget_shown(w: u64) -> bool {
    // SAFETY: a sane widget, read as `widget_visible` does.
    unsafe { ((w + 0x148) as *const u32).read_unaligned() & 0x400 == 0 && ((w + 0x155) as *const u8).read() == 1 }
}

unsafe fn is_scroll_box(base: usize, w: u64) -> bool {
    // SAFETY: a sane widget.
    unsafe { (w as *const u64).read_unaligned() == base as u64 + SCROLL_BOX_VTABLE && readable(w, 0x4d0) }
}

/// The scroll box that holds list widget `l`.
unsafe fn scroll_box_of(base: usize, l: u64) -> Option<u64> {
    // SAFETY: a sane widget; the parent at +0x70.
    unsafe {
        let p = ((l + 0x70) as *const u64).read_unaligned();
        (widget_sane(base, p) && is_scroll_box(base, p)).then_some(p)
    }
}

unsafe fn scroll_at(b: u64) -> [f32; 2] {
    // SAFETY: a scroll box, checked readable.
    unsafe { ((b + SCROLL_AT) as *const [f32; 2]).read_unaligned() }
}

/// Scrolls box `b` to `at`, in the menus' frame only.
unsafe fn scroll_to(base: usize, b: u64, at: [f32; 2], glide: bool) -> bool {
    if !SCROLL_TO_OK.load(Ordering::Acquire) || this_thread() != FRAME_THREAD.load(Ordering::Acquire) {
        return false;
    }
    // SAFETY: a scroll box read just now; the prologue checked at install.
    unsafe {
        let to: unsafe extern "C" fn(u64, *const [f32; 2], u8) -> u8 = std::mem::transmute(base + SCROLL_TO);
        to(b, &at, u8::from(glide)) & 1 == 1
    }
}

/// Forgets the item box `b` still has to scroll to. While its page is being laid out (a focus is enough for
/// that in Settings, Help and the cards of Progress) the title keeps it for a later frame.
unsafe fn drop_waiting_scroll(b: u64) {
    // SAFETY: a scroll box, checked readable to 0x4d0; the title's own way to clear it (`0x2a3f42c`).
    unsafe {
        ((b + 0x290) as *mut u32).write_unaligned(0);
        ((b + 0x1c0) as *mut u64).write_unaligned(b + 0x1d0);
        ((b + 0x1c8) as *mut u64).write_unaligned(0);
        ((b + 0x4ca) as *mut u8).write(0);
    }
}

/// Whether box `b` is at its top at 0 (see [`SCROLL_FROM_TOP`]).
unsafe fn scrolls_from_top(base: usize, b: u64) -> bool {
    // SAFETY: a scroll box; the prologue checked at install.
    unsafe {
        !SCROLL_FROM_TOP_OK.load(Ordering::Acquire) || {
            let from_top: unsafe extern "C" fn(u64) -> u8 = std::mem::transmute(base + SCROLL_FROM_TOP);
            from_top(b) & 1 == 1
        }
    }
}

/// How far box `b` can scroll each way, 0 where all of it shows.
unsafe fn scroll_room(base: usize, b: u64) -> Option<[f32; 2]> {
    // SAFETY: sane widgets only.
    unsafe {
        let [content] = widget_kids(base, b)[..] else { return None };
        let (own, all) = (widget_bounds(base, b)?, widget_bounds(base, content)?);
        Some([(all[2] - own[2]).max(0.0), (all[3] - own[3]).max(0.0)])
    }
}

/// The innermost shown box at a point that has more than it shows.
unsafe fn scroll_box_at(base: usize, w: u64, depth: u32, px: f32, py: f32) -> Option<u64> {
    // SAFETY: sane widgets only.
    unsafe {
        if depth > 18 || !widget_sane(base, w) || !widget_visible(w) || (w as *const u64).read_unaligned() == base as u64 + TAB_BAR_VTABLE {
            return None;
        }
        if let Some(inner) = widget_kids(base, w).into_iter().find_map(|c| scroll_box_at(base, c, depth + 1, px, py)) {
            return Some(inner);
        }
        (is_scroll_box(base, w)
            && widget_bounds(base, w).is_some_and(|b| rect_area_at(b, px, py).is_some())
            && scroll_room(base, w).is_some_and(|r| r[0] > 1.0 || r[1] > 1.0))
        .then_some(w)
    }
}

/// The scroll boxes shown under `w`.
unsafe fn scroll_boxes(base: usize, w: u64, depth: u32, out: &mut Vec<u64>) {
    // SAFETY: sane widgets only.
    unsafe {
        if depth > 18 || !widget_sane(base, w) || !widget_visible(w) || (w as *const u64).read_unaligned() == base as u64 + TAB_BAR_VTABLE {
            return;
        }
        if is_scroll_box(base, w) {
            out.push(w);
        }
        for c in widget_kids(base, w) {
            scroll_boxes(base, c, depth + 1, out);
        }
    }
}

/// When the wheel last scrolled a box (ms), and whether the row that came under
/// the cursor since still has to take the focus.
static WHEELED_AT: AtomicU64 = AtomicU64::new(0);
static WHEEL_REST: AtomicBool = AtomicBool::new(false);

/// Where a box at `at` goes for `notches` of the wheel (positive: back), a fifth
/// of what it shows each, along the way it can scroll. `from_top`: see [`SCROLL_FROM_TOP`].
fn wheel_goal(at: [f32; 2], shows: [f32; 2], room: [f32; 2], from_top: bool, notches: i32) -> [f32; 2] {
    let axis = usize::from(room[1] > 1.0);
    let mut goal = at;
    let (first, last) = if axis == 0 || from_top { (0.0, room[axis]) } else { (-room[axis], 0.0) };
    goal[axis] = (at[axis] - notches as f32 * shows[axis] * 0.2).clamp(first, last);
    goal
}

/// The items of scroll box `b` that can be seen, cut to what shows of them: its
/// child and their list, `None` when no focus controller is on it.
unsafe fn box_items(base: usize, b: u64) -> Option<(u64, Vec<MenuRow>)> {
    // SAFETY: sane widgets only.
    unsafe {
        let [content] = widget_kids(base, b)[..] else { return None };
        let ctrl = list_controller(base, content)?;
        if list_widget(base, ctrl) != Some(b) || !focus_input_active(ctrl) || !widget_visible(content) {
            return None;
        }
        let mut shows = widget_bounds(base, b)?;
        // A row that scrolls sideways is not cut at the sides of its box: on a
        // screen wider than 16:9 its cards show as far as the screen goes.
        if scroll_room(base, b).is_some_and(|r| r[1] <= 1.0)
            && let Some([x, _, w, _]) = widget_bounds(base, top_root_widget(b))
        {
            (shows[0], shows[2]) = (x, w);
        }
        let count = ((content + 0x16c) as *const i32).read_unaligned();
        let children = ((content + 0x170) as *const u64).read_unaligned();
        if !(1..=512).contains(&count) || !readable(children, count as u64 * 8) {
            return None;
        }
        let hl = (base as u64).wrapping_add(ROW_HIGHLIGHT_VTABLE);
        let kids: Vec<(usize, u64)> = (0..count as usize)
            .map(|i| (i, ((children + (i * 8) as u64) as *const u64).read_unaligned()))
            .filter(|&(_, c)| widget_sane(base, c) && widget_shown(c))
            .collect();
        // A list's rows carry the highlight (its headers do not); a gallery's
        // items are the widgets with something in them.
        let rows = kids.iter().any(|&(_, c)| has_row_highlight(base, c));
        let items = kids
            .into_iter()
            .filter_map(|(index, c)| {
                let parts = widget_kids(base, c);
                let light = parts.iter().copied().find(|&k| (k as *const u64).read_unaligned() == hl);
                if parts.is_empty() || rows && (light.is_none() || parts.len() < 2) {
                    return None;
                }
                let bounds = overlap(widget_bounds(base, c)?, shows)?;
                let focused = rows && light.is_some_and(|h| ((h + 0x12c) as *const u32).read_unaligned() == ROW_STATE_FOCUSED);
                Some(MenuRow { bounds, focused, widget: c, index: Some(index as i32) })
            })
            .collect::<Vec<_>>();
        (!items.is_empty()).then_some((content, items))
    }
}

/// What `a` and `b` (x, y, width, height) share, if more than a sliver.
fn overlap(a: [f32; 4], b: [f32; 4]) -> Option<[f32; 4]> {
    let (x, y) = (a[0].max(b[0]), a[1].max(b[1]));
    let (w, h) = ((a[0] + a[2]).min(b[0] + b[2]) - x, (a[1] + a[3]).min(b[1] + b[3]) - y);
    (w > 2.0 && h > 2.0).then_some([x, y, w, h])
}

/// Visible lists under `w`: scroll boxes with the focus, and widgets with two or more visible children that
/// carry the row highlight.
unsafe fn scan_lists(base: usize, w: u64, depth: u32, out: &mut Vec<(u64, Vec<MenuRow>)>) {
    // SAFETY: sane widgets only.
    unsafe {
        if depth > 14 || out.len() > 16 || !widget_sane(base, w) || !widget_visible(w) {
            return;
        }
        if (w as *const u64).read_unaligned() == base as u64 + TAB_BAR_VTABLE {
            return;
        }
        if is_scroll_box(base, w)
            && let Some(list) = box_items(base, w)
        {
            out.push(list);
            return;
        }
        let kids = widget_kids(base, w);
        if kids.iter().filter(|&&c| widget_visible(c) && has_row_highlight(base, c)).count() >= 2
            && let Some(rows) = list_rows(base, w)
        {
            out.push((w, rows));
            return;
        }
        for c in kids {
            scan_lists(base, c, depth + 1, out);
        }
    }
}

/// A click on a tab bar (the tabs at the top of Settings): the bumper presses
/// that take the selected tab to the one under the cursor (positive: RB,
/// next). `None` when the cursor isn't over a tab bar. A tab bar is a row of
/// three or more widgets of one kind whose ids (`+0x134`) include the
/// selection its parent holds (`+0x1d0`).
pub(crate) fn tab_click_steps(cursor: [f32; 2]) -> Option<i32> {
    looked(|l| l.tab.filter(|_| l.cursor == cursor).map(|t| t.0))?
}

/// `tab_click_steps`, on the menus' own thread.
fn tab_steps_at([nx, ny]: [f32; 2]) -> Option<i32> {
    let base = BASE.load(Ordering::Acquire);
    let root = MENU_ROOT.load(Ordering::Relaxed);
    if base == 0 || root == 0 {
        return None;
    }
    fn find(base: usize, w: u64, depth: u32, px: f32, py: f32) -> Option<i32> {
        // SAFETY: sane widgets only.
        unsafe {
            if depth > 18 || !widget_sane(base, w) || !widget_visible(w) {
                return None;
            }
            // Only a box that scrolls cuts what is in it: Help's tabs go on past the panel they are in.
            if is_scroll_box(base, w) {
                rect_area_at(widget_bounds(base, w)?, px, py)?;
            }
            let kids = widget_kids(base, w);
            if kids.len() >= 3 {
                let vt0 = (kids[0] as *const u64).read_unaligned();
                let bs: Vec<Option<[f32; 4]>> = kids.iter().map(|&k| widget_bounds(base, k)).collect();
                let parent = ((w + 0x70) as *const u64).read_unaligned();
                if kids.iter().all(|&k| (k as *const u64).read_unaligned() == vt0)
                    && bs.iter().all(|b| b.is_some_and(|b| bs[0].is_some_and(|f| (b[1] - f[1]).abs() < 1.0)))
                    && widget_sane(base, parent)
                {
                    let sel = ((parent + 0x1d0) as *const u32).read_unaligned();
                    let ids: Vec<u32> = kids.iter().map(|&k| ((k + 0x134) as *const u32).read_unaligned()).collect();
                    // Settings: the parent holds the selected tab's id. The
                    // map: the selected tab alone shows its underline, so it
                    // is the one tab with a different number of visible parts.
                    let current = ids.iter().position(|&id| id != 0 && id == sel).or_else(|| {
                        let shown: Vec<usize> = kids.iter().map(|&k| visible_parts(base, k, 0)).collect();
                        let odd: Vec<usize> = (0..shown.len())
                            .filter(|&i| shown.iter().enumerate().all(|(j, &n)| j == i || n != shown[i]))
                            .collect();
                        let others_equal = |i: usize| shown.iter().enumerate().filter(|&(j, _)| j != i).map(|(_, &n)| n).collect::<std::collections::BTreeSet<_>>().len() == 1;
                        match odd[..] {
                            [i] if others_equal(i) => Some(i),
                            _ => None,
                        }
                    });
                    if let Some(current) = current
                        && let Some(target) = bs.iter().position(|b| b.is_some_and(|b| rect_area_at(b, px, py).is_some()))
                    {
                        return Some(target as i32 - current as i32);
                    }
                }
            }
            kids.into_iter().find_map(|c| find(base, c, depth + 1, px, py))
        }
    }
    let (px, py) = unsafe { ui_point(base, root, [nx, ny]) }?;
    find(base, root, 0, px, py)
}

/// The tab a click asked for. The title's next steps on its bar are for it.
static TAB_WANTED: std::sync::Mutex<Option<TabWanted>> = std::sync::Mutex::new(None);
/// The presses of the way to a page that the bar has seen.
static PAGE_TAKEN: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy)]
struct TabWanted {
    bar: u64,
    tab: i32,
    /// The presses still to come for which the bar stays: before it goes to the tab, and after.
    before: u32,
    after: u32,
    gone: bool,
    /// The click, or the last press taken (ms).
    since: u64,
}

fn want_tab(wanted: Option<TabWanted>) {
    *TAB_WANTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = wanted;
}

/// A click at `cursor` on one of the pause menu's four tabs: the way there, on (positive)
/// or back, in presses. The title counts them, and opens the page it is on again for each: one
/// takes the bar to the tab clicked, the others go out on the page where that shows the least.
pub(crate) fn page_way(cursor: [f32; 2]) -> Option<i32> {
    let (bar, to, at) = looked(|l| {
        let (at, _) = l.pages.filter(|_| l.cursor == cursor)?;
        let (bar, to) = l.tab?.1?;
        Some((bar, to, at))
    })??;
    if to != at {
        /// Its room shows no change when it opens again.
        const CHARACTERS: i32 = 0;
        /// Its cards fade in each time it opens.
        const PROGRESS: i32 = 3;
        let others = (to - at).unsigned_abs() - 1;
        let bar_first = at == PROGRESS || to == CHARACTERS;
        let (before, after) = if bar_first { (0, others) } else { (others, 0) };
        PAGE_TAKEN.store(0, Ordering::Release);
        want_tab(Some(TabWanted { bar, tab: to, before, after, gone: false, since: now_ms() }));
    }
    Some(to - at)
}

/// How many presses of the way the bar has seen.
pub(crate) fn page_taken() -> u32 {
    PAGE_TAKEN.load(Ordering::Acquire)
}

/// The way is done, or given up: the bar follows the presses again.
pub(crate) fn page_way_done() {
    want_tab(None);
}

/// A click at `cursor`: `None` off the tab bars, else the bumper presses it
/// takes. One is enough when the step can land on the tab clicked: the menu's
/// pages follow the press itself, so the bar alone must not be moved.
pub(crate) fn tab_click(cursor: [f32; 2]) -> Option<i32> {
    let steps = tab_click_steps(cursor)?;
    if steps == 0 || !TAB_BAR_SELECT_OK.load(Ordering::Acquire) {
        return Some(steps);
    }
    let tab = looked(|l| l.tab.filter(|_| l.cursor == cursor).and_then(|t| t.1))?;
    // Not a tab that can be picked: nothing to press.
    let Some((bar, index)) = tab else { return Some(0) };
    want_tab(Some(TabWanted { bar, tab: index, before: 0, after: 0, gone: false, since: now_ms() }));
    Some(steps.signum())
}

/// Before a tab bar goes to a tab (`rcx` the bar, `edx` the tab): the one clicked,
/// if a click asked for this step.
unsafe extern "C" fn tab_bar_select(regs: *mut Regs) {
    /// A click older than this is dropped (its page never got ready).
    const LATEST_MS: u64 = 1500;
    let mut wanted = TAB_WANTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(w) = wanted.as_mut() else { return };
    if now_ms().saturating_sub(w.since) > LATEST_MS {
        *wanted = None;
        return;
    }
    // SAFETY: callhook's saved registers; the bar is the title's own argument.
    unsafe {
        if (*regs).rcx != w.bar {
            return;
        }
        PAGE_TAKEN.fetch_add(1, Ordering::AcqRel);
        let current = ((w.bar + 0x33c) as *const i32).read_unaligned();
        w.since = now_ms();
        if w.before > 0 || w.gone {
            let left = if w.gone { &mut w.after } else { &mut w.before };
            *left = left.saturating_sub(1);
            // The tab it is on: the title leaves at once, with no sound.
            (*regs).rdx = u64::from(current as u32);
            tracing::debug!("menu mouse: the tabs stay for a press of the way");
        } else {
            tracing::debug!(from = current, to = w.tab, "menu mouse: went to the tab clicked");
            (*regs).rdx = w.tab as u64;
            (*regs).r8 = u64::from(w.tab > current);
            w.gone = true;
        }
        if w.gone && w.after == 0 {
            *wanted = None;
        }
    }
}

/// The tab bar at a point in the UI's space, and the index of the tab there, of
/// those that can be picked.
unsafe fn tab_bar_at(base: usize, w: u64, depth: u32, px: f32, py: f32) -> Option<(u64, i32)> {
    // SAFETY: sane widgets only.
    unsafe {
        if depth > 18 || !widget_sane(base, w) || !widget_visible(w) {
            return None;
        }
        if (w as *const u64).read_unaligned() == base as u64 + TAB_BAR_VTABLE && readable(w, 0x350) {
            return tab_at(base, w, 0, px, py).map(|index| (w, index));
        }
        widget_kids(base, w).into_iter().find_map(|c| tab_bar_at(base, c, depth + 1, px, py))
    }
}

/// The index of the tab at a point, under a tab bar's widget.
unsafe fn tab_at(base: usize, w: u64, depth: u32, px: f32, py: f32) -> Option<i32> {
    // SAFETY: sane widgets only.
    unsafe {
        if is_scroll_box(base, w) {
            rect_area_at(widget_bounds(base, w)?, px, py)?;
        }
        let kids = widget_kids(base, w);
        let is_tab = |k: u64| (k as *const u64).read_unaligned() == base as u64 + TAB_VTABLE;
        if kids.len() >= 2 && kids.iter().all(|&k| is_tab(k)) {
            // Every child, or the index would not be the title's.
            if kids.len() as i32 != ((w + 0x16c) as *const i32).read_unaligned() {
                return None;
            }
            let at = kids.iter().position(|&k| widget_visible(k) && widget_bounds(base, k).is_some_and(|b| rect_area_at(b, px, py).is_some()))?;
            // Shown and enabled, as the title asks of the tabs it steps to.
            let on = |o: u64| ((kids[at] + o) as *const u8).read() == 1;
            return (on(0x153) && on(0x155)).then_some(at as i32);
        }
        if depth > 4 {
            return None;
        }
        kids.into_iter().find_map(|c| tab_at(base, c, depth + 1, px, py))
    }
}

/// The cursor (0..1 over the client area) in the UI space of a visible root
/// widget, which spans the screen.
unsafe fn ui_point(base: usize, root: u64, [nx, ny]: [f32; 2]) -> Option<(f32, f32)> {
    // SAFETY: a sane widget.
    unsafe {
        if !widget_sane(base, root) || !widget_visible(root) {
            return None;
        }
        let [x, y, w, h] = widget_bounds(base, root)?;
        mm::note_picture(w, h);
        (w > 0.0 && h > 0.0).then_some((x + nx * w, y + ny * h))
    }
}

/// A prompt on the menus' screen (Select, Back...).
#[derive(Clone, Debug)]
struct Prompt {
    /// Its words and its button picture: x, y, width and height as parts of
    /// the screen.
    area: [f32; 4],
    /// The button its picture shows, more than one for a stick or a pair.
    controls: &'static [larp_core::pad::PadControl],
}

/// The prompts the menus' last frame had, and when that was (ms).
static PROMPTS: std::sync::Mutex<(u64, Vec<Prompt>)> = std::sync::Mutex::new((0, Vec::new()));

/// The part of the screen that is prompt `index`, its words with its button
/// picture, of prompts each given as the areas of the widgets around its
/// picture, innermost (the picture) first: the outermost that is still one
/// line and holds no other prompt's picture.
fn prompt_area(prompts: &[Vec<[f32; 4]>], index: usize) -> Option<[f32; 4]> {
    /// How much taller than its picture a prompt's line may be.
    const TALLEST: f32 = 2.5;
    let own = prompts.get(index)?;
    let picture = *own.first()?;
    let holds_another = |area: [f32; 4]| {
        prompts.iter().enumerate().any(|(i, other)| {
            i != index && other.first().is_some_and(|p| rect_area_at(area, p[0] + p[2] / 2.0, p[1] + p[3] / 2.0).is_some())
        })
    };
    own.iter().skip(1).copied().take_while(|&area| area[3] <= picture[3] * TALLEST && !holds_another(area)).last().or(Some(picture))
}

/// Finds where the prompts are from the widgets their live icons name, on the
/// menus' own thread.
fn find_prompts() {
    let base = BASE.load(Ordering::Acquire);
    let (mut areas, mut controls) = (Vec::new(), Vec::new());
    for place in larp_game::prompts::place::now() {
        let Some(buttons) = place.controls().filter(|_| base != 0) else { continue };
        // SAFETY: sane widgets only.
        let found = unsafe {
            if !place.widgets.iter().all(|&w| widget_sane(base, w) && widget_visible(w)) {
                continue;
            }
            // Up to the root, which spans the screen.
            let mut root = place.widgets[0];
            for _ in 0..24 {
                let parent = ((root + 0x70) as *const u64).read_unaligned();
                if parent == root || !widget_sane(base, parent) {
                    break;
                }
                root = parent;
            }
            let Some([x, y, w, h]) = widget_bounds(base, root) else { continue };
            // The start screen has buttons only, and no list to take the picture's shape from.
            mm::note_picture(w, h);
            place.widgets.iter().map_while(|&at| widget_bounds(base, at)).map(|b| [(b[0] - x) / w, (b[1] - y) / h, b[2] / w, b[3] / h]).collect::<Vec<_>>()
        };
        areas.push(found);
        controls.push(buttons);
    }
    let prompts = controls.into_iter().enumerate().filter_map(|(i, controls)| Some(Prompt { area: prompt_area(&areas, i)?, controls })).collect();
    *PROMPTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = (now_ms(), prompts);
}

/// The buttons of the prompt under `point` (parts of the screen).
pub(crate) fn prompt_at([x, y]: [f32; 2]) -> Option<&'static [larp_core::pad::PadControl]> {
    let prompts = PROMPTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if now_ms().saturating_sub(prompts.0) > 250 {
        return None;
    }
    prompts.1.iter().find(|p| rect_area_at(p.area, x, y).is_some()).map(|p| p.controls)
}

/// The map's sections, the column of icons at its left: their list, and where each
/// is. With one open the title hides that list and still draws the icons.
static SECTIONS: std::sync::Mutex<(u64, Vec<[f32; 4]>)> = std::sync::Mutex::new((0, Vec::new()));

/// Keeps where the map's sections are while their list shows. In the menus' frame.
fn note_sections() {
    let (base, root) = (BASE.load(Ordering::Acquire), MENU_ROOT.load(Ordering::Relaxed));
    if base == 0 || root == 0 || ui_mode() != UiMode::Map {
        return;
    }
    // SAFETY: sane widgets only.
    let lists = unsafe { menu_lists(base, root) };
    // Icons, no words beside them.
    if let Some((l, rows)) = lists.iter().find(|(_, rows)| rows.iter().all(|r| r.bounds[2] < 2.0 * r.bounds[3])) {
        *SECTIONS.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = (*l, rows.iter().map(|r| r.bounds).collect());
    }
}

/// The section of the map at `cursor`: `Some(true)` while the list of one is open,
/// which has to close before a section can be picked.
pub(crate) fn section_waits(cursor: [f32; 2]) -> Option<bool> {
    looked(|l| l.section.filter(|_| l.cursor == cursor))?
}

/// `section_waits`, on the menus' own thread.
fn section_at(cursor: [f32; 2]) -> Option<bool> {
    let (base, root) = (BASE.load(Ordering::Acquire), MENU_ROOT.load(Ordering::Relaxed));
    if base == 0 || root == 0 || ui_mode() != UiMode::Map {
        return None;
    }
    let sections = SECTIONS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let l = sections.0;
    // SAFETY: sane widgets; the parent at +0x70.
    unsafe {
        let on = widget_sane(base, l)
            && shown_on_screen(base, ((l + 0x70) as *const u64).read_unaligned())
            && ui_point(base, root, cursor).is_some_and(|(px, py)| sections.1.iter().any(|&b| rect_area_at(b, px, py).is_some()));
        on.then(|| !widget_visible(l))
    }
}

/// The lists shown on the map now, as one number; 0 with none.
pub(crate) fn lists_shown() -> u64 {
    looked(|l| l.lists.iter().fold(0, |v, &(l, _)| v ^ l)).unwrap_or(0)
}

/// Whether the row at `cursor` shows the prompt to go right: it opens a list.
pub(crate) fn row_opens(cursor: [f32; 2]) -> bool {
    let prompts = PROMPTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    prompts.1.iter().any(|p| {
        p.controls == [larp_core::pad::PadControl::Right] && (p.area[1] - p.area[3]..=p.area[1] + 2.0 * p.area[3]).contains(&cursor[1])
    })
}

/// Visible widgets in the subtree of `w` (four levels).
unsafe fn visible_parts(base: usize, w: u64, depth: u32) -> usize {
    // SAFETY: sane widgets only.
    unsafe {
        if depth > 4 || !widget_sane(base, w) || !widget_visible(w) {
            return 0;
        }
        1 + widget_kids(base, w).into_iter().map(|c| visible_parts(base, c, depth + 1)).sum::<usize>()
    }
}

/// The hover on the input poll. On a visible vertical list under the cursor,
/// steps the focus with the d-pad from the focused row (its highlight in the
/// focused state) to the row under the cursor; a click waits for the steps.
pub(crate) fn hover_poll() {
    if FRAME_HOOKED.load(Ordering::Acquire) {
        // The menus' frame runs it. Also while that frame stands still (a save loads, a long hitch):
        // the title may be taking the page apart, and reading it from here crashed the game.
        if ui_mode() == UiMode::None {
            forget_menu();
        }
        return;
    }
    hover_now();
    look();
}

/// What the menus' frame last saw. The title takes its pages apart and builds them
/// in that frame, so no other thread may walk them: a click asks this instead.
struct Look {
    at: u64,
    cursor: [f32; 2],
    /// Each list and its rows, as parts of the screen.
    lists: Vec<(u64, Vec<[f32; 4]>)>,
    /// For the cursor: `section_waits`, and the steps to the tab under it with the
    /// bar and tab that can be picked there.
    section: Option<bool>,
    tab: Option<(i32, Option<(u64, i32)>)>,
    /// The pause menu's four tabs: the one picked, and the one under the cursor.
    pages: Option<(i32, Option<i32>)>,
    /// The page of the two characters shows, with nothing else to pick.
    characters: bool,
    /// One of the two is up close: the arrow that goes back to both (-1 left, 1 right).
    close: Option<i32>,
    /// Where the bar behind the four tabs ends, as a part of the screen.
    bar: Option<f32>,
    /// The cursor is on an arrow of a setting with choices: -1 for the left one, 1 for the right one.
    arrow: Option<i32>,
    /// The slider the mouse holds, else the one the cursor is on.
    slider: Option<Slider>,
}

static LOOK: std::sync::Mutex<Look> = std::sync::Mutex::new(Look { at: 0, cursor: [-1.0; 2], lists: Vec::new(), section: None, tab: None, pages: None, characters: false, close: None, bar: None, arrow: None, slider: None });

/// Takes the look, on the menus' own thread: at once when the cursor is elsewhere,
/// else every 30 ms.
fn look() {
    let (now, cursor) = (now_ms(), mm::cursor_norm());
    {
        let last = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let every = if SLIDER_HELD.load(Ordering::Acquire) != 0 { 8 } else { 30 };
        if last.cursor == cursor && now.saturating_sub(last.at) < every {
            return;
        }
    }
    let (base, root) = (BASE.load(Ordering::Acquire), MENU_ROOT.load(Ordering::Relaxed));
    let mut new = Look { at: now, cursor, lists: Vec::new(), section: None, tab: None, pages: None, characters: false, close: None, bar: None, arrow: None, slider: None };
    if base != 0 && root != 0 && ui_mode() != UiMode::None {
        // SAFETY: sane widgets only.
        unsafe {
            if widget_sane(base, root)
                && let Some([x, y, w, h]) = widget_bounds(base, root)
            {
                let part = |b: [f32; 4]| [(b[0] - x) / w, (b[1] - y) / h, b[2] / w, b[3] / h];
                new.lists = menu_lists(base, root).into_iter().map(|(l, rows)| (l, rows.iter().map(|r| part(r.bounds)).collect())).collect();
            }
            if let Some(bar) = four_tabs(base, root, 0) {
                let at = ui_point(base, root, cursor).and_then(|(px, py)| tab_bar_at(base, root, 0, px, py)).filter(|t| t.0 == bar);
                new.pages = Some((((bar + 0x33c) as *const i32).read_unaligned(), at.map(|t| t.1)));
                if let (Some(b), Some([_, y, _, h])) = (widget_bounds(base, bar), widget_bounds(base, root)) {
                    new.bar = Some((b[1] + b[3] + BAR_BELOW_TABS - y) / h);
                }
            }
            new.characters = new.lists.is_empty() && ui_mode() == UiMode::Menu && new.pages.is_some_and(|p| p.0 == 0);
            new.close = if new.pages.is_some_and(|p| p.0 == 0) { sides::close_up(base, root) } else { None };
            sides::find(base, root);
            new.arrow = ui_point(base, root, cursor).and_then(|(px, py)| arrow_at(base, root, px, py));
            new.slider = ui_point(base, root, cursor).and_then(|(px, py)| match SLIDER_HELD.load(Ordering::Acquire) {
                0 => slider_at(base, root, px, py),
                held => slider_of(base, held, px),
            });
            new.section = section_at(cursor);
            new.tab = tab_steps_at(cursor).map(|steps| (steps, ui_point(base, root, cursor).and_then(|(px, py)| tab_bar_at(base, root, 0, px, py))));
        }
    }
    *LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = new;
}

/// The two arrows beside a setting's choice, by their names' hashes.
const ARROW_LEFT: u32 = 0xafc3_8984;
const ARROW_RIGHT: u32 = 0x0a81_dbc8;

/// The arrow at a point on a row of the lists: as wide as it is and as high as its row.
unsafe fn arrow_at(base: usize, root: u64, px: f32, py: f32) -> Option<i32> {
    unsafe fn find(base: usize, w: u64, depth: u32, px: f32) -> Option<i32> {
        // SAFETY: sane widgets only.
        unsafe {
            if depth > 5 || !widget_sane(base, w) || !widget_visible(w) {
                return None;
            }
            let way = match ((w + 0x134) as *const u32).read_unaligned() {
                ARROW_LEFT => -1,
                ARROW_RIGHT => 1,
                _ => return widget_kids(base, w).into_iter().find_map(|c| find(base, c, depth + 1, px)),
            };
            let [x, _, width, _] = widget_bounds(base, w)?;
            // Half the gap between the two on each side.
            (x - 8.0..=x + width + 8.0).contains(&px).then_some(way)
        }
    }
    // SAFETY: sane widgets only.
    unsafe {
        let lists = menu_lists(base, root);
        let row = lists.iter().flat_map(|(_, rows)| rows).find(|r| rect_area_at(r.bounds, px, py).is_some())?;
        find(base, row.widget, 0, px)
    }
}

/// The arrow of a setting a click at `cursor` is on: -1 left, 1 right.
pub(crate) fn arrow_clicked(cursor: [f32; 2]) -> Option<i32> {
    looked(|l| l.arrow.filter(|_| l.cursor == cursor))?
}

/// The bar of a setting's slider: its kind and its name's hash; its lowest and highest value, and the value now.
const SLIDER_VTABLE: u64 = 0x0619_f340;
const SLIDER: u32 = 0x6ac6_9923;
const SLIDER_MIN: u64 = 0x1e0;
const SLIDER_MAX: u64 = 0x1e4;
const SLIDER_VALUE: u64 = 0x1ec;
/// The slider the mouse holds, 0 for none.
static SLIDER_HELD: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
struct Slider {
    widget: u64,
    value: f32,
    /// The value at the cursor.
    want: f32,
    range: f32,
}

/// The slider `w` with the cursor at `px`; `None` when it is no slider (any more).
unsafe fn slider_of(base: usize, w: u64, px: f32) -> Option<Slider> {
    // SAFETY: `w` is checked before it is read.
    unsafe {
        if !widget_sane(base, w)
            || (w as *const u64).read_unaligned() != base as u64 + SLIDER_VTABLE
            || ((w + 0x134) as *const u32).read_unaligned() != SLIDER
            || !readable(w, 0x220)
        {
            return None;
        }
        let [x, _, width, _] = widget_bounds(base, w)?;
        let [min, max, value] = [SLIDER_MIN, SLIDER_MAX, SLIDER_VALUE].map(|at| ((w + at) as *const f32).read_unaligned());
        let range = max - min;
        (width > 1.0 && range > 0.0 && range.is_finite() && value.is_finite())
            .then(|| Slider { widget: w, value, want: min + ((px - x) / width).clamp(0.0, 1.0) * range, range })
    }
}

/// The slider at a point on a row of the lists: a little longer than it is, and as high as its row.
unsafe fn slider_at(base: usize, root: u64, px: f32, py: f32) -> Option<Slider> {
    unsafe fn find(base: usize, w: u64, depth: u32, px: f32) -> Option<Slider> {
        // SAFETY: sane widgets only.
        unsafe {
            if depth > 7 || !widget_sane(base, w) || !widget_visible(w) {
                return None;
            }
            if let Some(slider) = slider_of(base, w, px) {
                let [x, _, width, _] = widget_bounds(base, w)?;
                return (x - 16.0..=x + width + 16.0).contains(&px).then_some(slider);
            }
            widget_kids(base, w).into_iter().find_map(|c| find(base, c, depth + 1, px))
        }
    }
    // SAFETY: sane widgets only.
    unsafe {
        let lists = menu_lists(base, root);
        let row = lists.iter().flat_map(|(_, rows)| rows).find(|r| rect_area_at(r.bounds, px, py).is_some())?;
        find(base, row.widget, 0, px)
    }
}

/// Takes hold of the slider a click at `cursor` is on.
pub(crate) fn slider_take(cursor: [f32; 2]) -> bool {
    let slider = looked(|l| l.slider.filter(|_| l.cursor == cursor)).flatten();
    SLIDER_HELD.store(slider.map_or(0, |s| s.widget), Ordering::Release);
    slider.is_some()
}

pub(crate) fn slider_drop() {
    SLIDER_HELD.store(0, Ordering::Release);
}

/// The slider the mouse holds: its value, the value at the cursor, and from its lowest to its highest.
pub(crate) fn slider_held() -> Option<(f32, f32, f32)> {
    let held = SLIDER_HELD.load(Ordering::Acquire);
    looked(|l| l.slider.filter(|s| s.widget == held).map(|s| (s.value, s.want, s.range)))?
}

/// How far the bar goes on below its tabs, in the menus' units.
const BAR_BELOW_TABS: f32 = 40.0;

/// Whether a point this far down the screen (0 to 1) is on the bar of the four tabs.
pub(crate) fn on_tab_bar(y: f32) -> bool {
    looked(|l| l.bar).flatten().is_some_and(|bottom| y <= bottom)
}

/// With one of the two characters up close, the arrow that goes back to both.
pub(crate) fn character_back() -> Option<i32> {
    looked(|l| l.close)?
}

/// The pause menu's bar of four tabs under `w`.
unsafe fn four_tabs(base: usize, w: u64, depth: u32) -> Option<u64> {
    // SAFETY: sane widgets only.
    unsafe {
        if depth > 18 || !widget_sane(base, w) || !widget_visible(w) {
            return None;
        }
        if (w as *const u64).read_unaligned() == base as u64 + TAB_BAR_VTABLE && readable(w, 0x350) {
            return (tab_count(base, w, 0) == Some(4)).then_some(w);
        }
        widget_kids(base, w).into_iter().find_map(|c| four_tabs(base, c, depth + 1))
    }
}

/// The one of the pause menu's four pages whose tab a click at `cursor` is on.
/// The title counts the presses to know when to make the room of the two
/// characters ready: a way of several tabs takes as many, see [`page_way`].
pub(crate) fn page_clicked(cursor: [f32; 2]) -> Option<i32> {
    looked(|l| l.pages.filter(|_| l.cursor == cursor)?.1)?
}

/// How many tabs a tab bar has.
unsafe fn tab_count(base: usize, w: u64, depth: u32) -> Option<usize> {
    // SAFETY: sane widgets only.
    unsafe {
        let kids = widget_kids(base, w);
        if kids.len() >= 2 && kids.iter().all(|&k| (k as *const u64).read_unaligned() == base as u64 + TAB_VTABLE) {
            return Some(kids.len());
        }
        if depth > 4 {
            return None;
        }
        kids.into_iter().find_map(|c| tab_count(base, c, depth + 1))
    }
}

/// On the page of the two characters, the arrow a click at `cursor` stands for: -1 left
/// and 1 right for the character on that side, 0 for none between them; with one up
/// close the way back to both, anywhere. `None` on other pages.
pub(crate) fn character_side(cursor: [f32; 2]) -> Option<i32> {
    if let Some(back) = character_back() {
        return Some(back);
    }
    looked(|l| l.characters).filter(|&on| on).map(|_| side_of(cursor[0]))
}

fn side_of(x: f32) -> i32 {
    if x < 0.4 {
        -1
    } else if x > 0.6 {
        1
    } else {
        0
    }
}

/// Whether a point is on one of the lists at the left of the map, its headers and gaps included.
pub(crate) fn over_map_list([x, y]: [f32; 2]) -> bool {
    looked(|l| {
        l.lists.iter().any(|(_, rows)| {
            let (left, right) = rows.iter().fold((f32::MAX, f32::MIN), |(a, b), r| (a.min(r[0]), b.max(r[0] + r[2])));
            let (top, bottom) = rows.iter().fold((f32::MAX, f32::MIN), |(a, b), r| (a.min(r[1]), b.max(r[1] + r[3])));
            (left..=right).contains(&x) && (top..=bottom).contains(&y)
        })
    })
    .unwrap_or(false)
}

/// Whether the wheel at a point is for the lists at the left of the map, not for the map's zoom: on the
/// icons of the sections, or anywhere on the panel of an open list, its title and headers included.
pub(crate) fn over_map_panel(at: [f32; 2]) -> bool {
    if on_tab_bar(at[1]) {
        return false;
    }
    let icons = SECTIONS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0;
    over_map_list(at) || section_waits(at).is_some() || looked(|l| on_open_panel(&l.lists, icons, at[0])).unwrap_or(false)
}

/// Whether a point this far across the screen is on the panel of an open list: it is as high as the
/// screen, unlike the column of the sections' `icons`.
fn on_open_panel(lists: &[(u64, Vec<[f32; 4]>)], icons: u64, x: f32) -> bool {
    lists.iter().filter(|(l, _)| *l != icons).any(|(_, rows)| {
        let (left, right) = rows.iter().fold((f32::MAX, f32::MIN), |(a, b), r| (a.min(r[0]), b.max(r[0] + r[2])));
        (left..=right).contains(&x)
    })
}

/// Reads the last look, `None` when there is none of late.
fn looked<T>(read: impl FnOnce(&Look) -> T) -> Option<T> {
    let look = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    (now_ms().saturating_sub(look.at) < 500).then(|| read(&look))
}

/// The last look was with the cursor where it is now.
pub(crate) fn looked_at(cursor: [f32; 2]) -> bool {
    looked(|l| l.cursor == cursor) == Some(true)
}

/// Back in the game: the next menu brings its own root.
fn forget_menu() {
    MENU_ROOT.store(0, Ordering::Relaxed);
    TAKEN_ROOT.store(0, Ordering::Relaxed);
    UNKNOWN_SINCE.store(0, Ordering::Relaxed);
    sides::set(0);
}

fn hover_now() {
    let mode = ui_mode();
    if mode == UiMode::None {
        forget_menu();
    }
    // While the mouse holds a slider its row keeps the focus, wherever the cursor goes.
    if mode == UiMode::None || !mm::menu_steps_idle() || SLIDER_HELD.load(Ordering::Acquire) != 0 {
        return;
    }
    let base = BASE.load(Ordering::Acquire);
    // Once a scroll has come to rest, what it brought under the cursor.
    let rested = WHEEL_REST.load(Ordering::Acquire) && now_ms().saturating_sub(WHEELED_AT.load(Ordering::Relaxed)) >= 300;
    if base == 0 || !(mm::hover_pending() || rested || MENU_WHEEL.load(Ordering::Acquire) != 0) {
        return;
    }
    // Rows still gliding by take no focus: it goes to the one they stop at.
    if WHEEL_REST.load(Ordering::Acquire) && !rested && MENU_WHEEL.load(Ordering::Acquire) == 0 {
        return;
    }
    let root = menu_root(base);
    if root == 0 {
        return;
    }
    let wheel = MENU_WHEEL.swap(0, Ordering::AcqRel);
    let moved = mm::take_hover_if_moved();
    if wheel == 0 && moved.is_none() && !rested {
        return;
    }
    if rested {
        WHEEL_REST.store(false, Ordering::Release);
    }
    let cursor = moved.unwrap_or_else(mm::cursor_norm);
    let Some((px, py)) = (unsafe { ui_point(base, root, cursor) }) else { return };
    // SAFETY: sane widgets only.
    let lists = unsafe { menu_lists(base, root) };
    let under = |rows: &[MenuRow]| rows.iter().position(|r| rect_area_at(r.bounds, px, py).is_some());
    let focused = |l: u64, rows: &[MenuRow]| match rows.iter().enumerate().filter(|r| r.1.focused).map(|r| r.0).collect::<Vec<_>>()[..] {
        [one] => Some(one),
        // SAFETY: a list and its rows read just now.
        [] => unsafe { focused_row(base, l, rows) },
        _ => None,
    };
    if wheel != 0 {
        let mut boxes = Vec::new();
        // SAFETY: sane widgets, read just now.
        let found = unsafe {
            scroll_boxes(base, root, 0, &mut boxes);
            // The box under the cursor, else the one of the list with the focus,
            // else the page's text (Brief's, beside its menu).
            let b = scroll_box_at(base, root, 0, px, py).or_else(|| {
                lists.iter().filter_map(|&(l, _)| scroll_box_of(base, l)).find(|&b| scroll_room(base, b).is_some_and(|r| r[0] > 1.0 || r[1] > 1.0))
            });
            let b = b.or_else(|| boxes.iter().copied().find(|&b| scroll_room(base, b).is_some_and(|r| r[0] > 1.0 || r[1] > 1.0)));
            // At its end it stays there: a step of the keys would go back to the
            // row with the focus.
            b.and_then(|b| Some((b, widget_bounds(base, b)?, scroll_room(base, b)?)))
                .map(|(b, own, room)| scroll_to(base, b, wheel_goal(scroll_at(b), [own[2], own[3]], room, scrolls_from_top(base, b), wheel), true))
        };
        if found.is_some() {
            WHEELED_AT.store(now_ms(), Ordering::Relaxed);
            WHEEL_REST.store(true, Ordering::Release);
            return;
        }
        // A menu beside a text does not move with the wheel, also when all of the
        // text shows.
        // SAFETY: sane widgets, read just now.
        if mode == UiMode::Menu && !boxes.is_empty() && !lists.iter().any(|&(l, _)| boxes.contains(&l) || unsafe { scroll_box_of(base, l) }.is_some()) {
            return;
        }
        // Nothing to scroll: the list under the cursor, else the one holding the
        // focus, goes to the next row up (a notch up) or down.
        let Some((l, rows)) = lists.iter().find(|(_, r)| under(r).is_some()).or_else(|| lists.iter().find(|(l, r)| focused(*l, r).is_some()))
        else {
            mm::set_menu_steps(wheel);
            return;
        };
        // A gallery is no column: its next item is not the one above or below.
        if rows.windows(2).any(|w| w[1].bounds[1] < w[0].bounds[1] + w[0].bounds[3] - 1.0) {
            return;
        }
        let Some(current) = focused(*l, rows) else { return };
        let target = current as i32 - wheel;
        if (0..rows.len() as i32).contains(&target) {
            // SAFETY: a list and row read just now.
            if !unsafe { focus_row_now(base, *l, rows[target as usize].widget) } {
                mm::set_menu_steps(wheel);
            }
        } else {
            // Past the visible rows: the game scrolls its list.
            mm::set_menu_steps(wheel);
        }
        return;
    }
    for (l, rows) in &lists {
        let Some(target) = under(rows) else { continue };
        let current = focused(*l, rows);
        // In a scroll box the row with the focus may be out of sight.
        if (current.is_some() || rows[target].index.is_some())
            && current != Some(target)
            // SAFETY: a list and row read just now.
            && !unsafe { focus_row_now(base, *l, rows[target].widget) }
            && let Some(current) = current
        {
            // Not on the map: the keys would move what is behind its lists.
            if mode == UiMode::Menu && rows[target].index.is_none() {
                mm::set_menu_steps(current as i32 - target as i32);
            }
        }
        return;
    }
}

/// The row that has the focus in list widget `l`, by its controller's own
/// index (the map's rows show the focus in other colours than the menus').
/// `None` when it counts other rows than `rows`.
unsafe fn focused_row(base: usize, l: u64, rows: &[MenuRow]) -> Option<usize> {
    // SAFETY: a controller of `l`, checked readable; the place of its focused
    // row at +0x1a4, its count of rows at +0x1a8.
    let (at, count) = unsafe {
        let ctrl = list_controller(base, l)?;
        (((ctrl + 0x1a4) as *const i32).read_unaligned(), ((ctrl + 0x1a8) as *const i32).read_unaligned())
    };
    if rows.iter().any(|r| r.index.is_some()) {
        return rows.iter().position(|r| r.index == Some(at));
    }
    (count == rows.len() as i32 && (0..count).contains(&at)).then_some(at as usize)
}

/// When the hover last set a focus (ms).
static FOCUS_SET_AT: AtomicU64 = AtomicU64::new(0);

/// The menus' frame has taken the cursor's last move and the wheel, and the
/// game has had a moment for the focus it was given: a click lands on the row
/// now under the cursor.
pub(crate) fn hover_settled() -> bool {
    // In this order: a frame that took the move is over before the time of the
    // focus it set is read.
    !frame_hover_live() && !FRAME_HOOKED.load(Ordering::Acquire)
        || (frame_hover_live()
            && !mm::hover_pending()
            && !(WHEEL_REST.load(Ordering::Acquire) && now_ms().saturating_sub(WHEELED_AT.load(Ordering::Relaxed)) < 400)
            && !FRAME_BUSY.load(Ordering::Acquire)
            && MENU_WHEEL.load(Ordering::Acquire) == 0
            && now_ms().saturating_sub(FOCUS_SET_AT.load(Ordering::Relaxed)) >= 80)
}

/// Logs what a click that was given up waited for.
pub(crate) fn note_lost_click() {
    tracing::info!(
        list_known = MENU_ROOT.load(Ordering::Relaxed) != 0,
        hover_pending = mm::hover_pending(),
        wheel_moving = WHEEL_REST.load(Ordering::Acquire),
        frame_busy = FRAME_BUSY.load(Ordering::Acquire),
        "menu mouse: a click was dropped, the hover never got to its row"
    );
}

/// The map has gone to the place of the row the mouse gave the focus. The title waits a moment
/// before it does, and a press before that is for the place it was on.
pub(crate) fn map_followed() -> bool {
    /// Presses 60 and 120 ms after the focus were too early, those from 300 ms on were not.
    const FOLLOWS_MS: u64 = 500;
    now_ms().saturating_sub(FOCUS_SET_AT.load(Ordering::Relaxed)) >= FOLLOWS_MS
}

/// Whether both points are on one row of the lists that show.
pub(crate) fn same_row(a: [f32; 2], b: [f32; 2]) -> bool {
    let on = |r: [f32; 4], [x, y]: [f32; 2]| rect_area_at(r, x, y).is_some();
    looked(|l| l.lists.iter().flat_map(|(_, rows)| rows).any(|&r| on(r, a) && on(r, b))).unwrap_or(false)
}

/// Wheel notches for the menus' frame (positive: up).
static MENU_WHEEL: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// The menus' frame runs the hover: the wheel moves the focus there too.
pub(crate) fn frame_hover_live() -> bool {
    now_ms().saturating_sub(FRAME_HOVER_AT.load(Ordering::Relaxed)) < 500
}

pub(crate) fn add_menu_wheel(notches: i32) {
    MENU_WHEEL.fetch_add(notches, Ordering::AcqRel);
}

struct MenuRow {
    bounds: [f32; 4],
    focused: bool,
    widget: u64,
    /// Its place among its list's children, for the items of a scroll box.
    index: Option<i32>,
}

/// The visible lists under `root`, each with its visible rows top to bottom or
/// the visible items of its gallery.
unsafe fn menu_lists(base: usize, root: u64) -> Vec<(u64, Vec<MenuRow>)> {
    let mut lists = Vec::new();
    // SAFETY: sane widgets only.
    unsafe {
        if widget_sane(base, root) {
            scan_lists(base, root, 0, &mut lists);
        }
    }
    lists
}

/// The visible rows of `l`, top to bottom; `None` unless they stand in one
/// column.
unsafe fn list_rows(base: usize, l: u64) -> Option<Vec<MenuRow>> {
    let hl_vt = (base as u64).wrapping_add(ROW_HIGHLIGHT_VTABLE);
    let mut rows: Vec<MenuRow> = Vec::new();
    // SAFETY: sane widgets only.
    unsafe {
        for c in widget_kids(base, l) {
            let kids = widget_kids(base, c);
            if !widget_visible(c) || kids.len() < 2 {
                continue;
            }
            let Some(h) = kids.iter().copied().find(|&k| (k as *const u64).read_unaligned() == hl_vt) else { continue };
            let Some(bounds) = widget_bounds(base, c) else { continue };
            rows.push(MenuRow { bounds, focused: ((h + 0x12c) as *const u32).read_unaligned() == ROW_STATE_FOCUSED, widget: c, index: None });
        }
    }
    rows.sort_by(|a, b| a.bounds[1].total_cmp(&b.bounds[1]));
    // One column, rows with a size and not overlapping (the map has containers
    // that hold highlights but no rows).
    let column = rows.len() >= 2
        && rows.iter().all(|r| r.bounds[2] > 1.0 && r.bounds[3] > 1.0 && (r.bounds[0] - rows[0].bounds[0]).abs() <= 1.0)
        && rows.windows(2).all(|w| w[1].bounds[1] >= w[0].bounds[1] + w[0].bounds[3] - 1.0);
    column.then_some(rows)
}

/// Whether a click at the cursor lands on something: `Some(false)` when the
/// menu shows lists and the cursor is on none of their rows (nor on a tab
/// bar), `None` when this menu's lists are not known.
pub(crate) fn click_lands([x, y]: [f32; 2]) -> Option<bool> {
    looked(|l| (!l.lists.is_empty()).then(|| l.lists.iter().flat_map(|(_, rows)| rows).any(|&r| rect_area_at(r, x, y).is_some())))?
}

#[cfg(test)]
mod tests {
    use super::{AtomicPair, MouseOwner, heading_of, mouse_owner, rect_inside, registered_raw_devices, share_latched, turn_between, window_class};

    #[test]
    fn the_panel_of_an_open_list_is_as_high_as_the_screen() {
        use super::on_open_panel;
        let icons = (1, vec![[0.01, 0.1, 0.02, 0.04], [0.01, 0.2, 0.02, 0.04]]);
        let open = (2, vec![[0.05, 0.1, 0.2, 0.05], [0.05, 0.5, 0.2, 0.05]]);
        assert!(on_open_panel(&[icons.clone(), open], 1, 0.1));
        assert!(!on_open_panel(&[icons.clone()], 1, 0.015));
        assert!(!on_open_panel(&[icons], 1, 0.1));
    }

    #[test]
    fn a_list_that_lives_outlasts_the_freed_ones() {
        use super::{MOST_LISTS, forget_lists};
        // The oldest lives, every other one was freed.
        let mut lists: Vec<(u64, u64)> = (0..MOST_LISTS as u64).map(|i| (i, i)).collect();
        forget_lists(&mut lists, |l| l.0 % 2 == 0);
        assert_eq!(lists.len(), MOST_LISTS / 2);
        assert_eq!(lists[0], (0, 0));
        // All live: the oldest make room.
        let mut lists: Vec<(u64, u64)> = (0..MOST_LISTS as u64).map(|i| (i, i)).collect();
        forget_lists(&mut lists, |_| true);
        assert_eq!(lists.len(), MOST_LISTS * 3 / 4);
        assert_eq!(lists.last(), Some(&(MOST_LISTS as u64 - 1, MOST_LISTS as u64 - 1)));
    }

    #[test]
    fn memory_is_readable_until_it_is_freed() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_NOACCESS, PAGE_READWRITE, VirtualAlloc, VirtualFree, VirtualProtect};
        // SAFETY: three pages of our own, the last one closed.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), 0x3000, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
            let mut old = 0;
            assert!(!at.is_null() && VirtualProtect(at.byte_add(0x2000), 0x1000, PAGE_NOACCESS, &mut old) != 0);
            let at = at as u64;
            assert!(super::readable(at + 0xff0, 0x20) && super::readable_now(at, 0x2000));
            assert!(!super::readable(at + 0x1ff0, 0x20) && !super::readable_now(at + 0x1ff0, 0x20));
            assert!(VirtualFree(at as *mut _, 0, MEM_RELEASE) != 0);
            assert!(!super::readable_now(at, 8));
        }
        assert!(!super::readable(0, 8) && !super::readable_now(u64::MAX - 2, 8));
    }

    #[test]
    fn the_wheel_scrolls_a_fifth_of_the_box_and_stops_at_its_ends() {
        let (shows, room) = ([1886.0, 1000.0], [0.0, 500.0]);
        assert_eq!(super::wheel_goal([0.0, 0.0], shows, room, true, -1), [0.0, 200.0]);
        assert_eq!(super::wheel_goal([0.0, 400.0], shows, room, true, -1), [0.0, 500.0]);
        assert_eq!(super::wheel_goal([0.0, 100.0], shows, room, true, 1), [0.0, 0.0]);
        // A row of cards goes sideways.
        assert_eq!(super::wheel_goal([0.0, 0.0], [1000.0, 400.0], [3000.0, 0.0], true, -2), [400.0, 0.0]);
        // Brief's text, opened at its bottom: up is below 0, and 0 is as far down as it goes.
        let (shows, room) = ([1928.0, 1500.0], [0.0, 8000.0]);
        assert_eq!(super::wheel_goal([0.0, 0.0], shows, room, false, 1), [0.0, -300.0]);
        assert_eq!(super::wheel_goal([0.0, -300.0], shows, room, false, -2), [0.0, 0.0]);
        assert_eq!(super::wheel_goal([0.0, -7900.0], shows, room, false, 1), [0.0, -8000.0]);
    }

    #[test]
    fn a_side_of_the_screen_is_a_character_and_the_middle_is_none() {
        assert_eq!([0.02, 0.39, 0.5, 0.61, 0.98].map(super::side_of), [-1, -1, 0, 1, 1]);
    }

    #[test]
    fn an_item_is_cut_to_what_its_box_shows() {
        assert_eq!(super::overlap([0.0, 90.0, 10.0, 20.0], [0.0, 0.0, 10.0, 100.0]), Some([0.0, 90.0, 10.0, 10.0]));
        assert_eq!(super::overlap([0.0, 100.0, 10.0, 20.0], [0.0, 0.0, 10.0, 100.0]), None);
    }

    #[test]
    fn a_scope_turns_as_finely_as_the_normal_view() {
        use super::{NORMAL_FOV, look_scale};
        let scale = |title, fov| look_scale(title, fov, 1.0, 1.0);
        let half_tan = |degrees: f32| (degrees.to_radians() * 0.5).tan();
        // The picture moves as far per count as in the normal view, at every zoom of a scope.
        for fov in [18.18, 12.0, 8.7, 2.0] {
            let step = scale(1.0, fov) / half_tan(fov);
            assert!((step * half_tan(NORMAL_FOV) - 1.0).abs() < 1e-4, "{fov}: {step}");
        }
        // No jump on the way in, and never finer twice.
        assert!(scale(1.0, 29.9) > 0.98);
        let scales: Vec<f32> = (10..=60).map(|half| scale(1.0, half as f32 * 0.5)).collect();
        assert!(scales.windows(2).all(|w| w[0] < w[1] && w[1] - w[0] < 0.05), "{scales:?}");
        assert_eq!(scale(0.1, 18.0), 0.1);
    }

    #[test]
    fn the_scopes_sensitivity_and_the_steady_aim_are_for_a_zoomed_view_only() {
        use super::look_scale;
        // Plain aim, the normal view and a bad value: the title's own.
        for fov in [37.0, 39.3, 41.5, 57.0, 0.0, -1.1, f32::NAN] {
            assert_eq!(look_scale(1.0, fov, 3.0, 0.5), 1.0);
        }
        // A pistol's optic: as the title has it, with both.
        assert_eq!(look_scale(1.0, 32.4, 1.0, 1.0), 1.0);
        assert!((look_scale(1.0, 32.4, 2.0, 0.3) - 0.6).abs() < 1e-4);
        let plain = look_scale(1.0, 12.0, 1.0, 1.0);
        assert!((look_scale(1.0, 12.0, 2.0, 1.0) / plain - 2.0).abs() < 1e-4);
        assert!((look_scale(1.0, 12.0, 1.0, 0.5) / plain - 0.5).abs() < 1e-4);
        assert!((look_scale(1.0, 12.0, 2.0, 0.5) / plain - 1.0).abs() < 1e-4);
    }

    #[test]
    fn turns_the_short_way_between_headings() {
        use std::f32::consts::{FRAC_PI_2, PI};
        // North is +Y; east is +X, a quarter turn clockwise.
        assert_eq!(heading_of(0.0, 1.0), Some(0.0));
        assert!((heading_of(1.0, 0.0).unwrap() + FRAC_PI_2).abs() < 1e-5);
        assert_eq!(heading_of(0.0, 0.0), None);
        assert!((turn_between(0.0, FRAC_PI_2) - FRAC_PI_2).abs() < 1e-5);
        // Across the back, not all the way round.
        assert!((turn_between(PI - 0.1, -PI + 0.1) - 0.2).abs() < 1e-5);
    }

    #[test]
    fn slow_camera_ticks_still_receive_recent_motion() {
        let motion = super::LookMotion::new();
        let mut last = 1_000_000;
        // Frame intervals reported in #824, followed by an ordinary frame.
        for interval in [103_700, 109_300, 105_700, 110_800, 131_200, 33_300] {
            let now = last + interval;
            motion.add(2, -3, last + 1_000);
            motion.add(-7, 9, now - 2_500);
            assert_eq!(motion.take(last, now), Some((-5, 6)));
            assert_eq!(motion.take(now, now + 1), Some((0, 0)));
            last = now;
        }
    }

    #[test]
    fn stale_motion_and_camera_transitions_do_not_jump() {
        let motion = super::LookMotion::new();
        motion.add(10, 30, 1_000);
        motion.add(0, 0, 115_000); // button-only report cannot refresh motion
        assert_eq!(motion.take(500, 120_000), None);
        motion.add(-1, 2, 130_000);
        assert_eq!(motion.take(120_000, 135_000), Some((-1, 2)));

        // Motion during a long cutscene must not leak into the next camera.
        let resume = 135_000 + super::MINIGAME_LOCK_US;
        motion.add(30, -7, resume - 1);
        assert_eq!(motion.take(135_000, resume), None);
        motion.add(5, 6, resume + 1);
        motion.clear();
        assert_eq!(motion.take(resume, resume + 40_000), Some((0, 0)));
    }

    #[test]
    fn mouse_owner_tells_ours_from_another_window_or_none() {
        use windows_sys::Win32::UI::Input::RAWINPUTDEVICE;
        let dev = |usage: u16, hwnd: usize| RAWINPUTDEVICE {
            usUsagePage: 0x01,
            usUsage: usage,
            dwFlags: 0,
            hwndTarget: hwnd as *mut std::ffi::c_void,
        };
        let ours = 0x1230 as *mut std::ffi::c_void;
        assert_eq!(mouse_owner(&[], ours), MouseOwner::Unregistered);
        // Another device class (the keyboard, usage 6) elsewhere does not matter.
        assert_eq!(mouse_owner(&[dev(0x06, 0x9990), dev(0x02, 0x1230)], ours), MouseOwner::Ours);
        assert_eq!(mouse_owner(&[dev(0x06, 0x1230)], ours), MouseOwner::Unregistered);
        assert_eq!(mouse_owner(&[dev(0x02, 0x4560)], ours), MouseOwner::Other(0x4560));
        assert_eq!(mouse_owner(&[dev(0x02, 0)], ours), MouseOwner::Other(0));
    }

    /// Raw-input registration is process-wide: the live tests take turns.
    static RAW_INPUT_SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A message-only window of a system class (destroy with `DestroyWindow`).
    fn message_window() -> *mut std::ffi::c_void {
        use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, HWND_MESSAGE};
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a NUL-terminated system class name; no parent but the message root.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null());
        hwnd
    }

    /// Registers (or with `RIDEV_REMOVE` and no window, removes) the mouse.
    fn register_mouse(hwnd: *mut std::ffi::c_void, flags: u32) -> bool {
        use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RegisterRawInputDevices};
        let rid = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x02, dwFlags: flags, hwndTarget: hwnd };
        // SAFETY: one entry, for a window of this process (or none to remove).
        unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) != 0 }
    }

    /// The real API, as the raw-input thread sees it: the last registration of
    /// the mouse wins and the process's registration list names the new target.
    #[test]
    fn raw_mouse_registration_follows_the_last_window() {
        use windows_sys::Win32::UI::Input::{RIDEV_INPUTSINK, RIDEV_REMOVE};
        use windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow;
        let _serial = RAW_INPUT_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (ours, theirs) = (message_window(), message_window());
        assert!(register_mouse(ours, RIDEV_INPUTSINK));
        assert_eq!(mouse_owner(&registered_raw_devices().unwrap(), ours), MouseOwner::Ours);
        assert!(register_mouse(theirs, RIDEV_INPUTSINK));
        assert_eq!(mouse_owner(&registered_raw_devices().unwrap(), ours), MouseOwner::Other(theirs as usize));
        assert!(window_class(theirs as usize).eq_ignore_ascii_case("static"));
        assert!(register_mouse(std::ptr::null_mut(), RIDEV_REMOVE));
        assert_eq!(mouse_owner(&registered_raw_devices().unwrap(), ours), MouseOwner::Unregistered);
        // SAFETY: the windows made above, on this thread.
        unsafe {
            DestroyWindow(ours);
            DestroyWindow(theirs);
        }
    }

    /// End to end: the real `vodka-raw-mouse` thread notices a later
    /// registration of the mouse and clears `RAW_THREAD_ACTIVE` so the game
    /// window path can take over.
    #[test]
    fn raw_thread_hands_over_when_another_component_takes_the_mouse() {
        use std::sync::atomic::Ordering;
        use windows_sys::Win32::UI::Input::{RIDEV_INPUTSINK, RIDEV_REMOVE};
        use windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow;
        if !super::raw_thread_enabled() {
            return;
        }
        let _serial = RAW_INPUT_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        super::start_raw_input_thread();
        assert!(super::RAW_THREAD_ACTIVE.load(Ordering::Acquire), "raw-input thread did not start");
        let theirs = message_window();
        assert!(register_mouse(theirs, RIDEV_INPUTSINK));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while super::RAW_THREAD_ACTIVE.load(Ordering::Acquire) {
            assert!(std::time::Instant::now() < deadline, "raw-input thread kept RAW_THREAD_ACTIVE");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        // It did not take the mouse back.
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert_eq!(mouse_owner(&registered_raw_devices().unwrap(), theirs), MouseOwner::Ours);
        assert!(!super::RAW_THREAD_ACTIVE.load(Ordering::Acquire));
        assert!(register_mouse(std::ptr::null_mut(), RIDEV_REMOVE));
        // SAFETY: the window made above, on this thread.
        unsafe { DestroyWindow(theirs) };
    }

    #[test]
    fn a_prompt_is_its_words_and_picture_but_not_the_line_of_them_all() {
        let line = [0.7, 0.9, 0.25, 0.05];
        let page = [0.0, 0.0, 1.0, 1.0];
        let select = vec![[0.8, 0.91, 0.02, 0.03], [0.75, 0.9, 0.08, 0.05], line, page];
        let back = vec![[0.92, 0.91, 0.02, 0.03], [0.87, 0.9, 0.08, 0.05], line, page];
        let both = [select.clone(), back.clone()];
        assert_eq!(super::prompt_area(&both, 0), Some(select[1]));
        assert_eq!(super::prompt_area(&both, 1), Some(back[1]));
        // Alone, its line is its own; the page is too tall.
        assert_eq!(super::prompt_area(&both[..1], 0), Some(line));
        assert_eq!(super::prompt_area(&[vec![select[0], page]], 0), Some(select[0]));
        assert_eq!(super::prompt_area(&[vec![]], 0), None);
    }

    #[test]
    fn rect_inside_clips_partially_scrolled_rows_with_slack() {
        let clip = Some([100.0, 200.0, 400.0, 300.0]);
        assert!(rect_inside([100.0, 200.0, 400.0, 40.0], clip));
        assert!(rect_inside([99.0, 198.5, 401.5, 40.0], clip)); // within 2 px slack
        assert!(!rect_inside([100.0, 190.0, 400.0, 40.0], clip)); // clipped at top edge
        assert!(!rect_inside([100.0, 470.0, 400.0, 40.0], clip)); // clipped at bottom edge
        assert!(rect_inside([100.0, 190.0, 400.0, 40.0], None));
    }

    #[test]
    fn atomic_pair_accumulates_and_drains_signed_deltas_without_carry_leak() {
        let pair = AtomicPair::new();
        assert_eq!(pair.take(), (0, 0));
        // Negative dx must not borrow from dy, and negative dy must preserve sign.
        pair.add(-12, 7);
        pair.add(-3, -20);
        pair.add(5, 1);
        assert_eq!(pair.take(), (-10, -12));
        assert_eq!(pair.take(), (0, 0));
        pair.add(42, -99);
        pair.clear();
        assert_eq!(pair.take(), (0, 0));
    }

    #[test]
    fn share_latched_shares_across_blending_cameras_in_same_engine_tick() {
        // Same block never reuses latch (next frame of same camera drains fresh delta).
        assert!(!share_latched(0x1000, 0x1000, 10_000, 10_500, 500, 500));
        // Different block within 1.5 ms shares even without engine_ms.
        assert!(share_latched(0x1000, 0x2000, 10_000, 11_000, 0, 0));
        // Different block > 1.5 ms later in the SAME engine tick shares.
        assert!(share_latched(0x1000, 0x2000, 10_000, 18_000, 500, 500));
        // Different block in a NEW engine tick (> 1.5 ms later) drains fresh delta.
        assert!(!share_latched(0x1000, 0x2000, 10_000, 43_333, 500, 533));
        // Stale (> 50 ms) never shares even if engine clock paused.
        assert!(!share_latched(0x1000, 0x2000, 10_000, 70_000, 500, 500));
    }

    #[test]
    fn tick_lock_is_locked_only_when_every_block_of_a_tick_is() {
        // 30 fps ticks (33.333 ms) with the engine clock in step: (µs, ms).
        let tick = |n: u64| (10_000 + n * 33_333, 500 + (n as u32) * 33);
        for live_first in [true, false] {
            let mut lock = super::TickLock::NEW;
            for n in 0..6 {
                let (us, ms) = tick(n);
                // A live block and an idle (locked) second one, both orders:
                // never locked, so the mouse stays on the look.
                let order = if live_first { [false, true] } else { [true, false] };
                for (k, block_locked) in order.into_iter().enumerate() {
                    let at = us + 2_000 * k as u64;
                    assert!(!lock.record(at, ms, block_locked), "tick {n}, live first {live_first}");
                }
            }
        }

        let mut lock = super::TickLock::NEW;
        let (us, ms) = tick(0);
        assert!(!lock.record(us, ms, false));
        // Only locked blocks from here on: known once their first tick ends.
        let (us, ms) = tick(1);
        assert!(!lock.record(us, ms, true));
        assert!(!lock.record(us + 3_000, ms, true));
        for n in 2..5 {
            let (us, ms) = tick(n);
            assert!(lock.record(us, ms, true));
            assert!(lock.record(us + 3_000, ms, true));
        }
        // A block that takes the mouse again unlocks at once, in its tick.
        let (us, ms) = tick(5);
        assert!(lock.record(us, ms, true));
        assert!(!lock.record(us + 3_000, ms, false));
        let (us, ms) = tick(6);
        assert!(!lock.record(us, ms, true));
    }

    #[test]
    fn tick_lock_handles_missing_and_paused_engine_clocks() {
        let mut lock = super::TickLock::NEW;
        assert!(!lock.record(1, 0, false));
        assert!(!lock.record(1_499, 0, true));
        assert!(!lock.record(2_000, 0, true));
        assert!(lock.record(4_000, 0, true));
        assert!(!lock.record(6_000, 42, false));
        assert!(!lock.record(10_000, 42, true));
        assert!(!lock.record(56_000, 42, true));
        assert!(lock.record(106_000, 42, true));
    }
}
