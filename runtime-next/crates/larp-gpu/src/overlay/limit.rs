//! What limits the frame rate, for the F9 panel's row "limited by".
//!
//! [`judge`] is the whole decision: a pure function of what the panel took
//! of the last three seconds or so ([`Signals`]), made of waits the layer
//! counts for each frame anyway ([`Look`], [`Looks`]). Nothing runs per
//! draw, and nothing is read while the panel is hidden.
//!
//! After the Cognac runtime (a fork of larp too, GPL-3.0-or-later): its
//! `overlay/cognac/limit.rs` of commit 1a9d8f6, with the same rules,
//! thresholds and tests. What is fed to it here is in `overlay/perf.rs`.
//!
//! # The states
//!
//! The rules were checked on recorded city sessions of the Cognac runtime,
//! of 12 to 15 December 2026 on an RTX 3060 and a Ryzen 7 5700X: 46
//! sessions, 2,686 windows of 3 s with 3,000 draws a frame or more. None of
//! this runtime was among them: the counters mean the same here, the figures
//! below are the other's. "The wait" is the larger of what the title's
//! threads slept at the card's fences and what the layer stood waiting for
//! the card, as a share of the time; "busy" is the card's clock (its queues
//! not empty).
//!
//! - [`Limit::Gpu`]: the wait is 25% or more and the card 97% busy or more.
//!   Recorded at 3840x2160 from half of it: a wait of 28% in the middle
//!   window (20% to 43% in four of five); at 2560x1440 with no upscaling:
//!   53% to 60%; the card 100% busy in both.
//! - [`Limit::Cpu`]: the wait is 3% or less, the card 93% busy or less, and
//!   the swap chain's presents take 10% or less. Recorded at 1920x1080 from
//!   a third of it: no wait in the middle window, 2% in one of ten, the card
//!   85% to 94% busy. The presents took 1.8% at most in any window; where
//!   they take more, the display stands in the frame (vertical sync, a full
//!   flip queue), not the processor.
//! - [`Limit::Cap`]: the typical frame is within 3% of the frame clock's
//!   interval and the title slept at that clock 1% of the time or more.
//!   Recorded in the menu at a cap of 120: frames of 8.3 ms, the card 20% to
//!   36% busy. Without the sleep a frame that only happens to take as long
//!   as the cap's would pass for a capped one.
//! - [`Limit::Pipelines`], [`Limit::Streaming`]: the title's threads stood
//!   20% of the time or more at pipelines being made, or at a full streaming
//!   queue. Recorded for pipelines: 17 windows, and none in nine of ten had
//!   any wait for one at all.
//! - [`Limit::Memory`]: frames with a burst of page faults and no dominant
//!   wait ([`burst`]) lost 20% of the time or more beyond the typical frame;
//!   or the card's memory in use is over the system's budget, which the
//!   system meets by moving the excess to the PC's memory, and nothing else
//!   is there to name. Recorded: 20 windows, all where the world loads (up
//!   to 62%); 1.3% in one window of ten. 95% of the budget in use is no
//!   slowdown by itself and is the panel's row on video memory.
//! - [`Limit::Mixed`]: everything between, and two states at once of which
//!   none is half again the other. Recorded at 2560x1440 from two thirds of
//!   it: a wait of 2% to 10% in the middle window, the card 98% to 100%
//!   busy. It is the honest name there, not a failure to look.
//! - [`Limit::NotEnough`]: fewer than 30 frames in 10 s, no card's clock
//!   yet, or a run in which the title's waits at the fence are not told
//!   (`LARP_OPT_FENCE_WAIT=0`, a build the hook does not know).
//!
//! # What these figures cannot tell apart
//!
//! - **A full card with no wait.** The card's clock knows that a queue is
//!   not empty, not how full the card is: at 97% busy and no wait it may
//!   have a third of the frame to spare or none. Mixed.
//! - **The title's own work from the layer's on the title's threads.** What
//!   the layer spends in the title's calls is timed for submissions only:
//!   "CPU" is the game and the runtime together.
//! - **The time of several threads from the frame's.** The waits are summed
//!   over the title's threads (pipelines came to 153% of the time in one
//!   window): two that stand at one pipeline count twice, and one the frame
//!   does not wait for counts too.
//! - **What fills the card** (resolution, geometry, rays), and a card held
//!   back by heat or power from one with much to do: the card's times by
//!   pass (`LARP_CARD_TIMES`) tell the first, nothing here the second.
//! - **A card slowed by its memory from one slowed by its work**, once the
//!   use is over the budget: with a wait that would name the card, mixed.
//! - **Whose memory a burst of page faults touched**, and whether the disk
//!   was read for it: the system's count has soft and hard faults in one.
//! - **Streaming that holds nobody up.** A texture that comes late with no
//!   thread waiting for it does not limit the frame rate and is not seen.
//! - **Reflex's wait for the card from its own cap.** With Reflex on the
//!   driver sleeps before a game tick in place of the wait at the fence.
//!   This layer times that sleep (the Cognac runtime does not), and it
//!   counts as a wait for the card: beside a full card it is one. Beside a
//!   card with room it is the driver's cap, and reads as mixed.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// What a verdict is of: this much time and this many frames at least, and
/// with long frames up to [`MOST_US`] of it for them.
const WINDOW_US: u64 = 3_000_000;
const LEAST_FRAMES: u64 = 30;
const MOST_US: u64 = 10_000_000;

/// Shares of the window's time, in percent (the module's comment): the waits
/// for the card that name it and those that rule it out, the presents beside
/// which the processor can be named, the time stood that names pipelines,
/// streaming and memory, and the clock's sleep that names the cap.
const CARD_WAITED: f32 = 25.0;
const CARD_HARDLY: f32 = 3.0;
const PRESENTS_HARDLY: f32 = 10.0;
const STOOD: f32 = 20.0;
const CLOCK_SLEPT: f32 = 1.0;
/// The card's busy share, in percent: at its limit from here on, and with
/// room up to here.
const BUSY_FULL: f32 = 97.0;
const BUSY_ROOM: f32 = 93.0;

/// Page faults in a frame from which a stall with no dominant measured wait
/// is memory touched for the first time (or read back), by the driver, the
/// title or the layer: 32 MB of 4 KiB pages, about 20 ms at the 2.7 µs a
/// fault measured in city runs (a frame of the city has about 900).
const FAULT_BURST: u64 = 8_192;

/// Why nothing can be said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Missing {
    Frames,
    CardClock,
    FenceWaits,
}

/// What limits the frame rate (the module's comment).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Limit {
    Gpu,
    Cpu,
    Pipelines,
    Streaming,
    Memory,
    Cap,
    Mixed,
    NotEnough(Missing),
}

/// What stood in the title's frames, in microseconds: in one of them, in
/// all so far, or in what came between two looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Waits {
    /// Slept by the title's threads at the card's fences, summed over them.
    pub(super) fence: u64,
    /// Stood by the layer waiting for the card, or slept by Reflex before
    /// the game's tick, the larger of the two in each frame.
    pub(super) card: u64,
    /// Stood by the title's threads at pipelines being made, summed.
    pub(super) pipelines: u64,
    /// Stood by the title's threads at a full streaming queue, summed.
    pub(super) streaming: u64,
    /// Inside the swap chain's `Present`.
    pub(super) presents: u64,
    /// Slept by the title at the frame clock.
    pub(super) clock: u64,
}

impl Waits {
    /// Each figure of both, by `of`.
    fn with(self, other: Waits, of: fn(u64, u64) -> u64) -> Waits {
        Waits {
            fence: of(self.fence, other.fence),
            card: of(self.card, other.card),
            pipelines: of(self.pipelines, other.pipelines),
            streaming: of(self.streaming, other.streaming),
            presents: of(self.presents, other.presents),
            clock: of(self.clock, other.clock),
        }
    }
}

/// Whether a frame of `us` microseconds was stretched by memory: a burst of
/// page faults ([`FAULT_BURST`]), and no one of `waits` that dominates. The
/// waits span several threads and may overlap: one must stand out by itself,
/// they are not summed.
fn burst(us: u64, mut waits: [u64; 4], faults: u64) -> bool {
    waits.sort_unstable();
    let [.., second, first] = waits;
    let dominant = first >= (us / 3).max(6_000) && first > second.saturating_mul(3) / 2;
    faults >= FAULT_BURST && !dominant
}

/// What [`judge`] goes by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Signals {
    /// The frames judged and the time they took.
    pub(super) frames: u64,
    pub(super) span_us: u64,
    /// The typical one of them (the median).
    pub(super) typical_us: u32,
    pub(super) waits: Waits,
    /// What the frames with a burst of page faults took beyond the typical.
    pub(super) burst_us: u64,
    /// The card's busy share in percent; `None`: no card's clock yet.
    pub(super) busy: Option<f32>,
    /// The frame clock's interval.
    pub(super) pace_us: u32,
    /// Whether the run tells the title's waits at the fence at all.
    pub(super) fence_told: bool,
    /// Whether the card's memory in use is over the system's budget.
    pub(super) over_budget: bool,
}

/// What limits the frame rate, and the time that says so.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Verdict {
    pub(super) limit: Limit,
    /// That time as a share of the window in percent (100 at most: see "the
    /// time of several threads"): the wait for the card for [`Limit::Gpu`],
    /// [`Limit::Cpu`] and [`Limit::Mixed`], the state's own for the others.
    pub(super) share: f32,
    pub(super) pace_us: u32,
}

pub(super) fn judge(s: &Signals) -> Verdict {
    let share = |us: u64| 100.0 * us as f32 / s.span_us.max(1) as f32;
    let w = s.waits;
    let card = w.fence.max(w.card);
    let is = |limit, us: u64| Verdict { limit, share: share(us).min(100.0), pace_us: s.pace_us };
    if s.frames < LEAST_FRAMES {
        return is(Limit::NotEnough(Missing::Frames), 0);
    }
    let held = share(w.clock) >= CLOCK_SLEPT && u64::from(s.typical_us.abs_diff(s.pace_us)) * 100 <= u64::from(s.pace_us) * 3;
    let full = share(card) >= CARD_WAITED && s.busy.is_some_and(|busy| busy >= BUSY_FULL);
    let mut there: Vec<(Limit, u64)> = [
        (Limit::Pipelines, w.pipelines, share(w.pipelines) >= STOOD),
        (Limit::Streaming, w.streaming, share(w.streaming) >= STOOD),
        (Limit::Memory, s.burst_us, share(s.burst_us) >= STOOD),
        (Limit::Cap, w.clock, held),
        // At the cap the card does not set the rate, however full it is.
        (Limit::Gpu, card, full && !held),
    ]
    .into_iter()
    .filter(|&(.., is_there)| is_there)
    .map(|(limit, us, _)| (limit, us))
    .collect();
    there.sort_by_key(|&(_, us)| std::cmp::Reverse(us));
    let named = match there[..] {
        [] => None,
        [one] => Some(one),
        // Two at once: the first only where it is half again the second.
        [first, second, ..] if first.1 * 2 >= second.1 * 3 => Some(first),
        _ => return is(Limit::Mixed, card),
    };
    match (named, s.busy) {
        (Some((Limit::Gpu, _)), _) if s.over_budget => is(Limit::Mixed, card),
        (Some((limit, us)), _) => is(limit, us),
        (None, None) => is(Limit::NotEnough(Missing::CardClock), 0),
        (None, Some(_)) if !s.fence_told => is(Limit::NotEnough(Missing::FenceWaits), 0),
        (None, Some(busy))
            if share(card) <= CARD_HARDLY && busy <= BUSY_ROOM && share(w.presents) <= PRESENTS_HARDLY =>
        {
            is(Limit::Cpu, card)
        }
        (None, Some(_)) if s.over_budget => is(Limit::Memory, 0),
        (None, Some(_)) => is(Limit::Mixed, card),
    }
}

/// What the panel has seen of the title's frames since it was shown. A copy
/// of it is kept four times a second ([`Looks`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Look {
    /// The frames the panel has counted, and the time they took.
    pub(super) frames: u64,
    pub(super) span_us: u64,
    pub(super) waits: Waits,
    /// Of these frames, the ones stretched by memory ([`burst`]), and the
    /// time they took.
    pub(super) bursts: u64,
    pub(super) burst_us: u64,
    /// The card's busy share in its last full second.
    pub(super) busy: Option<f32>,
}

impl Look {
    /// Counts a frame of `us` microseconds: what stood in it, what it spent
    /// preparing submissions, and its page faults.
    pub(super) fn frame(&mut self, us: u64, stood: Waits, prep: u64, faults: u64) {
        self.frames += 1;
        self.span_us += us;
        self.waits = self.waits.with(stood, u64::saturating_add);
        if burst(us, [stood.pipelines, stood.card.max(stood.fence), stood.streaming, prep], faults) {
            self.bursts += 1;
            self.burst_us += us;
        }
    }
}

/// The looks of the last seconds.
#[derive(Default)]
pub(super) struct Looks(VecDeque<Look>);

impl Looks {
    /// Takes a look. One with no frame since the last is let go: what stood
    /// since is the next frame's.
    pub(super) fn add(&mut self, look: Look) {
        if self.0.back().is_some_and(|last| last.frames == look.frames) {
            return;
        }
        self.0.push_back(look);
        // The oldest kept is the latest one a whole MOST_US back.
        while self.0.len() > 2 && look.span_us - self.0[1].span_us >= MOST_US {
            self.0.pop_front();
        }
    }

    /// Takes over the looks of `from`, in the memory of its own.
    pub(super) fn copy_from(&mut self, from: &Looks) {
        self.0.clone_from(&from.0);
    }

    /// What came in the window that ends now: [`WINDOW_US`] and
    /// [`LEAST_FRAMES`] or a little more, all there is when less. The busy
    /// share is the mean of the looks in it.
    pub(super) fn window(&self) -> Look {
        let Some(now) = self.0.back() else { return Look::default() };
        let whole = |l: &Look| now.span_us - l.span_us >= WINDOW_US && now.frames - l.frames >= LEAST_FRAMES;
        let first = self.0.iter().rposition(whole).unwrap_or(0);
        let from = self.0[first];
        let (sum, n) = self.0.range(first + 1..).filter_map(|l| l.busy).fold((0.0, 0u32), |(sum, n), b| (sum + b, n + 1));
        Look {
            frames: now.frames - from.frames,
            span_us: now.span_us - from.span_us,
            waits: now.waits.with(from.waits, u64::saturating_sub),
            bursts: now.bursts - from.bursts,
            burst_us: now.burst_us - from.burst_us,
            busy: (n != 0).then(|| sum / n as f32),
        }
    }
}

/// The state shown, and when it was last the verdict.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Said {
    pub(super) verdict: Verdict,
    pub(super) at: Instant,
}

/// The state shown gives way once it has not been the verdict for this
/// long: one whose figure lies at a threshold does not flicker.
const HOLD: Duration = Duration::from_secs(1);

/// What is shown after `verdict`, made at `at`.
pub(super) fn next(shown: Option<Said>, verdict: Verdict, at: Instant) -> Said {
    match shown {
        Some(s)
            if s.verdict.limit != verdict.limit
                && at.saturating_duration_since(s.at) < HOLD
                && !matches!(s.verdict.limit, Limit::NotEnough(_)) =>
        {
            s
        }
        _ => Said { verdict, at },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three seconds of 50 frames of 60 ms, with the share `wait` (percent)
    /// slept at the fence and the card `busy`.
    fn world(wait: f32, busy: f32) -> Signals {
        Signals {
            frames: 50,
            span_us: 3_000_000,
            typical_us: 60_000,
            waits: Waits { fence: (wait * 30_000.0) as u64, presents: 30_000, ..Waits::default() },
            burst_us: 20_000,
            busy: Some(busy),
            pace_us: 8_333,
            fence_told: true,
            over_budget: false,
        }
    }

    fn limit(s: &Signals) -> Limit {
        judge(s).limit
    }

    #[test]
    fn the_card_is_named_by_a_long_wait_while_it_is_full() {
        // 4K from half of it, and 1440p with no upscaling.
        assert_eq!(limit(&world(28.0, 100.0)), Limit::Gpu);
        assert_eq!(limit(&world(57.0, 100.0)), Limit::Gpu);
        assert_eq!(limit(&world(25.0, 97.0)), Limit::Gpu);
        let v = judge(&world(28.0, 100.0));
        assert!((v.share - 28.0).abs() < 0.1, "{v:?}");
        // The layer's own wait for the card (or Reflex's sleep for it) says
        // it as well as the title's.
        let mut s = world(0.0, 99.0);
        s.waits.card = 900_000;
        assert_eq!(limit(&s), Limit::Gpu);
        // A long wait beside a card with room is no full card: nor is it the
        // processor (Reflex's own cap).
        assert_eq!(limit(&world(28.0, 90.0)), Limit::Mixed);
        s.busy = Some(60.0);
        assert_eq!(limit(&s), Limit::Mixed);
    }

    #[test]
    fn the_processor_is_named_only_where_the_card_has_room() {
        assert_eq!(limit(&world(0.0, 88.0)), Limit::Cpu);
        assert_eq!(limit(&world(3.0, 93.0)), Limit::Cpu);
        // The display holding the presents (vertical sync) is neither.
        let mut s = world(0.0, 60.0);
        s.waits.presents = 600_000;
        assert_eq!(limit(&s), Limit::Mixed);
    }

    #[test]
    fn what_the_figures_do_not_tell_is_mixed() {
        // The reference mode, 1712x960 to 2560x1440.
        assert_eq!(limit(&world(4.5, 99.0)), Limit::Mixed);
        assert_eq!(limit(&world(10.0, 100.0)), Limit::Mixed);
        // A full card with no wait: a third to spare, or none.
        assert_eq!(limit(&world(0.5, 98.0)), Limit::Mixed);
        // Little wait, between the card's two thresholds.
        assert_eq!(limit(&world(1.0, 95.0)), Limit::Mixed);
        let v = judge(&world(10.0, 100.0));
        assert!((v.share - 10.0).abs() < 0.1, "{v:?}");
    }

    #[test]
    fn the_cap_is_named_by_its_sleep_and_not_by_the_rate_alone() {
        let mut menu = Signals {
            frames: 360,
            span_us: 3_000_000,
            typical_us: 8_333,
            waits: Waits { clock: 1_800_000, ..Waits::default() },
            busy: Some(28.0),
            pace_us: 8_333,
            fence_told: true,
            ..Signals::default()
        };
        assert_eq!(limit(&menu), Limit::Cap);
        // Within 3% of the cap's interval.
        menu.typical_us = 8_580;
        assert_eq!(limit(&menu), Limit::Cap);
        // As fast as the cap, with no sleep at it: the processor's own pace.
        menu.waits.clock = 10_000;
        assert_eq!(limit(&menu), Limit::Cpu);
        // Slower than the cap: what little it slept does not set the rate.
        (menu.typical_us, menu.waits.clock) = (9_500, 60_000);
        assert_eq!(limit(&menu), Limit::Cpu);
        // At the cap with a full card: still the cap.
        let mut full = world(30.0, 99.0);
        (full.pace_us, full.waits.clock) = (60_000, 100_000);
        assert_eq!(limit(&full), Limit::Cap);
    }

    #[test]
    fn pipelines_streaming_and_memory_are_named_by_the_time_they_took() {
        let mut s = world(1.0, 80.0);
        s.waits.pipelines = 599_000;
        assert_eq!(limit(&s), Limit::Cpu);
        s.waits.pipelines = 600_000;
        assert_eq!(limit(&s), Limit::Pipelines);
        // Two threads at one pipeline: never more than the time there was.
        s.waits.pipelines = 4_500_000;
        let v = judge(&s);
        assert_eq!((v.limit, v.share), (Limit::Pipelines, 100.0));
        let mut s = world(1.0, 80.0);
        s.waits.streaming = 700_000;
        assert_eq!(limit(&s), Limit::Streaming);
        // The world loading: 45% of the time lost in frames of a fault burst.
        let mut s = world(1.0, 80.0);
        s.burst_us = 1_350_000;
        assert_eq!(limit(&s), Limit::Memory);
        // None of them needs the card's clock or the fence's waits.
        (s.busy, s.fence_told) = (None, false);
        assert_eq!(limit(&s), Limit::Memory);
    }

    #[test]
    fn two_states_at_once_are_mixed_unless_one_is_half_again_the_other() {
        let mut s = world(30.0, 100.0);
        s.waits.pipelines = 800_000;
        assert_eq!(limit(&s), Limit::Mixed);
        s.waits.pipelines = 1_350_000;
        assert_eq!(limit(&s), Limit::Pipelines);
        s.waits.pipelines = 600_000;
        assert_eq!(limit(&s), Limit::Gpu);
        // One of them under its own threshold does not count.
        s.waits.pipelines = 500_000;
        assert_eq!(limit(&s), Limit::Gpu);
    }

    #[test]
    fn memory_over_the_budget_is_named_where_nothing_else_is() {
        let over = |wait, busy| Signals { over_budget: true, ..world(wait, busy) };
        // The card waits and its memory is over: either may be it.
        assert_eq!(limit(&over(40.0, 100.0)), Limit::Mixed);
        assert_eq!(limit(&over(10.0, 100.0)), Limit::Memory);
        // The card has room: the processor, whatever the memory.
        assert_eq!(limit(&over(0.0, 80.0)), Limit::Cpu);
    }

    #[test]
    fn too_little_to_go_by_is_said() {
        let few = Signals { frames: 29, ..world(40.0, 100.0) };
        assert_eq!(limit(&few), Limit::NotEnough(Missing::Frames));
        assert_eq!(limit(&Signals::default()), Limit::NotEnough(Missing::Frames));
        let no_clock = Signals { busy: None, ..world(40.0, 0.0) };
        assert_eq!(limit(&no_clock), Limit::NotEnough(Missing::CardClock));
        // The fence's waits not told: no wait seen is no proof of none.
        let untold = Signals { fence_told: false, ..world(0.0, 88.0) };
        assert_eq!(limit(&untold), Limit::NotEnough(Missing::FenceWaits));
        // But the layer's own wait beside a full card is proof of one.
        let mut s = Signals { fence_told: false, ..world(0.0, 100.0) };
        s.waits.card = 1_000_000;
        assert_eq!(limit(&s), Limit::Gpu);
    }

    #[test]
    fn a_frame_is_memorys_by_its_faults_unless_a_wait_explains_it() {
        // A frame of 120 ms with a burst, nothing else measured in it.
        assert!(burst(120_000, [0, 9_000, 0, 12_000], 30_000));
        assert!(!burst(120_000, [0, 9_000, 0, 12_000], 8_191));
        // A third of it stood at a pipeline: that is its cause.
        assert!(!burst(120_000, [40_000, 9_000, 0, 12_000], 30_000));
        // Two waits alike, neither half again the other: no one's.
        assert!(burst(120_000, [0, 44_000, 0, 41_000], 30_000));
        // Under 6 ms nothing dominates a short frame.
        assert!(burst(9_000, [5_000, 0, 0, 0], 30_000));
        assert!(!burst(9_000, [6_000, 0, 0, 0], 30_000));
        // And counted with the rest of a frame.
        let mut seen = Look::default();
        let stood = Waits { fence: 2_000, card: 9_000, presents: 400, ..Waits::default() };
        seen.frame(120_000, stood, 12_000, 30_000);
        seen.frame(60_000, stood, 12_000, 900);
        assert_eq!((seen.frames, seen.span_us, seen.bursts, seen.burst_us), (2, 180_000, 1, 120_000));
        assert_eq!(seen.waits, Waits { fence: 4_000, card: 18_000, presents: 800, ..Waits::default() });
    }

    /// Looks at frames of `us` each, a quarter second apart, half of it
    /// slept at the fence.
    fn looks(us: u64, seconds: u64) -> Looks {
        let mut looks = Looks::default();
        for i in 0..=seconds * 4 {
            let span_us = i * 250_000 / us * us;
            let waits = Waits { fence: 7_000_000 + span_us / 2, ..Waits::default() };
            let busy = (i > 4).then_some(90.0 + (i % 2) as f32);
            looks.add(Look { frames: span_us / us, span_us, waits, busy, ..Look::default() });
        }
        looks
    }

    #[test]
    fn a_window_is_the_last_three_seconds_and_thirty_frames() {
        assert_eq!(Looks::default().window(), Look::default());
        // 100 FPS for 20 s: the latest 3 s, the waits of them alone.
        let w = looks(10_000, 20).window();
        assert_eq!((w.frames, w.span_us, w.waits.fence), (300, 3_000_000, 1_500_000));
        assert!(w.busy.is_some_and(|b| (b - 90.5).abs() < 0.1), "{w:?}");
        // 5 FPS: as far back as 30 frames take.
        let w = looks(200_000, 20).window();
        assert!((30..=32).contains(&w.frames), "{w:?}");
        // 2 FPS: 10 s hold no 30 frames; what there is is kept to them.
        let slow = looks(500_000, 40);
        let w = slow.window();
        assert!(w.frames < 30 && (10_000_000..=10_500_000).contains(&w.span_us), "{w:?}");
        assert!(slow.0.len() < 50);
        // The first second: no busy share yet.
        assert_eq!(looks(10_000, 1).window().busy, None);
        // The worker's copy of them says the same.
        let mut copy = looks(200_000, 3);
        copy.copy_from(&slow);
        assert_eq!(copy.window(), slow.window());
    }

    #[test]
    fn a_look_with_no_new_frame_leaves_its_waits_to_the_next() {
        let mut l = Looks::default();
        let at = |frames, span_us, fence| Look {
            frames,
            span_us,
            waits: Waits { fence, ..Waits::default() },
            ..Look::default()
        };
        l.add(at(0, 0, 100));
        l.add(at(40, 2_000_000, 100));
        l.add(at(40, 2_000_000, 900_000));
        assert_eq!(l.window().waits.fence, 0);
        l.add(at(41, 3_400_000, 1_400_100));
        let w = l.window();
        assert_eq!((w.frames, w.waits.fence), (41, 1_400_000));
    }

    #[test]
    fn a_state_holds_until_it_has_not_been_the_verdict_for_a_second() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let (gpu, mixed) = (judge(&world(28.0, 100.0)), judge(&world(20.0, 100.0)));
        let first = next(None, judge(&Signals::default()), at(0));
        // Out of "not enough" at once.
        let mut said = next(Some(first), gpu, at(250));
        assert_eq!((said.verdict.limit, said.at), (Limit::Gpu, at(250)));
        // At its threshold, now over and now under: one state.
        for i in 0..20 {
            said = next(Some(said), if i % 3 == 0 { gpu } else { mixed }, at(500 + i * 250));
            assert_eq!(said.verdict.limit, Limit::Gpu);
        }
        // Its figures are the latest of its own.
        said = next(Some(said), judge(&world(35.0, 100.0)), at(6_000));
        assert!((said.verdict.share - 35.0).abs() < 0.1);
        // Gone for a second: the other, from then on.
        for ms in [6_250, 6_500, 6_750] {
            said = next(Some(said), mixed, at(ms));
            assert_eq!(said.verdict.limit, Limit::Gpu);
        }
        said = next(Some(said), mixed, at(7_000));
        assert_eq!((said.verdict.limit, said.at), (Limit::Mixed, at(7_000)));
    }
}
