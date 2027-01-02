//! Pictures are shown at even distances although the card needs longer for one and shorter for the next.
//!
//! Much of the engine's work on light comes only in every other frame, and ray structures are rebuilt now and then: with Ray Reconstruction and neural
//! rendering frames of 70 and 82 ms took turns, and each was shown the moment it was made. That is seen as a tremble, at the same rate. The card has the
//! next frame to work on anyway, so a picture that is made early can wait a few milliseconds without a frame less: the window's queue waits for a fence that
//! a thread of ours signals, at the last picture's time and the usual distance. On average a picture is kept [`AIM`] of a frame, never more than [`MOST`]. A
//! picture that is late is shown at once. In frames recorded on an RTX 3060 what one distance differs from the next by fell from 2.4 to 1.0 ms at 48 ms a
//! frame and from 4.6 to 1.9 at 79, for 3 to 6 ms of waiting.
//!
//! Only where neural rendering works beside the next frame and nothing is generated (generated pictures have their own times, [`super::generate::Pace`]).
//! `LARP_PC_EVEN_SHOWS=0`, and the step `without even` of a scene: each is shown when it is made.
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};

use super::until::until;
use super::{pace, without};
use crate::d3d::err;

/// So many distances say what is usual.
const LAST: usize = 16;
const ENOUGH: usize = 8;
/// What a picture is kept on average, and at the most, of a frame's time.
const AIM: f64 = 0.06;
const MOST: f64 = 0.16;
/// How much of the way to [`AIM`] is made good with every picture.
const PULL: f64 = 0.2;
/// A frame so much longer than usual, or longer than this at all, is a break: what was before says nothing.
const BREAK: f64 = 2.0;
const LONGEST: Duration = Duration::from_millis(250);
/// The log hears of it after so many pictures.
const SAID: u32 = 600;

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_PC_EVEN_SHOWS").is_ok_and(|v| ["0", "off", "false", "no"].iter().any(|o| v.trim().eq_ignore_ascii_case(o))))
}

/// When pictures were made and shown.
#[derive(Default)]
struct Times {
    /// The last one: when it was made, and when it was shown.
    last: Option<(Instant, Instant)>,
    /// Seconds between the last ones made.
    apart: VecDeque<f64>,
}

impl Times {
    /// The usual distance, without the longest and the shortest.
    fn usual(&self) -> Option<f64> {
        if self.apart.len() < ENOUGH {
            return None;
        }
        let (mut sum, mut least, mut most) = (0.0, f64::MAX, 0.0f64);
        for &t in &self.apart {
            (sum, least, most) = (sum + t, least.min(t), most.max(t));
        }
        Some((sum - least - most) / (self.apart.len() - 2) as f64)
    }

    /// A picture is made at `made`: when it is shown.
    fn shows(&mut self, made: Instant) -> Instant {
        let Some((before, shown)) = self.last else {
            self.last = Some((made, made));
            return made;
        };
        let time = made.saturating_duration_since(before);
        let usual = self.usual();
        if time > LONGEST || usual.is_some_and(|u| time.as_secs_f64() > BREAK * u) {
            self.apart.clear();
            self.last = Some((made, made));
            return made;
        }
        self.apart.push_back(time.as_secs_f64());
        if self.apart.len() > LAST {
            self.apart.pop_front();
        }
        let at = match self.usual() {
            None => made,
            Some(usual) => {
                // Seconds after `made`. (The last one may have been kept until after that.)
                let since = made.saturating_duration_since(shown).as_secs_f64() - shown.saturating_duration_since(made).as_secs_f64();
                let even = usual - since;
                let keeps = even + (AIM * usual - even) * PULL;
                made + Duration::from_secs_f64(keeps.clamp(0.0, MOST * usual))
            }
        };
        self.last = Some((made, at));
        at
    }
}

/// How far the distances are from each other, for the log: of the pictures as they were made and as they were shown.
#[derive(Default)]
struct Steps {
    last: Option<(Instant, Instant, [f64; 2])>,
    /// What one distance differs from the one before by, in milliseconds.
    differ: [f64; 2],
    kept: f64,
    count: u32,
}

impl Steps {
    fn one(&mut self, made: Instant, shown: Instant) -> Option<String> {
        let ms = |a: Instant, b: Instant| a.saturating_duration_since(b).as_secs_f64() * 1000.0;
        if let Some((m, s, before)) = self.last {
            let now = [ms(made, m), ms(shown, s)];
            if before[0] > 0.0 && now[0] < 250.0 {
                (0..2).for_each(|i| self.differ[i] += (now[i] - before[i]).abs());
                self.kept += ms(shown, made);
                self.count += 1;
            }
            self.last = Some((made, shown, if now[0] < 250.0 { now } else { [0.0; 2] }));
        } else {
            self.last = Some((made, shown, [0.0; 2]));
        }
        if self.count < SAID {
            return None;
        }
        let n = f64::from(self.count);
        let says = format!(
            "pictures shown evenly: one distance differs from the next by {:.2} ms instead of {:.2}, kept for {:.1} ms on average ({} pictures)",
            self.differ[1] / n, self.differ[0] / n, self.kept / n, self.count
        );
        (self.differ, self.kept, self.count) = ([0.0; 2], 0.0, 0);
        Some(says)
    }
}

/// A picture that is being made: it is when its fence has come to the number; and the gate's number for it.
struct Made {
    fence: ID3D12Fence,
    n: u64,
    gate: u64,
}

/// Opens the gate for good when its thread ends, whatever ended it: the window's queue must not stand before it.
struct Opens {
    gate: ID3D12Fence,
    works: Arc<AtomicBool>,
}

impl Drop for Opens {
    fn drop(&mut self) {
        self.works.store(false, SeqCst);
        // SAFETY: a fence of ours. (Numbers only rise; no picture ever has this one.)
        let _ = unsafe { self.gate.Signal(u64::MAX - 1) };
    }
}

fn follow(pictures: &Receiver<Made>, opens: &Opens) {
    let (mut times, mut steps) = (Times::default(), Steps::default());
    for picture in pictures {
        // (A lost card ends the wait, and the gate is opened all the same: nothing may stand before it.)
        let waited = until(&picture.fence, picture.n, "the pictures' gate");
        let made = Instant::now();
        if waited.is_ok() {
            let at = if without::even() { made } else { times.shows(made) };
            pace::sleep_to(at, Duration::from_millis(1));
            if let Some(says) = steps.one(made, at) {
                tracing::info!("{says}");
            }
        }
        // SAFETY: a fence of ours.
        if unsafe { opens.gate.Signal(picture.gate) }.is_err() {
            return;
        }
    }
}

/// The gate before the window, and the thread that opens it.
pub(super) struct Gate {
    fence: ID3D12Fence,
    n: u64,
    to: Sender<Made>,
    works: Arc<AtomicBool>,
}

impl Gate {
    pub(super) fn new(device: &ID3D12Device) -> Result<Gate, String> {
        // SAFETY: a plain creation.
        let fence: ID3D12Fence = unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.map_err(err("a gate before the window"))?;
        let ((to, pictures), works) = (channel(), Arc::new(AtomicBool::new(true)));
        let opens = Opens { gate: fence.clone(), works: works.clone() };
        std::thread::Builder::new()
            .name("pc-even-shows".into())
            .spawn(move || {
                // SAFETY: this thread's own priority.
                let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
                follow(&pictures, &opens);
            })
            .map_err(|e| format!("no thread for it: {e}"))?;
        Ok(Gate { fence, n: 0, to, works })
    }

    /// The picture is made when `fence` comes to `n`, whose signal is on its way: what the window's queue has to wait for before it shows it. Nothing, if
    /// nobody would open.
    pub(super) fn before(&mut self, fence: &ID3D12Fence, n: u64) -> Option<(ID3D12Fence, u64)> {
        if !self.works.load(SeqCst) {
            return None;
        }
        self.n += 1;
        self.to.send(Made { fence: fence.clone(), n, gate: self.n }).ok()?;
        Some((self.fence.clone(), self.n))
    }
}

/// Whether pictures are kept at all.
pub(super) fn wanted() -> bool {
    on()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn differ(all: &[f64]) -> f64 {
        all.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>() / (all.len() - 1) as f64
    }

    /// Plays frames that take so many milliseconds: how far apart they are shown, and how long each was kept.
    fn plays(frames: impl Iterator<Item = f64>) -> (Vec<f64>, Vec<f64>) {
        let (mut times, mut now) = (Times::default(), Instant::now());
        let (mut shown, mut apart, mut kept) = (None, Vec::new(), Vec::new());
        for ms in frames {
            now += Duration::from_secs_f64(ms / 1000.0);
            let at = times.shows(now);
            assert!(at >= now);
            if let Some(last) = shown.replace(at) {
                apart.push(at.saturating_duration_since(last).as_secs_f64() * 1000.0);
            }
            kept.push(at.saturating_duration_since(now).as_secs_f64() * 1000.0);
        }
        (apart, kept)
    }

    #[test]
    fn long_and_short_frames_in_turn_are_shown_evenly_and_none_is_lost() {
        let frames = |n: usize| if n % 2 == 0 { 70.0 } else { 82.0 };
        let (apart, kept) = plays((0..200).map(frames));
        let (apart, kept) = (&apart[40..], &kept[40..]);
        assert!(differ(apart) < 3.0, "{:?}", &apart[..8]);
        let mean = apart.iter().sum::<f64>() / apart.len() as f64;
        assert!((mean - 76.0).abs() < 0.2, "{mean}");
        assert!(kept.iter().all(|&k| k <= 0.16 * 76.0 + 0.1) && kept.iter().sum::<f64>() / (kept.len() as f64) < 9.0);
    }

    #[test]
    fn even_frames_stay_as_they_are_but_for_a_moment() {
        let (apart, kept) = plays((0..100).map(|_| 50.0));
        assert!(apart[40..].iter().all(|a| (a - 50.0).abs() < 0.1));
        assert!(kept[60..].iter().all(|&k| k < 0.07 * 50.0), "{:?}", &kept[90..]);
    }

    #[test]
    fn a_late_picture_is_shown_at_once_and_a_break_begins_anew() {
        let (mut times, mut now) = (Times::default(), Instant::now());
        for _ in 0..40 {
            now += Duration::from_millis(50);
            times.shows(now);
        }
        now += Duration::from_millis(75);
        assert_eq!(times.shows(now), now);
        now += Duration::from_millis(400);
        assert_eq!(times.shows(now), now);
        for _ in 0..ENOUGH - 1 {
            now += Duration::from_millis(50);
            assert_eq!(times.shows(now), now);
        }
    }

    #[test]
    fn a_road_that_gets_busier_keeps_nothing_back_for_long() {
        let (apart, kept) = plays((0..400).map(|n| 50.0 + n as f64 * 0.1));
        assert!(kept.iter().zip(50..).all(|(&k, _)| k <= 0.16 * 90.0));
        assert!(apart.iter().sum::<f64>() > 0.0 && kept[300..].iter().sum::<f64>() / 100.0 < 6.0);
    }

    #[test]
    fn the_gate_opens_for_every_picture_and_for_good_when_nobody_opens_it_any_more() {
        let Some(gpu) = crate::render::testgpu::Gpu::get() else { return };
        // SAFETY: plain creations and signals.
        unsafe {
            let made: ID3D12Fence = gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let mut gate = Gate::new(&gpu.device).unwrap();
            let mut last = None;
            for n in 1..=5 {
                last = gate.before(&made, n);
            }
            let (fence, n) = last.unwrap();
            assert_eq!(n, 5);
            assert_eq!(fence.GetCompletedValue(), 0);
            made.Signal(3).unwrap();
            fence.SetEventOnCompletion(3, Default::default()).unwrap();
            assert_eq!(fence.GetCompletedValue(), 3);
            // What is on its way when the window goes still opens.
            drop(gate);
            made.Signal(5).unwrap();
            fence.SetEventOnCompletion(5, Default::default()).unwrap();
            fence.SetEventOnCompletion(u64::MAX - 1, Default::default()).unwrap();
        }
    }
}
