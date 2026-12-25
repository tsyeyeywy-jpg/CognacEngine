//! How long the title's update thread waits before a game tick so that the
//! card always has work and no more of it than that.
//!
//! Reflex's own sleep ([`crate::reflex`]) holds the tick until the card can
//! take its frame: the least latency, and with it a card that runs dry. In
//! the runs of 23 December it slept 33 to 50 ms a frame and the graphics
//! queue then stood empty for 3.8 ms of a 58 ms frame, waiting for a
//! submission not yet sent. Without any sleep the title runs a whole frame
//! ahead, 60 ms more between the pad and the picture.
//!
//! Between the two: each submission to the graphics queue says whether the
//! queue had run out before it ([`sent`], the queue's own fence). A frame
//! with such a submission shortens the sleep at once, a frame without
//! lengthens it a little, whatever the scene. The sleep that ran the queue
//! out is remembered and stayed under for [`HELD`] frames before it is tried
//! again: a sleep that only grew back found the same end once in twenty
//! frames, each a hole in the card's work. Reflex's markers and its hold of
//! the clocks stay as they are, its low latency mode does not
//! ([`crate::reflex`]). With frame generation the driver's sleep stays: it
//! paces the pictures.
//!
//! `COGNAC_REFLEX_LEAD=0` gives the driver's sleep back, and
//! `monitor reflex_lead <0|1|2>` changes it while the title runs (2: no
//! sleep at all, for comparison).

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

/// What holds the tick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(crate) enum Hold {
    /// The driver's sleep.
    Driver = 0,
    /// The sleep of this module.
    Lead = 1,
    /// None.
    Nothing = 2,
}

/// The mode set while the title runs; [`UNSET`] until then.
static SET: AtomicU8 = AtomicU8::new(UNSET);
const UNSET: u8 = u8::MAX;
/// Whether a submission since the last tick found the queue run out.
static DRY: AtomicBool = AtomicBool::new(false);
/// Frames of [`Hold::Lead`] and those of them whose queue ran out, since
/// the last line of the log.
static FRAMES: AtomicU64 = AtomicU64::new(0);
static DRY_FRAMES: AtomicU64 = AtomicU64::new(0);

/// The least the sleep is shortened by at a frame whose queue ran out.
const DOWN_US: u64 = 3_000;
/// What a frame with work all through lengthens it by, and once more for
/// every [`CLEAN`] such frames in a row up to [`UP_MOST_US`]: a scene much
/// heavier than the last is caught up with in seconds.
const UP_US: u64 = 150;
const UP_MOST_US: u64 = 1_500;
const CLEAN: u32 = 25;
/// How far under a sleep that ran the queue out the next ones stay, for how
/// many frames with work all through, and what the bound then rises by a
/// frame.
const UNDER_US: u64 = 2_000;
const HELD: u32 = 150;
const RISE_US: u64 = 50;
/// Shortenings in a row after which the scene is another one, whose end is
/// looked for anew.
const ANOTHER: u32 = 3;
/// The longest sleep.
const MOST_US: u64 = 60_000;
/// The longest on the profiles held to a frame time ([`most_for_profile`]).
const PERFORMANCE_MOST_US: u64 = 38_000;
const RAY_TRACED_MOST_US: u64 = 25_000;
/// Ticks between a change of the sleep and the submissions that show it:
/// the render thread is a frame behind the tick, the submit thread behind
/// that.
const SEEN_AFTER: u8 = 2;

/// The longest sleep of the run's profile: its frame less some 15 ms.
fn most_for_profile() -> Option<u64> {
    if let Some(city) = crate::cardmem::city() {
        return Some(most_for_frame(city.frame_ms));
    }
    if crate::cardmem::ray_traced_profile() || crate::cardmem::optimized_profile() {
        Some(RAY_TRACED_MOST_US)
    } else {
        crate::cardmem::performance_profile().then_some(PERFORMANCE_MOST_US)
    }
}

fn most_for_frame(ms: u32) -> u64 {
    u64::from(ms).saturating_sub(15) * 1000
}

#[test]
fn a_city_profile_leaves_fifteen_ms_of_its_frame() {
    assert_eq!([40, 50].map(most_for_frame), [RAY_TRACED_MOST_US, 35_000]);
}

/// The sleep and what the last frames said of it.
#[derive(Default)]
struct Lead {
    sleep_us: u64,
    /// Ticks until a frame counts again.
    wait: u8,
    /// Shortenings in a row.
    row: u32,
    /// Frames with work all through in a row.
    clean: u32,
    /// What the sleep stays under since the queue last ran out; `None` while
    /// no end is known.
    bound: Option<u64>,
}

impl Lead {
    const fn new() -> Self {
        Lead { sleep_us: 0, wait: 0, row: 0, clean: 0, bound: None }
    }

    // Do not carry a full 60 ms hold from a saturated scene into a
    // lighter one. Leave about 15 ms of a 53 ms frame to feed the queue
    // (`most`: [`most_for_profile`], none: no such bound).
    fn for_scene(&mut self, dry: bool, most: Option<u64>) -> u64 {
        if let Some(most) = most {
            self.sleep_us = self.sleep_us.min(most);
            if dry && self.wait > 0 {
                self.wait = 0;
            }
        }
        let next = self.next(dry);
        if let Some(most) = most.filter(|&most| next >= most) {
            self.sleep_us = most;
        }
        self.sleep_us
    }

    /// The sleep of the tick that begins now, the frames since the last
    /// one having found the queue run out or not.
    fn next(&mut self, dry: bool) -> u64 {
        if self.wait > 0 {
            self.wait -= 1;
            return self.sleep_us;
        }
        if dry {
            // Twice as much each time in a row: a scene twice as light is
            // caught up with in a few frames.
            let down = DOWN_US.max(self.sleep_us / 8) << self.row.min(4);
            self.bound = (self.row < ANOTHER).then(|| self.sleep_us.saturating_sub(UNDER_US));
            self.sleep_us = self.sleep_us.saturating_sub(down);
            self.row += 1;
            self.clean = 0;
            self.wait = SEEN_AFTER;
        } else {
            self.row = 0;
            self.clean += 1;
            let up = (UP_US * u64::from(1 + self.clean / CLEAN)).min(UP_MOST_US);
            if self.clean > HELD {
                let rise = RISE_US * u64::from(self.clean / HELD);
                self.bound = self.bound.map(|b| b + rise).filter(|&b| b < MOST_US);
            }
            // A bound under the sleep holds it where it is; only a queue
            // that ran out shortens it.
            let most = self.bound.map_or(MOST_US, |b| b.max(self.sleep_us));
            self.sleep_us = (self.sleep_us + up).min(most);
        }
        self.sleep_us
    }
}

fn parse(value: Option<&str>) -> Hold {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "no") => Hold::Driver,
        Some("2") => Hold::Nothing,
        _ => Hold::Lead,
    }
}

/// What holds the tick now.
pub(crate) fn hold() -> Hold {
    static ASKED: OnceLock<Hold> = OnceLock::new();
    let hold = match SET.load(Relaxed) {
        0 => Hold::Driver,
        1 => Hold::Lead,
        2 => Hold::Nothing,
        _ => *ASKED.get_or_init(|| parse(std::env::var("COGNAC_REFLEX_LEAD").ok().as_deref())),
    };
    if hold == Hold::Lead && crate::dlssfg::asked_count() != 0 { Hold::Driver } else { hold }
}

/// `monitor reflex_lead <0|1|2>`.
pub(crate) fn set(value: &str) {
    let hold = parse(Some(value));
    SET.store(hold as u8, Relaxed);
    tracing::info!("Reflex: what holds the game tick now: {hold:?}");
}

/// Lists are about to go to the graphics queue, which had (`dry`) or had
/// not finished all that was sent to it.
pub(crate) fn sent(dry: bool) {
    crate::framechain::sent(dry);
    if dry {
        DRY.store(true, Relaxed);
    }
}

/// Holds the update thread before a game tick.
pub(crate) fn rest() {
    static LEAD: Mutex<Lead> = Mutex::new(Lead::new());
    let dry = DRY.swap(false, Relaxed);
    FRAMES.fetch_add(1, Relaxed);
    DRY_FRAMES.fetch_add(u64::from(dry), Relaxed);
    let sleep = LEAD.lock().unwrap_or_else(PoisonError::into_inner).for_scene(dry, most_for_profile());
    // Under half a millisecond the wake-up costs more than it holds.
    if sleep >= 500 {
        std::thread::sleep(Duration::from_micros(sleep));
    }
}

/// The frames held here since the last call and those whose queue ran out.
pub(crate) fn taken() -> (u64, u64) {
    (FRAMES.swap(0, Relaxed), DRY_FRAMES.swap(0, Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heavy_scene_leaves_room_and_consecutive_starvation_reacts() {
        let mut lead = Lead::new();
        for _ in 0..400 { lead.for_scene(false, None); }
        assert_eq!(lead.sleep_us, MOST_US);
        let most = Some(PERFORMANCE_MOST_US);
        assert_eq!(lead.for_scene(false, most), 38_000);
        let first = lead.for_scene(true, most);
        assert!(first < 38_000);
        assert!(lead.for_scene(true, most) < first);
        for _ in 0..8 { lead.for_scene(true, most); }
        assert_eq!(lead.sleep_us, 0);
        // Of a frame of 40 ms the same 15 are left to feed the queue.
        for _ in 0..400 { lead.for_scene(false, Some(RAY_TRACED_MOST_US)); }
        assert_eq!(lead.sleep_us, 25_000);
    }

    /// Runs `frames` of a title whose queue runs out when the sleep is over
    /// `most`, each seen [`SEEN_AFTER`] ticks late: the frames that ran out
    /// and the last sleep.
    fn run(lead: &mut Lead, frames: u32, most: u64) -> (u32, u64) {
        let mut late = std::collections::VecDeque::from([0u64; SEEN_AFTER as usize]);
        let mut dry = 0;
        let mut last = lead.sleep_us;
        for _ in 0..frames {
            late.push_back(last);
            let ran_out = late.pop_front().is_some_and(|s| s > most);
            dry += u32::from(ran_out);
            last = lead.next(ran_out);
        }
        (dry, last)
    }

    #[test]
    fn the_sleep_settles_just_under_where_the_queue_runs_out() {
        let mut lead = Lead::default();
        run(&mut lead, 600, 35_000);
        let (dry, last) = run(&mut lead, 1000, 35_000);
        assert!(dry <= 15, "ran out in {dry} frames of 1000");
        assert!((25_000..=35_500).contains(&last), "slept {last} us");
    }

    #[test]
    fn an_end_once_found_is_not_found_again_the_next_second() {
        let mut lead = Lead { sleep_us: 30_100, ..Lead::default() };
        lead.next(true);
        let (dry, last) = run(&mut lead, HELD, 30_000);
        assert_eq!(dry, 0, "ran out in {dry} frames of {HELD}");
        assert!((26_000..=30_000).contains(&last), "slept {last} us");
    }

    #[test]
    fn a_scene_that_grows_heavier_after_an_end_is_still_caught_up_with() {
        let mut lead = Lead::default();
        run(&mut lead, 600, 15_000);
        run(&mut lead, 900, 45_000);
        assert!(lead.sleep_us >= 35_000, "slept {} us", lead.sleep_us);
    }

    #[test]
    fn a_lighter_scene_is_caught_up_with_in_a_few_frames() {
        let mut lead = Lead::default();
        run(&mut lead, 600, 45_000);
        let (dry, _) = run(&mut lead, 30, 8_000);
        assert!(dry <= 16, "ran out in {dry} frames of 30");
        assert!(lead.sleep_us <= 9_000);
    }

    #[test]
    fn a_heavier_scene_is_caught_up_with_in_seconds() {
        let mut lead = Lead::default();
        run(&mut lead, 120, 40_000);
        assert!(lead.sleep_us >= 30_000, "slept {} us after 120 frames", lead.sleep_us);
    }

    #[test]
    fn a_title_that_always_runs_out_is_not_held() {
        let mut lead = Lead::default();
        for _ in 0..100 {
            lead.next(true);
        }
        assert_eq!(lead.sleep_us, 0);
    }

    #[test]
    fn the_switch() {
        assert_eq!(parse(None), Hold::Lead);
        assert_eq!(parse(Some("0")), Hold::Driver);
        assert_eq!(parse(Some(" off ")), Hold::Driver);
        assert_eq!(parse(Some("1")), Hold::Lead);
        assert_eq!(parse(Some("2")), Hold::Nothing);
    }
}
