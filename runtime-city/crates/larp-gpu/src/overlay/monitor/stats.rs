//! Frame times as the present publishes them, and what the panel says of
//! them. The present writes one word a frame into a ring; everything else
//! here is the monitor's thread's.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::*};

use super::super::cognac::Cause;

const RING: usize = 1024;
const MAX_US: u32 = (1 << 27) - 1;
/// Frames kept for the lows: five minutes of them, at most this many.
const KEPT: usize = 36_000;
const KEPT_US: u64 = 300_000_000;
/// The fewest frames a 1% and a 0.1% are said of.
const FOR_ONE: usize = 100;
const FOR_TENTH: usize = 1_000;
/// Frames before hitches are judged against the latest second's median.
const WARM: usize = 24;

static HEAD: AtomicU64 = AtomicU64::new(0);
static WORDS: [AtomicU64; RING] = [const { AtomicU64::new(0) }; RING];

/// A frame's time, why it was long if it was, and whether the title was in
/// play (a menu's and a loading screen's frames are not mixed with it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Frame {
    pub us: u32,
    pub cause: Cause,
    pub play: bool,
}

/// From the present alone: one writer.
pub(super) fn publish(f: Frame) {
    let n = HEAD.load(Relaxed).wrapping_add(1);
    let word = (n & 0xFFFF_FFFF) << 32 | u64::from(f.play) << 31 | (f.cause as u64) << 28 | u64::from(f.us.min(MAX_US));
    WORDS[n as usize % RING].store(word, Relaxed);
    HEAD.store(n, Release);
}

pub(super) fn published() -> u64 {
    HEAD.load(Acquire)
}

fn read(n: u64) -> Option<Frame> {
    let word = WORDS[n as usize % RING].load(Relaxed);
    ((word >> 32) as u32 == n as u32).then(|| Frame {
        us: word as u32 & MAX_US,
        cause: Cause::ALL.get((word >> 28 & 7) as usize).copied().unwrap_or_default(),
        play: word >> 31 & 1 != 0,
    })
}

/// The frames published after `used`, which moves on to the newest: as far
/// back as the ring holds them.
pub(super) fn since(used: &mut u64, mut f: impl FnMut(Frame)) {
    let head = published();
    for n in (*used).max(head.saturating_sub(RING as u64)) + 1..=head {
        if let Some(frame) = read(n) {
            f(frame);
        }
    }
    *used = head;
}

/// A frame at least this long, `typical` being the latest second's median,
/// is a hitch: half again as long, and never under 40 ms.
fn hitch_us(typical: u32) -> u32 {
    let t = typical.clamp(16_667, 250_000);
    40_000u32.max(t + t / 2)
}

/// And this long a freeze: twice as long, and never under 100 ms.
fn freeze_us(typical: u32) -> u32 {
    100_000u32.max(typical.clamp(16_667, 250_000) * 2)
}

/// `k` hundredths of `sorted` (shortest first) are at most this long.
fn percentile(sorted: &[u32], share: f64) -> f32 {
    let at = (share * sorted.len() as f64).ceil().max(1.0) as usize - 1;
    sorted[at.min(sorted.len() - 1)] as f32 / 1000.0
}

/// The rate of the slowest `part`th of `sorted` (shortest first): 1000 over
/// their mean time.
fn low(sorted: &[u32], part: usize) -> f32 {
    let n = sorted.len().div_ceil(part);
    let sum: u64 = sorted[sorted.len() - n..].iter().map(|&v| u64::from(v)).sum();
    n as f32 * 1_000_000.0 / sum.max(1) as f32
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Reading {
    /// Of the latest half second.
    pub fps: Option<f32>,
    pub ms: Option<f32>,
    pub low_1: Option<f32>,
    pub low_01: Option<f32>,
    /// The median, 95%, 99% and longest, of the graph's span.
    pub percentiles: Option<[f32; 4]>,
    /// The share of the graph's span spent in frames a wait explains.
    pub explained: [f32; Cause::ALL.len()],
    pub hitches: u64,
    pub freezes: u64,
    pub hitches_per_minute: Option<f32>,
    pub by_cause: [u64; Cause::ALL.len()],
    pub longest_us: u32,
    pub last: Option<(u32, Cause)>,
    pub session: Session,
}

/// Since the start or the last reset.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Session {
    pub frames: u64,
    pub us: u64,
    /// The slowest and fastest whole second.
    pub slowest: Option<f32>,
    pub fastest: Option<f32>,
}

impl Session {
    pub(super) fn mean(&self) -> Option<f32> {
        (self.us > 0).then(|| (self.frames as f64 * 1e6 / self.us as f64) as f32)
    }
}

pub(super) struct Window {
    used: u64,
    play: bool,
    frames: VecDeque<(u32, Cause)>,
    total: u64,
    scratch: Vec<u32>,
    typical: u32,
    second: (u32, u64),
    /// How often the lows and percentiles are worked out anew.
    slow_at: u64,
    now: u64,
    /// The last hitches' times, for how often they come.
    lately: VecDeque<u64>,
    out: Reading,
    /// Every frame since a benchmark was started.
    pub bench: Option<Vec<(u32, Cause)>>,
}

impl Window {
    pub(super) fn new() -> Window {
        Window {
            used: published(),
            play: false,
            frames: VecDeque::with_capacity(4096),
            total: 0,
            scratch: Vec::with_capacity(4096),
            typical: 16_667,
            second: (0, 0),
            slow_at: 0,
            now: 0,
            lately: VecDeque::new(),
            out: Reading::default(),
            bench: None,
        }
    }

    /// Forgets what was counted; a benchmark goes on.
    pub(super) fn reset(&mut self) {
        let bench = self.bench.take();
        *self = Window { bench, play: self.play, ..Window::new() };
    }

    /// The panel was hidden for a while, and no frame was looked at: what is
    /// said of the latest frames begins anew, the session goes on.
    pub(super) fn resume(&mut self) {
        self.frames.clear();
        self.lately.clear();
        (self.total, self.second, self.now, self.slow_at) = (0, (0, 0), 0, 0);
        let kept = self.out;
        self.out = Reading {
            hitches: kept.hitches,
            freezes: kept.freezes,
            by_cause: kept.by_cause,
            longest_us: kept.longest_us,
            last: kept.last,
            session: kept.session,
            ..Reading::default()
        };
    }

    fn add(&mut self, f: Frame) {
        if f.us == 0 {
            return;
        }
        if f.play != self.play {
            // The title went into play or out of it: the numbers are of one or the other.
            self.play = f.play;
            self.frames.clear();
            (self.total, self.second) = (0, (0, 0));
            self.out.percentiles = None;
            (self.out.low_1, self.out.low_01) = (None, None);
        }
        self.now += u64::from(f.us);
        if let Some(bench) = &mut self.bench {
            bench.push((f.us, f.cause));
        }
        if self.frames.len() > WARM && f.us >= hitch_us(self.typical) {
            let o = &mut self.out;
            o.hitches += 1;
            o.freezes += u64::from(f.us >= freeze_us(self.typical));
            o.longest_us = o.longest_us.max(f.us);
            o.last = Some((f.us, f.cause));
            o.by_cause[f.cause as usize] += 1;
            self.lately.push_back(self.now);
        }
        self.frames.push_back((f.us, f.cause));
        self.total += u64::from(f.us);
        while self.frames.len() > KEPT || self.total > KEPT_US && self.frames.len() > 1 {
            self.total -= u64::from(self.frames.pop_front().map_or(0, |v| v.0));
        }
        let s = &mut self.out.session;
        (s.frames, s.us) = (s.frames + 1, s.us + u64::from(f.us));
        self.second = (self.second.0 + 1, self.second.1 + u64::from(f.us));
        if self.second.1 >= 1_000_000 {
            let rate = self.second.0 as f32 * 1e6 / self.second.1 as f32;
            s.slowest = Some(s.slowest.map_or(rate, |v| v.min(rate)));
            s.fastest = Some(s.fastest.map_or(rate, |v| v.max(rate)));
            self.second = (0, 0);
        }
    }

    /// The latest frames, `us` of them, into the scratch; their time.
    fn latest(&mut self, us: u64, least: usize) -> u64 {
        self.scratch.clear();
        let mut sum = 0;
        for &(t, _) in self.frames.iter().rev() {
            self.scratch.push(t);
            sum += u64::from(t);
            if sum >= us && self.scratch.len() >= least {
                break;
            }
        }
        sum
    }

    /// Takes the frames presented since the last time; `span` is the
    /// graph's in seconds.
    pub(super) fn read(&mut self, span: u32) -> Reading {
        let mut used = self.used;
        since(&mut used, |f| self.add(f));
        self.used = used;
        if self.frames.is_empty() {
            (self.out.fps, self.out.ms) = (None, None);
            return self.out;
        }
        let sum = self.latest(500_000, 3);
        let ms = sum as f32 / 1000.0 / self.scratch.len() as f32;
        (self.out.ms, self.out.fps) = (Some(ms), Some(1000.0 / ms));
        self.latest(1_000_000, 16);
        let half = self.scratch.len() / 2;
        self.typical = *self.scratch.select_nth_unstable(half).1;
        let minute = self.now.saturating_sub(60_000_000);
        while self.lately.front().is_some_and(|&t| t < minute) {
            self.lately.pop_front();
        }
        let watched = self.now.min(60_000_000);
        self.out.hitches_per_minute = (watched >= 10_000_000).then(|| self.lately.len() as f32 * 6e7 / watched as f32);
        // The heavier figures twice a second.
        if self.now >= self.slow_at {
            self.slow_at = self.now + 480_000;
            self.slow(span);
        }
        self.out
    }

    fn slow(&mut self, span: u32) {
        let span = u64::from(span) * 1_000_000;
        self.latest(span, 1);
        let mut waits = [0u64; Cause::ALL.len()];
        let mut sum = 0u64;
        for &(us, cause) in self.frames.iter().rev().take(self.scratch.len()) {
            waits[cause as usize] += u64::from(us);
            sum += u64::from(us);
        }
        self.out.explained = waits.map(|w| w as f32 / sum.max(1) as f32);
        self.scratch.sort_unstable();
        let s = &self.scratch;
        self.out.percentiles =
            (s.len() >= 10).then(|| [percentile(s, 0.50), percentile(s, 0.95), percentile(s, 0.99), percentile(s, 1.0)]);
        self.scratch.clear();
        self.scratch.extend(self.frames.iter().map(|f| f.0));
        self.scratch.sort_unstable();
        let s = &self.scratch;
        self.out.low_1 = (s.len() >= FOR_ONE).then(|| low(s, 100));
        self.out.low_01 = (s.len() >= FOR_TENTH).then(|| low(s, 1000));
    }
}

/// What a finished benchmark says of its frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Summary {
    pub frames: usize,
    pub seconds: f64,
    pub fps: f32,
    pub low_1: Option<f32>,
    pub low_01: Option<f32>,
    pub percentiles: [f32; 4],
    pub over_100: usize,
}

pub(super) fn summary(frames: &[(u32, Cause)]) -> Option<Summary> {
    if frames.len() < 10 {
        return None;
    }
    let mut s: Vec<u32> = frames.iter().map(|f| f.0).collect();
    let us: u64 = s.iter().map(|&v| u64::from(v)).sum();
    s.sort_unstable();
    Some(Summary {
        frames: s.len(),
        seconds: us as f64 / 1e6,
        fps: (s.len() as f64 * 1e6 / us.max(1) as f64) as f32,
        low_1: (s.len() >= FOR_ONE).then(|| low(&s, 100)),
        low_01: (s.len() >= FOR_TENTH).then(|| low(&s, 1000)),
        percentiles: [percentile(&s, 0.50), percentile(&s, 0.95), percentile(&s, 0.99), percentile(&s, 1.0)],
        over_100: s.iter().filter(|&&v| v > 100_000).count(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(us: u32) -> Frame {
        Frame { us, cause: Cause::Unknown, play: true }
    }

    fn window(times: impl IntoIterator<Item = u32>) -> Window {
        let mut w = Window::new();
        for us in times {
            w.add(frame(us));
            w.typical = {
                w.latest(1_000_000, 16);
                let half = w.scratch.len() / 2;
                *w.scratch.select_nth_unstable(half).1
            };
        }
        w
    }

    #[test]
    fn the_lows_are_the_mean_of_the_slowest_frames() {
        // 990 frames of 20 ms, 9 of 50 and one of 200: the slowest 1% are the ten.
        let mut t = vec![20_000u32; 990];
        t.extend([50_000; 9]);
        t.push(200_000);
        let s = summary(&t.iter().map(|&us| (us, Cause::Unknown)).collect::<Vec<_>>()).unwrap();
        assert!((s.low_1.unwrap() - 1000.0 / 65.0).abs() < 0.01);
        assert!((s.low_01.unwrap() - 5.0).abs() < 0.01);
        assert_eq!(s.percentiles, [20.0, 20.0, 20.0, 200.0]);
        assert_eq!(s.over_100, 1);
        // Too few for a tenth of a percent, then for a percent.
        let few = |n: usize| summary(&vec![(20_000, Cause::Unknown); n]);
        assert_eq!(few(999).unwrap().low_01, None);
        assert_eq!(few(99).unwrap().low_1, None);
        assert_eq!(few(9), None);
    }

    #[test]
    fn the_percentiles_are_of_the_graphs_span_alone() {
        // A 900 ms freeze, then 12 s of 50 ms frames: out of a 10 s span, still in a 30 s one.
        let mut w = window(std::iter::once(900_000).chain(std::iter::repeat_n(50_000, 240)));
        w.slow(10);
        assert_eq!(w.out.percentiles.unwrap()[3], 50.0);
        w.slow(30);
        assert_eq!(w.out.percentiles.unwrap()[3], 900.0);
    }

    #[test]
    fn a_menus_frames_are_not_mixed_with_the_plays() {
        let mut w = window(std::iter::repeat_n(8_000, 500));
        for _ in 0..200 {
            w.add(Frame { us: 60_000, cause: Cause::Unknown, play: false });
        }
        w.slow(10);
        assert_eq!(w.out.percentiles.unwrap()[0], 60.0);
        assert!((w.out.low_1.unwrap() - 1000.0 / 60.0).abs() < 0.01);
    }

    #[test]
    fn steady_slow_frames_are_no_hitches_and_real_pauses_are() {
        let mut t: Vec<u32> = (0..1200u32).map(|i| 55_000 + i * 7919 % 30_000).collect();
        t[600] = 944_000;
        t[900] = 133_000;
        let w = window(t);
        assert_eq!((w.out.hitches, w.out.freezes, w.out.longest_us), (2, 1, 944_000));
        assert_eq!(w.out.last, Some((133_000, Cause::Unknown)));
    }

    #[test]
    fn a_frame_goes_through_the_ring_whole() {
        let f = Frame { us: 61_234, cause: Cause::Memory, play: true };
        let n = published() + 1;
        publish(f);
        // (Another test may publish beside this one; none does today.)
        assert_eq!(read(n), Some(f));
        assert_eq!(read(n + 5), None);
    }
}
