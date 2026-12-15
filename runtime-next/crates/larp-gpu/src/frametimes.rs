//! One line per presented frame in a file, `LARP_FRAME_TIMES=<file>`
//! (`COGNAC_FRAME_TIMES` in the Cognac launch contract): for measuring a
//! stretch of play (its percentiles, its long frames and what stood behind
//! them), which the log's lines give by five seconds only. Nothing without
//! the switch.
//!
//! Ported from the Cognac runtime (`runtime-src/crates/larp-gpu/src/frametimes.rs`
//! with the columns its commits 4cb042f and 3c9ce2e added, GPL-3.0-or-later):
//! the same file, the same columns in the same order with the same meaning, so that
//! `tools/analyze_frames.py`, `compare_ab.py` and `release_gate.py` read the
//! sessions of either runtime and lay them beside each other.
//!
//! ```text
//! frame,t_us,interval_us,draws,pipeline_wait_us,pipelines_in_play,prep_us,gpu_wait_us,dropped,translated,present_us,faults,remapped,title_wait_us,pc_made_kb,guard_faults,layer_big_kb,title_commit_kb,title_heap_kb,first_binds,tex_send_us,heap_pass_us
//! ```
//!
//! - `frame`: the title's frame the present ended ([`crate::frame::current`]);
//! - `t_us`: microseconds since the first present counted;
//! - `interval_us`: since the present before, taken where the present call
//!   returned (the times the log's "times between presents" line sorts);
//!   empty on the first line;
//! - `draws`: draws recorded since the present before;
//! - `pipeline_wait_us`: what title threads stood in pipeline waits since
//!   the present before (a long frame with a large share here waited for a
//!   pipeline being made). Draws of depth-tested geometry do not wait here
//!   (VODKA leaves them out until their pipeline is made): they are in
//!   `dropped`, where the Cognac runtime waits for them;
//! - `pipelines_in_play`: host pipelines a title thread made itself since
//!   the present before, from their blob or compiled;
//! - `prep_us`: what the submitting side spent preparing submissions since
//!   the present before (title memory copies, texture reads and detiling:
//!   the frame line's "preparing"), without the texture send inside it,
//!   which is `tex_send_us`;
//! - `gpu_wait_us`: what it stood waiting for the card in them (the frame
//!   line's "on the GPU");
//! - `dropped`: draws and dispatches recorded and not run on the host since
//!   the present before (no host pipeline: the frame line's "dropped");
//! - `translated`: shaders translated since the present before (not found
//!   in the shader cache);
//! - `present_us`: what the swap chain's `Present` took since the present
//!   before: the display's side of a frame (the compositor, a full flip
//!   queue);
//! - `faults`: the process's page faults since the present before (all of
//!   them, soft and hard: the system counts no hard ones per process), so a
//!   long frame with thousands of them is one memory was paged in for;
//! - `remapped`: 64 KiB pages of title memory the runtime mapped views
//!   over since the present before (`larp_hle` xmem: new ones and those
//!   mapped again beside a change), each 4 KiB of which faults at its first
//!   touch;
//! - `title_wait_us`: what title threads slept in their waits for a fence of
//!   the card's since the present before, summed over the threads (the
//!   title's fence wait in place of its own, `LARP_OPT_FENCE_WAIT`; 0
//!   without it): only the waits that sleep, not those the fence had already
//!   reached or reached within a short spin;
//! - `pc_made_kb`: KiB of the PC's memory made for the card since the
//!   present before (`crate::hostmem`: heaps and committed resources in it),
//!   whose pages the driver faults in as it makes them, one fault for each
//!   4 KiB;
//! - `guard_faults`: writes into guarded title memory since the present
//!   before (`crate::watch`), each a fault and an exception on the writing
//!   thread, some microseconds apiece: part of `faults`, the dearest part;
//! - `layer_big_kb`, `title_commit_kb`, `title_heap_kb`: always empty. The
//!   Cognac runtime counts there the blocks of 256 KiB or more its own heap
//!   and the title asked for, in a wrapper of the global allocator this
//!   runtime does not have; a 0 would say that none were made;
//! - `first_binds`: host pipelines bound to a list for the first time in the
//!   run since the present before ([`bound`]), made then or long before: the
//!   driver may finish a pipeline's code at its first use;
//! - `tex_send_us`: what the submitting side spent in the texture send of
//!   submissions since the present before (`Host::texture_send`: streamed
//!   mips' and texture events' uploads recorded and sent, the host textures
//!   made there, the slots showing them made again). The Cognac runtime
//!   sends at the start of a submission, ahead of its clock of "preparing";
//!   here the send is inside that clock, so it is taken out of `prep_us`:
//!   the two columns mean the same in both files, and their sum is the frame
//!   line's "preparing";
//! - `heap_pass_us`: what a recording thread spent since the present before
//!   bringing the buffer views that shaders pick from the heap by an index up
//!   to date (`crate::draw` `heap_buffers`, once a frame): the other recording
//!   threads that need them wait for it. Nearly nothing as a rule; large where
//!   the title replaced very many views or buffers at once (a quick turn, a
//!   zoom, the entry into the world).
//!
//! So a long frame names what stood in it: a pipeline wait, the layer's own
//! preparing, the card, a translation, the present, memory paged in; with
//! none of them large, the title's own threads.
//!
//! The present's thread reads the counters and hands them over ([`frame`]):
//! no lock, no formatting and no file call there. A thread of the file's own
//! makes the lines and writes them out once a second.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

/// The file asked for, if one is.
fn asked() -> Option<&'static Path> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| std::env::var_os("LARP_FRAME_TIMES").filter(|p| !p.is_empty()).map(PathBuf::from)).as_deref()
}

/// Whether the file is asked for: what is timed for it alone is timed only then.
pub(crate) fn on() -> bool {
    asked().is_some()
}

// Running totals kept for the file alone: each a relaxed add at an event
// that is rare or dear in itself, whether or not the file is written.

/// Pages (64 KiB) of title memory shown by views mapped since the start
/// (`crate::watch::title_memory_view_call`).
pub(crate) static PAGES_MAPPED: AtomicU64 = AtomicU64::new(0);
/// Writes into guarded blocks of title memory since the start, each taken as
/// a fault and an exception on the writing thread (`crate::watch`).
pub(crate) static GUARD_FAULTS: AtomicU64 = AtomicU64::new(0);
/// Bytes of the PC's memory made for the card since the start: heaps and
/// committed resources in it, each counted when it is made (`crate::hostmem`).
pub(crate) static PC_MADE: AtomicU64 = AtomicU64::new(0);
/// Host pipelines bound to a list for the first time in the run ([`bound`]).
static FIRST_BINDS: AtomicU64 = AtomicU64::new(0);
/// Microseconds in the texture send of submissions ([`texture_sent`]).
static TEXTURE_SEND_US: AtomicU64 = AtomicU64::new(0);
/// Microseconds title threads slept in fence waits ([`title_sleeps`]).
static TITLE_WAIT_US: AtomicU64 = AtomicU64::new(0);
/// Microseconds in passes over the heap's buffer views ([`heap_pass_took`]).
static HEAP_PASS_US: AtomicU64 = AtomicU64::new(0);

/// A frame's pass over the buffer views shaders pick by index (`crate::draw`
/// `heap_buffers`) took `us`.
pub(crate) fn heap_pass_took(us: u64) {
    HEAP_PASS_US.fetch_add(us, Relaxed);
}

/// The texture send of a submission (`Host::texture_send`) took `us`: told
/// beside the submission's "preparing", which it is part of, so both come
/// into the same line. 0 where it was not timed (without the file).
pub(crate) fn texture_sent(us: u64) {
    if us != 0 {
        TEXTURE_SEND_US.fetch_add(us, Relaxed);
    }
}

/// Host pipelines a list bound since the start, by their address: an open
/// table without a lock, for the recording threads are in it at once. The
/// Cognac runtime has a flag in the pipeline instead; here the source that
/// makes one is pinned as it is upstream (`tests/v072_cache_compat.rs`), and
/// this way a run without the file keeps nothing. A session binds a few
/// thousand pipelines; one made at the address of one that is gone counts as
/// bound before.
struct Bound<const PLACES: usize>([AtomicUsize; PLACES]);

impl<const PLACES: usize> Bound<PLACES> {
    const fn new() -> Self {
        Bound([const { AtomicUsize::new(0) }; PLACES])
    }

    /// Takes `pipeline` in; whether it was not there. Never with no place
    /// for it near its own.
    fn first(&self, pipeline: usize) -> bool {
        // The address' middle bits, spread (Knuth's multiplier): the lowest
        // are the same in every object.
        let spread = (pipeline as u64 >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32;
        for step in 0..64 {
            let place = &self.0[(spread as usize + step) % PLACES];
            let mut there = place.load(Relaxed);
            if there == 0 {
                match place.compare_exchange(0, pipeline, Relaxed, Relaxed) {
                    Ok(_) => return true,
                    Err(now) => there = now,
                }
            }
            if there == pipeline {
                return false;
            }
        }
        false
    }
}

/// A list bound the host pipeline at `pipeline`, for the first time in that
/// list (`crate::draw`). Nothing without the file.
pub(crate) fn bound(pipeline: usize) {
    static SEEN: Bound<{ 1 << 15 }> = Bound::new();
    if on() && SEEN.first(pipeline) {
        FIRST_BINDS.fetch_add(1, Relaxed);
    }
}

/// A title thread's sleep in a wait for a fence of the card's, from here
/// until what this gives is dropped (the title's fence wait the front end
/// places, its slow path): the file's `title_wait_us`, and one of the F9
/// panel's signs of what limits the frame rate. `None` without either.
pub fn title_sleeps() -> Option<TitleSleep> {
    (on() || crate::overlay::perf::shown()).then(|| TitleSleep(Instant::now()))
}

/// The microseconds of these sleeps so far.
pub(crate) fn title_wait_us() -> u64 {
    TITLE_WAIT_US.load(Relaxed)
}

/// Whether the front end's fence wait is in the title's place: without it
/// [`title_sleeps`] is never called, and no sleep is no sign of none.
static FENCE_TOLD: AtomicBool = AtomicBool::new(false);

/// The title's fence wait tells its sleeps from now on ([`title_sleeps`]).
pub fn title_fence_tells() {
    FENCE_TOLD.store(true, Relaxed);
}

/// Whether it does.
pub(crate) fn title_fence_told() -> bool {
    FENCE_TOLD.load(Relaxed)
}

/// [`title_sleeps`].
pub struct TitleSleep(Instant);

impl Drop for TitleSleep {
    fn drop(&mut self) {
        TITLE_WAIT_US.fetch_add(self.0.elapsed().as_micros() as u64, Relaxed);
    }
}

/// What the present's thread counted of the frame itself (`Meter::frame`,
/// the hitch line's own counters): draws, and microseconds.
#[derive(Clone, Copy, Default)]
pub(crate) struct Frame {
    pub(crate) drawn: u64,
    pub(crate) waited: u64,
    /// With the texture send ([`texture_sent`]) in it.
    pub(crate) prep: u64,
    pub(crate) gpu: u64,
    pub(crate) present: u64,
}

/// The running totals a line is the change of.
#[derive(Clone, Copy, Default)]
struct Totals {
    made: u64,
    dropped: u64,
    translated: u64,
    /// The system's count, 32 bits that wrap.
    faults: u32,
    remapped: u64,
    title_wait: u64,
    pc_made: u64,
    guarded: u64,
    first_binds: u64,
    tex_send: u64,
    heap_pass: u64,
}

impl Totals {
    fn now() -> Totals {
        Totals {
            made: crate::pipeline::made_by_title_threads(),
            dropped: crate::draw::dropped_total(),
            translated: crate::shader_cache::counts().1,
            faults: page_faults(),
            remapped: PAGES_MAPPED.load(Relaxed),
            title_wait: TITLE_WAIT_US.load(Relaxed),
            pc_made: PC_MADE.load(Relaxed),
            guarded: GUARD_FAULTS.load(Relaxed),
            first_binds: FIRST_BINDS.load(Relaxed),
            tex_send: TEXTURE_SEND_US.load(Relaxed),
            heap_pass: HEAP_PASS_US.load(Relaxed),
        }
    }

    /// What came between `before` and these.
    fn since(self, before: Totals) -> Totals {
        Totals {
            made: self.made.saturating_sub(before.made),
            dropped: self.dropped.saturating_sub(before.dropped),
            translated: self.translated.saturating_sub(before.translated),
            faults: self.faults.wrapping_sub(before.faults),
            remapped: self.remapped.saturating_sub(before.remapped),
            title_wait: self.title_wait.saturating_sub(before.title_wait),
            pc_made: self.pc_made.saturating_sub(before.pc_made),
            guarded: self.guarded.saturating_sub(before.guarded),
            first_binds: self.first_binds.saturating_sub(before.first_binds),
            tex_send: self.tex_send.saturating_sub(before.tex_send),
            heap_pass: self.heap_pass.saturating_sub(before.heap_pass),
        }
    }
}

/// The process's page faults since it started (the system's 32-bit count).
pub(crate) fn page_faults() -> u32 {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    // SAFETY: our own process and a sized structure.
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } == 0 {
        return 0;
    }
    c.PageFaultCount
}

/// A present as the thread that counted it hands it over.
#[derive(Clone, Copy)]
struct Sample {
    frame: u64,
    at: Instant,
    interval_us: Option<u32>,
    of: Frame,
    totals: Totals,
}

/// A present counted at `now`, `interval_us` after the one before (none
/// before the first), and what the counting thread has of the frame itself.
pub(crate) fn frame(now: Instant, interval_us: Option<u32>, of: Frame) {
    let Some(path) = asked() else { return };
    static ROWS: OnceLock<Option<Sender<Sample>>> = OnceLock::new();
    let Some(rows) = ROWS.get_or_init(|| start(path)) else { return };
    let frame = crate::frame::current();
    // (Refused once the writer gave up, which it said.)
    let _ = rows.send(Sample { frame, at: now, interval_us, of, totals: Totals::now() });
    // Every few seconds a line of the log with a frame's number, written at
    // its present: what lays the file's clock over the log's
    // (`tools/release_gate.py` cuts a scripted turn into its phases by such
    // lines; the Cognac runtime's log has many, this one's few).
    const MARK_US: u64 = 5_000_000;
    static FIRST: OnceLock<Instant> = OnceLock::new();
    static MARKED: AtomicU64 = AtomicU64::new(0);
    let nth = now.saturating_duration_since(*FIRST.get_or_init(|| now)).as_micros() as u64 / MARK_US + 1;
    if MARKED.swap(nth, Relaxed) != nth {
        tracing::info!(frame, "frame times: the log's clock at a present");
    }
}

/// The thread that writes `path`, and where it takes the presents from.
fn start(path: &'static Path) -> Option<Sender<Sample>> {
    let (to, rows) = std::sync::mpsc::channel();
    match std::thread::Builder::new().name("larp-frame-times".into()).spawn(move || writer(path, &rows)) {
        Ok(_) => Some(to),
        Err(error) => {
            tracing::warn!(%error, "frame times: no thread to write them, none are written");
            None
        }
    }
}

/// Writes the file: takes what came once a second (so the present's thread
/// never has a waiter to wake) and writes it out in one go. It never ends
/// while the file can be written; the process ends it, with the last
/// second's lines.
fn writer(path: &Path, rows: &Receiver<Sample>) {
    let file = match File::create(path) {
        Ok(file) => file,
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "frame times: the file cannot be made, none are written");
            return;
        }
    };
    tracing::info!(path = %path.display(), "frame times: one line per present (LARP_FRAME_TIMES)");
    if let Err(error) = follow(BufWriter::with_capacity(1 << 16, file), rows) {
        tracing::warn!(path = %path.display(), %error, "frame times: the file cannot be written, it ends here");
    }
}

/// [`writer`]'s loop: ends only when `out` cannot be written.
fn follow(out: impl Write, rows: &Receiver<Sample>) -> std::io::Result<()> {
    let mut log = Log::new(out);
    log.header()?;
    loop {
        for sample in rows.try_iter() {
            log.sample(&sample)?;
        }
        log.out.flush()?;
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// What makes the lines, one after another.
struct Log<W: Write> {
    out: W,
    /// When the first present was counted, and the totals at the present before.
    before: Option<(Instant, Totals)>,
}

impl<W: Write> Log<W> {
    fn new(out: W) -> Self {
        Log { out, before: None }
    }

    fn header(&mut self) -> std::io::Result<()> {
        writeln!(self.out, "{}", header())
    }

    fn sample(&mut self, s: &Sample) -> std::io::Result<()> {
        // The first present's line counts nothing of what came before it:
        // the run's start is no frame's.
        let (first, line) = match self.before {
            None => (s.at, Line { frame: s.frame, interval_us: s.interval_us, ..Line::default() }),
            Some((first, before)) => {
                let t_us = s.at.saturating_duration_since(first).as_micros() as u64;
                let interval_us = s.interval_us;
                (first, Line { frame: s.frame, t_us, interval_us, of: s.of, since: s.totals.since(before) })
            }
        };
        self.before = Some((first, s.totals));
        writeln!(self.out, "{line}")
    }
}

/// One line of the file.
#[derive(Default)]
struct Line {
    frame: u64,
    t_us: u64,
    interval_us: Option<u32>,
    of: Frame,
    /// The frame's share of each total.
    since: Totals,
}

/// The file's columns, each with where its figure comes from (`None`: an
/// empty field). One table for the first line and the others, so a name and
/// its figure cannot part. The names and their order are the Cognac
/// runtime's, which adds new ones at the end.
type Column = (&'static str, fn(&Line) -> Option<u64>);
const COLUMNS: [Column; 22] = [
    ("frame", |l| Some(l.frame)),
    ("t_us", |l| Some(l.t_us)),
    ("interval_us", |l| l.interval_us.map(u64::from)),
    ("draws", |l| Some(l.of.drawn)),
    ("pipeline_wait_us", |l| Some(l.of.waited)),
    ("pipelines_in_play", |l| Some(l.since.made)),
    ("prep_us", |l| Some(l.of.prep.saturating_sub(l.since.tex_send))),
    ("gpu_wait_us", |l| Some(l.of.gpu)),
    ("dropped", |l| Some(l.since.dropped)),
    ("translated", |l| Some(l.since.translated)),
    ("present_us", |l| Some(l.of.present)),
    ("faults", |l| Some(u64::from(l.since.faults))),
    ("remapped", |l| Some(l.since.remapped)),
    ("title_wait_us", |l| Some(l.since.title_wait)),
    ("pc_made_kb", |l| Some(l.since.pc_made >> 10)),
    ("guard_faults", |l| Some(l.since.guarded)),
    ("layer_big_kb", |_| None),
    ("title_commit_kb", |_| None),
    ("title_heap_kb", |_| None),
    ("first_binds", |l| Some(l.since.first_binds)),
    ("tex_send_us", |l| Some(l.since.tex_send)),
    ("heap_pass_us", |l| Some(l.since.heap_pass)),
];

/// The file's first line.
fn header() -> String {
    COLUMNS.map(|(name, _)| name).join(",")
}

impl std::fmt::Display for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, (_, figure)) in COLUMNS.iter().enumerate() {
            if i != 0 {
                f.write_str(",")?;
            }
            if let Some(n) = figure(self) {
                write!(f, "{n}")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Cognac runtime's first line, its `HEADER` as of 3c9ce2e.
    const COGNAC: &str = "frame,t_us,interval_us,draws,pipeline_wait_us,pipelines_in_play,prep_us,gpu_wait_us,dropped,\
                          translated,present_us,faults,remapped,title_wait_us,pc_made_kb,guard_faults,layer_big_kb,\
                          title_commit_kb,title_heap_kb,first_binds,tex_send_us,heap_pass_us";

    fn totals() -> Totals {
        Totals {
            made: 1,
            dropped: 3,
            translated: 2,
            faults: 1_204,
            remapped: 48,
            title_wait: 27_000,
            pc_made: 128 << 20,
            guarded: 37,
            first_binds: 14,
            tex_send: 6_400,
            heap_pass: 310,
        }
    }

    fn of() -> Frame {
        Frame { drawn: 6_012, waited: 390_000, prep: 15_900, gpu: 12_000, present: 850 }
    }

    #[test]
    fn the_columns_are_the_cognac_runtimes() {
        assert_eq!(header(), COGNAC);
    }

    /// Each figure under its own name: the fields are told apart by value.
    #[test]
    fn a_line_has_each_figure_in_its_column_and_the_absent_ones_empty() {
        let line = Line { frame: 8, t_us: 41_250, interval_us: Some(41_251), of: of(), since: totals() };
        let text = line.to_string();
        let found: Vec<(&str, &str)> = COGNAC.split(',').zip(text.split(',')).collect();
        assert_eq!(
            found,
            [
                ("frame", "8"),
                ("t_us", "41250"),
                ("interval_us", "41251"),
                ("draws", "6012"),
                ("pipeline_wait_us", "390000"),
                ("pipelines_in_play", "1"),
                // 15,900 us of preparing with 6,400 of texture send in it.
                ("prep_us", "9500"),
                ("gpu_wait_us", "12000"),
                ("dropped", "3"),
                ("translated", "2"),
                ("present_us", "850"),
                ("faults", "1204"),
                ("remapped", "48"),
                ("title_wait_us", "27000"),
                ("pc_made_kb", "131072"),
                ("guard_faults", "37"),
                ("layer_big_kb", ""),
                ("title_commit_kb", ""),
                ("title_heap_kb", ""),
                ("first_binds", "14"),
                ("tex_send_us", "6400"),
                ("heap_pass_us", "310"),
            ]
        );
        assert_eq!(text.split(',').count(), 22);
    }

    #[test]
    fn a_frame_is_the_change_of_the_totals_and_never_negative() {
        let before = Totals { made: 4, dropped: 10, faults: 1_000, pc_made: 1 << 20, tex_send: 500, ..totals() };
        let after = Totals { made: 6, dropped: 10, faults: 1_250, pc_made: 129 << 20, tex_send: 700, ..totals() };
        let d = after.since(before);
        assert_eq!((d.made, d.dropped, d.faults, d.pc_made, d.tex_send), (2, 0, 250, 128 << 20, 200));
        assert_eq!((d.translated, d.remapped, d.title_wait, d.guarded, d.first_binds), (0, 0, 0, 0, 0));
        // A total read lower than before (never expected) gives 0, not a wrap.
        assert_eq!(before.since(after).made, 0);
        // The page fault count is the system's 32 bits: past its wrap the
        // change is still the faults between.
        let wrapped = Totals { faults: 5, ..totals() }.since(Totals { faults: u32::MAX - 2, ..totals() });
        assert_eq!(wrapped.faults, 8);
        // More texture send than preparing (a submission counted half) is no
        // wrap either.
        let line = Line { of: Frame { prep: 100, ..of() }, since: totals(), ..Line::default() };
        assert_eq!(line.to_string().split(',').nth(6), Some("0"));
    }

    #[test]
    fn the_file_starts_at_the_first_present_with_an_empty_interval_and_no_figures() {
        let start = Instant::now();
        let mut log = Log::new(Vec::new());
        log.header().unwrap();
        let first = Sample { frame: 7, at: start, interval_us: None, of: of(), totals: totals() };
        log.sample(&first).unwrap();
        let later = Totals { dropped: 5, faults: 1_300, title_wait: 30_000, tex_send: 7_000, heap_pass: 104_310, ..totals() };
        let at = start + Duration::from_micros(41_250);
        log.sample(&Sample { frame: 8, at, interval_us: Some(41_250), of: of(), totals: later }).unwrap();
        // A window made again counts from nothing: no interval, the clock goes on.
        let at = start + Duration::from_micros(90_000);
        log.sample(&Sample { frame: 9, at, interval_us: None, of: Frame::default(), totals: later }).unwrap();
        let text = String::from_utf8(log.out).unwrap();
        assert_eq!(
            text.lines().collect::<Vec<_>>(),
            [
                COGNAC,
                "7,0,,0,0,0,0,0,0,0,0,0,0,0,0,0,,,,0,0,0",
                "8,41250,41250,6012,390000,0,15300,12000,2,0,850,96,0,3000,0,0,,,,0,600,104000",
                "9,90000,,0,0,0,0,0,0,0,0,0,0,0,0,0,,,,0,0,0",
            ]
        );
    }

    /// A pipeline is first bound once, whichever lists bind it and however
    /// many at a time.
    #[test]
    fn a_pipelines_first_binding_is_told_once() {
        let seen: Bound<1024> = Bound::new();
        // Objects as an allocator lays them, 600 of them, by four threads.
        let pipelines = || (0..600usize).map(|i| 0x1_a2b0_0000 + i * 0x140);
        let firsts: usize = std::thread::scope(|s| {
            let threads: Vec<_> =
                (0..4).map(|_| s.spawn(|| pipelines().filter(|&p| seen.first(p)).count())).collect();
            threads.into_iter().map(|t| t.join().unwrap()).sum()
        });
        assert_eq!(firsts, 600);
        assert_eq!(pipelines().filter(|&p| seen.first(p)).count(), 0);
        // A full table tells no first one: the count stops, nothing hangs.
        let full: Bound<8> = Bound::new();
        assert_eq!(pipelines().filter(|&p| full.first(p)).count(), 8);
    }

    /// Off by default: nothing is timed for the file without the switch, nor
    /// for the F9 panel while it is hidden (tests run with neither).
    #[test]
    fn nothing_is_timed_without_the_switch() {
        if std::env::var_os("LARP_FRAME_TIMES").is_none() && !crate::overlay::perf::shown() {
            assert!(!on() && title_sleeps().is_none());
        }
    }

    #[test]
    fn the_system_counts_our_page_faults() {
        let before = page_faults();
        assert_ne!(before, 0);
        // 16 MiB touched for the first time, 4 KiB apart: at least as many faults.
        let pages: Vec<u8> = vec![1; 16 << 20];
        assert!(std::hint::black_box(&pages).iter().step_by(4096).all(|b| *b == 1));
        assert!(page_faults().wrapping_sub(before) >= 1);
    }
}
