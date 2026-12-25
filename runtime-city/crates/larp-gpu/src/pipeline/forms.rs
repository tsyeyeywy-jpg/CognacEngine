//! The faster of a program's forms, found in the title's own scene.
//!
//! Some of the title's compute programs translate to more than one host program that gives every
//! thread the same numbers: a loop over a wave's lights walked by the wave or by each lane alone
//! (`larp_shader::emit::translate_form`), a console wave as two host waves that exchange or each
//! on its own, work only some lanes keep done by all or gone around by a wave without one of them.
//! Which one a card runs faster hangs on the scene and on the card: a form that won
//! every offline trial has cost a tenth of the frame in play. So the runtime asks the card.
//!
//! With `COGNAC_AUTO_FORMS=1`, for each program of [`LOOPS`] or [`SKIPS`] the title keeps dispatching
//! ([`AFTER`]) and that takes the card long enough to matter ([`worth`]): one worker of the lowest
//! priority translates the other form and makes its pipeline; both then take turns by frame ([`turn`]) with a time stamp before and behind each of
//! their dispatches; and once each has [`ENOUGH`] frames, the one that took the card less time
//! ([`verdict`]) stays. No picture depends on it: the forms are the same program.
//!
//! `COGNAC_AUTO_FORMS=heavy` asks of the heavy ones alone: programs of [`LOOPS`] that take the
//! card [`HEAVY_MS`] a frame. With `1` the many small ones came first and the run ended before the
//! heaviest was asked of; their verdicts came to 0.02 ms a frame.
//!
//! `COGNAC_AUTO_FORMS=kept` runs what earlier runs chose and tries nothing new.
//!
//! What was found is kept in [`FILE`] beside the pipeline cache, for this build and driver, and a
//! later run starts with it, without the turns. Deleting the file measures again. A line of the
//! log says each verdict with its numbers.
//!
//! Every other pipeline costs one load of a byte a bind, and one of a pointer a dispatch.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicPtr, AtomicU8, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, mpsc};

use windows::Win32::Graphics::Direct3D12::*;

use super::host::HostPipeline;
use larp_shader::emit::Form;

use super::{Shader, Translated};
use crate::host::HostList;

/// Programs with a loop over a wave's lights a lane may walk alone
/// (`larp_shader::emit::light_loops`), found by the translator's proof in the title's stored
/// programs (`crates/larp-shader/examples/forms.rs <store> all`), sorted.
const LOOPS: &[u64] = include!("forms/programs.rs");

/// Programs the form that goes around work no lane keeps is another program of
/// (`larp_shader::emit::Form::skips`), found the same way (`FORMS_SKIPS=1 forms <store> all`),
/// sorted.
const SKIPS: &[u64] = include!("forms/skips.rs");

/// The verdicts of earlier runs.
const FILE: &str = "program-forms.tsv";
/// Frames between a program's first dispatch and the making of its other form: past the load, and
/// for programs that stay.
const AFTER: u64 = 240;
/// Frames a program is timed for before another form of it is made, and the least time a frame it
/// must take: the driver compiles such a program for seconds.
const WEIGHED: usize = 24;
const LEAST_MS: f64 = 0.04;
/// That least time with `COGNAC_AUTO_FORMS=heavy`.
const HEAVY_MS: f64 = 0.5;
/// Frames a program that was light is left alone before it is timed again: in the next scene it may
/// be the heaviest, and the stamps cost the card a little themselves.
const REST: u64 = 900;
/// Frames of each form a verdict takes.
const ENOUGH: usize = 90;
/// Frames of turns after which a verdict is given with what there is.
const LONGEST: u64 = 3000;
/// A form replaces another when it takes less than this share of its time: below that the turns
/// have not told them apart.
const LEAST_GAIN: f64 = 0.97;
/// Dispatches timed at once: those of [`LATE`] frames.
const STAMPS: usize = 4096;
/// Frames after which a list recorded in one has run on the card.
const LATE: u64 = 12;

/// A form of a program ([`larp_shader::emit::Form`]), by its name in [`FILE`] and the log.
const NAMES: [(Form, &str); 7] = [
    (LANES, "own-lanes"),
    (HALVES, "half-waves"),
    (HALF_LANES, "own-lanes-half-waves"),
    (SKIPPING, "skips"),
    (Form { skips: true, ..LANES }, "own-lanes-skips"),
    (Form { skips: true, ..HALVES }, "half-waves-skips"),
    (Form { skips: true, ..HALF_LANES }, "own-lanes-half-waves-skips"),
];
/// Each lane walks its own lights.
const LANES: Form = Form { own_lanes: true, half_waves: false, skips: false };
/// Each host wave is a wave of its own: no meeting of the two at every exchange.
const HALVES: Form = Form { own_lanes: false, half_waves: true, skips: false };
/// Both.
const HALF_LANES: Form = Form { half_waves: true, ..LANES };
/// A wave goes around work none of its lanes keeps. Tried last, as an addition to the form in use
/// then ([`next`]).
const SKIPPING: Form = Form { own_lanes: false, half_waves: false, skips: true };

fn name(form: Form) -> &'static str {
    NAMES.iter().find(|n| n.0 == form).map_or("another", |n| n.1)
}

fn named(name: &str) -> Option<Form> {
    NAMES.iter().find(|n| n.1 == name).map(|n| n.0)
}

/// The next form to try of those `left`, with `using` in use; what an earlier run chose (`known`)
/// is a whole form already.
fn next(left: &mut Vec<Form>, using: Option<Form>, known: bool) -> Option<Form> {
    let form = left.pop()?;
    Some(if form == SKIPPING && !known { Form { skips: true, ..using.unwrap_or_default() } } else { form })
}

/// What a program's pipeline does at a bind ([`Choice::state`]).
const UNSEEN: u8 = 0;
/// Its own pipeline, for good.
const PLAIN: u8 = 1;
/// [`Trial::best`] (its own while that is null).
const BEST: u8 = 2;
/// [`Trial::best`] and [`Trial::rival`] by turns.
const TURNS: u8 = 3;

/// A pipeline's part of this ([`super::make::Pending`]).
#[derive(Default)]
pub(super) struct Choice {
    state: AtomicU8,
    /// (Never freed: there are as many as [`LOOPS`] and [`SKIPS`] in use.)
    trial: AtomicPtr<Trial>,
}

/// One program's forms.
pub(crate) struct Trial {
    choice: *const Choice,
    shader: Arc<Shader>,
    /// The frame it was first bound in, or the one it rests until ([`REST`]).
    since: AtomicU64,
    asked: std::sync::atomic::AtomicBool,
    /// Its dispatches are timed to see whether a form is worth making ([`worth`]).
    weighed: std::sync::atomic::AtomicBool,
    /// The form in use, null for the translation's own; the one it is measured against. (Never
    /// freed: lists in flight use them.)
    best: AtomicPtr<HostPipeline>,
    rival: AtomicPtr<HostPipeline>,
    turns: Mutex<Turns>,
}

// SAFETY: the pointer is to a `Choice` in a `Pending` `make::shared` holds for good; its fields
// are atomic.
unsafe impl Send for Trial {}
// SAFETY: as above.
unsafe impl Sync for Trial {}

#[derive(Default)]
struct Turns {
    /// The frame the turns, or the weighing before them, began in.
    began: u64,
    weighing: bool,
    /// Card ticks by frame, of the form in use and of the rival.
    ticks: [HashMap<u64, u64>; 2],
    /// The forms still to try, the last first, the one in turns, the one in use.
    left: Vec<Form>,
    trying: Option<Form>,
    using: Option<Form>,
    /// What the last turns measured ([`keep`]).
    last: Option<Measured>,
}

/// The form tried, the milliseconds a frame without and with it, the frames of each.
type Measured = (Form, f64, f64, [usize; 2]);

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The programs asked of.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    None,
    Kept,
    Heavy,
    All,
}

fn asked() -> Asked {
    static ASKED: OnceLock<Asked> = OnceLock::new();
    *ASKED.get_or_init(|| match std::env::var("COGNAC_AUTO_FORMS") {
        Ok(v) if v.trim().eq_ignore_ascii_case("heavy") => Asked::Heavy,
        Ok(v) if v.trim().eq_ignore_ascii_case("kept") => Asked::Kept,
        _ if larp_core::switch::on("COGNAC_AUTO_FORMS") => Asked::All,
        _ => Asked::None,
    })
}

/// Whether frame `n` is the rival's: as many of them among the even frames as among the odd, and
/// among any four in a row, so that work that comes every other frame falls on both alike.
fn turn(n: u64) -> bool {
    n.count_ones() & 1 != 0
}

/// The pipeline a bind of `base` uses.
#[inline]
pub(super) fn pick<'a>(base: &'a HostPipeline, choice: &'a Choice, shaders: &[Arc<Shader>]) -> &'a HostPipeline {
    match choice.state.load(Acquire) {
        PLAIN => base,
        UNSEEN => {
            seen(base, choice, shaders);
            base
        }
        state => {
            // SAFETY: set, and leaked, before the state said so.
            let trial = unsafe { &*choice.trial.load(Acquire) };
            let rival = trial.rival.load(Acquire);
            if state == TURNS && !rival.is_null() && turn(crate::frame::current()) {
                // SAFETY: a leaked box.
                return unsafe { &*rival };
            }
            if !trial.asked.load(Relaxed)
                && crate::frame::current().saturating_sub(trial.since.load(Relaxed)) >= AFTER
                && !trial.asked.swap(true, AcqRel)
            {
                weigh(trial);
            }
            // SAFETY: null or a leaked box.
            unsafe { trial.best.load(Acquire).as_ref() }.unwrap_or(base)
        }
    }
}

/// The first bind: whether the program has other forms.
fn seen(base: &HostPipeline, choice: &Choice, shaders: &[Arc<Shader>]) {
    let forms = match shaders {
        [shader] if asked() != Asked::None && base.compute => forms_of(shader, asked()),
        _ => Vec::new(),
    };
    if forms.is_empty() {
        choice.state.store(PLAIN, Release);
        return;
    }
    let trial = Box::into_raw(Box::new(Trial {
        choice,
        shader: shaders[0].clone(),
        since: crate::frame::current().into(),
        asked: false.into(),
        weighed: false.into(),
        best: AtomicPtr::default(),
        rival: AtomicPtr::default(),
        turns: Mutex::new(Turns { left: forms, ..Turns::default() }),
    }));
    if choice.trial.compare_exchange(std::ptr::null_mut(), trial, AcqRel, Acquire).is_err() {
        // SAFETY: made above, seen by nobody else.
        drop(unsafe { Box::from_raw(trial) });
        return;
    }
    // (another thread's bind finds it from here on)
    base.trial.store(trial, Release);
    choice.state.store(BEST, Release);
}

/// The forms to try of `shader`'s program, the last first; the one an earlier run chose alone.
fn forms_of(shader: &Shader, asked: Asked) -> Vec<Form> {
    let Ok(hash) = u64::from_str_radix(&shader.hash, 16) else { return Vec::new() };
    let of = |list: &[u64]| list.binary_search(&hash).is_ok();
    let (loops, skips) = (of(LOOPS), of(SKIPS));
    if !(loops || skips) || shader.translated().is_none_or(|t| t.replaced) {
        return Vec::new();
    }
    match kept().get(&hash) {
        Some(None) => Vec::new(),
        Some(Some(form)) => vec![*form],
        None if asked == Asked::Kept || asked == Asked::Heavy && !loops => Vec::new(),
        None => to_try(loops, loops && larp_shader::emit::half_waves_known(&shader.container), skips),
    }
}

/// The last first.
fn to_try(loops: bool, halves: bool, skips: bool) -> Vec<Form> {
    let all = [(skips, SKIPPING), (halves, HALF_LANES), (halves, HALVES), (loops, LANES)];
    all.into_iter().filter(|f| f.0).map(|f| f.1).collect()
}

/// Begins the timing of `trial`'s program as it is; a form an earlier run chose is made at once.
fn weigh(trial: &'static Trial) {
    if u64::from_str_radix(&trial.shader.hash, 16).is_ok_and(|h| kept().contains_key(&h)) {
        return make(trial);
    }
    let mut turns = locked(&trial.turns);
    turns.weighing = true;
    turns.began = crate::frame::current();
    RUNNING.fetch_add(1, Relaxed);
    trial.weighed.store(true, Release);
}

/// Whether a program that took the card `ticks` a frame, `per_ms` of them a millisecond, is worth
/// another form; `None`: too few frames yet.
fn worth(ticks: &HashMap<u64, u64>, frames: u64, per_ms: f64, least_ms: f64) -> Option<bool> {
    (ticks.len() >= WEIGHED || frames >= LONGEST).then(|| middle(ticks) >= least_ms * per_ms)
}

/// Has the worker make the next form of `trial`.
fn make(trial: &'static Trial) {
    static JOBS: OnceLock<mpsc::Sender<&'static Trial>> = OnceLock::new();
    let jobs = JOBS.get_or_init(|| {
        let (send, take) = mpsc::channel::<&'static Trial>();
        // (translating a large program takes a deep stack)
        let _ = std::thread::Builder::new().name("program forms".into()).stack_size(64 << 20).spawn(move || {
            crate::drivercache::lowest_priority();
            take.into_iter().for_each(work);
        });
        send
    });
    let _ = jobs.send(trial);
}

fn work(trial: &'static Trial) {
    // SAFETY: see [`Trial`].
    let choice = unsafe { &*trial.choice };
    let chosen = u64::from_str_radix(&trial.shader.hash, 16).ok().and_then(|h| kept().get(&h).copied().flatten());
    loop {
        let found = {
            let mut turns = locked(&trial.turns);
            let using = turns.using;
            next(&mut turns.left, using, chosen.is_some())
        };
        let Some(form) = found else {
            // (the forms left came to nothing new: what the turns before found is the verdict)
            let mut turns = locked(&trial.turns);
            if let Some(last) = turns.last.take() {
                keep(&trial.shader.hash, turns.using, true, last);
            }
            choice.state.store(if trial.best.load(Acquire).is_null() { PLAIN } else { BEST }, Release);
            return;
        };
        let Some(made) = made(trial, form) else { continue };
        let made = Box::into_raw(Box::new(made));
        let mut turns = locked(&trial.turns);
        if chosen == Some(form) {
            turns.using = Some(form);
            trial.best.store(made, Release);
            return;
        }
        turns.trying = Some(form);
        turns.ticks = Default::default();
        turns.began = crate::frame::current();
        // SAFETY: made above.
        unsafe { &*made }.trial.store(std::ptr::from_ref(trial).cast_mut(), Release);
        trial.rival.store(made, Release);
        choice.state.store(TURNS, Release);
        RUNNING.fetch_add(1, Relaxed);
        return;
    }
}

/// `trial`'s program in `form`, with a pipeline of its own.
fn made(trial: &Trial, form: Form) -> Option<HostPipeline> {
    let shader = &trial.shader;
    let t = shader.translated()?;
    let host = match larp_shader::emit::translate_form(&shader.container, form) {
        Ok(host) => host,
        Err(error) => {
            tracing::debug!(program = %shader.hash, form = name(form), %error, "program forms: does not translate");
            return None;
        }
    };
    if host.dxil == t.host.dxil {
        return None;
    }
    // (with the skips a form may be the one in use over again)
    if let Some(using) = locked(&trial.turns).using
        && larp_shader::emit::translate_form(&shader.container, using).is_ok_and(|u| u.dxil == host.dxil)
    {
        return None;
    }
    let translated = OnceLock::new();
    let _ = translated.set(Some(Translated {
        host,
        used: t.used.clone(),
        stores: t.stores,
        stores_by_address: t.stores_by_address,
        stores_images: t.stores_images,
        threads: t.threads,
        replaced: false,
    }));
    let second = Arc::new(Shader {
        stage: shader.stage,
        hash: shader.hash.clone(),
        container: shader.container.clone(),
        translated,
        quad: OnceLock::new(),
    });
    HostPipeline::new(&[second], None, false)
}

// ---- the card's time ----

/// Programs weighed or in turns.
static RUNNING: AtomicU64 = AtomicU64::new(0);

struct Clock {
    heap: ID3D12QueryHeap,
    back: ID3D12Resource,
    at: *const u64,
}
// SAFETY: D3D12 objects are free-threaded; the pointer is into the mapped buffer the struct owns.
unsafe impl Send for Clock {}
// SAFETY: as above.
unsafe impl Sync for Clock {}

/// A dispatch between its two stamps ([`before`]).
pub(crate) struct Open {
    stamp: usize,
    trial: &'static Trial,
    rival: bool,
}

struct Sent {
    frame: u64,
    open: Open,
}

#[derive(Default)]
struct Ring {
    sent: std::collections::VecDeque<Sent>,
    next: usize,
    out: usize,
    /// The start last read at each place: a place whose list never ran holds it still.
    last: Vec<u64>,
}

static RING: Mutex<Option<Ring>> = Mutex::new(None);

fn clock() -> Option<&'static Clock> {
    static CLOCK: OnceLock<Option<Clock>> = OnceLock::new();
    CLOCK
        .get_or_init(|| {
            let device = &crate::host::host()?.device;
            let count = STAMPS as u32 * 2;
            let (mut heap, mut back) = (None::<ID3D12QueryHeap>, None::<ID3D12Resource>);
            let readback = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: u64::from(count) * 8,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            };
            let mut at = std::ptr::null_mut();
            // SAFETY: plain object creation; a read-back buffer may stay mapped.
            unsafe {
                let stamps =
                    D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: count, NodeMask: 0 };
                device.CreateQueryHeap(&stamps, &mut heap).ok()?;
                let state = D3D12_RESOURCE_STATE_COPY_DEST;
                device
                    .CreateCommittedResource(&readback, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut back)
                    .ok()?;
                back.as_ref()?.Map(0, None, Some(&mut at)).ok()?;
            }
            crate::hostmem::committed(crate::hostmem::Pool::Diagnostics, &readback, back.as_ref()?);
            Some(Clock { heap: heap?, back: back?, at: at.cast() })
        })
        .as_ref()
}

/// Before a dispatch with `p` on `list`: its first stamp, while its program is in turns.
#[inline]
pub(crate) fn before(list: &HostList, p: &HostPipeline) -> Option<Open> {
    let trial = p.trial.load(Acquire);
    if trial.is_null() {
        return None;
    }
    // SAFETY: a leaked box.
    stamp(list, p, unsafe { &*trial })
}

fn stamp(list: &HostList, p: &HostPipeline, trial: &'static Trial) -> Option<Open> {
    let rival = trial.rival.load(Acquire);
    if rival.is_null() && !trial.weighed.load(Acquire) {
        return None;
    }
    let clock = clock()?;
    let stamp = {
        let mut ring = locked(&RING);
        let ring = ring.get_or_insert_with(|| Ring { last: vec![0; STAMPS], ..Ring::default() });
        if ring.out == STAMPS {
            return None;
        }
        ring.out += 1;
        ring.next = (ring.next + 1) % STAMPS;
        ring.next
    };
    // SAFETY: an open list and our own heap.
    unsafe { list.list.EndQuery(&clock.heap, D3D12_QUERY_TYPE_TIMESTAMP, stamp as u32 * 2) };
    Some(Open { stamp, trial, rival: std::ptr::eq(rival, p) })
}

/// Behind that dispatch: its second stamp.
#[inline]
pub(crate) fn after(list: &HostList, open: Option<Open>) {
    let (Some(open), Some(clock)) = (open, clock()) else { return };
    let at = open.stamp as u32 * 2;
    // SAFETY: an open list, our own heap and read-back buffer.
    unsafe {
        list.list.EndQuery(&clock.heap, D3D12_QUERY_TYPE_TIMESTAMP, at + 1);
        list.list.ResolveQueryData(&clock.heap, D3D12_QUERY_TYPE_TIMESTAMP, at, 2, &clock.back, u64::from(at) * 8);
    }
    if let Some(ring) = locked(&RING).as_mut() {
        ring.sent.push_back(Sent { frame: crate::frame::current(), open });
    }
}

/// Once a frame: the stamps of frames the card is through with, and the verdicts due.
pub(crate) fn frame() {
    if RUNNING.load(Relaxed) == 0 {
        return;
    }
    let now = crate::frame::current();
    let mut met: Vec<&'static Trial> = Vec::new();
    if let (Some(clock), Some(ring)) = (clock(), locked(&RING).as_mut()) {
        while ring.sent.front().is_some_and(|s| now.saturating_sub(s.frame) >= LATE) {
            let Some(Sent { frame, open }) = ring.sent.pop_front() else { break };
            ring.out -= 1;
            // SAFETY: inside the mapped buffer; the card wrote it frames ago, or not at all.
            let [from, to] = [0, 1].map(|k| unsafe { clock.at.add(open.stamp * 2 + k).read_volatile() });
            if from == ring.last[open.stamp] || to <= from {
                continue;
            }
            ring.last[open.stamp] = from;
            let mut turns = locked(&open.trial.turns);
            // (not those of the turns before)
            if (turns.trying.is_none() && !turns.weighing) || frame <= turns.began {
                continue;
            }
            *turns.ticks[usize::from(open.rival)].entry(frame).or_default() += to - from;
            drop(turns);
            if !met.iter().any(|t| std::ptr::eq(*t, open.trial)) {
                met.push(open.trial);
            }
        }
    }
    met.into_iter().for_each(|t| judge(t, now));
}

/// The mean of the middle half of `ticks`: a frame another queue's work or a stall fell into says
/// nothing of a form.
fn middle(ticks: &HashMap<u64, u64>) -> f64 {
    let mut all: Vec<u64> = ticks.values().copied().collect();
    all.sort_unstable();
    let quarter = all.len() / 4;
    let mid = &all[quarter..all.len() - quarter];
    mid.iter().sum::<u64>() as f64 / mid.len().max(1) as f64
}

/// Whether the rival stays, once there is enough to say so: `ticks` of the form in use and of the
/// rival, `frames` after the turns began.
fn verdict(ticks: &[HashMap<u64, u64>; 2], frames: u64) -> Option<bool> {
    let least = ticks[0].len().min(ticks[1].len());
    if least < ENOUGH && frames < LONGEST {
        return None;
    }
    Some(least >= 8 && middle(&ticks[1]) < middle(&ticks[0]) * LEAST_GAIN)
}

fn judge(trial: &'static Trial, now: u64) {
    let mut turns = locked(&trial.turns);
    let per_ms = crate::host::host().and_then(|h| h.graphics_timestamp_frequency()).unwrap_or(1) as f64 / 1e3;
    let frames = now.saturating_sub(turns.began);
    if turns.weighing {
        let least = if asked() == Asked::Heavy { HEAVY_MS } else { LEAST_MS };
        let Some(worth) = worth(&turns.ticks[0], frames, per_ms, least) else { return };
        turns.weighing = false;
        turns.ticks = Default::default();
        drop(turns);
        trial.weighed.store(false, Release);
        RUNNING.fetch_sub(1, Relaxed);
        if worth {
            make(trial);
        } else if asked() == Asked::Heavy {
            trial.since.store(now + REST, Relaxed);
            trial.asked.store(false, Release);
        } else {
            // SAFETY: see [`Trial`].
            unsafe { &*trial.choice }.state.store(PLAIN, Release);
        }
        return;
    }
    let Some(form) = turns.trying else { return };
    let Some(better) = verdict(&turns.ticks, frames) else { return };
    let ms = |ticks| middle(ticks) / per_ms;
    let (was, new) = (ms(&turns.ticks[0]), ms(&turns.ticks[1]));
    let frames = turns.ticks.each_ref().map(HashMap::len);
    // SAFETY: see [`Trial`].
    let choice = unsafe { &*trial.choice };
    // (no turns from here on; what is recorded with either is still right)
    choice.state.store(BEST, Release);
    let rival = trial.rival.swap(std::ptr::null_mut(), AcqRel);
    if better {
        trial.best.store(rival, Release);
        turns.using = Some(form);
    }
    turns.trying = None;
    RUNNING.fetch_sub(1, Relaxed);
    tracing::info!(
        program = %trial.shader.hash,
        form = name(form),
        ms_before = format_args!("{was:.3}"),
        ms_with = format_args!("{new:.3}"),
        frames = format_args!("{} / {}", frames[0], frames[1]),
        "program forms: {}",
        if better { "the new form is faster and stays" } else { "the form in use stays" }
    );
    turns.last = Some((form, was, new, frames));
    keep(&trial.shader.hash, turns.using, turns.left.is_empty(), (form, was, new, frames));
    let more = !turns.left.is_empty();
    drop(turns);
    if more {
        make(trial);
    } else if !better && trial.best.load(Acquire).is_null() {
        choice.state.store(PLAIN, Release);
    }
}

// ---- what earlier runs found ----

fn file() -> Option<PathBuf> {
    Some(super::blobs::dir()?.join(FILE))
}

/// What a verdict holds for: the code pipelines follow from and the card's driver.
fn key() -> String {
    let code: String = super::manifest::code()[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("{code}-{:x}", crate::host::host().and_then(|h| h.nvidia_driver_version()).unwrap_or(0))
}

/// The verdicts of earlier runs by program: the form in use, `None` for the translation's own.
fn kept() -> &'static HashMap<u64, Option<Form>> {
    static KEPT: OnceLock<HashMap<u64, Option<Form>>> = OnceLock::new();
    KEPT.get_or_init(|| {
        file().and_then(|f| std::fs::read_to_string(f).ok()).map(|text| parsed(&text, &key())).unwrap_or_default()
    })
}

/// The last whole verdicts of `key` in `text`: key, program, form in use, whether nothing was left
/// to try, and what was measured (for people).
fn parsed(text: &str, key: &str) -> HashMap<u64, Option<Form>> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let mut f = line.split('\t');
        let (Some(k), Some(program), Some(form), Some("done")) = (f.next(), f.next(), f.next(), f.next()) else {
            continue;
        };
        let (true, Ok(program)) = (k == key, u64::from_str_radix(program, 16)) else { continue };
        match form {
            "own" => out.insert(program, None),
            form => named(form).and_then(|form| out.insert(program, Some(form))),
        };
    }
    out
}

fn line(key: &str, program: &str, using: Option<Form>, done: bool, (tried, was, new, n): Measured) -> String {
    format!(
        "{key}\t{program}\t{}\t{}\t{}\t{was:.4}\t{new:.4}\t{}\t{}\n",
        using.map_or("own", name),
        if done { "done" } else { "more" },
        name(tried),
        n[0],
        n[1],
    )
}

fn keep(program: &str, using: Option<Form>, done: bool, measured: Measured) {
    let text = line(&key(), program, using, done, measured);
    if let Some(file) = file()
        && let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(file)
    {
        let _ = std::io::Write::write_all(&mut file, text.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_programs_are_sorted_for_the_search() {
        for list in [LOOPS, SKIPS] {
            assert!(list.is_sorted_by(|a, b| a < b));
            assert!(list.binary_search(&0xa53a_7977_fe76_2268).is_ok());
        }
    }

    #[test]
    fn the_skips_come_last_and_add_to_what_the_card_chose() {
        let run = |mut left: Vec<Form>, stays: &[Form]| {
            let (mut using, mut tried) = (None, Vec::new());
            while let Some(form) = next(&mut left, using, false) {
                tried.push(name(form));
                using = if stays.contains(&form) { Some(form) } else { using };
            }
            tried
        };
        let forms = |last| ["own-lanes", "half-waves", "own-lanes-half-waves", last];
        assert_eq!(run(to_try(true, true, true), &[]), forms("skips"));
        assert_eq!(run(to_try(true, true, true), &[LANES]), forms("own-lanes-skips"));
        assert_eq!(run(to_try(true, true, true), &[HALVES]), forms("half-waves-skips"));
        assert_eq!(run(to_try(true, true, true), &[LANES, HALF_LANES]), forms("own-lanes-half-waves-skips"));
        assert_eq!(run(to_try(false, false, true), &[]), ["skips"]);
        assert_eq!(run(to_try(true, false, false), &[]), ["own-lanes"]);
        // What an earlier run chose is made as it is, and every name is read back.
        assert_eq!(next(&mut vec![SKIPPING], Some(LANES), true), Some(SKIPPING));
        assert!(NAMES.iter().all(|n| named(name(n.0)) == Some(n.0)));
    }

    /// The upscaler's filter runs every other frame, and other work every fourth: each form gets
    /// as many of those as the other.
    #[test]
    fn the_turns_share_every_other_and_every_fourth_frame_evenly() {
        for step in [1u64, 2, 4] {
            for phase in 0..step {
                let rivals = (0..256u64).filter(|n| n % step == phase && turn(*n)).count() as u64;
                assert_eq!(rivals * 2, 256 / step, "every {step}, from {phase}");
            }
        }
    }

    fn ticks(n: u64, of: impl Fn(u64) -> u64) -> HashMap<u64, u64> {
        (0..n).map(|k| (k, of(k))).collect()
    }

    #[test]
    fn a_form_stays_only_for_a_gain_the_turns_can_tell() {
        let all = ENOUGH as u64;
        let base = ticks(all, |k| 1000 + k % 40);
        let v = |rival: HashMap<u64, u64>, frames| verdict(&[base.clone(), rival], frames);
        assert_eq!(v(ticks(all, |k| 700 + k % 40), 200), Some(true));
        assert_eq!(v(ticks(all, |k| 995 + k % 40), 200), Some(false), "under the least gain");
        assert_eq!(v(ticks(all, |k| 1300 + k % 40), 200), Some(false));
        // a few stalls of either say nothing
        assert_eq!(v(ticks(all, |k| if k % 10 == 0 { 90_000 } else { 700 }), 200), Some(true));
        // too few frames: not yet, and in the end only with some
        assert_eq!(v(ticks(all / 2, |_| 700), 200), None);
        assert_eq!(v(ticks(all / 2, |_| 700), LONGEST), Some(true));
        assert_eq!(v(ticks(3, |_| 700), LONGEST), Some(false));
        assert_eq!(v(HashMap::new(), LONGEST), Some(false));
    }

    #[test]
    fn another_form_is_made_only_of_a_program_the_card_spends_time_on() {
        // A million ticks a millisecond.
        let of = |n, us: u64| worth(&ticks(n, |_| us * 1000), n, 1e6, LEAST_MS);
        assert_eq!(of(WEIGHED as u64 - 1, 900), None, "too few frames");
        assert_eq!(of(WEIGHED as u64, 900), Some(true));
        assert_eq!(of(WEIGHED as u64, 40), Some(true));
        assert_eq!(of(WEIGHED as u64, 12), Some(false));
        // One that left the scene is given up in the end.
        assert_eq!(worth(&HashMap::new(), LONGEST, 1e6, LEAST_MS), Some(false));
        // Asked of the heavy ones alone.
        let heavy = |us: u64| worth(&ticks(WEIGHED as u64, |_| us * 1000), WEIGHED as u64, 1e6, HEAVY_MS);
        assert_eq!((heavy(9400), heavy(600), heavy(120)), (Some(true), Some(true), Some(false)));
    }

    #[test]
    fn verdicts_hold_for_their_build_and_driver_and_the_last_one_counts() {
        let n = (LANES, 6.6, 1.5, [90, 91]);
        let text = [
            line("aa-1", "a53a7977fe762268", Some(LANES), false, n),
            line("aa-1", "a53a7977fe762268", Some(HALF_LANES), true, n),
            line("aa-1", "0926a680fc26dcba", None, true, n),
            line("aa-1", "230256e20bfd61ab", Some(LANES), false, n),
            line("aa-2", "9d4962b03185c07b", Some(LANES), true, n),
            "aa-1\tnot a line".to_owned(),
        ]
        .concat();
        let found = parsed(&text, "aa-1");
        assert_eq!(found.get(&0xa53a_7977_fe76_2268), Some(&Some(HALF_LANES)));
        assert_eq!(found.get(&0x0926_a680_fc26_dcba), Some(&None));
        assert_eq!(found.len(), 2, "neither the one with forms left nor another driver's: {found:?}");
        assert!(parsed(&text, "bb-1").is_empty());
    }
}
