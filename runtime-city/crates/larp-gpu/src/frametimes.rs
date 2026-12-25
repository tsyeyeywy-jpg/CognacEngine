//! One line per presented frame in a file, `COGNAC_FRAME_TIMES=<file>`: for
//! measuring a stretch of play (its percentiles, its long frames and what
//! stood behind them), which the log's lines give by five seconds only.
//! Nothing without the switch.
//!
//! ```text
//! frame,t_us,interval_us,draws,pipeline_wait_us,pipelines_in_play,prep_us,gpu_wait_us,dropped,translated,present_us,faults,remapped,title_wait_us,pc_made_kb,guard_faults,layer_big_kb,title_commit_kb,title_heap_kb,first_binds,tick_at_us,built_at_us,tick_end_at_us,posted_at_us,origin_at_us,first_send_at_us,last_send_at_us,cap_wait_us,tick_sleep_us,dry_sends
//! ```
//!
//! - `frame`: the title's frame the present ended ([`crate::frame::current`]);
//! - `t_us`: microseconds since the first present counted;
//! - `interval_us`: since the present before, taken where the present call
//!   returned (the times the log's "times between presents" line sorts);
//! - `draws`: draws recorded since the present before;
//! - `pipeline_wait_us`: what title threads stood in pipeline waits since
//!   the present before (a long frame with a large share here waited for a
//!   pipeline being made);
//! - `pipelines_in_play`: host pipelines made in play since the present
//!   before, from their blob or compiled;
//! - `prep_us`: what the submitting side spent preparing submissions since
//!   the present before (title memory copies, texture reads and detiling:
//!   the frame line's "preparing");
//! - `gpu_wait_us`: what it stood waiting for the card in them (the frame
//!   line's "on the GPU");
//! - `dropped`: draws and dispatches recorded and not run on the host since
//!   the present before (no host pipeline: the frame line's "dropped");
//! - `translated`: shaders translated since the present before (not found
//!   in the shader cache);
//! - `present_us`: what the swap chain's `Present` took since the present
//!   before (`crate::host::present_total_us`): the display's side of a frame
//!   (the compositor, a full flip queue);
//! - `faults`: the process's page faults since the present before (all of
//!   them, soft and hard: the system counts no hard ones per process), so a
//!   long frame with thousands of them is one memory was paged in for;
//! - `remapped`: 64 KiB pages of title memory the runtime mapped views
//!   over since the present before (`larp_hle` xmem: new ones and those
//!   mapped again beside a change), each 4 KiB of which faults at its first
//!   touch;
//! - `title_wait_us`: what title threads slept in their waits for a fence of
//!   the card's since the present before, summed over the threads (the
//!   title's fence wait in place of its own, `COGNAC_OPT_FENCE_WAIT`; 0
//!   without it): only the waits that sleep, not those the fence had already
//!   reached or reached within a short spin;
//! - `pc_made_kb`: KiB of the PC's memory made for the card since the
//!   present before (`crate::hostmem`: heaps and committed resources in it),
//!   whose pages the driver faults in as it makes them, one fault for each
//!   4 KiB: a frame with some 32,800 faults and 131,072 here made a 128 MiB
//!   heap of placed buffers;
//! - `guard_faults`: writes into guarded title memory since the present
//!   before (`crate::watch`), each a fault and an exception on the writing
//!   thread, some microseconds apiece: part of `faults`, the dearest part;
//! - `layer_big_kb`: KiB of the layer's own heap blocks of 256 KiB or more
//!   made since the present before (`crate::memsrc`, [`crate::memsrc::Big`]);
//! - `title_commit_kb`: KiB the title committed since the present before,
//!   by its `VirtualAlloc` and `XMemVirtualAlloc` (calls of 256 KiB or more);
//! - `title_heap_kb`: KiB of the title's CRT heap blocks of 256 KiB or more
//!   (`malloc`, `calloc`, `realloc`) made since the present before.
//!
//! - `tick_at_us` to `last_send_at_us`: when, as `t_us` counts, the title's threads last came to each step of a frame
//!   (`crate::framechain`): the update thread began its tick, flipped the frame heaps (it had waited for the render
//!   thread by then) and returned; the render thread began a frame; the submit thread began one, sent its first lists
//!   to the graphics queue and its last. Empty until the step has come once.
//! - `cap_wait_us`, `tick_sleep_us`: waits of the submit thread for the frame cap and of the update thread before its
//!   tick (`crate::queuelead`).
//! - `dry_sends`: sends that found the graphics queue with nothing left to do.
//! - `card_idle_us`: how long the card had nothing of ours on either queue since the present before (the card's
//!   clock, `crate::host`): the interval less it is the card's time. Empty without that clock.
//! - `vram_mb`, `vram_budget_mb`, `ram_mb`: the card's own memory in use and what the run keeps to, and the process's
//!   working set.
//! - `step`: the step of the profile that holds a frame time (`crate::frame::quality_step`).
//! - `first_binds`: title pipelines bound to a list for the first time in
//!   the run since the present before (`crate::draw`), made then or long
//!   before. The driver may finish a pipeline's code at its first use, not
//!   at its making: in the 13 December city run the frames of 80 ms and
//!   more with 10,000 page faults or more had them in the driver's compiler
//!   threads and its code memory while no pipeline was made.
//!
//! The three before it are what was asked for, fresh memory or not: beside
//! `faults` they name who made the memory a frame faulted in.
//!
//! So a long frame names what stood in it: a pipeline wait, the layer's own
//! preparing, the card, a translation, the present, memory paged in; with
//! none of them large, the title's own threads. A long frame whose title
//! threads slept little at the card's fences ran short of the title's own
//! work, not the card's: its threads were busy, or waited on each other.
//!
//! The lines go through a buffer written out once a second, on the thread
//! that counts presents: no file call in a frame but that one.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The file's first line.
const HEADER: &str = "frame,t_us,interval_us,draws,pipeline_wait_us,pipelines_in_play,prep_us,gpu_wait_us,dropped,\
                      translated,present_us,faults,remapped,title_wait_us,pc_made_kb,guard_faults,layer_big_kb,\
                      title_commit_kb,title_heap_kb,first_binds,tick_at_us,built_at_us,tick_end_at_us,posted_at_us,\
                      origin_at_us,first_send_at_us,last_send_at_us,cap_wait_us,tick_sleep_us,dry_sends,\
                      card_idle_us,vram_mb,vram_budget_mb,ram_mb,step";

/// Microseconds title threads slept in fence waits ([`title_fence_waited`]).
static TITLE_WAIT_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A title thread slept `us` microseconds in a wait for a fence of the
/// card's (the title's fence wait the front end places, its slow path):
/// the file's `title_wait_us`. A relaxed add; cheap whether or not the file
/// is written.
pub fn title_fence_waited(us: u64) {
    TITLE_WAIT_US.fetch_add(us, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn title_wait_us() -> u64 {
    TITLE_WAIT_US.load(std::sync::atomic::Ordering::Relaxed)
}

/// Title pipelines bound for the first time in the run ([`first_bound`]).
static FIRST_BINDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A title pipeline was bound to a list for the first time in the run
/// (`crate::draw`): the file's `first_binds`. A relaxed add, once a pipeline.
pub(crate) fn first_bound() {
    FIRST_BINDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// The running totals a line is the change of.
#[derive(Clone, Copy, Default)]
struct Totals {
    drawn: u64,
    waited: u64,
    made: u64,
    prep: u64,
    gpu: u64,
    dropped: u64,
    translated: u64,
    present: u64,
    faults: u64,
    remapped: u64,
    title_wait: u64,
    /// Bytes of the PC's memory made for the card (`crate::hostmem`).
    pc_made: u64,
    /// Writes into guarded title memory (`crate::watch::GUARD_FAULTS`).
    guarded: u64,
    /// Blocks of 256 KiB or more by where they came from (`crate::memsrc`).
    blocks: crate::memsrc::Totals,
    /// Title pipelines bound for the first time ([`first_bound`]).
    first_binds: u64,
    /// Waits for the frame cap and before the title's ticks, and sends to a graphics queue run out (`crate::framechain`).
    chain: [u64; 3],
    /// The card with nothing of ours to do (`crate::host::card_idle_total_us`).
    idle: u64,
}

impl Totals {
    fn now() -> (Totals, Memory) {
        let (waited, made) = crate::pipeline::in_play_totals();
        let [prep, gpu] = crate::host::submission_totals();
        let (faults, working_set, commit) = process_memory();
        let totals = Totals {
            drawn: crate::draw::drawn(),
            waited,
            made,
            prep,
            gpu,
            dropped: crate::draw::dropped_total(),
            translated: crate::shader_cache::counts().1,
            present: crate::host::present_total_us(),
            faults,
            remapped: crate::watch::PAGES_MAPPED_TOTAL.load(std::sync::atomic::Ordering::Relaxed),
            title_wait: TITLE_WAIT_US.load(std::sync::atomic::Ordering::Relaxed),
            pc_made: crate::hostmem::pc_made_total(),
            guarded: crate::watch::GUARD_FAULTS.load(std::sync::atomic::Ordering::Relaxed),
            blocks: crate::memsrc::Totals::now(),
            first_binds: FIRST_BINDS.load(std::sync::atomic::Ordering::Relaxed),
            chain: crate::framechain::sums(),
            idle: crate::host::card_idle_total_us(),
        };
        (totals, Memory::now(working_set, commit))
    }

    /// What came between `before` and these.
    fn since(self, before: Totals) -> Totals {
        Totals {
            drawn: self.drawn.saturating_sub(before.drawn),
            waited: self.waited.saturating_sub(before.waited),
            made: self.made.saturating_sub(before.made),
            prep: self.prep.saturating_sub(before.prep),
            gpu: self.gpu.saturating_sub(before.gpu),
            dropped: self.dropped.saturating_sub(before.dropped),
            translated: self.translated.saturating_sub(before.translated),
            present: self.present.saturating_sub(before.present),
            // The system's count is 32 bits and wraps.
            faults: (self.faults as u32).wrapping_sub(before.faults as u32) as u64,
            remapped: self.remapped.saturating_sub(before.remapped),
            title_wait: self.title_wait.saturating_sub(before.title_wait),
            pc_made: self.pc_made.saturating_sub(before.pc_made),
            guarded: self.guarded.saturating_sub(before.guarded),
            blocks: self.blocks.since(before.blocks),
            first_binds: self.first_binds.saturating_sub(before.first_binds),
            chain: [0, 1, 2].map(|n| self.chain[n].saturating_sub(before.chain[n])),
            idle: self.idle.saturating_sub(before.idle),
        }
    }
}

/// The process's page faults since it started (the system's 32-bit count),
/// its working set and its private commit in bytes.
#[cfg(windows)]
pub(crate) fn process_memory() -> (u64, u64, u64) {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    // SAFETY: our own process and a sized structure.
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } == 0 {
        return (0, 0, 0);
    }
    (u64::from(c.PageFaultCount), c.WorkingSetSize as u64, c.PagefileUsage as u64)
}

#[cfg(not(windows))]
pub(crate) fn process_memory() -> (u64, u64, u64) {
    (0, 0, 0)
}

/// What the line of a frame with many page faults ([`storm_line`]) compares,
/// at each present (not in the file): the working set, and the running
/// totals of what the layer does to PC memory that a first touch faults on.
#[derive(Clone, Copy, Default)]
struct Memory {
    working_set: u64,
    /// The process's private commit: memory made (a `VirtualAlloc` commit,
    /// an allocator's pages taken back) grows it, while pages given back to
    /// the system to be faulted in again (a reset, the working set trimmed)
    /// leave it as it was.
    commit: u64,
    /// Loaded textures' bytes given up and kept at their place
    /// (`crate::streamed`).
    given: u64,
    kept: u64,
    /// Bytes committed by the streaming arena (`crate::pager`) and by the
    /// title's write-combined heap (`crate::wcdemand`).
    arena: u64,
    wc: u64,
}

impl Memory {
    fn now(working_set: u64, commit: u64) -> Memory {
        Memory {
            working_set,
            commit,
            given: crate::mips::given_up_bytes(),
            kept: crate::streamed::kept_bytes(),
            arena: crate::pager::committed_ever(),
            wc: crate::wcdemand::committed_ever(),
        }
    }
}

/// A frame of the world (this many draws or more) with this many page faults
/// or more (40 MB of 4 KiB pages; a frame of the city has about 900, one in
/// ten 2,600 or more; of its frames of 70 ms or more, about half had 3,000
/// or more and one in four 10,000 or more) gets an INFO line
/// ([`storm_line`]), the first [`STORMS_SAID`] of them (a quarter hour of
/// the city had some 60).
const STORM_DRAWS: u64 = 1000;
const STORM_FAULTS: u64 = 10_000;
const STORMS_SAID: u32 = 80;

/// The line of a frame with [`STORM_FAULTS`] page faults or more: what the
/// working set and the layer's memory did in it, so that the next run says
/// where such a frame's faults came from. A working set that grew by about
/// the faults' pages is memory touched for the first time (a commit, a page
/// given up and written again); one that did not is pages the system had
/// taken out of the working set touched again, or written after a write
/// watch's reset (`crate::watch`). A private commit that grew with them is
/// memory made in the frame (the layer's, the title's, an allocator's pages
/// taken back after it had given them up); one that did not is memory made
/// before, its pages faulted in again.
fn storm_line(frame: u64, interval_us: Option<u32>, of: &Totals, before: Memory, after: Memory, ring_from: u64) {
    use crate::memsrc::Source;
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    let grew = |a: u64, b: u64| mb(b.saturating_sub(a));
    tracing::info!(
        "a frame with {} page faults ({:.0} MB of 4 KiB pages; frame {frame}, {:.1} ms, {} draws): the working set \
         {:+.0} MB to {:.0} MB, the private commit {:+.0} MB to {:.0} MB; in the frame the streaming arena committed {:.1} MB, loaded textures' pages given up \
         {:.1} MB and kept {:.1} MB (COGNAC_STREAM_GIVE_UP), the title's write-combined heap committed {:.1} MB, title \
         memory views mapped over {} pages of 64 KiB, the PC's memory made for the card (heaps, committed buffers; the \
         driver faults each page in as it makes them) {:.1} MB, writes into guarded title memory {} (each a fault and \
         an exception on the writing thread); the PC's free memory {:.0} MB; blocks of 256 KB or more asked for in the \
         frame: the layer's heap {:.1} MB in {} (and {:.1} MB of them freed), the title's VirtualAlloc commits {:.1} MB \
         in {}, its XMemVirtualAlloc commits {:.1} MB in {}, its CRT heap {:.1} MB in {}; title pipelines bound for \
         the first time in the run {}; by thread: {}",
        of.faults,
        of.faults as f64 * 4096.0 / (1 << 20) as f64,
        interval_us.map_or(0.0, |us| f64::from(us) / 1000.0),
        of.drawn,
        (after.working_set as f64 - before.working_set as f64) / (1 << 20) as f64,
        mb(after.working_set),
        (after.commit as f64 - before.commit as f64) / (1 << 20) as f64,
        mb(after.commit),
        grew(before.arena, after.arena),
        grew(before.given, after.given),
        grew(before.kept, after.kept),
        grew(before.wc, after.wc),
        of.remapped,
        mb(of.pc_made),
        of.guarded,
        crate::host::physical_ram().map_or(0.0, |(available, _)| mb(available)),
        mb(of.blocks.of(Source::Layer)),
        of.blocks.blocks[Source::Layer as usize],
        mb(of.blocks.layer_freed),
        mb(of.blocks.of(Source::TitleVirtual)),
        of.blocks.blocks[Source::TitleVirtual as usize],
        mb(of.blocks.of(Source::TitleXmem)),
        of.blocks.blocks[Source::TitleXmem as usize],
        mb(of.blocks.of(Source::TitleHeap)),
        of.blocks.blocks[Source::TitleHeap as usize],
        of.first_binds,
        crate::memsrc::threads_text(ring_from, 6),
    );
}

struct Log {
    #[cfg(windows)]
    watch: Option<faultsites::Watch>,
    out: BufWriter<File>,
    first: Instant,
    written: Instant,
    /// The totals at the present before.
    before: Totals,
    memory: Memory,
    /// [`storm_line`]s written.
    storms: u32,
}

/// The file, if asked for and made.
fn log() -> Option<&'static Mutex<Log>> {
    static LOG: OnceLock<Option<Mutex<Log>>> = OnceLock::new();
    LOG.get_or_init(|| {
        let path = std::env::var_os("COGNAC_FRAME_TIMES").filter(|p| !p.is_empty())?;
        let path = std::path::PathBuf::from(path);
        let file = match File::create(&path) {
            Ok(file) => file,
            Err(e) => {
                tracing::warn!(path = %path.display(), %e, "frame times: the file cannot be made, none are written");
                return None;
            }
        };
        let mut out = BufWriter::with_capacity(1 << 16, file);
        let _ = writeln!(out, "{HEADER}");
        tracing::info!(path = %path.display(), "frame times: one line per present (COGNAC_FRAME_TIMES)");
        let now = Instant::now();
        let (before, memory) = Totals::now();
        Some(Mutex::new(Log { out, first: now, written: now, before, memory, storms: 0, #[cfg(windows)] watch: faultsites::Watch::start() }))
    })
    .as_ref()
}

#[cfg(windows)]
mod faultsites;

/// A present counted at `now`, `interval_us` after the one before (none
/// before the first).
pub(crate) fn frame(now: Instant, interval_us: Option<u32>) {
    let Some(log) = log() else { return };
    let mut log = log.lock().unwrap_or_else(|e| e.into_inner());
    let (totals, memory) = Totals::now();
    let line = Line {
        frame: crate::frame::current(),
        t_us: now.saturating_duration_since(log.first).as_micros() as u64,
        interval_us,
        of: totals.since(log.before),
        steps: crate::framechain::times(log.first),
        state: State {
            clock: crate::host::card_clock_there(),
            vram: crate::cardmem::last_figures().map(|f| [f.used >> 20, f.budget >> 20]),
            ram: memory.working_set >> 20,
            step: crate::frame::quality_step(),
        },
    };
    let storm = line.of.faults >= STORM_FAULTS && line.of.drawn >= STORM_DRAWS && log.storms < STORMS_SAID;
    #[cfg(windows)]
    {
        let activity = crate::memsrc::activity();
        let report = storm || (line.of.drawn >= STORM_DRAWS && interval_us.unwrap_or(0) >= 150_000);
        if report {
            tracing::info!("fault activity frame {}: bytes [DS title, DS mip buffer, DS cache subset, save writes] {activity:?}",
                line.frame);
        }
        if let Some(watch) = log.watch.as_mut() {
            watch.drain(line.frame, report);
        }
    }
    if storm {
        log.storms += 1;
        storm_line(line.frame, interval_us, &line.of, log.memory, memory, log.before.blocks.ring);
    }
    log.before = totals;
    log.memory = memory;
    let _ = writeln!(log.out, "{line}");
    if now.saturating_duration_since(log.written) >= Duration::from_secs(1) {
        log.written = now;
        let _ = log.out.flush();
    }
}

/// How the run stood at the present.
#[derive(Clone, Copy, Default)]
struct State {
    /// The card's clock runs: `card_idle_us` says something.
    clock: bool,
    /// The card's own memory in use and the budget, MB.
    vram: Option<[u64; 2]>,
    /// The working set, MB.
    ram: u64,
    step: u8,
}

/// One line of the file.
struct Line {
    frame: u64,
    t_us: u64,
    interval_us: Option<u32>,
    /// The frame's share of each total.
    of: Totals,
    /// When the title's threads last came to each step of a frame, as `t_us` counts.
    steps: [Option<u64>; crate::framechain::STEPS],
    state: State,
}

impl std::fmt::Display for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{},{},", self.frame, self.t_us)?;
        if let Some(interval) = self.interval_us {
            write!(f, "{interval}")?;
        }
        let o = &self.of;
        use crate::memsrc::Source;
        write!(
            f,
            ",{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            o.drawn,
            o.waited,
            o.made,
            o.prep,
            o.gpu,
            o.dropped,
            o.translated,
            o.present,
            o.faults,
            o.remapped,
            o.title_wait,
            o.pc_made >> 10,
            o.guarded,
            o.blocks.of(Source::Layer) >> 10,
            (o.blocks.of(Source::TitleVirtual) + o.blocks.of(Source::TitleXmem)) >> 10,
            o.blocks.of(Source::TitleHeap) >> 10,
            o.first_binds,
        )?;
        for step in self.steps {
            f.write_str(",")?;
            if let Some(at) = step {
                write!(f, "{at}")?;
            }
        }
        let [cap, sleep, dry] = o.chain;
        write!(f, ",{cap},{sleep},{dry},")?;
        let s = &self.state;
        if s.clock {
            write!(f, "{}", o.idle)?;
        }
        match s.vram {
            Some([used, budget]) => write!(f, ",{used},{budget}")?,
            None => f.write_str(",,")?,
        }
        write!(f, ",{},{}", s.ram, s.step)
    }
}

#[cfg(test)]
mod tests {
    use super::{HEADER, Line, State, Totals};

    #[test]
    fn a_line_has_the_headers_columns_and_an_empty_first_interval() {
        let columns = HEADER.split(',').count();
        assert_eq!(columns, 35);
        assert!(HEADER.contains(",first_binds,tick_at_us,") && HEADER.ends_with(",dry_sends,card_idle_us,vram_mb,vram_budget_mb,ram_mb,step"), "new columns go last: tools read the older ones by name and place");
        let first = Line { frame: 7, t_us: 0, interval_us: None, of: Totals { drawn: 12, ..Totals::default() }, steps: [None; 7], state: State::default() };
        assert_eq!(first.to_string(), "7,0,,12,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,,,,,,,,0,0,0,,,,0,0");
        let later = Line {
            frame: 8,
            t_us: 41_250,
            interval_us: Some(41_250),
            of: Totals {
                drawn: 6_012,
                waited: 390_000,
                made: 1,
                prep: 9_500,
                gpu: 12_000,
                dropped: 3,
                translated: 2,
                present: 850,
                faults: 1_204,
                remapped: 48,
                title_wait: 27_000,
                pc_made: 128 << 20,
                guarded: 37,
                blocks: crate::memsrc::Totals {
                    made: [3 << 20, 1 << 20, 2 << 20, 512 << 10],
                    blocks: [3, 1, 1, 1],
                    layer_freed: 1 << 20,
                    ring: 6,
                },
                first_binds: 14,
                chain: [1_200, 340, 1],
                idle: 3_400,
            },
            steps: [Some(2_000), Some(9_000), Some(15_000), None, Some(21_000), Some(22_000), Some(40_900)],
            state: State { clock: true, vram: Some([8_294, 9_409]), ram: 17_142, step: 5 },
        };
        assert_eq!(
            later.to_string(),
            "8,41250,41250,6012,390000,1,9500,12000,3,2,850,1204,48,27000,131072,37,3072,3072,512,14,2000,9000,15000,,21000,22000,40900,1200,340,1,3400,8294,9409,17142,5"
        );
        assert_eq!(later.to_string().split(',').count(), columns);
    }

    #[test]
    fn a_frame_is_the_change_of_the_totals_and_never_negative() {
        let before = Totals {
            drawn: 100,
            waited: 5,
            made: 1,
            prep: 50,
            gpu: 70,
            dropped: 2,
            translated: 9,
            present: 400,
            faults: 1_000,
            remapped: 10,
            title_wait: 4_000,
            pc_made: 1 << 20,
            guarded: 5,
            blocks: crate::memsrc::Totals::default(),
            first_binds: 40,
            chain: [900, 40, 7],
            idle: 100,
        };
        let after = Totals {
            drawn: 160,
            waited: 5,
            made: 3,
            prep: 58,
            gpu: 90,
            dropped: 2,
            translated: 10,
            present: 700,
            faults: 1_250,
            remapped: 26,
            title_wait: 31_000,
            pc_made: 129 << 20,
            guarded: 45,
            blocks: crate::memsrc::Totals { made: [4 << 20, 0, 0, 0], blocks: [2, 0, 0, 0], layer_freed: 0, ring: 2 },
            first_binds: 47,
            chain: [1_000, 40, 9],
            idle: 350,
        };
        let d = after.since(before);
        assert_eq!((d.first_binds, d.chain, d.idle), (7, [100, 0, 2], 250));
        assert_eq!((d.drawn, d.waited, d.made, d.prep, d.gpu, d.dropped, d.translated), (60, 0, 2, 8, 20, 0, 1));
        assert_eq!(
            (d.present, d.faults, d.remapped, d.title_wait, d.pc_made, d.guarded),
            (300, 250, 16, 27_000, 128 << 20, 40)
        );
        assert_eq!((d.blocks.made[0], d.blocks.blocks[0], d.blocks.ring), (4 << 20, 2, 2));
        // A total read lower than before (never expected) gives 0, not a wrap.
        assert_eq!(before.since(after).drawn, 0);
        // The page fault count is the system's 32 bits: past its wrap the
        // change is still the faults between.
        let wrapped = Totals { faults: 5, ..Totals::default() }.since(Totals { faults: u64::from(u32::MAX) - 2, ..Totals::default() });
        assert_eq!(wrapped.faults, 8);
    }
}
