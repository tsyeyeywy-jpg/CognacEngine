//! Cognac's full, read-only F9 panel. A present only publishes counters;
//! the background worker takes the system measurements and rasterizes the text.
//! The graph is sent as fixed-size root constants to the existing blend pass.

mod layout;
mod metrics;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

pub(super) const GRAPH_SAMPLES: usize = 192;
const RING: usize = 512;
const MAX_US: u32 = (1 << 28) - 1;
const MAX_HISTORY: usize = 16_384;
const REFRESH: Duration = Duration::from_millis(250);
/// Frames a window holds before hitches are counted against its median.
const WARM_FRAMES: usize = 24;
/// The span of the latest frames whose median the hitches are judged
/// against ([`recent_median`]), and the fewest frames it takes.
const BASELINE_US: u64 = 1_000_000;
const BASELINE_FRAMES: usize = 16;
static VISIBLE: AtomicBool = AtomicBool::new(false);
static HEAD: AtomicU64 = AtomicU64::new(0);
static START: AtomicU64 = AtomicU64::new(0);
static FRAMES: [AtomicU64; RING] = [const { AtomicU64::new(0) }; RING];
static DRAW_CALLS: AtomicU64 = AtomicU64::new(0);
static STREAM_WAIT: AtomicU64 = AtomicU64::new(0);
static OUTPUT: AtomicU64 = AtomicU64::new(0);
static FORMAT: AtomicU32 = AtomicU32::new(0);
static BASE_US: AtomicU32 = AtomicU32::new(16_667);
static GPU_BUSY: AtomicU32 = AtomicU32::new(f32::NAN.to_bits());
static GPU_MS: AtomicU32 = AtomicU32::new(f32::NAN.to_bits());
static CPU_PREP: AtomicU32 = AtomicU32::new(f32::NAN.to_bits());

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Cause {
    #[default]
    Unknown = 0,
    Pipeline = 1,
    GpuWait = 2,
    Streaming = 3,
    CpuPrep = 4,
    /// No measured wait dominates, and the process took a burst of page
    /// faults in the frame ([`FAULT_BURST`] or more): fresh memory touched
    /// for the first time (or pages read back), by the driver, the title or
    /// the layer. 2026-12-14 city run: 49% of the frames of 60 ms or more had
    /// such a burst and none of the waits above.
    Memory = 5,
}

/// Page faults in a frame from which a stall with no dominant measured wait
/// counts as [`Cause::Memory`]: 32 MB of 4 KiB pages, about 20 ms at the
/// 2.7 µs a fault measured in city runs (a frame of the city has about 900).
const FAULT_BURST: u64 = 8_192;

impl Cause {
    pub(super) const ALL: [Self; 6] = [Self::Unknown, Self::Pipeline, Self::GpuWait, Self::Streaming, Self::CpuPrep, Self::Memory];

    fn classify(us: u32, waits: [u64; 4]) -> Self {
        let mut ranked = [(0, 0u64); 4];
        for (i, time) in waits.into_iter().enumerate() {
            ranked[i] = (i + 1, time);
        }
        ranked.sort_unstable_by_key(|&(_, time)| std::cmp::Reverse(time));
        let [(kind, first), (_, second), ..] = ranked;
        // The counters span multiple threads and may overlap. Require a
        // dominant measured contribution rather than summing them.
        if first >= u64::from(us / 3).max(6_000) && first > second.saturating_mul(3) / 2 {
            Self::ALL[kind]
        } else {
            Self::Unknown
        }
    }

    /// [`Cause::classify`], with a frame no measured wait explains named
    /// [`Cause::Memory`] when it took [`FAULT_BURST`] page faults or more.
    pub(super) fn classify_with_faults(us: u32, waits: [u64; 4], faults: u64) -> Self {
        match Self::classify(us, waits) {
            Self::Unknown if faults >= FAULT_BURST => Self::Memory,
            cause => cause,
        }
    }
}

#[derive(Clone, Copy)]
struct Counters {
    wait: [u64; 5],
    draws: u64,
    /// The process's page faults (the system's 32-bit count, which wraps).
    faults: u64,
}

thread_local! {
    static PREVIOUS: Cell<Option<(u32, Counters)>> = const { Cell::new(None) };
    static GRAPH_CACHE: RefCell<GraphCache> = RefCell::new(GraphCache::default());
}

pub(super) fn visible() -> bool {
    VISIBLE.load(Acquire) && super::monitor::classic() && super::perf::size() == super::perf::Size::Medium
}

pub(super) fn changed(show: bool) {
    if show {
        START.store(HEAD.load(Acquire), Release);
        BASE_US.store(16_667, Relaxed);
        DRAW_CALLS.store(0, Relaxed);
        for value in [&GPU_BUSY, &GPU_MS, &CPU_PREP] {
            value.store(f32::NAN.to_bits(), Relaxed);
        }
        VISIBLE.store(true, Release);
        if let Some(worker) = worker() {
            worker.unpark();
        }
    } else {
        VISIBLE.store(false, Release);
        *IMAGE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

// An opt-in meter, separate from the panel's FPS history. This measures CPU
// wall time to sample and record F9, not the background worker or GPU cost.
static RECORD_NS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub(super) fn timing_start(active: bool) -> Option<Instant> {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    if active && *ENABLED.get_or_init(|| std::env::var_os("COGNAC_LOG_F9_TIMING").is_some_and(|v| v == "1")) {
        Some(Instant::now())
    } else {
        None
    }
}

pub(super) fn timing_end(began: Option<Instant>) {
    if let Some(began) = began {
        let ns = began.elapsed().as_nanos() as u64;
        RECORD_NS[0].fetch_add(1, Relaxed);
        RECORD_NS[1].fetch_add(ns, Relaxed);
        RECORD_NS[2].fetch_max(ns, Relaxed);
    }
}

pub(super) fn second(busy: Option<f64>, mean_ms: f64, prep_ms: f64) {
    if RECORD_NS[0].load(Relaxed) != 0 {
        let [count, total, max] = RECORD_NS.each_ref().map(|v| v.swap(0, Relaxed));
        if count != 0 {
            tracing::info!(count, mean_us = total as f64 / count as f64 / 1000.0,
                peak_us = max as f64 / 1000.0, "Cognac F9: CPU overlay sections (sample/record)");
        }
    }
    let busy = busy.map_or(f32::NAN, |v| v as f32);
    GPU_BUSY.store(busy.to_bits(), Relaxed);
    // Queue occupancy is measured by the host queue clock, not a per-frame
    // GPU timestamp. The panel labels this as mean queue time.
    GPU_MS.store((busy * mean_ms as f32 / 100.0).to_bits(), Relaxed);
    CPU_PREP.store((prep_ms as f32).to_bits(), Relaxed);
}

pub(super) fn streaming_waited(us: u64) {
    STREAM_WAIT.fetch_add(us, Relaxed);
}

pub(super) fn streaming_us() -> u64 {
    STREAM_WAIT.load(Relaxed)
}

pub(super) fn frame(interval: Option<u32>) {
    if !visible() {
        changed(true); // Overlay enabled at startup by the existing setting.
    }
    let session = super::perf::session();
    let (pipe, _) = crate::pipeline::in_play_totals();
    let [prep, gpu] = crate::host::submission_totals();
    let now = Counters {
        wait: [pipe, gpu, crate::frametimes::title_wait_us(), STREAM_WAIT.load(Relaxed), prep],
        draws: crate::draw::drawn(),
        faults: crate::frametimes::process_memory().0,
    };
    let previous = PREVIOUS.with(|p| p.replace(Some((session, now))));
    let (Some(us), Some((then, before))) = (interval, previous) else { return };
    if then != session || us == 0 {
        return;
    }
    let [pipe, gpu, fence, stream, prep] = std::array::from_fn(|i| now.wait[i].saturating_sub(before.wait[i]));
    let faults = u64::from((now.faults as u32).wrapping_sub(before.faults as u32));
    let cause = Cause::classify_with_faults(us, [pipe, gpu.max(fence), stream, prep], faults);
    DRAW_CALLS.store(now.draws.saturating_sub(before.draws), Relaxed);
    // The title's present meter is the sole writer. A sample and its tag
    // are published in one atomic word, including across a ring wrap.
    let sequence = HEAD.load(Relaxed).wrapping_add(1);
    let word = (sequence << 32) | u64::from(us.min(MAX_US)) | ((cause as u64) << 28);
    FRAMES[sequence as usize % RING].store(word, Relaxed);
    HEAD.store(sequence, Release);
}

fn sample(sequence: u64) -> Option<(u32, Cause)> {
    let word = FRAMES[sequence as usize % RING].load(Relaxed);
    if (word >> 32) as u32 != sequence as u32 {
        return None;
    }
    let cause = Cause::ALL.get(((word >> 28) & 15) as usize).copied().unwrap_or_default();
    let us = word as u32 & MAX_US;
    (us != 0).then_some((us, cause))
}

#[derive(Default)]
struct GraphCache {
    head: u64,
    start: u64,
    words: GraphWords,
}

#[derive(Clone, Copy)]
pub(super) struct GraphWords(pub(super) [u32; GRAPH_SAMPLES / 4]);

impl Default for GraphWords {
    fn default() -> Self {
        Self([0; GRAPH_SAMPLES / 4])
    }
}

/// The typical frame a hitch is measured against: the window's median,
/// kept between 60 and 4 FPS. Steady slow frames (a card-bound city at
/// 14 FPS) are the baseline, not hitches: with the old 40-45 ms cap every
/// such frame was counted, 2278 "stutters" in 4 minutes of driving with
/// "Unknown" for nearly all of them.
fn typical(baseline: u32) -> u32 {
    baseline.clamp(16_667, 250_000)
}

/// A frame at least this long is a hitch: half again the typical frame,
/// and never under 40 ms.
fn hitch_us(baseline: u32) -> u32 {
    let base = typical(baseline);
    40_000u32.max(base + base / 2)
}

/// A hitch at least this long is severe: twice the typical frame, and
/// never under 100 ms (the longest pause the city target allows).
fn severe_us(baseline: u32) -> u32 {
    100_000u32.max(typical(baseline) * 2)
}

fn graph_tone(us: u32, baseline: u32) -> u8 {
    let base = typical(baseline);
    if us >= severe_us(baseline) {
        3
    } else if us >= hitch_us(baseline) {
        2
    } else if us >= 50_000 || us >= base + base / 3 {
        // Slower than 20 FPS, or a third over the typical frame.
        1
    } else {
        0
    }
}

pub(super) fn graph() -> GraphWords {
    let head = HEAD.load(Acquire);
    let start = START.load(Acquire);
    GRAPH_CACHE.with(|cell| {
        let mut cached = cell.borrow_mut();
        if head == cached.head && start == cached.start {
            return cached.words;
        }
        let mut values = [0u32; GRAPH_SAMPLES];
        let count = head.saturating_sub(start).min(GRAPH_SAMPLES as u64) as usize;
        for i in 0..count {
            values[GRAPH_SAMPLES - count + i] = sample(head - count as u64 + 1 + i as u64).map_or(0, |v| v.0);
        }
        let top = values.iter().copied().max().unwrap_or(0).max(33_333);
        let baseline = BASE_US.load(Relaxed);
        let mut words = GraphWords::default();
        for (i, us) in values.into_iter().enumerate().filter(|&(_, us)| us != 0) {
            let height = (u64::from(us) * 63).div_ceil(u64::from(top)).min(63) as u8;
            let point = height | (graph_tone(us, baseline) << 6);
            words.0[i / 4] |= u32::from(point) << (8 * (i % 4));
        }
        *cached = GraphCache { head, start, words };
        words
    })
}

#[derive(Clone, Copy, Default)]
struct Timings {
    current: Option<f32>,
    average: Option<f32>,
    last_ms: Option<f32>,
    low: Option<f32>,
    low_tenth: Option<f32>,
    longest: Option<f32>,
    stutters: u64,
    severe: u64,
    longest_stall: u32,
    last_stall: Option<(u32, Cause)>,
    bottlenecks: [u64; 6],
}

/// The median of the latest frames, [`BASELINE_US`] of them and at least
/// [`BASELINE_FRAMES`] (all there are when fewer): the frame a hitch is
/// judged against. The minute the window keeps is too long for it: after a
/// menu of 8 ms frames, its median stays the menu's for most of a minute of
/// a world drawn at 65 ms, and every frame of those counted as a stutter.
/// One long frame among the latest does not move it.
fn recent_median(frames: &VecDeque<u32>, out: &mut Vec<u32>) -> Option<u32> {
    out.clear();
    let mut span = 0u64;
    for &us in frames.iter().rev() {
        out.push(us);
        span += u64::from(us);
        if span >= BASELINE_US && out.len() >= BASELINE_FRAMES {
            break;
        }
    }
    let n = out.len();
    (n > 0).then(|| *out.select_nth_unstable(n / 2).1)
}

struct Window {
    frames: VecDeque<u32>,
    scratch: Vec<u32>,
    total_us: u64,
    used: u64,
    times: Timings,
}

impl Window {
    fn new(sequence: u64) -> Self {
        Self {
            frames: VecDeque::with_capacity(MAX_HISTORY),
            scratch: Vec::with_capacity(MAX_HISTORY),
            total_us: 0,
            used: sequence,
            times: Timings::default(),
        }
    }

    fn add(&mut self, us: u32, cause: Cause) {
        self.total_us += u64::from(us);
        if self.frames.len() == MAX_HISTORY {
            self.total_us -= u64::from(self.frames.pop_front().unwrap_or(0));
        }
        self.frames.push_back(us);
        while self.frames.len() > 1 && self.total_us - u64::from(self.frames[0]) >= 60_000_000 {
            self.total_us -= u64::from(self.frames.pop_front().unwrap_or(0));
        }
        self.times.last_ms = Some(us as f32 / 1000.0);
        let base = BASE_US.load(Relaxed);
        // The baseline is the median of the frames read so far: until a
        // second or so is in, it is the 60 FPS placeholder, and every
        // ordinary frame of a slow scene would pass for a hitch.
        if self.frames.len() > WARM_FRAMES && us >= hitch_us(base) {
            self.times.stutters += 1;
            self.times.severe += u64::from(us >= severe_us(base));
            self.times.longest_stall = self.times.longest_stall.max(us);
            self.times.last_stall = Some((us, cause));
            self.times.bottlenecks[cause as usize] += 1;
        }
    }

    fn read(&mut self) -> Timings {
        let head = HEAD.load(Acquire);
        let first = self.used.max(head.saturating_sub(RING as u64)) + 1;
        for seq in first..=head {
            if let Some((us, cause)) = sample(seq) {
                self.add(us, cause);
            }
        }
        self.used = head;
        if self.frames.is_empty() {
            return self.times;
        }
        let mut count = 0;
        let mut recent = 0u64;
        for &time in self.frames.iter().rev() {
            recent += u64::from(time);
            count += 1;
            if recent >= 1_000_000 {
                break;
            }
        }
        let rate = |n, us: u64| n as f32 * 1_000_000.0 / us.max(1) as f32;
        self.times.current = Some(rate(count, recent));
        self.times.average = Some(rate(self.frames.len(), self.total_us));
        if let Some(median) = recent_median(&self.frames, &mut self.scratch) {
            BASE_US.store(median, Relaxed);
        }
        self.scratch.clear();
        self.scratch.extend(self.frames.iter());
        let n = self.scratch.len();
        self.times.longest = self.scratch.iter().max().map(|us| *us as f32 / 1000.0);
        if n >= 100 {
            let one = n.div_ceil(100);
            let tenth = n.div_ceil(1000);
            let slow = |a: &u32, b: &u32| b.cmp(a);
            self.scratch.select_nth_unstable_by(one - 1, slow);
            let tail = &mut self.scratch[..one];
            tail.sort_unstable_by(slow);
            self.times.low = Some(rate(one, tail.iter().map(|&v| u64::from(v)).sum()));
            self.times.low_tenth = (n >= 1000).then(|| rate(tenth, tail[..tenth].iter().map(|&v| u64::from(v)).sum()));
        }
        self.times
    }
}

pub(super) struct Surface {
    pub(super) resource: ID3D12Resource,
    pub(super) size: (u32, u32),
    pub(super) graph: [u32; 4],
    output: (u32, u32),
    mapped: usize,
}
// The resource is a free-threaded D3D12 object. The worker writes only a
// surface with no published or in-flight references, before publishing it.
unsafe impl Send for Surface {}
unsafe impl Sync for Surface {}

static IMAGE: Mutex<Option<Arc<Surface>>> = Mutex::new(None);

pub(super) fn picture(width: u32, height: u32, format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT) -> Option<Arc<Surface>> {
    let format_changed = FORMAT.swap(format.0 as u32, AcqRel) != format.0 as u32;
    let packed = (u64::from(width) << 32) | u64::from(height);
    if OUTPUT.swap(packed, AcqRel) != packed || format_changed {
        if let Some(worker) = worker() {
            worker.unpark();
        }
    }
    IMAGE.try_lock().ok()?.as_ref().filter(|pic| pic.output == (width, height)).cloned()
}

fn worker() -> Option<&'static std::thread::Thread> {
    static THREAD: OnceLock<Option<std::thread::Thread>> = OnceLock::new();
    THREAD.get_or_init(|| match std::thread::Builder::new().name("cognac-f9".into()).spawn(work) {
        Ok(worker) => Some(worker.thread().clone()),
        Err(error) => {
            tracing::warn!(%error, "Cognac F9: unable to start the panel worker");
            None
        }
    }).as_ref()
}

fn work() {
    let mut session = u32::MAX;
    let mut window = Window::new(0);
    let mut system = metrics::System::default();
    let mut canvas = None;
    let mut pool: Vec<Arc<Surface>> = Vec::with_capacity(3);
    loop {
        if !visible() {
            pool.clear();
            canvas = None;
            session = u32::MAX;
            std::thread::park();
            continue;
        }
        let token = super::perf::session();
        if session != token {
            window = Window::new(START.load(Acquire));
            system = metrics::System::default();
            session = token;
        }
        let packed = OUTPUT.load(Acquire);
        let output = ((packed >> 32) as u32, packed as u32);
        if output.0 == 0 || output.1 == 0 {
            std::thread::park_timeout(REFRESH);
            continue;
        }
        let Some(host) = crate::host::host() else {
            std::thread::park_timeout(REFRESH);
            continue;
        };
        let format = windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(FORMAT.load(Acquire) as i32);
        if !super::blend::ready(host, format) {
            std::thread::park_timeout(REFRESH);
            continue;
        }
        let timing = window.read();
        let layout = layout::Layout::for_output(output);
        if pool.first().is_some_and(|p| p.output != output) {
            pool.clear();
        }
        let mut free = pool.iter().find(|p| Arc::strong_count(p) == 1).cloned();
        if free.is_none() && pool.len() < 3 {
            let (width, height) = layout.size();
            if let Some((resource, ptr)) = host.upload_buffer(crate::hostmem::Pool::Upload, u64::from(width) * u64::from(height) * 4) {
                let surface = Arc::new(Surface { resource, size: (width, height), graph: layout.graph(), output, mapped: ptr as usize });
                pool.push(surface.clone());
                free = Some(surface);
            }
        }
        if let Some(surface) = free {
            let snapshot = system.read(host, timing);
            let pixels = layout.paint(&mut canvas, &snapshot);
            // SAFETY: this upload buffer is not published or used by a list;
            // only this worker can bring it out of the pool.
            unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr().cast::<u8>(), surface.mapped as *mut u8, pixels.len()) };
            let mut image = IMAGE.lock().unwrap_or_else(|e| e.into_inner());
            if visible() && super::perf::session() == token {
                *image = Some(surface);
            }
        }
        std::thread::park_timeout(REFRESH);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cause_requires_a_dominant_measured_wait() {
        assert_eq!(Cause::classify(80_000, [65_000, 0, 0, 1_000]), Cause::Pipeline);
        assert_eq!(Cause::classify(85_000, [0, 62_000, 0, 2_000]), Cause::GpuWait);
        assert_eq!(Cause::classify(150_000, [0, 0, 92_000, 5_000]), Cause::Streaming);
        assert_eq!(Cause::classify(150_000, [0, 0, 38_000, 38_000]), Cause::Unknown);
    }

    #[test]
    fn a_stall_no_wait_explains_is_memory_only_after_a_fault_burst() {
        assert_eq!(Cause::classify_with_faults(90_000, [0, 0, 0, 0], 12_000), Cause::Memory);
        assert_eq!(Cause::classify_with_faults(90_000, [0, 0, 0, 0], 900), Cause::Unknown);
        // A dominant measured wait keeps its name whatever the faults.
        assert_eq!(Cause::classify_with_faults(80_000, [65_000, 0, 0, 1_000], 20_000), Cause::Pipeline);
        // The cause fits the four bits a ring word keeps for it.
        assert!(Cause::ALL.iter().all(|&c| (c as u64) < 16 && Cause::ALL[c as usize] == c));
    }

    #[test]
    fn graph_flags_sustained_frames_and_hitches_separately() {
        assert_eq!(graph_tone(18_000, 16_667), 0);
        assert_eq!(graph_tone(25_000, 16_667), 1);
        assert_eq!(graph_tone(41_000, 16_667), 2);
        assert_eq!(graph_tone(110_000, 33_333), 3);
        // A steady 14 FPS city: its ordinary frames are slow (tone 1), not
        // hitches; a PSO wait of 245 ms on top of them is severe.
        assert_eq!(graph_tone(66_000, 65_000), 1);
        assert_eq!(graph_tone(80_000, 65_000), 1);
        assert_eq!(graph_tone(100_000, 65_000), 2);
        assert_eq!(graph_tone(320_000, 65_000), 3);
    }

    /// The tests that move the shared baseline run one at a time.
    static BASELINE: Mutex<()> = Mutex::new(());

    /// The frames added one by one, the baseline read after each as
    /// `Window::read` reads it ([`recent_median`]).
    fn window_of(frames: &[u32]) -> Window {
        let _one = BASELINE.lock().unwrap_or_else(|e| e.into_inner());
        BASE_US.store(16_667, Relaxed);
        let mut window = Window::new(0);
        let mut scratch = Vec::new();
        for &us in frames {
            window.add(us, Cause::Unknown);
            if let Some(median) = recent_median(&window.frames, &mut scratch) {
                BASE_US.store(median, Relaxed);
            }
        }
        window
    }

    #[test]
    fn the_baseline_is_the_latest_second() {
        let mut scratch = Vec::new();
        assert_eq!(recent_median(&VecDeque::new(), &mut scratch), None);
        // Fewer than a second's frames: all of them.
        assert_eq!(recent_median(&VecDeque::from([10_000, 30_000, 20_000]), &mut scratch), Some(20_000));
        // A minute of a 120 FPS menu, then a second of the world at 65 ms.
        let mut frames: VecDeque<u32> = std::iter::repeat_n(8_333, 7_200).collect();
        frames.extend(std::iter::repeat_n(65_000, 16));
        assert_eq!(recent_median(&frames, &mut scratch), Some(65_000));
        // One long frame among the latest does not move it.
        frames.push_back(1_274_000);
        assert_eq!(recent_median(&frames, &mut scratch), Some(65_000));
    }

    #[test]
    fn a_world_after_a_fast_menu_is_not_a_run_of_stutters() {
        // The 2026-12-14 city run: the menu at 120 FPS for a minute, then the
        // world at 55-95 ms a frame with one real pause.
        let mut frames = vec![8_333u32; 7_200];
        for i in 0..900u32 {
            frames.push(55_000 + (i * 7919) % 40_000);
        }
        frames[7_200 + 600] = 553_000;
        let window = window_of(&frames);
        // The world's first frames, until they are most of the latest
        // second, are still judged against the menu's.
        assert!(window.times.stutters <= 20, "{} stutters", window.times.stutters);
        assert_eq!(window.times.longest_stall, 553_000);
        assert!(window.times.severe >= 1);
    }

    #[test]
    fn steady_slow_frames_are_not_stutters() {
        // 4 minutes of the 2026-12-14 city run: frames of 55-95 ms around a
        // 65 ms median, and three real pauses.
        let mut frames = Vec::new();
        for i in 0..3600u32 {
            frames.push(55_000 + (i * 7919) % 40_000);
        }
        frames[1000] = 1_274_000;
        frames[2000] = 319_000;
        frames[3000] = 133_000;
        let window = window_of(&frames);
        assert_eq!(window.times.stutters, 3, "only the three pauses are hitches");
        assert_eq!(window.times.severe, 2, "319 ms and 1274 ms are twice the median and over 100 ms");
        assert_eq!(window.times.longest_stall, 1_274_000);
    }

    #[test]
    fn a_hitch_in_a_fast_scene_still_counts() {
        let mut frames = vec![16_667u32; 600];
        frames[300] = 45_000;
        frames[400] = 120_000;
        let window = window_of(&frames);
        assert_eq!(window.times.stutters, 2);
        assert_eq!(window.times.severe, 1);
    }

    #[test]
    fn the_first_frames_are_not_judged_against_the_placeholder() {
        let _one = BASELINE.lock().unwrap_or_else(|e| e.into_inner());
        BASE_US.store(16_667, Relaxed);
        let mut window = Window::new(0);
        for _ in 0..WARM_FRAMES {
            window.add(70_000, Cause::Unknown);
        }
        assert_eq!(window.times.stutters, 0);
    }
}

