//! The storage workers' slow requests and file reads, told in the log.
//!
//! One is slow when it takes longer than the title's frames do lately: two
//! frames for a whole request, one for its file read. (The limits were 16
//! and 8 ms, shorter than a single frame here, so ordinary reads were called
//! slow 20 to 40 times a minute and a real stall looked like the rest.) The
//! first of a spell is said at once, and so is any at least twice as long as
//! the ones said since; the others are summed up every ten seconds: how many
//! there were, all their time, and the longest.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Whole requests, and the file reads in them. The names are what
/// `package/tools/gpu_stats.py` looks for.
pub(super) static REQUESTS: Slow = Slow::new("storage worker slow request", 2, Duration::from_millis(50));
pub(super) static FILE_READS: Slow = Slow::new("storage worker slow file read", 1, Duration::from_millis(25));

/// The time a spell's later slow ones are gathered for before a line.
const GATHER: Duration = Duration::from_secs(10);
/// The title's frames are counted over so long, in microseconds.
const LOOK_US: u64 = 500_000;

/// One kind of slow line.
pub(super) struct Slow {
    name: &'static str,
    /// Slow is longer than so many of the title's frames ([`limit`]).
    frames: u32,
    floor: Duration,
    spell: Mutex<Spell>,
    /// When the gathered ones are to be said ([`micros`]); `u64::MAX` with
    /// none. An ordinary request reads this and locks nothing.
    tell_at: AtomicU64,
}

impl Slow {
    const fn new(name: &'static str, frames: u32, floor: Duration) -> Slow {
        Slow { name, frames, floor, spell: Mutex::new(Spell::NONE), tell_at: AtomicU64::new(u64::MAX) }
    }

    /// One that took `took` ended at `now`; `what` says which, if it was slow.
    pub(super) fn ended(&self, now: Instant, took: Duration, what: impl FnOnce() -> String) {
        let at = micros(now);
        LATELY.look(at, larp_gpu::frame::current());
        if took < self.floor && at < self.tell_at.load(Relaxed) {
            return;
        }
        let limit = limit(LATELY.mean.load(Relaxed), self.frames, self.floor);
        let mut spell = self.spell.lock().unwrap_or_else(|e| e.into_inner());
        let line = if took >= limit { spell.slow(now, took, limit, what()) } else { spell.due(now) };
        self.tell_at.store(spell.tell_at().map_or(u64::MAX, micros), Relaxed);
        drop(spell);
        if let Some(line) = line {
            tracing::info!("{}: {line}", self.name);
        }
    }
}

/// Microseconds since the first call in this run, and one.
fn micros(now: Instant) -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    now.saturating_duration_since(*START.get_or_init(|| now)).as_micros() as u64 + 1
}

/// How long is slow: `frames` of the title's frames of `mean_us`; at least
/// `floor`, so a high frame rate makes no ordinary read slow, and at most
/// five times that, so a low one hides no stall. With no frame lately, the
/// floor.
fn limit(mean_us: u64, frames: u32, floor: Duration) -> Duration {
    (Duration::from_micros(mean_us) * frames).clamp(floor, floor * 5)
}

/// The title's mean frame time lately, counted by whichever worker ends
/// something half a second after the last count.
struct Lately {
    /// When the frames were last counted ([`micros`]; 0 never), and how many
    /// had begun.
    at: AtomicU64,
    frames: AtomicU64,
    /// Their mean over the time before that, in microseconds; 0 with none.
    mean: AtomicU64,
}

static LATELY: Lately = Lately { at: AtomicU64::new(0), frames: AtomicU64::new(0), mean: AtomicU64::new(0) };

impl Lately {
    fn look(&self, now: u64, frames: u64) {
        let at = self.at.load(Relaxed);
        if at != 0 && now.saturating_sub(at) < LOOK_US {
            return;
        }
        if self.at.compare_exchange(at, now, Relaxed, Relaxed).is_err() {
            return;
        }
        let begun = frames.saturating_sub(self.frames.swap(frames, Relaxed));
        let mean = if at == 0 || begun == 0 { 0 } else { (now - at) / begun };
        self.mean.store(mean, Relaxed);
    }
}

/// The slow ones of one kind since the last line.
struct Spell {
    /// When the last line was said, and the longest one said at once or in a
    /// sum since the last quiet time.
    said: Option<Instant>,
    loudest: Duration,
    /// Not said yet: how many, all their time, the longest and which.
    count: u32,
    total: Duration,
    worst: Duration,
    what: String,
}

impl Spell {
    const NONE: Spell = Spell {
        said: None,
        loudest: Duration::ZERO,
        count: 0,
        total: Duration::ZERO,
        worst: Duration::ZERO,
        what: String::new(),
    };

    /// When the gathered ones are to be said.
    fn tell_at(&self) -> Option<Instant> {
        self.said.filter(|_| self.count != 0).map(|at| at + GATHER)
    }

    /// A slow one, over `limit`: the line to say now, if any.
    fn slow(&mut self, now: Instant, took: Duration, limit: Duration, what: String) -> Option<String> {
        let quiet = self.count == 0 && self.said.is_none_or(|at| now.saturating_duration_since(at) >= GATHER);
        if quiet || took >= self.loudest * 2 {
            // The gathered ones keep their own time to be said at.
            if self.count == 0 {
                self.said = Some(now);
            }
            self.loudest = took;
            return Some(format!("{what} (over {} ms)", limit.as_millis()));
        }
        self.count += 1;
        self.total += took;
        if took > self.worst {
            (self.worst, self.what) = (took, what);
        }
        self.due(now)
    }

    /// The sum of the gathered ones, once their time has come.
    fn due(&mut self, now: Instant) -> Option<String> {
        let at = self.said.filter(|_| self.tell_at().is_some_and(|tell| now >= tell))?;
        let line = format!(
            "{} more in {:.0} s, {} ms in all, the longest: {}",
            self.count,
            now.saturating_duration_since(at).as_secs_f64(),
            self.total.as_millis(),
            self.what
        );
        *self = Spell { said: Some(now), loudest: self.worst, ..Spell::NONE };
        Some(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn slow_is_longer_than_the_titles_frames() {
        // The mean frame time, two frames for a request, one for a read.
        for (frame_us, request, read) in [
            (0, 50, 25),         // no frame lately
            (8_333, 50, 25),     // 120 frames a second
            (16_667, 50, 25),    // 60
            (33_333, 66, 33),    // 30
            (62_500, 125, 62),   // 16
            (100_000, 200, 100), // 10
            (250_000, 250, 125), // 4
            (3_000_000, 250, 125),
        ] {
            assert_eq!(limit(frame_us, 2, ms(50)).as_millis(), request, "request at {frame_us} us");
            assert_eq!(limit(frame_us, 1, ms(25)).as_millis(), read, "read at {frame_us} us");
        }
    }

    #[test]
    fn the_frames_are_counted_over_half_a_second() {
        let lately = Lately { at: AtomicU64::new(0), frames: AtomicU64::new(0), mean: AtomicU64::new(0) };
        let mean = || lately.mean.load(Relaxed);
        // The first call knows no time before it.
        lately.look(1, 1000);
        assert_eq!(mean(), 0);
        lately.look(400_001, 1010);
        assert_eq!(mean(), 0, "too soon");
        lately.look(500_001, 1008);
        assert_eq!(mean(), 62_500);
        lately.look(500_002, 5000);
        assert_eq!(mean(), 62_500);
        // A long time with no storage work: the mean of all of it.
        lately.look(10_500_001, 1308);
        assert_eq!(mean(), 33_333);
        // No frame at all (a loading screen): none known.
        lately.look(11_500_001, 1308);
        assert_eq!(mean(), 0);
    }

    /// What a run says of slow ones at (milliseconds, how long), in their
    /// order, with other work ending every 100 ms.
    fn said(slow: &[(u64, u64)], until: u64) -> Vec<(u64, String)> {
        let start = Instant::now();
        let mut spell = Spell::NONE;
        let mut lines = Vec::new();
        let mut slow = slow.iter().peekable();
        for now in 0..=until {
            let at = start + ms(now);
            while let Some((_, took)) = slow.next_if(|(when, _)| *when == now) {
                lines.extend(spell.slow(at, ms(*took), ms(50), format!("one of {took}")).map(|l| (now, l)));
            }
            if now % 100 == 0 {
                lines.extend(spell.due(at).map(|l| (now, l)));
            }
        }
        assert_eq!(slow.next(), None, "out of order, or too late");
        lines
    }

    #[test]
    fn the_first_is_said_at_once_and_the_rest_summed_up() {
        let lines = said(&[(1000, 60), (2000, 70), (3000, 90), (4000, 55)], 60_000);
        assert_eq!(
            lines,
            [
                (1000, "one of 60 (over 50 ms)".to_owned()),
                (11_000, "3 more in 10 s, 215 ms in all, the longest: one of 90".to_owned()),
            ]
        );
        // Alone, each after a quiet time: each its own line, nothing more.
        let lines = said(&[(1000, 60), (12_000, 60), (30_000, 60)], 60_000);
        assert_eq!(lines.iter().map(|l| l.0).collect::<Vec<_>>(), [1000, 12_000, 30_000]);
    }

    /// A stall in the middle of a spell is not kept for its sum: one twice
    /// as long as what was said is said at once, and the sum keeps its time.
    #[test]
    fn a_stall_is_never_kept_back() {
        let lines = said(&[(1000, 60), (2000, 70), (3000, 400), (3001, 500), (4000, 900)], 60_000);
        assert_eq!(
            lines,
            [
                (1000, "one of 60 (over 50 ms)".to_owned()),
                (3000, "one of 400 (over 50 ms)".to_owned()),
                (4000, "one of 900 (over 50 ms)".to_owned()),
                (11_000, "2 more in 10 s, 570 ms in all, the longest: one of 500".to_owned()),
            ]
        );
    }

    /// The worst case, slow ones without an end: a line every ten seconds,
    /// and every slow one is in one of them.
    #[test]
    fn lines_are_few_and_count_every_slow_one() {
        let slow: Vec<(u64, u64)> = (0..6000).map(|n| (n * 10, 50 + n * 37 % 100)).collect();
        let lines = said(&slow, 80_000);
        assert!(lines.len() <= 2 + 60 / 10 + 1, "{lines:?}");
        let more: u64 = lines
            .iter()
            .filter_map(|(_, l)| l.split_once(" more in ")?.0.parse::<u64>().ok())
            .sum();
        let alone = lines.iter().filter(|(_, l)| l.contains("(over")).count() as u64;
        assert_eq!(more + alone, 6000);
        // All the time is in them too.
        let all: u64 = slow.iter().map(|s| s.1).sum();
        let told: u64 = lines
            .iter()
            .map(|(_, l)| match l.split_once(" s, ") {
                Some((_, rest)) => rest.split_once(" ms in all").expect("a sum").0.parse::<u64>().unwrap(),
                None => l.trim_start_matches("one of ").split(' ').next().unwrap().parse::<u64>().unwrap(),
            })
            .sum();
        assert_eq!(told, all);
    }
}
