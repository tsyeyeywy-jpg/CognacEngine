//! F9 input, the compact-overlay compatibility mode, and frame meter hooks.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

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
    Size::of(toggles())
}

/// Whether F9 is held, as last seen.
static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// F9 seen held or not (by the title's input or by [`poll_key`]): a press shows the next size.
pub fn key(held: bool) {
    if HELD.swap(held, Ordering::AcqRel) != held && held {
        toggle();
    }
}

/// F9 read while the game's window has the focus, at most every [`POLL_EVERY_MS`]: the title does not
/// poll its input at every moment (at the start, while it loads), and a press then was lost. (A
/// press is held for longer than that, and the queries are system calls: not made at each present.)
fn poll_key() {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1;
    let last = LAST.load(Ordering::Relaxed);
    if last != 0 && now - last < POLL_EVERY_MS {
        return;
    }
    LAST.store(now, Ordering::Relaxed);
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0u32;
    // SAFETY: plain queries of the foreground window and the key's state.
    let ours = unsafe {
        let window = GetForegroundWindow();
        !window.is_invalid() && GetWindowThreadProcessId(window, Some(&mut pid)) != 0 && pid == std::process::id()
    };
    if ours {
        // SAFETY: as above.
        key(unsafe { GetAsyncKeyState(0x78) } as u16 & 0x8000 != 0);
    }
}

/// The time between two readings of F9 by [`poll_key`].
const POLL_EVERY_MS: u64 = 50;

/// F9 opens the full panel or closes the currently visible panel.
pub fn toggle() {
    set_size(if size() == Size::Off { Size::Medium } else { Size::Off });
}

/// Existing settings can still select their compact panel.
pub fn set_size(size: Size) {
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

/// Who knows the title's clock (`larp_hle::weather::clock`): asked by the threads that paint the
/// panels, never by one that draws frames.
static GAME_CLOCK: std::sync::OnceLock<fn() -> Option<String>> = std::sync::OnceLock::new();

/// The panels' line with the title's clock and weather comes from `source` from here on; `None` of
/// its: there is no line.
pub fn game_clock_from(source: fn() -> Option<String>) {
    let _ = GAME_CLOCK.set(source);
}

pub(super) fn game_clock() -> Option<String> {
    GAME_CLOCK.get().and_then(|line| line())
}

/// Swap chain presents so far, on either path (the title's frames, and
/// frame generation's own with them).
static PRESENTS: AtomicU64 = AtomicU64::new(0);

/// A swap chain present was made.
pub(crate) fn presented() {
    PRESENTS.fetch_add(1, Ordering::Relaxed);
}

/// The frame meter's latest second: busy share, mean interval, and CPU submission preparation.
pub(crate) fn second(busy: Option<f64>, mean_ms: f64, prep_ms: f64) {
    super::cognac::look_at_memory();
    if size() == Size::Medium {
        super::cognac::second(busy, mean_ms, prep_ms);
    }
}

/// What the settings menu says of the frame rate, in the layer's language.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diagnosis {
    /// What limits it, in a few words.
    pub state: String,
    /// The figures that rests on and since when it stands; with the full
    /// panel closed, what it last was or that nothing was measured.
    pub about: String,
    /// What has been short for a while or held frames up, a sentence each.
    /// They inform: nothing is changed by them.
    pub notices: Vec<String>,
}

/// What limits the frame rate, as the full panel last measured it (it
/// measures only while it shows), and the memory that is short (looked at
/// once a second either way).
pub fn diagnosis() -> Diagnosis {
    super::cognac::diagnosis()
}

pub(crate) fn frame(interval: Option<u32>) {
    poll_key();
    match size() {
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
