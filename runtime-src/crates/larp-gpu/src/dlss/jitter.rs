//! The jitter the title gives its upscaler, judged once in the log.
//!
//! The title moves its camera by a part of a pixel each frame and tells the
//! upscaler by how much. That is the only source of detail finer than the
//! render size: an upscaler that is given no jitter, or one that is not the
//! picture's, can only smooth. The first dispatch's line names one frame's,
//! and in every run it was `-0 -0`, so no log of a release build told whether
//! the jitter moves at all. Here: the least and the greatest of the first
//! [`WINDOW`] dispatches, with a verdict.
//!
//! Sound is the end of it: one relaxed load a dispatch from then on. Anything
//! else is a WARN, and the next dispatches are watched on, so that a verdict
//! out of a still start screen does not stand for the drive after it: a line
//! when a later window says otherwise.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Dispatches to one verdict. Longer than the sequence of any render scale
/// offered (FidelityFX: 8 positions times the output's pixels to one of the
/// render's, 17 at 0.667 and 72 at a third), so a window has all of it.
const WINDOW: u32 = 120;

/// The least way between the two ends of an axis that a sequence over the
/// pixel has. The shortest one of FidelityFX, 8 positions at a render scale
/// of 1, goes 0.81 of a pixel across and 0.78 down.
const WAY: f32 = 0.5;

/// How far from the pixel's middle a position may lie: half a pixel, and a
/// rounding.
const REACH: f32 = 0.501;

/// What the dispatches of a window were given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    /// Positions over the whole pixel and none outside it.
    Sound,
    /// 0 on both axes every time.
    Zero,
    /// An axis that goes less than [`WAY`]: one that stands still, or a
    /// jitter in another unit than pixels.
    Narrow,
    /// A position further than half a pixel off: another unit again.
    Wide,
    /// Not a number, or an infinite one.
    Broken,
}

impl Verdict {
    /// What it means for the picture, for the line.
    fn words(self) -> &'static str {
        match self {
            Verdict::Sound => "it moves over the whole pixel, as an upscaler needs it",
            Verdict::Zero => {
                "none at all: the upscaler gets the same sample of each pixel in every frame, cannot find detail \
                 finer than the render size, and the picture stays soft"
            }
            Verdict::Narrow => {
                "less than half a pixel along an axis: it does not move there or is not given in pixels, and the \
                 upscaler finds little detail finer than the render size"
            }
            Verdict::Wide => {
                "more than half a pixel off: it is not given in pixels of the render size, and the upscaler puts its \
                 samples in the wrong places"
            }
            Verdict::Broken => "not a number: the upscaler cannot place its samples",
        }
    }
}

/// The jitters of the dispatches of one window.
#[derive(Clone, Copy, Debug)]
struct Range {
    least: [f32; 2],
    most: [f32; 2],
    broken: bool,
}

impl Range {
    const NONE: Range = Range { least: [f32::INFINITY; 2], most: [f32::NEG_INFINITY; 2], broken: false };

    fn take(&mut self, jitter: [f32; 2]) {
        for (axis, at) in jitter.into_iter().enumerate() {
            if !at.is_finite() {
                self.broken = true;
                continue;
            }
            // `+ 0.0`: the title gives -0 for 0.
            self.least[axis] = self.least[axis].min(at + 0.0);
            self.most[axis] = self.most[axis].max(at + 0.0);
        }
    }

    fn verdict(&self) -> Verdict {
        let (least, most) = (self.least, self.most);
        if self.broken {
            Verdict::Broken
        } else if least == [0.0; 2] && most == [0.0; 2] {
            Verdict::Zero
        } else if least.iter().chain(&most).any(|at| at.abs() > REACH) {
            Verdict::Wide
        } else if (0..2).any(|axis| most[axis] - least[axis] < WAY) {
            Verdict::Narrow
        } else {
            Verdict::Sound
        }
    }
}

/// The window under way and what was said last.
struct Watch {
    /// Dispatches in the windows before this one.
    before: u32,
    /// Dispatches in this one.
    seen: u32,
    range: Range,
    said: Option<Verdict>,
}

impl Watch {
    const NEW: Watch = Watch { before: 0, seen: 0, range: Range::NONE, said: None };

    /// One dispatch's jitter. The line and its verdict where this one ends a
    /// window whose verdict is not the one said last.
    fn take(&mut self, jitter: [f32; 2]) -> Option<(Verdict, String)> {
        self.range.take(jitter);
        self.seen += 1;
        if self.seen < WINDOW {
            return None;
        }
        let (range, first) = (self.range, self.before + 1);
        let last = self.before.saturating_add(self.seen);
        (self.before, self.seen, self.range) = (last, 0, Range::NONE);
        let verdict = range.verdict();
        if self.said.replace(verdict) == Some(verdict) {
            return None;
        }
        Some((verdict, line(first, last, &range, verdict)))
    }
}

/// The words of the line for dispatches `first` to `last`.
fn line(first: u32, last: u32, range: &Range, verdict: Verdict) -> String {
    let axis = |i: usize| {
        if range.least[i] > range.most[i] {
            // Nothing finite on it.
            "nothing".to_owned()
        } else {
            format!("{:.3}..{:.3}", range.least[i], range.most[i])
        }
    };
    format!(
        "upscaler: the title's jitter in its dispatches {first} to {last}: x {}, y {} (pixels of the render size): {}",
        axis(0),
        axis(1),
        verdict.words()
    )
}

/// The title's upscaler is dispatched with `jitter`, as it is passed on.
/// INFO or WARN at the end of the first [`WINDOW`], in every build; after a
/// sound one nothing more.
pub(super) fn passed(jitter: [f32; 2]) {
    static DONE: AtomicBool = AtomicBool::new(false);
    static WATCH: Mutex<Watch> = Mutex::new(Watch::NEW);
    if DONE.load(Relaxed) {
        return;
    }
    let said = WATCH.lock().unwrap_or_else(|e| e.into_inner()).take(jitter);
    match said {
        Some((Verdict::Sound, line)) => {
            DONE.store(true, Relaxed);
            tracing::info!("{line}");
        }
        Some((_, line)) => tracing::warn!("{line}"),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::super::halton;
    use super::{Range, Verdict, WINDOW, Watch};

    /// The positions FidelityFX gives for `count` phases (`super::query`).
    fn sequence(count: i32) -> impl Iterator<Item = [f32; 2]> {
        (0..).map(move |i| [halton(i % count + 1, 2) - 0.5, halton(i % count + 1, 3) - 0.5])
    }

    fn range(of: impl IntoIterator<Item = [f32; 2]>) -> Range {
        let mut range = Range::NONE;
        for jitter in of {
            range.take(jitter);
        }
        range
    }

    #[test]
    fn the_sequences_of_all_render_scales_are_sound() {
        // 8 phases at native size, 17 at 1712 of 2560, 56 at 0.375, 72 at a
        // third: each has been through within a window.
        for count in [8, 17, 18, 32, 56, 72] {
            assert!(count < WINDOW as i32);
            let seen = range(sequence(count).take(WINDOW as usize));
            assert_eq!(seen.verdict(), Verdict::Sound, "{count} phases: {seen:?}");
            // `COGNAC_DLSS_JITTER=negate` is the same way from the other end.
            let negated = range(sequence(count).take(WINDOW as usize).map(|[x, y]| [-x, -y]));
            assert_eq!(negated.verdict(), Verdict::Sound, "{count} phases negated: {negated:?}");
        }
    }

    #[test]
    fn what_is_not_a_jitter_over_the_pixel_is_named() {
        // Zeroes of both signs, as the first dispatch's line shows them.
        assert_eq!(range([[0.0, -0.0], [-0.0, 0.0]]).verdict(), Verdict::Zero);
        // An axis that stands still, a jitter that does, one in the units of
        // the projection (2 over the width) or of the texture.
        assert_eq!(range([[-0.4, 0.1], [0.4, 0.1]]).verdict(), Verdict::Narrow);
        assert_eq!(range([[0.25, -0.25]; 3]).verdict(), Verdict::Narrow);
        assert_eq!(range(sequence(17).take(120).map(|[x, y]| [x * 2.0 / 1712.0, y * 2.0 / 960.0])).verdict(), Verdict::Narrow);
        // Pixels of the output in place of the render size's, at a third.
        assert_eq!(range(sequence(72).take(120).map(|[x, y]| [x * 3.0, y * 3.0])).verdict(), Verdict::Wide);
        assert_eq!(range([[0.0, 0.0], [f32::NAN, 0.0]]).verdict(), Verdict::Broken);
        assert_eq!(range([[0.0, f32::INFINITY]]).verdict(), Verdict::Broken);
    }

    #[test]
    fn a_window_ends_in_one_line() {
        let mut watch = Watch::NEW;
        let mut lines = Vec::new();
        for jitter in sequence(17).take(5 * WINDOW as usize) {
            lines.extend(watch.take(jitter));
        }
        assert_eq!(lines.len(), 1);
        let (verdict, line) = &lines[0];
        assert_eq!(*verdict, Verdict::Sound);
        assert_eq!(
            line,
            "upscaler: the title's jitter in its dispatches 1 to 120: x -0.469..0.438, y -0.463..0.426 (pixels of the \
             render size): it moves over the whole pixel, as an upscaler needs it"
        );
    }

    #[test]
    fn a_still_start_is_taken_back_when_the_jitter_moves() {
        let mut watch = Watch::NEW;
        // Nothing before the window's end.
        for _ in 1..WINDOW {
            assert!(watch.take([-0.0, -0.0]).is_none());
        }
        let (verdict, line) = watch.take([-0.0, -0.0]).expect("the window is full");
        assert_eq!(verdict, Verdict::Zero);
        assert!(
            line.starts_with("upscaler: the title's jitter in its dispatches 1 to 120: x 0.000..0.000, y 0.000..0.000 ("),
            "{line}"
        );
        // The same again is not said again.
        for _ in 0..2 * WINDOW {
            assert!(watch.take([0.0, 0.0]).is_none());
        }
        let moved: Vec<_> = sequence(17).take(2 * WINDOW as usize).filter_map(|jitter| watch.take(jitter)).collect();
        assert_eq!(moved.len(), 1);
        assert_eq!(moved[0].0, Verdict::Sound);
        assert!(moved[0].1.contains("in its dispatches 361 to 480:"), "{}", moved[0].1);
    }

    #[test]
    fn an_axis_without_a_number_is_not_given_one() {
        let mut watch = Watch::NEW;
        let said = (0..WINDOW).find_map(|_| watch.take([f32::NAN, 0.25])).expect("a line");
        assert_eq!(said.0, Verdict::Broken);
        assert!(said.1.contains("x nothing, y 0.250..0.250"), "{}", said.1);
    }
}
