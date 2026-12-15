//! The texture pace (the option `texture_pace`, off by default): the title's
//! texture detail upgrades a frame, raised with the frame time.
//!
//! The title puts the sharper textures of its models in place a few at a
//! time: its streamer counts the textures it has put in place in a frame, and
//! once the count reaches `texture_upgrades_a_frame` ([`KEY`], its own number
//! is 5) the rest wait for a later frame. The number is made for the
//! console's 30 frames a second, 150 a second. At 16 frames a second the same
//! number allows 80, so textures that are long read sharpen half as fast
//! while driving. The pace raises the number with the mean frame time, for as
//! many a second as at 30 frames a second: never below what the profile or
//! the title gives, at most [`TIMES`] times that and [`MOST`] a frame.
//!
//! The number reaches the title the way a change in the menu does
//! (`super::hand_over`: a copy of its settings block through its settings
//! manager's set, at the manager's own point of the frame). The title then
//! applies the whole block again, so only a change that matters is handed
//! over: a look at the mean once a second, a dead band around the number the
//! title has, and two looks in a row that ask for more, or five that ask for
//! less.
//!
//! Plan: nobody has seen this in the game. The same drive with the option off
//! and on, at the same frame rate, decides: on by default if surfaces sharpen
//! sooner and no frame gets longer for it, else this file and its row go.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Instant;

/// The option whose number is paced, a whole number in the title's block.
pub(super) const KEY: &str = "texture_upgrades_a_frame";

/// A frame at the console's 30 frames a second, in milliseconds.
const CONSOLE_MS: f64 = 1000.0 / 30.0;
/// The most upgrades a frame the pace asks for.
const MOST: f64 = 20.0;
/// The most times the base the pace asks for.
const TIMES: f64 = 4.0;
/// A longer frame is a loading screen, a pause or a hitch, and not counted.
const LONGEST_MS: f64 = 250.0;
/// One look at the mean for so much counted time.
const LOOK_MS: f64 = 1000.0;
/// Looks in a row that ask for more before the number is raised, and for
/// less before it is lowered.
const RAISE_AFTER: u32 = 2;
const LOWER_AFTER: u32 = 5;

/// The upgrades a frame that give `base` at 30 frames a second for frames of
/// `mean_ms`, not rounded.
fn asked(base: u32, mean_ms: f64) -> f64 {
    let base = f64::from(base);
    (base * (mean_ms / CONSOLE_MS).clamp(1.0, TIMES)).min(MOST).max(base)
}

/// The number a look at `mean_ms` asks for where the title has `current`.
/// The dead band is a fifth of `current` (three quarters at least, so a
/// number just rounded to stays), and the base is gone back to as soon as
/// less than a tenth over it is asked for.
fn step(current: u32, base: u32, mean_ms: f64) -> u32 {
    let current = current.max(base);
    let asked = asked(base, mean_ms);
    if current > base && asked <= f64::from(base) * 1.1 {
        return base;
    }
    if (asked - f64::from(current)).abs() < (f64::from(current) * 0.2).max(0.75) {
        return current;
    }
    asked.round() as u32
}

/// What was seen of the title's frames.
struct Frames {
    /// The frame count and the time of the last call that found a new frame.
    last: Option<(u64, Instant)>,
    /// The frames counted since the last look, and their milliseconds.
    count: u64,
    ms: f64,
    /// The mean frame time, in milliseconds: half the last look's, half what
    /// it was before. 0 before the first look.
    mean: f64,
    /// Looks in a row that asked for more, and for less.
    more: u32,
    less: u32,
}

impl Frames {
    const NONE: Frames = Frames { last: None, count: 0, ms: 0.0, mean: 0.0, more: 0, less: 0 };

    /// A call at the title's frame number `frame`; true when the mean is new,
    /// at most once a second. Several calls in a frame are one; a call after
    /// several frames takes their mean.
    fn seen(&mut self, frame: u64, now: Instant) -> bool {
        let Some((was, at)) = self.last else {
            self.last = Some((frame, now));
            return false;
        };
        if frame == was {
            return false;
        }
        self.last = Some((frame, now));
        let frames = frame.wrapping_sub(was);
        let ms = now.saturating_duration_since(at).as_secs_f64() * 1000.0;
        if ms / frames as f64 > LONGEST_MS {
            return false;
        }
        self.count += frames;
        self.ms += ms;
        if self.ms < LOOK_MS {
            return false;
        }
        let mean = self.ms / self.count as f64;
        self.mean = if self.mean == 0.0 { mean } else { (self.mean + mean) / 2.0 };
        (self.count, self.ms) = (0, 0.0);
        true
    }

    /// The number to have after a look, where the title has `current`.
    fn look(&mut self, current: u32, base: u32) -> u32 {
        let to = step(current, base, self.mean);
        (self.more, self.less) = match to.cmp(&current) {
            std::cmp::Ordering::Greater => (self.more + 1, 0),
            std::cmp::Ordering::Less => (0, self.less + 1),
            std::cmp::Ordering::Equal => (0, 0),
        };
        if self.more < RAISE_AFTER && self.less < LOWER_AFTER {
            return current;
        }
        (self.more, self.less) = (0, 0);
        to
    }
}

static ON: AtomicBool = AtomicBool::new(false);
/// What the profile or the title gives; 0 before the title's first apply (and
/// for a number below 1, which is not paced).
static BASE: AtomicU32 = AtomicU32::new(0);
/// What the pace asks for; 0 nothing yet. Below the base it is the base.
static WANTED: AtomicU32 = AtomicU32::new(0);
/// What the title was last given, through a block of its own or ours; 0
/// before the title's first apply.
static GIVEN: AtomicU32 = AtomicU32::new(0);
/// The raised numbers given in this run, bit n for n ([`MOST`] < 32): a block
/// the title copies from its current one carries one of them.
static RAISED: AtomicU32 = AtomicU32::new(0);
/// Locked once a frame by the title's thread that asks the settings manager
/// ([`ask`]), and by the menu, which may hold the settings' lock: nothing is
/// locked while this is held.
static FRAMES: Mutex<Frames> = Mutex::new(Frames::NONE);

fn frames() -> std::sync::MutexGuard<'static, Frames> {
    FRAMES.lock().unwrap_or_else(|e| e.into_inner())
}

/// Turns the pace on or off (the option `texture_pace`). Off gives the title
/// the base back at the next [`ask`].
pub(super) fn set(on: bool) {
    if ON.swap(on, Relaxed) != on {
        *frames() = Frames::NONE;
        WANTED.store(0, Relaxed);
    }
}

/// The number the title should have now.
fn now() -> u32 {
    let wanted = if ON.load(Relaxed) { WANTED.load(Relaxed) } else { 0 };
    wanted.max(BASE.load(Relaxed))
}

/// Whether the title has another number than it should.
pub(super) fn due() -> bool {
    GIVEN.load(Relaxed) != now()
}

/// Once a frame, at the settings manager's condition: the frame is counted
/// while the pace is on. True when a number is to be handed over.
pub(super) fn ask() -> bool {
    let base = BASE.load(Relaxed);
    if ON.load(Relaxed) && base != 0 {
        let mut frames = frames();
        if frames.seen(larp_gpu::frame::current(), Instant::now()) {
            WANTED.store(frames.look(now(), base), Relaxed);
        }
    }
    due()
}

/// The number for a block of the title's where the profile or the title gives
/// `base`; it counts as given. Another base starts the pace anew.
pub(super) fn over(base: f64) -> f64 {
    let whole = base as u32;
    if BASE.swap(whole, Relaxed) != whole {
        WANTED.store(0, Relaxed);
    }
    let v = now();
    GIVEN.store(v, Relaxed);
    if v <= whole {
        return base;
    }
    RAISED.fetch_or(1 << v.min(31), Relaxed);
    f64::from(v)
}

/// Whether a number found in a block of the title's may be one this run
/// raised: then it says nothing about the title's own.
pub(super) fn raised(v: f64) -> bool {
    (0.0..32.0).contains(&v) && RAISED.load(Relaxed) & (1 << v as u32) != 0
}

/// Why the title is given the number, for the log.
pub(super) fn why() -> String {
    if !ON.load(Relaxed) {
        return "texture_pace off".to_owned();
    }
    format!(
        "texture_pace: {} at 30 frames a second, the frames take {:.1} ms",
        BASE.load(Relaxed),
        frames().mean
    )
}

/// How the pace stands, for the menu. `live`: the title's settings manager is
/// asked every frame in this run.
pub(super) fn status(live: bool) -> String {
    if !ON.load(Relaxed) {
        return String::new();
    }
    if !live {
        return "does nothing in this run: the title's settings manager is not hooked".to_owned();
    }
    let mean = frames().mean;
    if mean == 0.0 {
        return "waits for the title's frames".to_owned();
    }
    format!("{} a frame now ({} at 30 frames a second), frames of {mean:.0} ms", now(), BASE.load(Relaxed))
}

/// The pace's globals as a test found them, put back however it ends. The
/// test must hold `super::test_globals()`.
#[cfg(test)]
pub(super) struct Globals(bool, [u32; 4]);

#[cfg(test)]
impl Globals {
    /// Off, with no block seen.
    pub(super) fn fresh() -> Self {
        let all = [&BASE, &WANTED, &GIVEN, &RAISED].map(|a| a.swap(0, Relaxed));
        *frames() = Frames::NONE;
        Self(ON.swap(false, Relaxed), all)
    }

    /// The mean frame time, as if the looks had found it, and one look more:
    /// true if a number is to be handed over.
    pub(super) fn looked(&self, mean_ms: f64) -> bool {
        let mut frames = frames();
        frames.mean = mean_ms;
        WANTED.store(frames.look(now(), BASE.load(Relaxed)), Relaxed);
        due()
    }
}

#[cfg(test)]
impl Drop for Globals {
    fn drop(&mut self) {
        ON.store(self.0, Relaxed);
        for (a, v) in [&BASE, &WANTED, &GIVEN, &RAISED].into_iter().zip(self.1) {
            a.store(v, Relaxed);
        }
        *frames() = Frames::NONE;
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{Frames, LOWER_AFTER, asked, step};

    fn at_fps(fps: f64) -> f64 {
        1000.0 / fps
    }

    /// The number for steady frames where the title has its base.
    #[test]
    fn as_many_a_second_as_on_the_console() {
        for (fps, upgrades) in [(60.0, 5), (30.0, 5), (20.0, 8), (16.0, 9), (10.0, 15), (7.5, 20), (4.0, 20)] {
            assert_eq!(step(5, 5, at_fps(fps)), upgrades, "{fps} frames a second");
        }
        // The same a second, within the rounding: 150.
        for fps in [10.0, 16.0, 20.0, 30.0] {
            let a_second = f64::from(step(5, 5, at_fps(fps))) * fps;
            assert!((a_second - 150.0).abs() <= 10.0, "{a_second} a second at {fps}");
        }
    }

    #[test]
    fn never_below_the_base_nor_above_twenty() {
        for base in [1, 2, 5, 10, 20, 40] {
            for ms in 1..1000 {
                let ms = f64::from(ms);
                let n = asked(base, ms);
                assert!(n >= f64::from(base) && n <= f64::from(base.max(20)), "{base} at {ms} ms: {n}");
                for current in 0..=40 {
                    assert!(step(current, base, ms) >= base, "{base} at {ms} ms from {current}");
                }
            }
        }
        // The profile's own number may be above the pace's most: it stays.
        assert_eq!(step(40, 40, at_fps(10.0)), 40);
        assert_eq!(step(20, 20, at_fps(10.0)), 20);
        assert_eq!(step(10, 10, at_fps(10.0)), 20);
    }

    /// A number the pace settled on is kept for frames a little shorter or
    /// longer, and at 30 frames a second the base comes back.
    #[test]
    fn a_dead_band_keeps_the_number() {
        for base in [1, 2, 5, 10] {
            for ms in 1..1000 {
                let ms = f64::from(ms) / 2.0;
                let settled = step(base, base, ms);
                assert_eq!(step(settled, base, at_fps(30.0)), base, "{base} after {ms} ms");
                if settled == base {
                    continue;
                }
                for around in [0.95, 1.0, 1.05] {
                    assert_eq!(step(settled, base, ms * around), settled, "{base} at {ms} ms, then {around} of it");
                }
            }
        }
    }

    /// Frames of `ms` milliseconds for `seconds`, as the title's thread sees
    /// them; the numbers the title was given.
    struct Run {
        frames: Frames,
        frame: u64,
        now: Instant,
        current: u32,
        given: Vec<u32>,
    }

    impl Run {
        fn new() -> Self {
            Run { frames: Frames::NONE, frame: 0, now: Instant::now(), current: 5, given: Vec::new() }
        }

        fn drive(&mut self, seconds: f64, ms: impl Fn(u64) -> f64) {
            let mut left = seconds * 1000.0;
            while left > 0.0 {
                let took = ms(self.frame);
                left -= took;
                self.frame += 1;
                self.now += Duration::from_secs_f64(took / 1000.0);
                // The manager's condition may be asked more than once a frame.
                for _ in 0..2 {
                    if self.frames.seen(self.frame, self.now) {
                        let to = self.frames.look(self.current, 5);
                        if to != self.current {
                            self.given.push(to);
                            self.current = to;
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_steady_rate_is_followed_once() {
        for (fps, given) in [(60.0, vec![]), (30.0, vec![]), (19.0, vec![8]), (16.0, vec![9]), (10.0, vec![15])] {
            let mut run = Run::new();
            run.drive(120.0, |_| at_fps(fps));
            assert_eq!(run.given, given, "{fps} frames a second");
        }
        // Back at 30 frames a second the base comes back, not at once.
        let mut run = Run::new();
        run.drive(30.0, |_| at_fps(16.0));
        run.drive(f64::from(LOWER_AFTER) - 1.5, |_| at_fps(30.0));
        assert_eq!(run.given, [9], "a few quick seconds change nothing");
        run.drive(30.0, |_| at_fps(30.0));
        assert_eq!(run.current, 5);
        assert!(run.given.len() <= 3, "{:?}", run.given);
    }

    /// Frame times that swing around the edge of a number, from frame to
    /// frame and from second to second, do not change it back and forth.
    #[test]
    fn it_does_not_flap() {
        // 40 ms is where 5 becomes 6.
        for (low, high) in [(38.0, 42.0), (30.0, 50.0), (45.0, 75.0), (55.0, 70.0), (20.0, 120.0)] {
            let mut by_frame = Run::new();
            by_frame.drive(600.0, |n| if n % 2 == 0 { low } else { high });
            assert!(by_frame.given.len() <= 2, "{low}/{high} by frame: {:?}", by_frame.given);
            // Waves of about three seconds.
            let mut by_wave = Run::new();
            by_wave.drive(600.0, |n| if (n / 64) % 2 == 0 { low } else { high });
            assert!(by_wave.given.len() <= 24, "{low}/{high} in waves: {:?}", by_wave.given);
        }
    }

    /// Loading screens, pauses and hitches: frames over 250 ms count for
    /// nothing, whether the condition is asked during them or not.
    #[test]
    fn long_frames_do_not_push_it_up() {
        let mut run = Run::new();
        run.drive(60.0, |_| at_fps(30.0));
        run.drive(120.0, |_| 260.0);
        run.drive(60.0, |_| 4000.0);
        assert_eq!(run.given, [0u32; 0]);
        // One hitch of 0.7 s every two seconds of 30 frames a second.
        run.drive(120.0, |n| if n % 60 == 0 { 700.0 } else { at_fps(30.0) });
        assert_eq!(run.given, [0u32; 0]);
        // A pause with no call at all, then 30 frames a second again.
        run.now += Duration::from_secs(300);
        run.drive(20.0, |_| at_fps(30.0));
        assert_eq!(run.given, [0u32; 0]);
        // Several frames between two calls count by their mean.
        let mut frames = Frames::NONE;
        let start = Instant::now();
        assert!(!frames.seen(10, start));
        assert!(frames.seen(40, start + Duration::from_millis(1500)));
        assert_eq!(frames.mean.round(), 50.0);
    }

    /// The mean is looked at once a second at most.
    #[test]
    fn one_look_a_second() {
        let mut frames = Frames::NONE;
        let start = Instant::now();
        let mut looks = Vec::new();
        for n in 0..1000u64 {
            let t = Duration::from_millis(17 * n);
            if frames.seen(n, start + t) {
                looks.push(t);
            }
        }
        assert!(looks.len() >= 15, "{looks:?}");
        assert!(looks.windows(2).all(|w| w[1] - w[0] >= Duration::from_secs(1)), "{looks:?}");
    }
}
