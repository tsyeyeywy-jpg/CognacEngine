//! F9 and the frame meter's hooks: they go to the performance monitor
//! ([`super::monitor`]) or, where its settings ask for it, to the panel of
//! 1.4.0.9 (`cognac`, and `painted` for its small form).

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use super::monitor::{self, config::Mode};

/// The panel's size: off, small or medium.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size {
    Off = 0,
    Small = 1,
    Medium = 2,
}

impl Size {
    pub fn of(n: u32) -> Size {
        match n % 3 {
            1 => Size::Small,
            2 => Size::Medium,
            _ => Size::Off,
        }
    }
}

/// Presses of F9 so far (the size is this modulo 3, [`Size::of`]), with the environment's start
/// size; [`UNREAD`] until the environment was read.
static TOGGLES: AtomicU32 = AtomicU32::new(UNREAD);
const UNREAD: u32 = u32::MAX;

/// [`TOGGLES`], read from the environment the first time.
fn toggles() -> u32 {
    let t = TOGGLES.load(Ordering::Acquire);
    if t != UNREAD {
        return t;
    }
    let start = match std::env::var("COGNAC_PERF_OVERLAY").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "" | "0" | "off" => Size::Off,
        "mini" | "small" => Size::Small,
        _ => Size::Medium,
    };
    let _ = TOGGLES.compare_exchange(UNREAD, start as u32, Ordering::AcqRel, Ordering::Acquire);
    TOGGLES.load(Ordering::Acquire)
}

/// The panel's size now.
pub fn size() -> Size {
    if monitor::classic() {
        return Size::of(toggles());
    }
    match (monitor::on(), monitor::config::get().mode) {
        (false, _) => Size::Off,
        (true, Mode::Mini | Mode::Fps) => Size::Small,
        (true, _) => Size::Medium,
    }
}

/// The panel's keys are looked at (by the title's input, and by each of its frames).
pub fn keys() {
    monitor::keys();
}

/// F9 opens the full panel or closes the currently visible panel.
pub(super) fn toggle() {
    set_classic(if size() == Size::Off { Size::Medium } else { Size::Off });
}

/// The settings menu's choice.
pub fn set_size(to: Size) {
    if monitor::classic() {
        return set_classic(to);
    }
    if to != Size::Off && size() != to {
        monitor::set_mode(if to == Size::Small { Mode::Mini } else { Mode::Full });
    }
    monitor::set_on(to != Size::Off);
}

fn set_classic(size: Size) {
    static CHANGE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _change = CHANGE.lock().unwrap_or_else(|e| e.into_inner());
    let old = toggles();
    if Size::of(old) == size {
        return;
    }
    TOGGLES.store((old / 3 + 1) * 3 + size as u32, Ordering::Release);
    super::painted::sized(size);
    super::hide_corner();
    super::cognac::changed(size == Size::Medium);
}

pub(super) fn session() -> u32 {
    toggles() / 3
}

/// Frame generation now: frames shown for each of the title's (0: off), its name, whether it is
/// AMD's (one added to each), and whether Streamline presents the generated frames (our presents
/// then count only the title's).
pub(super) fn generation() -> (u32, &'static str, bool, bool) {
    if crate::slfg::live() {
        let n = crate::slfg::shown_per_frame();
        return if n > 1 { (n, "DLSS", false, true) } else { (0, "", false, true) };
    }
    match crate::dlssfg::running() {
        Some(g) => (
            crate::dlssfg::generated_each() + 1,
            g.name(),
            matches!(g, crate::dlssfg::Generator::Fsr | crate::dlssfg::Generator::Ditto),
            false,
        ),
        None => (0, "", false, false),
    }
}

/// Swap chain presents so far, on either path (the title's frames, and
/// frame generation's own with them).
static PRESENTS: AtomicU64 = AtomicU64::new(0);

pub(super) fn presents() -> u64 {
    PRESENTS.load(Ordering::Relaxed)
}

/// A swap chain present was made.
pub(crate) fn presented() {
    PRESENTS.fetch_add(1, Ordering::Relaxed);
}

/// The frame meter's latest second: busy share, mean interval, and CPU submission preparation.
pub(crate) fn second(busy: Option<f64>, mean_ms: f64, prep_ms: f64) {
    monitor::second(busy);
    if size() != Size::Off {
        super::cognac::second(busy, mean_ms, prep_ms);
    }
}

pub(crate) fn frame(interval: Option<u32>) {
    keys();
    if !monitor::classic() {
        if Size::of(toggles()) != Size::Off {
            // The panel of before was left by its settings: its picture goes.
            set_classic(Size::Off);
        }
        let timing = super::cognac::timing_start(monitor::on());
        monitor::frame(interval);
        super::cognac::timing_end(timing);
        return;
    }
    match Size::of(toggles()) {
        Size::Off => {}
        Size::Small => super::painted::frame(PRESENTS.load(Ordering::Relaxed)),
        Size::Medium => {
            let timing = super::cognac::timing_start(true);
            super::cognac::frame(interval);
            super::cognac::timing_end(timing);
        }
    }
}

/// Host-measured time a title thread blocked on a full streaming queue.
pub fn streaming_waited(us: u64) {
    super::cognac::streaming_waited(us);
}

/// Frame times (ms) for the 1% low, 0.1% low, and longest frame. Both F9
/// panels use the mean duration of the slowest fraction of title frames.
pub(super) fn frame_lows(times: impl ExactSizeIterator<Item = f32>) -> Option<[f32; 3]> {
    let count = times.len();
    if count < 100 {
        return None;
    }
    let mut samples: Vec<_> = times.collect();
    let one = count.div_ceil(100);
    let tenth = count.div_ceil(1000);
    let descending = |a: &f32, b: &f32| b.total_cmp(a);
    samples.select_nth_unstable_by(one - 1, descending);
    let tail = &mut samples[..one];
    tail.sort_unstable_by(descending);
    Some([tail.iter().sum::<f32>() / one as f32, tail[..tenth].iter().sum::<f32>() / tenth as f32, tail[0]])
}

#[cfg(test)]
#[test]
fn frame_lows_match_the_sorted_tail_across_cutoffs_and_ties() {
    for n in [0usize, 99, 100, 101, 200, 999, 1000, 1001, 3600] {
        let mut times: Vec<_> = (0..n).map(|i| (i * 37 % 53 + 5) as f32).collect();
        let got = frame_lows(times.iter().copied());
        if n < 100 {
            assert_eq!(got, None);
            continue;
        }
        times.sort_by(|a, b| b.total_cmp(a));
        let mean = |k: usize| times[..k].iter().sum::<f32>() / k as f32;
        assert_eq!(got, Some([mean(n.div_ceil(100)), mean(n.div_ceil(1000)), times[0]]));
    }
}
