//! The performance monitor on F9: its state, its keys, its thread and its
//! part of a present.
//!
//! Three sides take part. The title's present publishes each frame's time
//! and what waited in it ([`frame`], a few relaxed loads and one store).
//! The monitor's thread wakes four times a second while the panel shows,
//! reads the sensors and the renderer's own state ([`snapshot`]), lays the
//! panel out ([`layout`]) and paints its text into an upload buffer, only
//! where something changed. Every present of the swap chain then draws the
//! panel with one triangle ([`shader`]): the graph, the bars and the
//! animations move on with the presents, without any text being drawn.
//! With the panel hidden the thread sleeps and a present reads two flags.

mod bench;
mod canvas;
pub mod config;
mod edit;
mod graph;
mod layout;
pub(super) mod sensors;
pub(crate) use sensors::{own_threads, thread_cycles};
mod shader;
mod snapshot;
pub(crate) mod stateline;
mod stats;
mod text;

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::cognac::Cause;
use config::{Act, Config, Corner, Mode, Motion};
use graph::{COLUMNS, Graph};
use layout::{Look, Scene};
use stats::Frame;

pub use edit::{Mouse, mouse};

/// The time between two looks at the figures.
const REFRESH: Duration = Duration::from_millis(250);

/// The player has the panel on; [`UNREAD`] until the settings were read.
static ON: AtomicU8 = AtomicU8::new(UNREAD);
const UNREAD: u8 = 2;
/// Hidden for a clean screenshot until this time ([`now_ms`]); 0: not.
static HIDDEN_UNTIL: AtomicU64 = AtomicU64::new(0);
static EDITING: AtomicBool = AtomicBool::new(false);
/// The panel, or what is left of it while it closes, is to be drawn.
static DRAWN: AtomicBool = AtomicBool::new(false);
/// Lines the detailed column is scrolled by.
static SCROLL: AtomicU32 = AtomicU32::new(0);
/// Resets asked for so far: of the statistics, and of what the graph shows.
static RESETS: AtomicU64 = AtomicU64::new(0);
/// Times the panel was shown: what was counted before has a gap after it.
static SHOWINGS: AtomicU64 = AtomicU64::new(0);
/// The output's size and format, as the last present had them.
static OUTPUT: AtomicU64 = AtomicU64::new(0);
static FORMAT: AtomicU32 = AtomicU32::new(0);
/// The queues' busy share in percent, by the host's queue clock.
static BUSY: AtomicU32 = AtomicU32::new(f32::NAN.to_bits());
/// The median and the 95% of the graph's span, for the graph's height.
static AIM: AtomicU64 = AtomicU64::new(0);
/// What the graph's top stands for, for the detailed column.
static TOP: AtomicU32 = AtomicU32::new(0);
/// The title's state: bit 0 known, 1 in play, 2 a cinematic camera, and
/// until when it counts as firing.
static TITLE: AtomicU8 = AtomicU8::new(0);
static FIRED_UNTIL: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// Whether the settings ask for the panel of 1.4.0.9 instead.
pub(super) fn classic() -> bool {
    static SEEN: AtomicU64 = AtomicU64::new(0);
    let n = config::changes();
    let seen = SEEN.load(Relaxed);
    if seen >> 1 == n {
        return seen & 1 != 0;
    }
    let classic = config::get().classic;
    SEEN.store(n << 1 | u64::from(classic), Relaxed);
    classic
}

/// Whether the player has the panel on.
pub fn on() -> bool {
    match ON.load(Acquire) {
        UNREAD => {
            // `COGNAC_PERF_OVERLAY` goes before the settings' own word.
            let asked = std::env::var("COGNAC_PERF_OVERLAY").unwrap_or_default().trim().to_ascii_lowercase();
            let on = match asked.as_str() {
                "" => config::get().enabled,
                "0" | "off" => false,
                "mini" | "small" => {
                    config::change(|c| c.mode = Mode::Mini);
                    true
                }
                _ => true,
            };
            let _ = ON.compare_exchange(UNREAD, u8::from(on), AcqRel, Acquire);
            if on && ON.load(Acquire) == 1 {
                SHOWINGS.fetch_add(1, AcqRel);
                wake();
            }
            on
        }
        on => on == 1,
    }
}

pub fn set_on(to: bool) {
    if on() == to {
        return;
    }
    ON.store(u8::from(to), Release);
    if to {
        SHOWINGS.fetch_add(1, AcqRel);
        HIDDEN_UNTIL.store(0, Relaxed);
        BUSY.store(f32::NAN.to_bits(), Relaxed);
    } else {
        EDITING.store(false, Release);
    }
    config::change(|c| c.enabled = to);
    tracing::info!(on = to, "F9 monitor: {}", if to { "opened" } else { "closed" });
    OPENED.store(now_ms(), Relaxed);
    SAID_DRAWN.store(false, Relaxed);
    wake();
}

/// When the panel was asked for last ([`now_ms`]).
static OPENED: AtomicU64 = AtomicU64::new(0);

/// Whether the log has the panel's first picture since it was opened: that
/// it was asked for and that it is on the screen are two lines, so that a
/// panel that does not show is told from a key that was not read.
static SAID_DRAWN: AtomicBool = AtomicBool::new(false);

/// Shows the panel in this form.
pub fn set_mode(mode: Mode) {
    config::change(|c| c.mode = mode);
    SCROLL.store(0, Relaxed);
    wake();
}

/// The panel is being arranged with the mouse: the title gets no input.
pub fn editing() -> bool {
    EDITING.load(Acquire)
}

pub fn act(act: Act) {
    match act {
        Act::Toggle => set_on(!on()),
        Act::NextMode => {
            let next = config::get().mode.next();
            set_mode(next);
            set_on(true);
        }
        Act::FullMini => {
            // From the small forms to the full one, from the large to MINI.
            let next = if on() && matches!(config::get().mode, Mode::Full | Mode::Compact | Mode::Advanced) { Mode::Mini } else { Mode::Full };
            set_mode(next);
            set_on(true);
        }
        Act::Edit => {
            let to = !editing();
            if to {
                set_on(true);
            }
            edit::ended();
            EDITING.store(to, Release);
        }
        Act::ResetStatistics => {
            RESETS.fetch_add(1, AcqRel);
        }
        Act::Benchmark => bench::toggle(),
        Act::Screenshot => {
            let hidden = HIDDEN_UNTIL.load(Relaxed) > now_ms();
            HIDDEN_UNTIL.store(if hidden { 0 } else { now_ms() + 5_000 }, Relaxed);
        }
    }
    wake();
}

/// Whether frames are looked at: for the panel, or for a benchmark that
/// goes on without it.
fn measuring() -> bool {
    on() || bench::running()
}

/// Whether the panel shows now: on, and not hidden for the moment.
fn wanted() -> bool {
    if !on() {
        return false;
    }
    if editing() {
        return true;
    }
    let now = now_ms();
    if HIDDEN_UNTIL.load(Relaxed) > now {
        return false;
    }
    let hides = hides();
    let title = TITLE.load(Relaxed);
    !(hides & 1 != 0 && title & 4 != 0 || hides & 2 != 0 && title & 3 == 1 || hides & 4 != 0 && FIRED_UNTIL.load(Relaxed) > now)
}

/// When the panel hides by itself: bits for cutscenes, the menu, firing.
fn hides() -> u8 {
    static SEEN: AtomicU64 = AtomicU64::new(0);
    let n = config::changes();
    let seen = SEEN.load(Relaxed);
    if seen >> 3 == n {
        return (seen & 7) as u8;
    }
    let c = config::get();
    let bits = u8::from(c.hide_in_cutscenes) | u8::from(c.hide_in_menu) << 1 | u8::from(c.hide_while_firing) << 2;
    SEEN.store(n << 3 | u64::from(bits), Relaxed);
    bits
}

/// The title's input side tells what the title is at: in play (where that
/// is known), under a cinematic camera, with the trigger held.
pub fn title(playing: Option<bool>, cinematic: bool, firing: bool) {
    let bits = playing.map_or(0, |p| 1 | u8::from(p) << 1) | u8::from(cinematic) << 2;
    TITLE.store(bits, Relaxed);
    if firing {
        FIRED_UNTIL.store(now_ms() + 1_200, Relaxed);
    }
}

fn playing() -> Option<bool> {
    let t = TITLE.load(Relaxed);
    (t & 1 != 0).then_some(t & 2 != 0)
}

/// The panel's keys, read while the game's window has the focus: from the
/// present and from the title's input, at most every 12 ms. A key acts once
/// however long it is held, and with exactly the modifiers it is set to.
pub(crate) fn keys() {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let (now, last) = (now_ms(), LAST.load(Relaxed));
    if now < last + 12 || LAST.compare_exchange(last, now, AcqRel, Relaxed).is_err() {
        return;
    }
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    static KEYS: Mutex<Keys> =
        Mutex::new(Keys { seen: 0, combos: [None; config::ACTS.len()], held: [false; config::ACTS.len()], ours: false, since: [0; 3] });
    let Ok(mut k) = KEYS.try_lock() else { return };
    let changes = config::changes();
    if k.seen != changes {
        k.combos = config::get().keys.map(Some);
        k.seen = changes;
    }
    let mut pid = 0u32;
    // SAFETY: plain queries of the foreground window.
    let ours = unsafe {
        let window = GetForegroundWindow();
        !window.is_invalid() && GetWindowThreadProcessId(window, Some(&mut pid)) != 0 && pid == std::process::id()
    };
    // (A press while another window had the focus is not ours: what the
    // system remembers of it is read away at the first look after.)
    let fresh = ours && !k.ours;
    k.ours = ours;
    if !ours {
        if editing() {
            act(Act::Edit);
        }
        return;
    }
    // SAFETY: plain queries of keys.
    let state = |vk: u8| unsafe { GetAsyncKeyState(i32::from(vk)) } as u16;
    let mut read: [(u8, u16); config::ACTS.len()] = [(0, 0); config::ACTS.len()];
    for i in 0..read.len() {
        let key = k.combos[i].map_or(0, |c| c.key);
        // (A look clears the system's note of a press: one look for each key.)
        read[i] = (key, read[..i].iter().find(|r| r.0 == key).map_or_else(|| if key == 0 { 0 } else { state(key) }, |r| r.1));
    }
    for (since, vk) in k.since.iter_mut().zip([0x10, 0x11, 0x12]) {
        *since = if state(vk) & 0x8000 == 0 { 0 } else if *since == 0 { now } else { *since };
    }
    let mut acts = None;
    for (i, (_, s)) in read.into_iter().enumerate() {
        let (down, tapped) = (s & 0x8000 != 0, s & 1 != 0 && !fresh);
        let pressed = (down || tapped) && !k.held[i];
        k.held[i] = down;
        if !pressed || fresh {
            continue;
        }
        if let Some(c) = k.combos[i]
            && [c.shift, c.ctrl, c.alt] == meant(k.since, now)
        {
            acts = Some(config::ACTS[i].0);
        }
    }
    drop(k);
    if let Some(a) = acts {
        if classic() {
            // The panel of 1.4.0.9 has one key and one action.
            if a == Act::Toggle {
                super::perf::toggle();
            }
        } else {
            act(a);
        }
    }
}

struct Keys {
    seen: u64,
    combos: [Option<config::Combo>; config::ACTS.len()],
    held: [bool; config::ACTS.len()],
    ours: bool,
    /// Since when Shift, Ctrl and Alt are down ([`now_ms`]; 0: up).
    since: [u64; 3],
}

/// Which of Shift, Ctrl and Alt are held for a key pressed now. One down for
/// longer than [`FOR_THE_TITLE`] is the title's (Shift runs, Ctrl crouches):
/// F9 on the run is F9, which else changed the panel's form and never closed
/// it.
fn meant(since: [u64; 3], now: u64) -> [bool; 3] {
    since.map(|s| s != 0 && now.saturating_sub(s) <= FOR_THE_TITLE)
}

const FOR_THE_TITLE: u64 = 1_500;

#[cfg(test)]
#[test]
fn a_modifier_held_for_the_title_is_not_the_hotkeys() {
    assert_eq!(meant([0, 0, 0], 9_000), [false; 3]);
    assert_eq!(meant([8_900, 0, 8_000], 9_000), [true, false, true]);
    assert_eq!(meant([3_000, 8_990, 0], 9_000), [false, true, false]);
    assert_eq!(meant([7_500, 7_499, 0], 9_000), [true, false, false]);
}

/// The base keys the panel takes, which the title is not given.
pub fn takes(vk: u8) -> bool {
    static SEEN: AtomicU64 = AtomicU64::new(0);
    static TAKEN: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
    let n = config::changes();
    if SEEN.load(Acquire) != n {
        let mut bits = [0u64; 4];
        for c in config::get().keys {
            bits[usize::from(c.key >> 6)] |= u64::from(c.key != 0) << (c.key & 63);
        }
        for (to, b) in TAKEN.iter().zip(bits) {
            to.store(b, Relaxed);
        }
        SEEN.store(n, Release);
    }
    vk != 0 && TAKEN[usize::from(vk >> 6)].load(Relaxed) >> (vk & 63) & 1 != 0
}

/// The counters a frame's waits are taken from.
#[derive(Clone, Copy)]
struct Counters {
    /// Pipelines, the queues, the title's fences, the streaming, the preparation.
    wait: [u64; 5],
    faults: u64,
}

fn counters() -> Counters {
    let [prep, gpu] = crate::host::submission_totals();
    Counters {
        wait: [
            crate::pipeline::in_play_totals().0,
            gpu,
            crate::frametimes::title_wait_us(),
            super::cognac::streaming_us(),
            prep,
        ],
        faults: crate::frametimes::process_memory().0,
    }
}

/// A title frame was presented, this long after the one before.
pub(super) fn frame(interval: Option<u32>) {
    use std::cell::Cell;
    thread_local! {
        static PREVIOUS: Cell<Option<(u64, Counters)>> = const { Cell::new(None) };
    }
    if !measuring() {
        return;
    }
    let showing = SHOWINGS.load(Relaxed);
    let now = counters();
    let previous = PREVIOUS.with(|p| p.replace(Some((showing, now))));
    let (Some(us), Some((then, before))) = (interval, previous) else { return };
    if then != showing || us == 0 {
        return;
    }
    let [pipe, gpu, fence, stream, prep] = std::array::from_fn(|i| now.wait[i].saturating_sub(before.wait[i]));
    let faults = u64::from((now.faults as u32).wrapping_sub(before.faults as u32));
    let cause = Cause::classify_with_faults(us, [pipe, gpu.max(fence), stream, prep], faults);
    stats::publish(Frame { us, cause, play: playing().unwrap_or(true) });
}

pub(super) fn second(busy: Option<f64>) {
    BUSY.store(busy.map_or(f32::NAN, |v| v as f32).to_bits(), Relaxed);
}

/// A painted panel: its text on the card, and where the rest goes.
struct Picture {
    scene: Scene,
    config: Config,
    editing: bool,
    output: (u32, u32),
    surface: Arc<Surface>,
}

/// An upload buffer a panel's text is painted into, and its copy in the
/// card's memory, which the shader reads: read over the bus at each present,
/// ADVANCED took the card 0.25 ms of an RTX 3060. It is written only while
/// no picture, present or list holds it.
struct Surface {
    resource: ID3D12Resource,
    mapped: usize,
    room: usize,
    /// `None`: there was no room for one, the upload buffer is read.
    card: Option<ID3D12Resource>,
    /// Bytes painted that a list has still to copy to `card`.
    due: AtomicUsize,
}

impl Surface {
    fn new((resource, mapped): (ID3D12Resource, *mut u8), room: usize, card: Option<ID3D12Resource>) -> Surface {
        Surface { resource, mapped: mapped as usize, room, card, due: AtomicUsize::new(0) }
    }

    /// Fills it; nothing else holds it.
    fn fill(&self, px: &[u8]) {
        let len = px.len().min(self.room);
        // SAFETY: the buffer has room for it.
        unsafe { std::ptr::copy_nonoverlapping(px.as_ptr(), self.mapped as *mut u8, len) };
        self.due.store(len.next_multiple_of(4).min(self.room), Release);
    }

    /// Where the shader reads it in `list`, which copies it to the card
    /// first if it is new; whether it does.
    fn on_card(&self, list: &ID3D12GraphicsCommandList) -> (u64, bool) {
        // SAFETY: live buffers and an open list; the copy's own barrier.
        unsafe {
            let Some(card) = &self.card else { return (self.resource.GetGPUVirtualAddress(), false) };
            let due = self.due.swap(0, AcqRel);
            if due > 0 {
                list.CopyBufferRegion(card, 0, &self.resource, 0, due as u64);
                let read = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
                list.ResourceBarrier(&[crate::host::transition(card, D3D12_RESOURCE_STATE_COPY_DEST, read)]);
            }
            (card.GetGPUVirtualAddress(), due > 0)
        }
    }
}
// SAFETY: a free-threaded D3D12 object, and the address it is mapped at.
unsafe impl Send for Surface {}
// SAFETY: as above.
unsafe impl Sync for Surface {}

static IMAGE: Mutex<Option<Arc<Picture>>> = Mutex::new(None);

fn image() -> MutexGuard<'static, Option<Arc<Picture>>> {
    IMAGE.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a list that draws the panel reads, until the card has run it.
pub(super) struct Kept {
    _picture: Arc<Picture>,
    _ring: Arc<shader::Ring>,
}

/// Whether a present has the panel to draw.
pub(super) fn shown() -> bool {
    DRAWN.load(Acquire) || !classic() && wanted()
}

/// The panel's place in the output: `size` pixels, from the corner or the
/// share of the room left beside it that the settings give.
fn place(c: &Config, output: (u32, u32), size: (f32, f32)) -> (f32, f32) {
    let inset = (output.1 / 90).clamp(7, 24) as f32;
    let room = (output.0 as f32 - size.0, output.1 as f32 - size.1);
    let far = |room: f32| (room - inset).max(0.0);
    let (x, y) = match c.corner {
        Corner::TopLeft => (inset, inset),
        Corner::TopRight => (far(room.0), inset),
        Corner::BottomLeft => (inset, far(room.1)),
        Corner::BottomRight => (far(room.0), far(room.1)),
        Corner::Custom => (c.at.0 * room.0, c.at.1 * room.1),
    };
    (x.min(room.0).max(0.0).round(), y.min(room.1).max(0.0).round())
}

/// The present's side of the panel: what moves from one present to the next.
struct Show {
    last: Option<Instant>,
    /// How far it is opened, 0 to 1.
    open: f32,
    graph: Graph,
    /// Frames the graph has taken, and the showing and the reset it is of.
    used: u64,
    of: (u64, u64),
    bars: [f32; shader::BARS],
    /// The form shown, since when, and the ground's rectangle at the change.
    form: Option<(Mode, bool, u32, (u32, u32))>,
    since: f32,
    from: [f32; 4],
    ground: [f32; 4],
    points: Vec<u32>,
}

static SHOW: Mutex<Option<Show>> = Mutex::new(None);

/// Slow at both ends.
fn eased(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mixed(a: [u8; 3], b: [u8; 3], share: f32) -> [f32; 3] {
    std::array::from_fn(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * share) / 255.0)
}

fn rgb(c: [u8; 3], w: f32) -> [f32; 4] {
    let [r, g, b] = c.map(|v| f32::from(v) / 255.0);
    [r, g, b, w]
}

impl Show {
    fn new() -> Show {
        Show {
            last: None,
            open: 0.0,
            graph: Graph::new(),
            used: stats::published(),
            of: (0, 0),
            bars: [0.0; shader::BARS],
            form: None,
            since: f32::MAX,
            from: [0.0; 4],
            ground: [0.0; 4],
            points: vec![0; COLUMNS + 2],
        }
    }

    /// A present at `now`: whether the panel is to be drawn in it. Closed,
    /// all but the graph starts over.
    fn present(&mut self, pic: &Picture, wanted: bool, now: Instant) -> bool {
        // (The first present of an opening has none before it to count from
        // and counts as one of a 60th: with no time passed it stayed closed,
        // started over, and so did every present after it. In 1.4.1.0 the
        // panel was never seen with its animations on.)
        let passed = self.last.replace(now).map_or(1.0 / 60.0, |l| now.duration_since(l).as_secs_f32()).min(0.25);
        self.step(pic, wanted, passed);
        if self.open <= 0.0 {
            *self = Show { graph: std::mem::replace(&mut self.graph, Graph::new()), used: self.used, of: self.of, ..Show::new() };
            return false;
        }
        true
    }

    /// Moves on to now: the graph's new frames, and the animations by the
    /// time that passed.
    fn step(&mut self, pic: &Picture, wanted: bool, passed: f32) {
        let c = &pic.config;
        let of = (SHOWINGS.load(Relaxed), RESETS.load(Relaxed));
        if self.of != of {
            self.graph.clear();
            if self.of.0 != of.0 {
                self.used = stats::published();
            }
            self.of = of;
        }
        if let Some(g) = pic.scene.graph {
            self.graph.shape((g[2] - g[0]).round() as usize, c.seconds);
        }
        let graph = &mut self.graph;
        let mut latest = None;
        stats::since(&mut self.used, |f| {
            graph.add(f.us);
            latest = Some(f.us as f32 / 1000.0);
        });
        let aim = AIM.load(Relaxed);
        let (mid, high) = (f32::from_bits((aim >> 32) as u32), f32::from_bits(aim as u32));
        if mid > 0.0 {
            graph.aim(mid, high, passed);
        } else if let Some(ms) = latest {
            graph.aim(ms, ms, passed);
        }
        TOP.store(graph.top.to_bits(), Relaxed);

        let speed = c.speed as f32 / 100.0;
        let step = |ms: f32| if c.motion == Motion::Off { 1.0 } else { passed * 1000.0 * speed / ms };
        self.open = if wanted { self.open + step(140.0) } else { self.open - step(115.0) }.clamp(0.0, 1.0);
        self.since += step(175.0);
        // Where frames are long, what is only pleasant is left out.
        let slow = passed > 0.045 || c.motion != Motion::On;
        for (shown, bar) in self.bars.iter_mut().zip(&pic.scene.bars) {
            *shown = if slow { bar.fill } else { *shown + (bar.fill - *shown) * (1.0 - (-passed * speed / 0.045).exp()) };
        }
    }

    /// The numbers of a present, and the part of the output it covers.
    fn set(&mut self, pic: &Picture, format: DXGI_FORMAT) -> (shader::Set, [i32; 4], usize) {
        let (s, c) = (&pic.scene, &pic.config);
        let size = (s.panel[2] - s.panel[0], s.panel[3] - s.panel[1]);
        let (px, py) = place(c, pic.output, size);
        // Opening, it comes in from the edge it stands at.
        let away = if c.motion == Motion::On { (1.0 - eased(self.open)) * 10.0 * (pic.output.1 as f32 / 1440.0).max(0.5) } else { 0.0 };
        let from_right = px + size.0 * 0.5 > pic.output.0 as f32 * 0.5;
        let at = (px - s.panel[0] + if from_right { away } else { -away }, py - s.panel[1]);
        let at = [at.0.round(), at.1.round()];
        let form = (c.mode, pic.editing, c.scale, pic.output);
        let ground = [at[0] + s.panel[0], at[1] + s.panel[1], at[0] + s.panel[2], at[1] + s.panel[3]];
        if self.form != Some(form) {
            // Being resized, it follows the hand at once.
            let morph = self.form.is_some_and(|f| f.0 != form.0 && f.3 == form.3) && c.motion == Motion::On;
            (self.since, self.from) = if morph { (0.0, self.ground) } else { (f32::MAX, ground) };
            self.form = Some(form);
        }
        let t = eased(self.since);
        self.ground = std::array::from_fn(|i| self.from[i] + (ground[i] - self.from[i]) * t);
        let panel: [f32; 4] = std::array::from_fn(|i| self.ground[i] - at[i % 2]);
        let u = s.unit;
        let mut set = shader::Set {
            at: at.map(|v| v as i32),
            size: [s.size.0, s.size.1],
            pitch: s.size.0 * 4,
            light: match format {
                DXGI_FORMAT_R16G16B16A16_FLOAT => 1,
                DXGI_FORMAT_R10G10B10A2_UNORM if crate::hdr::hdr_active() => 2,
                _ => 0,
            },
            paper: crate::hdr::paper_white(),
            alpha: eased(self.open),
            panel,
            ground: rgb(layout::GROUND, s.ground * c.opacity as f32 / 100.0),
            edge: rgb([112, 114, 123], s.edge * 0.85),
            radius: s.radius,
            edge_wide: (2.2 * u).max(1.0),
            inside: eased((self.since - 0.35) / 0.65),
            track: rgb([57, 59, 63], (4.5 * u).max(1.0)),
            rows: [-1.0; 4],
            ..Default::default()
        };
        if let Some((d, colour)) = s.dot {
            (set.dot_at, set.dot_rgb) = ([d[0], d[1], d[2], 1.0], rgb(colour, 1.0));
        }
        for (i, b) in s.bars.iter().take(shader::BARS).enumerate() {
            (set.bars[i], set.bar_rgb[i]) = (b.area, rgb(b.colour, self.bars[i]));
        }
        let mut points = 0;
        if let Some(g) = s.graph {
            let high = g[3] - g[1];
            let line = (1.75 * u).max(0.65);
            let (n, phase) = self.graph.words(&mut self.points);
            points = n;
            set.columns = n as f32;
            set.graph = g;
            set.graph_rgb = rgb([8, 10, 11], 1.0);
            set.line_rgb = rgb(c.accent, line);
            // (Measured in the picture: 61,7,32 under the line, 16,12,18 below,
            // for the accent as it is there.)
            let [r, g, b] = c.accent.map(|v| f32::from(v) / 255.0);
            set.fill_top = [r * 0.24, g * 0.17, b * 0.26, 1.0];
            let [r, g, b] = mixed(layout::GROUND, c.accent, 0.03);
            set.fill_low = [r, g, b, 1.0];
            set.grid_rgb = rgb([128, 128, 134], 0.75);
            set.grid = [(9.4 * u).max(3.0), (0.95 * u).max(0.45), 8.0, phase];
            // (As the line's points: inside its half width at both ends.)
            for (row, (share, _)) in set.rows.iter_mut().zip(self.graph.guides()) {
                *row = line + 0.5 + (1.0 - share) * (high - 2.0 * line - 1.0);
            }
        }
        let area = [
            (at[0] as i32).min(self.ground[0].floor() as i32),
            (at[1] as i32).min(self.ground[1].floor() as i32),
            (at[0] as i32 + s.size.0 as i32).max(self.ground[2].ceil() as i32),
            (at[1] as i32 + s.size.1 as i32).max(self.ground[3].ceil() as i32),
        ];
        (set, area, points)
    }
}

/// The output's size and format, at every present: at the first, the
/// monitor's thread makes ready what an opening needs ([`prepare`]).
pub(crate) fn output(format: DXGI_FORMAT, width: u32, height: u32) {
    let packed = u64::from(width) << 32 | u64::from(height);
    if OUTPUT.load(Relaxed) == packed && FORMAT.load(Relaxed) == format.0 as u32 {
        return;
    }
    OUTPUT.store(packed, Release);
    FORMAT.store(format.0 as u32, Release);
    wake();
}

/// Records the panel over `back`, a copy destination that is left one.
/// `None`: nothing was drawn.
pub(super) fn record(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    format: DXGI_FORMAT,
    width: u32,
    height: u32,
) -> Option<Kept> {
    output(format, width, height);
    let wanted = !classic() && wanted();
    let mut show = SHOW.try_lock().ok()?;
    let pic = IMAGE.try_lock().ok()?.as_ref().filter(|p| p.output == (width, height)).cloned();
    let Some(pic) = pic else {
        // Nothing is painted yet, or not for this output.
        DRAWN.store(false, Release);
        return None;
    };
    let show = show.get_or_insert_with(Show::new);
    if !show.present(&pic, wanted, Instant::now()) {
        DRAWN.store(false, Release);
        return None;
    }
    DRAWN.store(true, Release);
    let (pass, ring) = shader::PASS.get()?.as_ref()?;
    let (set, area, points) = show.set(&pic, format);
    edit::placed(&pic, [set.at[0] as f32, set.at[1] as f32]);
    let rtv = host.rtv(0, Some(back), None);
    // SAFETY: an open list and the live back buffer.
    unsafe {
        list.ResourceBarrier(&[crate::host::transition(back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
    }
    let (text, copied) = pic.surface.on_card(list);
    let drawn = pass.draw(list, rtv, format, (width, height), area, ring, &set, &show.points[..points], text);
    // SAFETY: as above.
    unsafe {
        list.ResourceBarrier(&[crate::host::transition(back, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST)]);
    }
    if drawn && !SAID_DRAWN.swap(true, Relaxed) {
        let ms = now_ms().saturating_sub(OPENED.load(Relaxed));
        tracing::info!(ms, width, height, format = format.0, at = ?set.at, mode = ?pic.config.mode, "F9 monitor: on the screen");
    }
    (drawn || copied).then(|| Kept { _picture: pic, _ring: ring.clone() })
}

fn wake() {
    if let Some(worker) = worker() {
        worker.unpark();
    }
}

fn worker() -> Option<&'static std::thread::Thread> {
    static THREAD: OnceLock<Option<std::thread::Thread>> = OnceLock::new();
    THREAD
        .get_or_init(|| match std::thread::Builder::new().name("cognac-f9-monitor".into()).spawn(work) {
            Ok(worker) => Some(worker.thread().clone()),
            Err(error) => {
                tracing::warn!(%error, "F9 monitor: its thread could not be started");
                None
            }
        })
        .as_ref()
}

/// The means a frame of what the counters counted between two looks.
#[derive(Default)]
struct Feeder {
    last: Option<(Instant, u64, [u64; 3])>,
    prep_ms: Option<f32>,
    fence_ms: Option<f32>,
    draws: u64,
    /// When a frame was last seen published.
    moved: Option<(Instant, u64)>,
}

impl Feeder {
    fn read(&mut self) -> snapshot::Feed {
        let (now, frames) = (Instant::now(), stats::published());
        if self.moved.is_none_or(|m| m.1 != frames) {
            self.moved = Some((now, frames));
        }
        let quiet = self.moved.is_none_or(|m| now.duration_since(m.0).as_millis() > 1_500);
        let [prep, _] = crate::host::submission_totals();
        let totals = [prep, crate::frametimes::title_wait_us(), crate::draw::drawn()];
        match self.last {
            None => self.last = Some((now, frames, totals)),
            Some((at, then, before)) if now.duration_since(at).as_millis() >= 480 && frames >= then + 3 => {
                let each = |i: usize| (totals[i].wrapping_sub(before[i])) as f32 / (frames - then) as f32;
                (self.prep_ms, self.fence_ms, self.draws) = (Some(each(0) / 1000.0), Some(each(1) / 1000.0), each(2) as u64);
                self.last = Some((now, frames, totals));
            }
            Some(_) => {}
        }
        let busy = f32::from_bits(BUSY.load(Relaxed));
        snapshot::Feed {
            quiet,
            playing: playing(),
            busy: busy.is_finite().then_some(busy),
            prep_ms: self.prep_ms,
            fence_ms: self.fence_ms,
            draws: self.draws,
            cap: cap(),
        }
    }
}

/// The frame rate the title is held to: what its settings have now, the
/// menu's change with them, else the launch's (`COGNAC_FRAME_RATE`; 0: not
/// held).
fn cap() -> Option<f32> {
    if let Some(now) = crate::frame::cap() {
        return Some(now as f32);
    }
    static CAP: OnceLock<Option<f32>> = OnceLock::new();
    *CAP.get_or_init(|| std::env::var("COGNAC_FRAME_RATE").ok()?.trim().parse().ok().filter(|&f: &f32| f > 0.0))
}

/// The screen's size of text over the usual, by how much the window
/// stretches the picture.
fn dpi(height: u32) -> f32 {
    let (dpi, client) = crate::host::shown_dpi().unwrap_or((96, height));
    let stretch = if client > 0 { height as f32 / client as f32 } else { 1.0 };
    // (The panel is sized for 1440 lines at 96 DPI: a larger setting of the
    // system's makes it larger where the lines do not already.)
    (dpi as f32 / 96.0 * stretch * 8.0).round() / 8.0 * 0.62
}

/// What the painted panel was made of: painted again when it changes.
type Made = (Scene, u64, (u32, u32), u32, bool);

/// All the monitor's thread holds while the panel shows.
struct Desk {
    letters: text::Letters,
    reader: snapshot::Reader,
    pool: Vec<Arc<Surface>>,
    made: Option<Made>,
}

fn work() {
    let mut window = stats::Window::new();
    let mut feeder = Feeder::default();
    let mut bench = bench::Bench::default();
    let mut desk: Option<Desk> = None;
    let (mut showings, mut resets) = (0, RESETS.load(Acquire));
    loop {
        config::keep();
        let showing = on() && !classic();
        if !showing && !DRAWN.load(Acquire) {
            // (Its last picture and buffers go with it; lists hold what they read.)
            *image() = None;
            if let Some(d) = &mut desk {
                d.pool.clear();
                d.made = None;
            }
        }
        if !measuring() {
            bench.stop(&mut window);
            if !classic() {
                prepare(&mut desk);
            }
            match config::write_in() {
                Some(left) => std::thread::park_timeout(left + Duration::from_millis(5)),
                None if DRAWN.load(Acquire) => std::thread::park_timeout(REFRESH),
                None => std::thread::park(),
            }
            continue;
        }
        let began = Instant::now();
        let shown_now = SHOWINGS.load(Acquire);
        if showings != shown_now {
            showings = shown_now;
            window.resume();
            feeder = Feeder::default();
            AIM.store(0, Relaxed);
        }
        let reset = RESETS.load(Acquire);
        if resets != reset {
            resets = reset;
            window.reset();
            AIM.store(0, Relaxed);
        }
        let packed = OUTPUT.load(Acquire);
        let output = ((packed >> 32) as u32, packed as u32);
        if let Some(host) = crate::host::host_if_initialized() {
            prepare(&mut desk);
            if let Some(d) = &mut desk {
                d.refresh(host, &mut window, &mut feeder, &mut bench, output, showing);
            }
        }
        // While it is arranged by hand, the panel follows the hand.
        let every = if editing() { Duration::from_millis(30) } else { REFRESH };
        std::thread::park_timeout(every.saturating_sub(began.elapsed()).max(Duration::from_millis(8)));
    }
}

/// The panel's pass for this format, made if it is not.
fn pass(host: &crate::host::Host, format: DXGI_FORMAT) -> bool {
    let pass = shader::PASS.get_or_init(|| {
        let ring = host.upload_buffer(crate::hostmem::Pool::Upload, shader::RING_BYTES as u64)?;
        match shader::Pass::new(&host.device) {
            Ok(pass) => Some((pass, Arc::new(shader::Ring::new(ring)))),
            Err(error) => {
                tracing::warn!(%error, "F9 monitor: its shaders could not be made");
                None
            }
        }
    });
    pass.as_ref().is_some_and(|(p, _)| p.ready(&host.device, format))
}

/// What an opening waits for: the fonts, the sensors, the shaders and their
/// pipeline. Made on the monitor's thread at the first present, not at the
/// first press of F9 beside a title that takes the whole processor.
fn prepare(desk: &mut Option<Desk>) {
    if desk.is_some() || OUTPUT.load(Acquire) == 0 {
        return;
    }
    let Some(host) = crate::host::host_if_initialized() else { return };
    let began = Instant::now();
    *desk = text::Letters::new().map(|letters| Desk { letters, reader: snapshot::Reader::new(host), pool: Vec::new(), made: None });
    let read = began.elapsed().as_millis() as u64;
    let ready = pass(host, DXGI_FORMAT(FORMAT.load(Acquire) as i32));
    tracing::info!(
        fonts = desk.is_some(),
        sensors_ms = read,
        shaders = ready,
        ms = began.elapsed().as_millis() as u64,
        "F9 monitor: ready to open"
    );
}

impl Desk {
    fn refresh(
        &mut self,
        host: &crate::host::Host,
        window: &mut stats::Window,
        feeder: &mut Feeder,
        bench: &mut bench::Bench,
        output: (u32, u32),
        showing: bool,
    ) {
        let changes = config::changes();
        let config = config::get();
        bench.follow(window);
        let reading = window.read(config.seconds);
        if let Some([p50, p95, ..]) = reading.percentiles {
            AIM.store(u64::from(p50.to_bits()) << 32 | u64::from(p95.to_bits()), Relaxed);
        }
        let feed = feeder.read();
        let numbers = (f32::from_bits(TOP.load(Relaxed)), crate::frame::current() as u32);
        let mut snap = self.reader.read(host, &config, &reading, &feed, output, numbers);
        bench.sample(&snap);
        if let Some(line) = bench.line(&config) {
            snap.warning = Some(line);
        }
        if !showing || output.0 == 0 || output.1 == 0 {
            return;
        }
        if !pass(host, DXGI_FORMAT(FORMAT.load(Acquire) as i32)) {
            return;
        }
        let (across, down) = super::squeeze_of(output.0, output.1);
        let squeeze = across as f32 / down as f32;
        let editing = editing();
        let look = Look { config: &config, output, dpi: dpi(output.1), squeeze, editing, scroll: SCROLL.load(Relaxed) as usize };
        let scene = layout::scene(&self.letters, &look, &snap);
        // (As far as the lines go, and no further.)
        if scene.hidden_lines == 0 && config.mode != Mode::Advanced {
            SCROLL.store(0, Relaxed);
        }
        let made = (scene, changes, output, squeeze.to_bits(), editing);
        if self.made.as_ref() == Some(&made) {
            return;
        }
        let scene = &made.0;
        let bytes = scene.size.0 as usize * scene.size.1 as usize * 4;
        self.pool.retain(|s| s.room >= bytes && s.room <= bytes * 3 || Arc::strong_count(s) > 1);
        let mut free = self.pool.iter().find(|s| Arc::strong_count(s) == 1 && s.room >= bytes).cloned();
        if free.is_none() && self.pool.len() < 4 {
            let room = (bytes + bytes / 8).next_multiple_of(65_536);
            if let Some(upload) = host.upload_buffer(crate::hostmem::Pool::Upload, room as u64) {
                let card = host.uav_buffer(crate::hostmem::Pool::Upload, room as u64);
                let surface = Arc::new(Surface::new(upload, room, card));
                self.pool.push(surface.clone());
                free = Some(surface);
            }
        }
        // All are still read by the card: at the next look.
        let Some(surface) = free else { return };
        let canvas = scene.paint(&mut self.letters, squeeze);
        surface.fill(&canvas.px);
        *image() = Some(Arc::new(Picture { scene: made.0.clone(), config, editing, output, surface }));
        self.made = Some(made);
    }
}

/// Sets a field of the settings, or does an action, by its name: for the
/// input script and the settings menu.
pub fn command(what: &str, value: &str) -> bool {
    if (what, value) == ("act", "reset_layout") {
        edit::reset_layout();
        return true;
    }
    if what == "act" {
        let Some(&(a, ..)) = config::ACTS.iter().find(|a| a.1 == value) else { return false };
        act(a);
        return true;
    }
    if what == "card_times" {
        // Not the panel's: where the card's time goes, into the log.
        crate::cardzones::set_times(matches!(value, "1" | "on" | "true"));
        return true;
    }
    if what == "reflex_lead" {
        // Not the panel's: what holds the title's tick (`crate::queuelead`).
        crate::queuelead::set(value);
        return true;
    }
    if what == "barrier_test" {
        return crate::barriers::test(value);
    }
    if what == "lab" || what == "lab_mode" {
        // Not the panel's: two versions of programs side by side (`crate::pipeline::lab`).
        return if what == "lab" { crate::pipeline::lab::choose(value) } else { crate::pipeline::lab::mode(value) };
    }
    if what == "shading_rate" {
        // Not the panel's: the title's variable-rate shading, on or off.
        crate::shadingrate::set_on(matches!(value, "1" | "on" | "true"));
        return true;
    }
    if what == "show" {
        set_on(matches!(value, "1" | "on" | "true"));
        return true;
    }
    let done = config::change(|c| if what == "preset" { c.preset(value) } else { c.set(what, value) });
    wake();
    done
}

#[cfg(test)]
mod tests;
