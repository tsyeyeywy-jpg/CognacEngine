//! How neural rendering shares the card with the frame that is drawn beside it.
//!
//! The model works on the last picture while the card draws the next one, on a queue of its own. Three then want the same units and the same memory:
//! the model, the next frame on the graphics queue, and the next frame's Ray Reconstruction on its queue. On an RTX 3060 at 1600x900 the model took
//! 33 to 40 ms that way, alone 14, and a frame was 26 ms shorter without it: a third of its price is the crowd. What helps depends on the card, the
//! sizes and how long the engine's own frame is, so it is not laid down here but measured, once the game runs evenly:
//!
//! - [`Way::First`]: the model's queue goes before the others, as before 2.4.5;
//! - [`Way::Even`]: it is one among them, so the graphics queue is not pushed aside;
//! - [`Way::Behind`]: as that, and Ray Reconstruction only begins when the model is through with the picture before. Both fill the same units, and take
//!   longer beside each other than one behind the other;
//! - [`Way::Alone`]: as that, and the next frame's own work only begins when the model is through as well. In a trace of 3,148 frames in the city (RTX 3060,
//!   1600x900, model at three quarters) Ray Reconstruction took 34 ms beside the graphics queue and 16 with it idle, the model 31 and 20, and what the
//!   graphics queue did meanwhile took 2.4 times as long as alone: one behind the other that is some 65 ms of work in place of 74. Whether it comes to
//!   that is for the measurement to say.
//!
//! Each has its turns of [`SETTLES`] + [`COUNTS`] frames, forwards and backwards, so that a road that gets busier counts for all alike. Another than
//! the first is only taken where it was shorter in most rounds and by [`BETTER`] on the whole. It is the same work in every way, to the last bit of the
//! picture: only when each part of it runs is different.
//!
//! `LARP_PC_NR_SHARE=first`, `even`, `behind` or `alone`: that one, and nothing is measured.
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{ID3D12CommandQueue, ID3D12Fence};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Way {
    First,
    Even,
    Behind,
    Alone,
}

const WAYS: [Way; 4] = [Way::First, Way::Even, Way::Behind, Way::Alone];
/// One round.
const ORDER: [usize; 2 * WAYS.len()] = [0, 1, 2, 3, 3, 2, 1, 0];
const ROUNDS: usize = 4;
/// Frames after a change that say nothing: those before it are still on the card.
const SETTLES: u32 = 5;
const COUNTS: u32 = 10;
/// So many frames without a break come before it begins.
const CALM: u32 = 120;
/// A frame longer than this is a break (something loads, a menu), and the turn begins anew.
const BREAK: Duration = Duration::from_millis(250);
/// After so many breaks it is left for later.
const BREAKS: u32 = 8;
/// How much shorter a frame must be for another way than the first.
const BETTER: f64 = 0.985;
/// Frames that are no longer than this times what the player's limit makes them say nothing: it is the limit that was measured. Then it is tried again
/// after so many frames.
const LIMITED: f64 = 1.02;
const LATER: u32 = 1500;

/// What a result holds for: the sizes of the picture, of the model's work and of what the engine draws, and whether rays are rebuilt.
pub(super) type For = ([u32; 2], [u32; 2], [u32; 2], bool);

/// Turns that are over, and the one that goes on.
#[derive(Default)]
struct Trial {
    turn: usize,
    frames: u32,
    breaks: u32,
    now: Vec<f64>,
    /// Of every round the times of each way.
    times: [[Vec<f64>; WAYS.len()]; ROUNDS],
}

/// The mean without the longest and the shortest tenth.
fn mean(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    let off = times.len() / 10;
    let kept = &times[off..times.len() - off];
    kept.iter().sum::<f64>() / kept.len().max(1) as f64
}

impl Trial {
    fn way(&self) -> usize {
        ORDER[self.turn % ORDER.len()]
    }

    /// A frame took `time`. Whether that was the last one.
    fn frame(&mut self, time: Duration) -> bool {
        if time > BREAK {
            (self.frames, self.breaks) = (0, self.breaks + 1);
            self.now.clear();
            return false;
        }
        self.frames += 1;
        if self.frames > SETTLES {
            self.now.push(time.as_secs_f64() * 1000.0);
        }
        if self.frames == SETTLES + COUNTS {
            let way = self.way();
            let now = std::mem::take(&mut self.now);
            self.times[self.turn / ORDER.len()][way].extend(now);
            (self.turn, self.frames) = (self.turn + 1, 0);
        }
        self.turn == ORDER.len() * ROUNDS
    }

    /// The best way, and the milliseconds of a frame in each.
    fn result(self) -> (Way, [f64; WAYS.len()]) {
        let rounds = self.times.map(|round| round.map(mean));
        let all: [f64; WAYS.len()] = std::array::from_fn(|way| rounds.iter().map(|r| r[way]).sum::<f64>() / ROUNDS as f64);
        let won = |way: usize| rounds.iter().filter(|r| r[way] < r[0]).count() * 4 >= ROUNDS * 3 && all[way] < all[0] * BETTER;
        let best = (1..WAYS.len()).filter(|&way| won(way)).min_by(|&a, &b| all[a].total_cmp(&all[b]));
        (WAYS[best.unwrap_or(0)], all)
    }
}

/// The way there is, and the trial that looks for it.
struct Shares {
    of: Option<For>,
    way: Way,
    /// Frames in a row without a break, and how many there must be.
    calm: u32,
    wants: u32,
    last: Option<Instant>,
    trial: Option<Trial>,
    done: bool,
}

impl Shares {
    const fn new() -> Shares {
        Shares { of: None, way: Way::First, calm: 0, wants: CALM, last: None, trial: None, done: false }
    }

    /// A frame for `of` is there `now`, and none may be shorter than `least` milliseconds: how its picture goes to the model, and what there is to say.
    fn frame(&mut self, of: For, now: Instant, least: f64) -> (Way, Option<String>) {
        let time = self.last.replace(now).map(|last| now.saturating_duration_since(last));
        if self.of != Some(of) {
            *self = Shares { of: Some(of), last: Some(now), ..Shares::new() };
            return (self.way, None);
        }
        let Some(time) = time.filter(|_| !self.done) else { return (self.way, None) };
        let mut says = None;
        match &mut self.trial {
            None => {
                self.calm = if time > BREAK { 0 } else { self.calm + 1 };
                if self.calm >= self.wants {
                    self.trial = Some(Trial::default());
                }
            }
            Some(trial) => {
                if trial.frame(time) {
                    let (way, [first, even, behind, alone]) = self.trial.take().map(Trial::result).unwrap_or((Way::First, [0.0; WAYS.len()]));
                    if first.min(even).min(behind).min(alone) <= least * LIMITED {
                        // (If there is one that keeps to the limit better than the first it is taken until then.)
                        (self.way, self.calm, self.wants) = (way, 0, LATER);
                        return (self.way, None);
                    }
                    (self.way, self.done) = (way, true);
                    says = Some(format!("a frame took {first:.1} ms with the model first, {even:.1} ms evenly, {behind:.1} ms with Ray Reconstruction behind it, {alone:.1} ms with one behind the other: {way:?} from here on"));
                } else if trial.breaks > BREAKS {
                    (self.trial, self.calm) = (None, 0);
                }
            }
        }
        (self.trial.as_ref().map_or(self.way, |t| WAYS[t.way()]), says)
    }
}

fn named(said: Option<&str>) -> Option<Way> {
    match said?.trim().to_ascii_lowercase().as_str() {
        "first" | "0" | "off" | "false" | "no" => Some(Way::First),
        "even" => Some(Way::Even),
        "behind" => Some(Way::Behind),
        "alone" => Some(Way::Alone),
        _ => None,
    }
}

/// How the model is to work on the frame that is there now. Once for each.
pub(super) fn frame(of: For) -> Way {
    static NAMED: OnceLock<Option<Way>> = OnceLock::new();
    static SHARES: Mutex<Shares> = Mutex::new(Shares::new());
    if let Some(way) = *NAMED.get_or_init(|| named(std::env::var("LARP_PC_NR_SHARE").ok().as_deref())) {
        return way;
    }
    let least = super::frames::most().map_or(0.0, |most| 1000.0 / f64::from(most.max(1)));
    let (way, says) = SHARES.lock().unwrap_or_else(PoisonError::into_inner).frame(of, Instant::now(), least);
    if let Some(says) = says {
        tracing::info!("neural rendering: its share of the card, picture {:?}, model {:?}, drawn {:?}: {says}", of.0, of.1, of.2);
    }
    way
}

/// What the next Ray Reconstruction goes behind: the model's list, which is on its queue already.
static AHEAD: Mutex<Option<(ID3D12Fence, u64)>> = Mutex::new(None);

pub(super) fn is_ahead(list: Option<(&ID3D12Fence, u64)>) {
    *AHEAD.lock().unwrap_or_else(PoisonError::into_inner) = list.map(|(fence, n)| (fence.clone(), n));
}

/// Ray Reconstruction is about to go to `queue`.
pub(super) fn goes_behind(queue: &ID3D12CommandQueue) {
    if let Some((fence, n)) = AHEAD.lock().unwrap_or_else(PoisonError::into_inner).take() {
        // SAFETY: a fence that is kept until here; its signal is on its queue, which waits for nothing that comes behind this.
        let _ = unsafe { queue.Wait(&fence, n) };
    }
}

/// The engine's `queue` goes on with the next frame behind the model's list, which is on its queue already.
pub(super) fn lets_go_first(queue: &ID3D12CommandQueue, (fence, n): (&ID3D12Fence, u64)) {
    // SAFETY: a fence that lives as long as the window's lists; its signal is on its queue, which waits for nothing that comes behind this: the end of the
    // frame it works on, and what the window showed before.
    let _ = unsafe { queue.Wait(fence, n) };
}

#[cfg(test)]
mod tests {
    use super::*;

    const OF: For = ([1600, 900], [1200, 676], [1072, 608], true);

    /// Plays until it has settled, with so many milliseconds a frame in each way. (The frames a change meets on the card still take the old way's time.)
    fn plays(shares: &mut Shares, times: [f64; 4], mut more: impl FnMut(u32) -> f64) -> (Way, Option<String>, u32) {
        let (mut now, mut ways) = (Instant::now(), [Way::First; 3]);
        for n in 0..2000 {
            let (way, says) = shares.frame(OF, now, 0.0);
            if says.is_some() {
                return (way, says, n);
            }
            ways = [way, ways[0], ways[1]];
            now += Duration::from_secs_f64((times[ways[2] as usize] + more(n)) / 1000.0);
        }
        (shares.way, None, 2000)
    }

    #[test]
    fn the_quickest_way_is_taken_and_kept() {
        let all = [
            ([83.0, 79.0, 76.0, 78.0], Way::Behind),
            ([74.0, 73.7, 72.3, 65.0], Way::Alone),
            ([48.0, 45.0, 47.0, 51.0], Way::Even),
            ([40.0, 44.0, 46.0, 49.0], Way::First),
            ([40.0, 39.8, 39.7, 39.6], Way::First),
        ];
        for (times, way) in all {
            let mut shares = Shares::new();
            // Frames are uneven, and the road gets busier.
            let (found, says, n) = plays(&mut shares, times, |n| f64::from(n * 7919 % 13) - 6.0 + f64::from(n) * 0.01);
            assert_eq!(found, way, "{times:?}: {says:?}");
            assert!(n < 900, "{n}");
            let later = Instant::now() + Duration::from_secs(600);
            assert_eq!(shares.frame(OF, later, 0.0), (way, None));
        }
    }

    #[test]
    fn breaks_do_not_count_and_another_size_is_another_case() {
        let mut shares = Shares::new();
        let (found, says, _) = plays(&mut shares, [60.0, 55.0, 58.0, 59.0], |n| if n % 97 == 0 { 400.0 } else { 0.0 });
        // (Calm is asked for first, which it never is here.)
        assert_eq!((found, says), (Way::First, None));
        let (found, ..) = plays(&mut shares, [60.0, 55.0, 58.0, 59.0], |n| if n > 230 && n % 97 == 0 { 400.0 } else { 0.0 });
        assert_eq!(found, Way::Even);
        let other = ([1600, 900], [1200, 676], [1600, 900], true);
        assert_eq!(shares.frame(other, Instant::now(), 0.0), (Way::First, None));
        assert!(!shares.done && shares.calm == 0);
    }

    #[test]
    fn it_goes_back_to_the_first_when_the_game_keeps_stopping() {
        let (mut shares, mut now) = (Shares::new(), Instant::now());
        for _ in 0..CALM + 3 {
            shares.frame(OF, now, 0.0);
            now += Duration::from_millis(50);
        }
        assert!(shares.trial.is_some());
        for _ in 0..=BREAKS {
            now += BREAK * 2;
            shares.frame(OF, now, 0.0);
        }
        assert!(shares.trial.is_none() && !shares.done && shares.way == Way::First);
    }

    #[test]
    fn a_limit_that_is_kept_settles_nothing() {
        let (mut shares, mut now) = (Shares::new(), Instant::now());
        let frames = CALM + (SETTLES + COUNTS) * (ORDER.len() * ROUNDS) as u32 + 10;
        for _ in 0..frames {
            assert_eq!(shares.frame(OF, now, 50.0).1, None);
            now += Duration::from_millis(50);
        }
        assert!(!shares.done && shares.trial.is_none() && shares.wants == LATER && shares.way == Way::First);
    }

    #[test]
    fn the_switch_names_one() {
        assert_eq!(["first", "0", " Even ", "behind", "ALONE"].map(|v| named(Some(v))), [Some(Way::First), Some(Way::First), Some(Way::Even), Some(Way::Behind), Some(Way::Alone)]);
        assert_eq!([None, Some("auto"), Some("")].map(named), [None; 3]);
    }
}
