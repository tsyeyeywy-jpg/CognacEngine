//! What a long session changes: a line a minute with the figures that tell
//! a frame rate that fell for good from one that follows the scene.
//!
//! Reports of a run that is fine for 15 to 90 minutes and then stays at 2
//! to 10 fps until the title is started again show one signature in
//! `play.log`: the frame line's "ms on the GPU" (the wait for the card)
//! steps from a few ms to 50 to 500 and stays there, also in the pause
//! menu, with the card's own memory in use just under its budget. The
//! frame line does not say which of the layer's pools grew up to that
//! budget: the account of them (`crate::hostmem`) is a debug line. This
//! module says it at the default level, once a minute, as changes:
//!
//! - **the minute's line**: the world's frame rate and wait for the card
//!   over the minute beside the run's best minute, and every figure of
//!   the account with its change since the last line;
//! - **a warning** when a minute's wait for the card is several times the
//!   best minute's ([`COLLAPSE_TIMES`]), with what changed since the last
//!   minute that was still near the best: the step that came with the fall;
//! - **a scene break's summary**: a break is a stretch with next to no
//!   draws (a load, a full-screen menu, a cut to black: [`BREAK_DRAWS`])
//!   between two stretches of the world. Once the world has run again for
//!   [`SETTLE`] samples the line says the frame rate and the wait before
//!   and after, and what every figure changed by across the break. A
//!   cutscene drawn by the world's own passes with no cut to black is not
//!   a break by this test; the minute's lines cover it.
//!
//! The figures are read only when a line needs them ([`Watch::feed`]'s
//! `figures`), so a second with no line costs a few float operations.
//! `COGNAC_SESSION_WATCH=0` (or `off`, `false`, `no`) writes none.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Draws a frame from which a sample counts as the world.
const WORLD_DRAWS: f64 = 1000.0;
/// Draws a frame under which a sample counts as a scene break.
const BREAK_DRAWS: f64 = 500.0;
/// Samples under [`BREAK_DRAWS`] in a row that make a break.
const BREAK_SAMPLES: u32 = 3;
/// World samples in a row after a break before its summary is written.
const SETTLE: u32 = 20;
/// World samples kept for the "before" of a break.
const BEFORE: usize = 30;
/// Seconds between two of the minute's lines.
const EVERY: f64 = 60.0;
/// World samples a minute needs to be compared with the best.
const MINUTE_LEAST: u32 = 20;
/// A minute's wait for the card that is this many times the best
/// minute's, and at least [`COLLAPSE_LEAST_MS`], is said as a warning.
const COLLAPSE_TIMES: f64 = 4.0;
const COLLAPSE_LEAST_MS: f64 = 20.0;
/// A minute within this many times the best minute's wait (or under
/// [`COLLAPSE_LEAST_MS`]) is "still near the best".
const NEAR_TIMES: f64 = 2.0;
/// Changes under this many MB are left out of a list of changes.
const SAID_FROM_MB: i64 = 8;

/// One figure of the account.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Figure {
    pub(crate) name: &'static str,
    pub(crate) value: i64,
    /// Bytes, said in MB; otherwise a count.
    pub(crate) bytes: bool,
}

impl Figure {
    pub(crate) fn bytes(name: &'static str, value: u64) -> Self {
        Self {
            name,
            value: value as i64,
            bytes: true,
        }
    }
    pub(crate) fn count(name: &'static str, value: u64) -> Self {
        Self {
            name,
            value: value as i64,
            bytes: false,
        }
    }
    fn said(&self) -> i64 {
        if self.bytes {
            self.value >> 20
        } else {
            self.value
        }
    }
}

/// One second of the frame line.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sample {
    /// Seconds the sample covers.
    pub(crate) secs: f64,
    pub(crate) fps: f64,
    /// Of a frame, ms waiting for the card.
    pub(crate) gpu_ms: f64,
    pub(crate) draws: f64,
}

/// A line to write.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Line {
    Info(String),
    Warn(String),
}

#[derive(Debug, Clone, Copy, Default)]
struct Mean {
    fps: f64,
    gpu_ms: f64,
    n: u32,
}

impl Mean {
    fn add(&mut self, s: &Sample) {
        self.fps += s.fps;
        self.gpu_ms += s.gpu_ms;
        self.n += 1;
    }
    fn fps(&self) -> f64 {
        if self.n == 0 {
            0.0
        } else {
            self.fps / f64::from(self.n)
        }
    }
    fn gpu_ms(&self) -> f64 {
        if self.n == 0 {
            0.0
        } else {
            self.gpu_ms / f64::from(self.n)
        }
    }
}

struct Break {
    /// The world's mean before it, and the figures as it began.
    before: Mean,
    figures: Vec<Figure>,
    /// Seconds under [`BREAK_DRAWS`].
    secs: f64,
    /// World samples since it ended, and their mean.
    after: Mean,
}

/// The session's state (module comment). Fed once a second.
#[derive(Default)]
pub(crate) struct Watch {
    /// Seconds since the start, and at the last minute's line.
    now: f64,
    written: f64,
    minutes: u32,
    /// The world's samples of the minute being gathered.
    minute: Mean,
    /// The best minute so far (the lowest wait for the card).
    best: Option<Mean>,
    /// The figures at the last minute's line, and at the last minute that
    /// was near the best, with its number.
    last: Option<Vec<Figure>>,
    near: Option<(u32, Vec<Figure>)>,
    /// Whether the last compared minute was a collapsed one (the warning is
    /// written when one begins, not every minute of it).
    collapsed: bool,
    /// The last world samples, newest last.
    recent: Vec<Sample>,
    /// Samples under [`BREAK_DRAWS`] in a row, their seconds, and the
    /// figures read at the first of them.
    low: u32,
    low_secs: f64,
    low_figures: Option<Vec<Figure>>,
    /// Whether the world was seen at all (the start's menu is no break).
    world_seen: bool,
    open: Option<Break>,
    breaks: u32,
}

/// The changes from `from` to `to` worth saying, largest first: `name
/// +change (now value)`. Figures are matched by name.
fn changes(from: &[Figure], to: &[Figure]) -> String {
    let mut list: Vec<(i64, String)> = to
        .iter()
        .filter_map(|t| {
            let f = from.iter().find(|f| f.name == t.name)?;
            let d = t.said() - f.said();
            let least = if t.bytes { SAID_FROM_MB } else { 1 };
            (d.abs() >= least).then(|| (d, format!("{} {:+} (now {})", t.name, d, t.said())))
        })
        .collect();
    list.sort_by_key(|(d, _)| std::cmp::Reverse(d.abs()));
    if list.is_empty() {
        "nothing by 8 MB or more".to_owned()
    } else {
        list.into_iter()
            .map(|(_, s)| s)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Every figure with its change since `from` (where there is one).
fn all(from: Option<&[Figure]>, to: &[Figure]) -> String {
    to.iter()
        .filter(|t| t.value != 0)
        .map(|t| {
            let d = from
                .and_then(|f| f.iter().find(|f| f.name == t.name))
                .map(|f| t.said() - f.said());
            match d {
                Some(d) if d != 0 => format!("{} {} ({:+})", t.name, t.said(), d),
                _ => format!("{} {}", t.name, t.said()),
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

impl Watch {
    /// Takes a second's sample; `figures` reads the account and is called
    /// only when a line or a break's start needs it.
    pub(crate) fn feed(
        &mut self,
        s: Sample,
        figures: &mut dyn FnMut() -> Vec<Figure>,
    ) -> Vec<Line> {
        let mut lines = Vec::new();
        self.now += s.secs;
        if s.draws >= WORLD_DRAWS {
            self.world(s, figures, &mut lines);
        } else if s.draws < BREAK_DRAWS && self.world_seen {
            if self.low == 0 {
                self.low_figures = Some(figures());
                self.low_secs = 0.0;
            }
            self.low += 1;
            self.low_secs += s.secs;
            if let Some(open) = self.open.as_mut() {
                // The world did not settle after the break before: the two are one.
                open.secs += s.secs;
                open.after = Mean::default();
            }
        }
        if self.now - self.written >= EVERY {
            self.minute_line(figures, &mut lines);
        }
        lines
    }

    fn world(
        &mut self,
        s: Sample,
        figures: &mut dyn FnMut() -> Vec<Figure>,
        lines: &mut Vec<Line>,
    ) {
        self.world_seen = true;
        if self.low >= BREAK_SAMPLES && self.open.is_none() {
            let mut before = Mean::default();
            self.recent.iter().for_each(|r| before.add(r));
            self.open = Some(Break {
                before,
                figures: self.low_figures.take().unwrap_or_default(),
                secs: self.low_secs,
                after: Mean::default(),
            });
        }
        self.low = 0;
        self.minute.add(&s);
        if let Some(open) = self.open.as_mut() {
            open.after.add(&s);
        }
        if let Some(b) = self.open.take_if(|o| o.after.n >= SETTLE) {
            self.breaks += 1;
            let now = figures();
            lines.push(Line::Info(format!(
                "session watch: scene break {} ({:.0} s with under {BREAK_DRAWS:.0} draws a frame: a load, a menu or a cut to \
                 black) and {SETTLE} s of the world since: before it {:.1} fps with {:.1} ms a frame waiting for the GPU, \
                 after it {:.1} fps with {:.1} ms; changed across it, MB: {}",
                self.breaks,
                b.secs,
                b.before.fps(),
                b.before.gpu_ms(),
                b.after.fps(),
                b.after.gpu_ms(),
                changes(&b.figures, &now),
            )));
            self.recent.clear();
        }
        if self.recent.len() == BEFORE {
            self.recent.remove(0);
        }
        self.recent.push(s);
    }

    fn minute_line(&mut self, figures: &mut dyn FnMut() -> Vec<Figure>, lines: &mut Vec<Line>) {
        self.written = self.now;
        self.minutes += 1;
        let now = figures();
        let m = std::mem::take(&mut self.minute);
        let world = if m.n == 0 {
            "no second of it in the world".to_owned()
        } else {
            format!(
                "in the world {:.1} fps with {:.1} ms a frame waiting for the GPU",
                m.fps(),
                m.gpu_ms()
            )
        };
        let best = self.best.map_or_else(String::new, |b| {
            format!(
                " (the run's best minute: {:.1} fps with {:.1} ms)",
                b.fps(),
                b.gpu_ms()
            )
        });
        lines.push(Line::Info(format!(
            "session watch (COGNAC_SESSION_WATCH=0 for none): minute {}: {world}{best}; MB and counts now, with the change since \
             the last line: {}",
            self.minutes,
            all(self.last.as_deref(), &now),
        )));
        if m.n >= MINUTE_LEAST {
            let best = *self.best.get_or_insert(m);
            let near = m.gpu_ms() < COLLAPSE_LEAST_MS || m.gpu_ms() <= best.gpu_ms() * NEAR_TIMES;
            let collapsed =
                m.gpu_ms() >= COLLAPSE_LEAST_MS && m.gpu_ms() >= best.gpu_ms() * COLLAPSE_TIMES;
            if collapsed && !self.collapsed {
                let since = self.near.as_ref().map_or_else(
                    || "no earlier minute of this run was near the best".to_owned(),
                    |(minute, then)| {
                        format!(
                            "changed since minute {minute}, the last near the best, MB: {}",
                            changes(then, &now)
                        )
                    },
                );
                lines.push(Line::Warn(format!(
                    "session watch: frames wait for the GPU {:.1} ms in the world this minute, {:.0} times the run's best \
                     minute ({:.1} ms): {:.1} fps against {:.1}. When this stays, also in a menu, the system has likely moved \
                     memory of the layer's off the card (the card's own use at its budget); starting the title again undoes \
                     it. {since}",
                    m.gpu_ms(),
                    m.gpu_ms() / best.gpu_ms().max(0.1),
                    best.gpu_ms(),
                    m.fps(),
                    best.fps(),
                )));
            }
            if collapsed || near {
                self.collapsed = collapsed;
            }
            if near {
                self.near = Some((self.minutes, now.clone()));
            }
            if m.gpu_ms() < best.gpu_ms() {
                self.best = Some(m);
            }
        }
        self.last = Some(now);
    }
}

/// Whether a line that repeats may be written at `now`: the first time, and
/// then once `quiet` has passed since it last was. `last` is taken to `now`
/// when it may.
pub(crate) fn due(last: &mut Option<Instant>, now: Instant, quiet: Duration) -> bool {
    let due = last.is_none_or(|at| now.saturating_duration_since(at) >= quiet);
    if due {
        *last = Some(now);
    }
    due
}

fn flag_on(value: Option<&std::ffi::OsStr>) -> bool {
    value
        .and_then(|v| v.to_str())
        .map(str::trim)
        .is_none_or(|v| {
            v != "0"
                && !v.eq_ignore_ascii_case("off")
                && !v.eq_ignore_ascii_case("false")
                && !v.eq_ignore_ascii_case("no")
        })
}

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| flag_on(std::env::var_os("COGNAC_SESSION_WATCH").as_deref()))
}

/// How the front end reads the title's own memory (`larp_hle` `xmem`), for
/// the line; named once at the start ([`title_memory_from`]). This crate
/// does not see the front end, so the front end hands it over.
static TITLE_MEMORY: OnceLock<fn() -> TitleMemory> = OnceLock::new();

/// The title's own memory as the front end counts it, in bytes.
#[derive(Debug, Clone, Copy, Default)]
pub struct TitleMemory {
    /// Its heap's blocks not freed yet.
    pub heap: u64,
    /// The physical pages it holds (those of its alias pool too, which
    /// commit no memory of the process).
    pub physical: u64,
    /// What its reservations have committed; `None` where they are not
    /// recorded (only with `COGNAC_TITLE_MEMORY=title`).
    pub reserved: Option<u64>,
}

/// The front end names how the title's own memory is read, for the minute's
/// line beside the process's commit (the rest of that commit is the layer's,
/// the runtime's and the driver's). A second call is ignored.
pub fn title_memory_from(read: fn() -> TitleMemory) {
    let _ = TITLE_MEMORY.set(read);
}

/// The account's figures as they stand: the system's count, the layer's
/// pools on the card, its heaps' free space, what is on the card in no
/// pool of the layer's, and the process's and the system's commit.
fn figures() -> Vec<Figure> {
    use crate::hostmem::Place;
    let a = crate::hostmem::now();
    let card = a.total(Place::Card);
    let mut out = Vec::with_capacity(48);
    if let Some([own, shared]) =
        crate::host::host_if_initialized().and_then(|h| h.video_memory_groups())
    {
        out.push(Figure::bytes("the card's own in use", own[1]));
        out.push(Figure::bytes("its budget", own[0]));
        out.push(Figure::bytes(
            "the PC's shared with the card in use",
            shared[1],
        ));
        out.push(Figure {
            name: "on the card in no pool",
            value: own[1] as i64 - card as i64,
            bytes: true,
        });
    }
    out.push(Figure::bytes("the layer's pools on the card", card));
    for (pool, bytes) in a.largest(Place::Card) {
        out.push(Figure::bytes(pool.name(), bytes));
    }
    out.push(Figure::bytes(
        "kept mip textures (of the streamed)",
        crate::mips::kept_bytes(),
    ));
    out.push(Figure::bytes(
        "free in the layer's heaps on the card",
        a.free[Place::Card as usize],
    ));
    out.push(Figure::bytes(
        "free in the streamed textures' heaps",
        a.streamed_free,
    ));
    out.push(Figure::bytes(
        "the layer's in the PC's memory",
        a.total(Place::Pc),
    ));
    let [.., heaps, released] = crate::heaps::counts();
    out.push(Figure::count("heaps of placed buffers held", heaps));
    out.push(Figure::count("heaps of placed buffers released", released));
    // Last, so the figures before keep their places: the process's commit
    // (its private bytes), then the system's, to tell the two apart.
    out.push(Figure::bytes("the process's commit", crate::host::private_bytes()));
    if let Some((used, _)) = crate::host::system_commit() {
        out.push(Figure::bytes("the system's commit", used));
    }
    // After the commits, so the figures before keep their places: the
    // pipelines kept, whose code the host driver holds on the card outside
    // every pool (beside "on the card in no pool"), and the pipelines whose
    // draws went without them in play (a host driver's stall).
    let [graphics, compute, capped] = crate::pipeline::kept_and_capped();
    out.push(Figure::count("graphics pipelines kept", graphics));
    out.push(Figure::count("compute pipelines kept", compute));
    out.push(Figure::count("pipelines whose draws went without them in play", capped));
    // After the pipelines, so the figures before keep their places: where
    // the memory of the line's totals goes. The PC's side of the layer's
    // account by pool, and its heaps' free space (the line said only the
    // total); the placed buffers' heaps by where they lie, their empty
    // spares, and the spares let go idle (`crate::heaps::trim_idle`); the
    // command allocators alive, whose memory grows with the lists recorded
    // on them and is the driver's (in no pool); what of the process is
    // resident; and the title's own memory, which with the layer's PC side
    // tells what of the process's commit is whose.
    for (pool, bytes) in a.largest(Place::Pc) {
        out.push(Figure::bytes(pool.pc_name(), bytes));
    }
    out.push(Figure::bytes(
        "free in the layer's heaps in the PC's memory",
        a.free[Place::Pc as usize],
    ));
    let [on_card, in_pc, empty, idle] = crate::heaps::spares();
    out.push(Figure::count("of the placed buffers' heaps, in the card's memory", on_card));
    out.push(Figure::count("of the placed buffers' heaps, in the PC's memory", in_pc));
    out.push(Figure::count("of the placed buffers' heaps, empty (spares)", empty));
    out.push(Figure::count("spare heaps let go idle", idle));
    out.push(Figure::count("command allocators alive", crate::allocators::alive()));
    out.push(Figure::bytes("the process's private and resident", crate::host::private_resident()));
    if let Some(read) = TITLE_MEMORY.get() {
        let title = read();
        out.push(Figure::bytes("the title's physical pages", title.physical));
        out.push(Figure::bytes("the title's heap blocks", title.heap));
        if let Some(reserved) = title.reserved {
            out.push(Figure::bytes("the title's reservations, committed", reserved));
        }
    }
    // Last, so the figures before keep their places: the host driver's own
    // shader cache files mapped into the process, and what of them is
    // resident (`crate::drivercache`, from its last look).
    if let Some((mapped, resident)) = crate::drivercache::figures() {
        out.push(Figure::bytes("the host driver's shader cache files mapped", mapped));
        out.push(Figure::bytes("of them resident", resident));
    }
    // Last, so the figures before keep their places: blocks of 256 KB or
    // more asked for since the start by where they came from
    // (`crate::memsrc`), whose change by the minute beside the commit's
    // tells whose memory the commit grew by.
    {
        use crate::memsrc::Source;
        let b = crate::memsrc::Totals::now();
        out.push(Figure::bytes("blocks asked of the layer's heap", b.of(Source::Layer)));
        out.push(Figure::bytes("of them freed", b.layer_freed));
        out.push(Figure::bytes("the title's VirtualAlloc commits", b.of(Source::TitleVirtual)));
        out.push(Figure::bytes("the title's XMemVirtualAlloc commits", b.of(Source::TitleXmem)));
        out.push(Figure::bytes("the title's CRT heap blocks asked", b.of(Source::TitleHeap)));
    }
    out
}

/// Once a second, from the frame line: the second's frame rate, wait for
/// the card of a frame and draws a frame.
pub(crate) fn second(secs: f64, fps: f64, gpu_ms: f64, draws: f64) {
    if !enabled() {
        return;
    }
    static WATCH: Mutex<Option<Watch>> = Mutex::new(None);
    let lines = {
        let mut w = WATCH
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        w.get_or_insert_with(Watch::default).feed(
            Sample {
                secs,
                fps,
                gpu_ms,
                draws,
            },
            &mut figures,
        )
    };
    for line in lines {
        match line {
            Line::Info(l) => tracing::info!("{l}"),
            Line::Warn(l) => tracing::warn!("{l}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(fps: f64, gpu_ms: f64, draws: f64) -> Sample {
        Sample {
            secs: 1.0,
            fps,
            gpu_ms,
            draws,
        }
    }

    /// Feeds `n` samples with figures from `mb` (the card's use and one pool, in MB).
    fn run(w: &mut Watch, n: u32, sample: Sample, mb: (u64, u64), reads: &mut u32) -> Vec<Line> {
        let mut lines = Vec::new();
        for _ in 0..n {
            lines.extend(w.feed(sample, &mut || {
                *reads += 1;
                vec![
                    Figure::bytes("the card's own in use", mb.0 << 20),
                    Figure::bytes("streamed textures", mb.1 << 20),
                    Figure::count("heaps of placed buffers held", 3),
                ]
            }));
        }
        lines
    }

    #[test]
    fn the_switch_is_on_unless_turned_off() {
        use std::ffi::OsStr;
        assert!(flag_on(None));
        assert!(flag_on(Some(OsStr::new("1"))));
        for off in ["0", "off", "FALSE", " no "] {
            assert!(!flag_on(Some(OsStr::new(off))));
        }
    }

    #[test]
    fn a_line_that_repeats_waits_out_its_quiet_time() {
        let (start, quiet, mut last) = (Instant::now(), Duration::from_secs(60), None);
        let written: Vec<u64> =
            (0..200).filter(|&s| due(&mut last, start + Duration::from_secs(s), quiet)).collect();
        assert_eq!(written, [0, 60, 120, 180]);
        // One asked for now and then: the quiet time runs from the last written.
        let mut last = None;
        let at = |s| start + Duration::from_secs(s);
        assert!(due(&mut last, at(10), quiet));
        assert!(!due(&mut last, at(69), quiet));
        assert!(due(&mut last, at(500), quiet));
        assert!(!due(&mut last, at(559), quiet));
        // A moment before the last (two threads' clocks read in turn).
        assert!(!due(&mut last, at(499), quiet));
    }

    #[test]
    fn a_minute_writes_one_line_and_reads_the_figures_once() {
        let (mut w, mut reads) = (Watch::default(), 0);
        let lines = run(&mut w, 59, s(60.0, 2.0, 5000.0), (6000, 3000), &mut reads);
        assert!(lines.is_empty());
        assert_eq!(reads, 0, "a second with no line reads nothing");
        let lines = run(&mut w, 1, s(60.0, 2.0, 5000.0), (6000, 3000), &mut reads);
        assert_eq!(reads, 1);
        let [Line::Info(l)] = &lines[..] else {
            panic!("{lines:?}")
        };
        assert!(
            l.contains("minute 1: in the world 60.0 fps with 2.0 ms"),
            "{l}"
        );
        assert!(
            l.contains("the card's own in use 6000, streamed textures 3000"),
            "{l}"
        );
        // The next minute says the change.
        let lines = run(&mut w, 60, s(58.0, 2.5, 5000.0), (6400, 3350), &mut reads);
        let [Line::Info(l)] = &lines[..] else {
            panic!("{lines:?}")
        };
        assert!(
            l.contains("the card's own in use 6400 (+400), streamed textures 3350 (+350)"),
            "{l}"
        );
        assert!(
            l.contains("the run's best minute: 60.0 fps with 2.0 ms"),
            "{l}"
        );
        assert!(l.contains("heaps of placed buffers held 3"), "{l}");
    }

    #[test]
    fn a_wait_that_steps_up_is_warned_once_with_what_changed_since_the_last_good_minute() {
        let (mut w, mut reads) = (Watch::default(), 0);
        assert_eq!(
            run(&mut w, 60, s(30.0, 2.0, 6000.0), (6000, 3000), &mut reads).len(),
            1
        );
        assert_eq!(
            run(&mut w, 60, s(29.0, 3.0, 6000.0), (6500, 3400), &mut reads).len(),
            1
        );
        // The fall (issue #3789's figures: 0.8-5 ms to 90-128 ms).
        let lines = run(&mut w, 60, s(5.0, 110.0, 8000.0), (6850, 3720), &mut reads);
        let [Line::Info(_), Line::Warn(l)] = &lines[..] else {
            panic!("{lines:?}")
        };
        assert!(
            l.contains(
                "110.0 ms in the world this minute, 55 times the run's best minute (2.0 ms)"
            ),
            "{l}"
        );
        assert!(
            l.contains("changed since minute 2, the last near the best"),
            "{l}"
        );
        assert!(
            l.contains("the card's own in use +350 (now 6850), streamed textures +320 (now 3720)"),
            "{l}"
        );
        // It stays: no second warning.
        let lines = run(&mut w, 120, s(5.0, 115.0, 8000.0), (6850, 3720), &mut reads);
        assert!(
            lines.iter().all(|l| matches!(l, Line::Info(_))),
            "{lines:?}"
        );
        // It recovers and falls again: warned again.
        run(&mut w, 60, s(30.0, 2.5, 6000.0), (6000, 3000), &mut reads);
        let lines = run(&mut w, 60, s(5.0, 100.0, 8000.0), (6900, 3800), &mut reads);
        assert!(
            lines.iter().any(|l| matches!(l, Line::Warn(_))),
            "{lines:?}"
        );
    }

    #[test]
    fn a_heavy_scene_that_only_doubles_the_wait_is_not_warned() {
        let (mut w, mut reads) = (Watch::default(), 0);
        run(&mut w, 60, s(40.0, 4.0, 4000.0), (6000, 3000), &mut reads);
        let lines = run(&mut w, 60, s(30.0, 14.0, 11000.0), (6000, 3000), &mut reads);
        assert!(
            lines.iter().all(|l| matches!(l, Line::Info(_))),
            "{lines:?}"
        );
        // Under the least wait nothing is a collapse, whatever the ratio.
        let (mut w, mut reads) = (Watch::default(), 0);
        run(&mut w, 60, s(60.0, 0.1, 4000.0), (6000, 3000), &mut reads);
        let lines = run(&mut w, 60, s(40.0, 9.0, 9000.0), (6000, 3000), &mut reads);
        assert!(
            lines.iter().all(|l| matches!(l, Line::Info(_))),
            "{lines:?}"
        );
    }

    #[test]
    fn a_scene_break_is_summed_up_once_the_world_has_settled() {
        let (mut w, mut reads) = (Watch::default(), 0);
        assert!(run(&mut w, 30, s(30.0, 2.0, 6000.0), (6000, 3000), &mut reads).is_empty());
        // A break of 8 s: its figures are read once, as it begins.
        assert!(run(&mut w, 8, s(30.0, 0.0, 90.0), (6000, 3000), &mut reads).is_empty());
        assert_eq!(reads, 1);
        assert!(run(&mut w, 19, s(12.0, 60.0, 7000.0), (6700, 3600), &mut reads).is_empty());
        let lines = run(&mut w, 1, s(12.0, 60.0, 7000.0), (6700, 3600), &mut reads);
        let [Line::Info(l)] = &lines[..] else {
            panic!("{lines:?}")
        };
        assert!(
            l.contains("scene break 1 (8 s with under 500 draws a frame"),
            "{l}"
        );
        assert!(l.contains("before it 30.0 fps with 2.0 ms a frame waiting for the GPU, after it 12.0 fps with 60.0 ms"), "{l}");
        assert!(
            l.contains("the card's own in use +700 (now 6700), streamed textures +600 (now 3600)"),
            "{l}"
        );
    }

    #[test]
    fn the_start_and_a_short_dip_are_no_break() {
        let (mut w, mut reads) = (Watch::default(), 0);
        // The start's menu, before any world.
        run(&mut w, 40, s(60.0, 0.0, 13.0), (2000, 0), &mut reads);
        // Two low seconds in the world.
        run(&mut w, 10, s(30.0, 2.0, 6000.0), (6000, 3000), &mut reads);
        run(&mut w, 2, s(30.0, 0.0, 90.0), (6000, 3000), &mut reads);
        let lines = run(&mut w, 40, s(30.0, 2.0, 6000.0), (6000, 3000), &mut reads);
        assert!(
            lines
                .iter()
                .all(|l| matches!(l, Line::Info(t) if !t.contains("scene break"))),
            "{lines:?}"
        );
    }

    #[test]
    fn a_break_resumed_before_the_world_settled_is_one_break() {
        let (mut w, mut reads) = (Watch::default(), 0);
        // 54 s in all: no minute's line among them.
        run(&mut w, 20, s(30.0, 2.0, 6000.0), (6000, 3000), &mut reads);
        run(&mut w, 5, s(30.0, 0.0, 90.0), (6000, 3000), &mut reads);
        assert!(run(&mut w, 5, s(30.0, 2.0, 6000.0), (6100, 3100), &mut reads).is_empty());
        run(&mut w, 4, s(30.0, 0.0, 90.0), (6100, 3100), &mut reads);
        let lines = run(&mut w, 20, s(30.0, 2.0, 6000.0), (6300, 3200), &mut reads);
        let [Line::Info(l)] = &lines[..] else {
            panic!("{lines:?}")
        };
        assert!(l.contains("scene break 1 (9 s"), "{l}");
        assert!(l.contains("the card's own in use +300 (now 6300)"), "{l}");
    }

    #[test]
    fn changes_leave_out_what_moved_under_8_mb_and_say_counts_from_one() {
        let from = [
            Figure::bytes("a", 100 << 20),
            Figure::bytes("b", 100 << 20),
            Figure::count("heaps", 3),
        ];
        let to = [
            Figure::bytes("a", 107 << 20),
            Figure::bytes("b", 40 << 20),
            Figure::count("heaps", 5),
        ];
        assert_eq!(changes(&from, &to), "b -60 (now 40), heaps +2 (now 5)");
        assert_eq!(changes(&from, &from), "nothing by 8 MB or more");
    }
}
