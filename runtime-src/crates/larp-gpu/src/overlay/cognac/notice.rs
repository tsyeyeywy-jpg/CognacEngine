//! What is short and what holds frames up, for the F9 panel's rows, the
//! settings menu's row and (memory) the log. A notice informs: none changes
//! a setting or what the layer does.
//!
//! - **Memory** ([`second`]) is looked at once a second, the panel shown or
//!   not: what runs out does so over minutes, with no panel open. The card's
//!   by the system's budget and count, which the layer asks for every frame
//!   anyway (`crate::cardmem`); the PC's by one `GlobalMemoryStatusEx`, a
//!   microsecond or two. It is said what is free and what is left to commit,
//!   and never that the disk was read: no figure here tells that.
//! - **Pipelines** ([`frame`]) are counted while the panel is shown: the
//!   frames a wait for a pipeline held up, apart from the pipelines that are
//!   made in the background with nothing waiting for them.
//!
//! A figure at its threshold comes and goes by the second. [`Lasting`] makes
//! a notice of what was there for most of its last seconds and drops it once
//! it was in none of them; the log has it at most every [`QUIET`].

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::sessionwatch::due;

/// The time between two lines of one notice in the log.
const QUIET: Duration = Duration::from_secs(300);

/// The card's memory is short within this much of the system's budget: the
/// margin the layer itself keeps (`crate::cardmem::Figures::target`).
fn card_margin(budget: u64) -> u64 {
    (budget / 16).max(256 << 20)
}

/// The PC is short with less memory available than this, or less left to
/// commit: where the layer's own pools stop keeping what they could make
/// again (`crate::mips`, `LOW_PHYSICAL` and `LOW_COMMIT`).
const PC_LEAST: u64 = 2 << 30;

/// A condition looked at once a second: a notice from where it was there in
/// `least` of the last `of` seconds (64 at most), until it was in none.
struct Lasting {
    least: u32,
    of: u32,
    /// Its seconds, the latest in the lowest bit.
    seconds: u64,
    since: Option<Instant>,
    logged: Option<Instant>,
}

impl Lasting {
    const fn new(least: u32, of: u32) -> Lasting {
        Lasting { least, of, seconds: 0, since: None, logged: None }
    }

    /// Takes a second; whether its line is due in the log.
    fn feed(&mut self, there: bool, now: Instant) -> bool {
        let seen = self.seconds << 1 | u64::from(there);
        self.seconds = if self.of < 64 { seen & ((1 << self.of) - 1) } else { seen };
        if self.seconds == 0 {
            self.since = None;
        } else if self.since.is_none() && self.seconds.count_ones() >= self.least {
            // From the first of the seconds that made it one.
            let first = 63 - self.seconds.leading_zeros();
            self.since = Some(now.checked_sub(Duration::from_secs(first.into())).unwrap_or(now));
        }
        self.since.is_some() && there && due(&mut self.logged, now, QUIET)
    }
}

/// The memory at the last second's look, in bytes, and since when it has
/// been short.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Memory {
    /// The card's in use and the system's budget for it.
    pub(super) card: Option<[u64; 2]>,
    /// The PC's available, and what is left to commit (with the page file).
    pub(super) pc: Option<[u64; 2]>,
    pub(super) card_short: Option<Instant>,
    pub(super) pc_short: Option<Instant>,
}

fn card_short([used, budget]: [u64; 2]) -> bool {
    used > budget.saturating_sub(card_margin(budget))
}

fn pc_short([available, commit]: [u64; 2]) -> bool {
    available < PC_LEAST || commit < PC_LEAST
}

struct State {
    memory: Memory,
    card: Lasting,
    pc: Lasting,
}

static STATE: Mutex<State> = Mutex::new(State::new());

impl State {
    const fn new() -> State {
        State {
            memory: Memory { card: None, pc: None, card_short: None, pc_short: None },
            card: Lasting::new(10, 15),
            pc: Lasting::new(10, 15),
        }
    }

    /// Takes a second's figures; the lines due in the log.
    fn feed(&mut self, card: Option<[u64; 2]>, pc: Option<[u64; 2]>, now: Instant) -> [Option<String>; 2] {
        let log_card = self.card.feed(card.is_some_and(card_short), now);
        let log_pc = self.pc.feed(pc.is_some_and(pc_short), now);
        // A second in which the layer was just asking the system has no
        // figures of the card's (`crate::cardmem::last_figures`): a notice
        // that stands keeps those before.
        let last = self.memory.card.filter(|_| self.card.since.is_some());
        self.memory = Memory { card: card.or(last), pc, card_short: self.card.since, pc_short: self.pc.since };
        [card.filter(|_| log_card).map(card_line), pc.filter(|_| log_pc).map(pc_line)]
    }
}

fn card_line([used, budget]: [u64; 2]) -> String {
    format!(
        "memory: the card's is nearly all in use: {} of the {} MB the system allows, {} MB left, for 10 s or more. Past that \
         budget the system moves the excess to the PC's memory and frames take longer (the F10 menu's texture detail and the \
         output's and the render's size take the most of it). Said every 5 minutes at most while it lasts; no setting is changed",
        used >> 20,
        budget >> 20,
        budget.saturating_sub(used) >> 20,
    )
}

fn pc_line([available, commit]: [u64; 2]) -> String {
    format!(
        "memory: the PC's is running out: {} MB of memory available, {} MB left to commit with the page file, for 10 s or more. \
         With none available the system takes pages back from the programs that run, with none left to commit an allocation \
         fails. Said every 5 minutes at most while it lasts; no setting is changed",
        available >> 20,
        commit >> 20,
    )
}

/// The memory the PC has available, and what is left to commit, in bytes.
fn pc_memory() -> Option<[u64; 2]> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: a structure of its size to fill in.
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some([m.ullAvailPhys, m.ullAvailPageFile])
}

/// Once a second from the frame meter, in every build and with no panel
/// shown.
pub(super) fn second() {
    let card = crate::cardmem::last_figures().map(|f| [f.used, f.system]);
    let lines = STATE.lock().unwrap_or_else(|e| e.into_inner()).feed(card, pc_memory(), Instant::now());
    for line in lines.into_iter().flatten() {
        tracing::warn!("{line}");
    }
}

/// The memory at the last second's look.
pub(super) fn memory() -> Memory {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).memory
}

/// Frames a wait for a pipeline held up since the panel was opened.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct HeldUp {
    pub(super) frames: u64,
    /// The most one was held up by, in microseconds, and when the last was.
    pub(super) longest_us: u64,
    pub(super) last: Option<Instant>,
}

/// The panel marks frames held up for this long after the last of them. The
/// count stays, but a pause of an hour ago, or of the loading screen, is no
/// fault of now.
const MARKED: Duration = Duration::from_secs(10);

impl HeldUp {
    pub(super) fn marked(&self, now: Instant) -> bool {
        self.last.is_some_and(|at| now.saturating_duration_since(at) < MARKED)
    }
}

static HELD_UP: Mutex<HeldUp> = Mutex::new(HeldUp { frames: 0, longest_us: 0, last: None });

/// From here on a frame counts as held up: less is lost in what one scene's
/// frames differ by anyway.
const HELD_UP_LEAST: u64 = 6_000;

/// What a wait for a pipeline held a frame of `us` microseconds up by: the
/// title's threads `waited` (summed over them) beside a frame that took that
/// much longer than the scene's `typical` one, the smaller of the two. A
/// thread that waits while the frame ends on time held nothing up, and with
/// no typical frame measured yet (0, the panel's first quarter of a second)
/// nothing is judged. (A frame that something else made long at the same
/// moment passes for one: the waits are known by the frame, not by what the
/// frame's end waited for.)
fn held_up_by(us: u32, waited: u64, typical: u32) -> u64 {
    if typical == 0 {
        return 0;
    }
    waited.min(u64::from(us.saturating_sub(typical)))
}

/// A frame while the panel is shown: two figures compared, and a lock only
/// for a frame that was held up.
pub(super) fn frame(us: u32, waited: u64, typical: u32) {
    let by = held_up_by(us, waited, typical);
    if by >= HELD_UP_LEAST {
        let mut h = HELD_UP.lock().unwrap_or_else(|e| e.into_inner());
        *h = HeldUp { frames: h.frames + 1, longest_us: h.longest_us.max(by), last: Some(Instant::now()) };
    }
}

pub(super) fn held_up() -> HeldUp {
    *HELD_UP.lock().unwrap_or_else(|e| e.into_inner())
}

/// The panel was opened: its frames are counted anew.
pub(super) fn opened() {
    *HELD_UP.lock().unwrap_or_else(|e| e.into_inner()) = HeldUp::default();
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    /// The seconds at which a condition given by `there` logs, and the ones
    /// it is a notice in.
    fn fed(least: u32, of: u32, seconds: u64, there: impl Fn(u64) -> bool) -> (Vec<u64>, Vec<u64>) {
        let start = Instant::now();
        let mut l = Lasting::new(least, of);
        let (mut logged, mut shown) = (Vec::new(), Vec::new());
        for s in 0..seconds {
            if l.feed(there(s), start + Duration::from_secs(s)) {
                logged.push(s);
            }
            if l.since.is_some() {
                shown.push(s);
            }
        }
        (logged, shown)
    }

    #[test]
    fn a_passing_shortage_is_no_notice() {
        // Nine seconds of it, then none.
        assert_eq!(fed(10, 15, 60, |s| (20..29).contains(&s)), (vec![], vec![]));
        // One second in three, for an hour.
        assert_eq!(fed(10, 15, 3600, |s| s % 3 == 0), (vec![], vec![]));
        assert_eq!(fed(10, 15, 3600, |_| false), (vec![], vec![]));
    }

    #[test]
    fn a_lasting_one_is_said_once_and_again_after_the_quiet_time() {
        let (logged, shown) = fed(10, 15, 700, |s| s >= 100);
        assert_eq!(logged, [109, 409], "its tenth second, then five minutes on");
        assert_eq!(shown, (109..700).collect::<Vec<_>>());
    }

    #[test]
    fn one_that_comes_and_goes_is_one_notice_and_keeps_the_quiet_time() {
        // On for 20 s of each 40, for 10 minutes: its gaps end it, and each
        // return is a notice again, but the log stays quiet.
        let (logged, shown) = fed(10, 15, 600, |s| s % 40 < 20);
        assert_eq!(logged, [9, 329]);
        assert!(shown.contains(&30) && !shown.contains(&36) && shown.contains(&50), "{shown:?}");
        // A figure at its threshold, four seconds of five: one notice.
        let (logged, shown) = fed(10, 15, 290, |s| s % 5 != 0);
        assert_eq!((logged.len(), shown.len()), (1, 290 - shown[0] as usize));
    }

    #[test]
    fn a_notice_stands_since_the_first_second_of_it() {
        let start = Instant::now();
        let mut l = Lasting::new(10, 15);
        for s in 0..40u64 {
            l.feed(s >= 12, start + Duration::from_secs(s));
        }
        assert_eq!(l.since, Some(start + Duration::from_secs(12)));
    }

    #[test]
    fn memory_is_short_at_the_layers_own_marks() {
        // The reference card: 11.2 GB allowed, a margin of 0.7.
        let budget = 11_264 << 20;
        assert!(!card_short([10_560 << 20, budget]));
        assert!(card_short([10_561 << 20, budget]));
        // Over it, and a budget under the least margin.
        assert!(card_short([budget + GIB, budget]));
        assert!(card_short([1, 0]));
        // The PC: either of the two.
        assert!(!pc_short([2 * GIB, 2 * GIB]));
        assert!(pc_short([2 * GIB - 1, 40 * GIB]));
        assert!(pc_short([10 * GIB, GIB]));
    }

    #[test]
    fn the_lines_have_the_figures_and_claim_no_disk() {
        let start = Instant::now();
        let mut state = State::new();
        let mut lines = Vec::new();
        for s in 0..30 {
            let due = state.feed(Some([11_000 << 20, 11_264 << 20]), Some([1_500 << 20, 9 * GIB]), start + Duration::from_secs(s));
            lines.extend(due.into_iter().flatten());
        }
        let [card, pc] = &lines[..] else { panic!("{lines:?}") };
        assert!(card.contains("11000 of the 11264 MB the system allows, 264 MB left"), "{card}");
        assert!(pc.contains("1500 MB of memory available, 9216 MB left to commit"), "{pc}");
        assert!(lines.iter().all(|l| !l.contains("disk") && l.contains("no setting is changed")));
        assert!(state.memory.card_short.is_some() && state.memory.pc_short.is_some());
        // No figures of the system's: none, and no notice in the end.
        for s in 30..50 {
            assert_eq!(state.feed(None, None, start + Duration::from_secs(s)), [None, None]);
        }
        assert_eq!(state.memory, Memory::default());
    }

    #[test]
    fn a_notice_that_stands_keeps_its_figures_through_a_second_without_any() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut state = State::new();
        let full = Some([11_000 << 20, 11_264 << 20]);
        // No notice yet: nothing to keep.
        state.feed(full, None, at(0));
        state.feed(None, None, at(1));
        assert_eq!(state.memory.card, None);
        for s in 2..20 {
            state.feed(full, None, at(s));
        }
        state.feed(None, None, at(20));
        assert_eq!((state.memory.card, state.memory.card_short), (full, Some(at(0))));
        // Gone for good: the notice ends, and its figures with it.
        for s in 21..36 {
            state.feed(None, None, at(s));
        }
        assert_eq!((state.memory.card, state.memory.card_short), (None, None));
    }

    #[test]
    fn the_system_answers_the_memory_question() {
        let [available, commit] = pc_memory().expect("GlobalMemoryStatusEx answers");
        assert!(available > 0 && commit > 0);
    }

    #[test]
    fn a_frame_is_held_up_by_no_more_than_it_took_too_long() {
        // A wait of 245 ms in a frame of 300 of a 60 ms scene: 240.
        assert_eq!(held_up_by(300_000, 245_000, 60_000), 240_000);
        // Two threads at one pipeline, summed: still the frame's own excess.
        assert_eq!(held_up_by(300_000, 490_000, 60_000), 240_000);
        // Background work of a thread the frame did not wait for.
        assert_eq!(held_up_by(58_000, 50_000, 60_000), 0);
        assert_eq!(held_up_by(63_000, 50_000, 60_000), 3_000);
        // A long frame of another's making.
        assert_eq!(held_up_by(300_000, 0, 60_000), 0);
        // An ordinary frame of a slow scene, before its typical one is known.
        assert_eq!(held_up_by(60_000, 50_000, 0), 0);
    }

    #[test]
    fn frames_held_up_are_marked_for_a_while_and_not_for_good() {
        let at = Instant::now();
        let h = HeldUp { frames: 3, longest_us: 245_000, last: Some(at) };
        assert!(h.marked(at) && h.marked(at + Duration::from_secs(9)));
        assert!(!h.marked(at + MARKED) && !h.marked(at + Duration::from_secs(3600)));
        assert!(!HeldUp::default().marked(at));
    }

    #[test]
    fn frames_held_up_are_counted_with_the_longest() {
        opened();
        frame(58_000, 50_000, 60_000);
        assert_eq!(held_up(), HeldUp::default());
        frame(300_000, 245_000, 60_000);
        frame(90_000, 20_000, 60_000);
        let h = held_up();
        assert_eq!((h.frames, h.longest_us), (2, 240_000));
        assert!(h.last.is_some());
        opened();
        assert_eq!(held_up(), HeldUp::default());
    }
}
