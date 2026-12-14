//! VictoriaEngine's full, read-only F9 panel. A present only publishes counters;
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
enum Cause {
    #[default]
    Unknown = 0,
    Pipeline = 1,
    GpuWait = 2,
    Streaming = 3,
    CpuPrep = 4,
}

impl Cause {
    const ALL: [Self; 5] = [Self::Unknown, Self::Pipeline, Self::GpuWait, Self::Streaming, Self::CpuPrep];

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
}

#[derive(Clone, Copy)]
struct Counters {
    wait: [u64; 5],
    draws: u64,
}

thread_local! {
    static PREVIOUS: Cell<Option<(u32, Counters)>> = const { Cell::new(None) };
    static GRAPH_CACHE: RefCell<GraphCache> = RefCell::new(GraphCache::default());
}

pub(super) fn visible() -> bool {
    VISIBLE.load(Acquire) && super::perf::size() == super::perf::Size::Medium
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
    if active && *ENABLED.get_or_init(|| std::env::var_os("LARP_LOG_F9_TIMING").is_some_and(|v| v == "1")) {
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
                peak_us = max as f64 / 1000.0, "VictoriaEngine F9: CPU overlay sections (sample/record)");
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
    if visible() {
        STREAM_WAIT.fetch_add(us, Relaxed);
    }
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
    };
    let previous = PREVIOUS.with(|p| p.replace(Some((session, now))));
    let (Some(us), Some((then, before))) = (interval, previous) else { return };
    if then != session || us == 0 {
        return;
    }
    let [pipe, gpu, fence, stream, prep] = std::array::from_fn(|i| now.wait[i].saturating_sub(before.wait[i]));
    let cause = Cause::classify(us, [pipe, gpu.max(fence), stream, prep]);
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

fn graph_tone(us: u32, baseline: u32) -> u8 {
    let base = baseline.clamp(16_667, 40_000);
    if us >= 90_000 || us >= base * 3 {
        3
    } else if us >= 50_000 || us >= base * 2 {
        2
    } else if us >= base + base / 3 {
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
    bottlenecks: [u64; 5],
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
        let base = BASE_US.load(Relaxed).clamp(16_667, 45_000);
        if us >= 40_000u32.max(base * 3 / 2) {
            self.times.stutters += 1;
            self.times.severe += u64::from(us >= 100_000u32.max(base * 2));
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
        self.scratch.clear();
        self.scratch.extend(self.frames.iter());
        let n = self.scratch.len();
        let quartile = *self.scratch.select_nth_unstable(n / 4).1;
        BASE_US.store(quartile, Relaxed);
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
    THREAD.get_or_init(|| match std::thread::Builder::new().name("victoria-f9".into()).spawn(work) {
        Ok(worker) => Some(worker.thread().clone()),
        Err(error) => {
            tracing::warn!(%error, "VictoriaEngine F9: unable to start the panel worker");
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
    fn graph_flags_sustained_frames_and_hitches_separately() {
        assert_eq!(graph_tone(18_000, 16_667), 0);
        assert_eq!(graph_tone(25_000, 16_667), 1);
        assert_eq!(graph_tone(39_000, 16_667), 2);
        assert_eq!(graph_tone(110_000, 33_333), 3);
    }
}

