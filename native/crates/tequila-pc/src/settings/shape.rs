//! How large a picture the engine makes, and how large the one is the window is for: `resolution`, `aspect_ratio` and `supersampling` together.
//! From Darner's `picture.rs` and `supersample.rs` (GPL-3.0-or-later).
use larp_game::settings::{title_lists, TITLE_SIZES};

type Size = (u32, u32);

/// The engine's largest picture on either console. With supersampling it makes this one or none: at sizes between a window's and this one Darner's
/// players had it stop as it began (3200x1800, 2880x1620, 2400x1350).
const LARGEST: Size = (3840, 2160);
const LARGEST_ON_SMALL: Size = (2560, 1440);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shape {
    /// What the engine makes.
    pub(super) output: Size,
    /// What the window is for if that is smaller.
    pub(super) smaller: Option<Size>,
}

/// The picture for the size the player chose, another shape for it (0: none) and how much larger the engine is to make it. `small`: the engine has
/// the smaller console's settings. What was asked for and cannot be is said.
pub(super) fn shape(chosen: Size, aspect: usize, factor: f64, small: bool) -> (Shape, Option<String>) {
    // (At 1440 lines, as Darner has them.)
    const ASPECTS: [Size; 4] = [(2304, 1440), (3440, 1440), (5120, 1440), (1920, 1440)];
    let plain = |output| Shape { output, smaller: None };
    let other = aspect.checked_sub(1).and_then(|i| ASPECTS.get(i));
    let (size, mut why) = match other {
        Some(&size) if chosen == (2560, 1440) && !small => (size, None),
        Some(_) => (chosen, Some("another aspect ratio is there for 2560x1440 only, with the settings of the larger console".to_owned())),
        None => (chosen, None),
    };
    if factor <= 1.0 {
        return (plain(size), why);
    }
    let largest = if small { LARGEST_ON_SMALL } else { LARGEST };
    let (w, h) = size;
    if u64::from(w) * 9 != u64::from(h) * 16 {
        why = Some(format!("supersampling needs a picture of 16:9, not {w}x{h}"));
    } else if h >= largest.1 {
        why = Some(format!("supersampling: {w}x{h} is as large as the engine's pictures get"));
    } else if f64::from(h) * factor < f64::from(largest.1) {
        let needs = f64::from(largest.1) / f64::from(h);
        why = Some(format!("supersampling by {factor}: the engine makes no picture between {w}x{h} and {}x{}, which takes {needs:.2}", largest.0, largest.1));
    } else {
        return (Shape { output: largest, smaller: Some(size) }, why);
    }
    (plain(size), why)
}

/// The picture the engine is to make for a screen that has more pixels than the size the player chose: as many as the screen has, at most 2560x1440, in
/// the same shape and one of the engine's own sizes. The scene is still drawn in the size that was chosen; what changes is who makes a picture for the
/// screen of it. A model that has the movement and 20 places in every pixel does it (DLSS, Ray Reconstruction), and not a filter that sees one finished
/// picture of 1600x900 and can only stretch it. Measured on an RTX 3060 from 1600x900: Ray Reconstruction (E) takes 15.4 ms for 1600x900 and
/// 15.7 for 2560x1440, DLSS (K) 1.2 and 2.4 (`what_a_larger_output_costs`).
pub(super) fn for_screen(chosen: Size, screen: Option<Size>) -> Option<Size> {
    const MOST: Size = (2560, 1440);
    let (sw, sh) = screen?;
    let same = |(w, h): Size| u64::from(w) * u64::from(chosen.1) == u64::from(h) * u64::from(chosen.0);
    // (Down to half of its width, as DLSS has it for "performance": below that much is made up.)
    let fits = |&(w, h): &Size| w <= sw.min(MOST.0) && h <= sh.min(MOST.1) && w > chosen.0 && w <= 2 * chosen.0 && same((w, h));
    TITLE_SIZES.iter().copied().filter(fits).max_by_key(|s| s.0)
}

/// The largest of the engine's own sizes that fits in.
pub(super) fn listed((w, h): Size) -> Size {
    if title_lists(w, h) {
        return (w, h);
    }
    let fits = TITLE_SIZES.iter().copied().filter(|&(lw, lh)| lw <= w && lh <= h);
    fits.max_by_key(|&(lw, lh)| u64::from(lw) * u64::from(lh)).unwrap_or((1280, 720))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_with_more_pixels_gets_a_picture_made_for_it() {
        let screen = Some((2560, 1440));
        for chosen in [(1280, 720), (1600, 900), (1664, 936), (1920, 1080)] {
            assert_eq!(for_screen(chosen, screen), screen, "{chosen:?}");
        }
        // As large already, another shape, a screen nobody knows, and one so large that too much would have to be made up.
        assert_eq!([(2560, 1440), (3840, 2160), (1920, 1200), (3440, 1440), (0, 0)].map(|c| for_screen(c, screen)), [None; 5]);
        assert_eq!(for_screen((1600, 900), None), None);
        assert_eq!(for_screen((1600, 900), Some((3840, 2160))), Some((2560, 1440)));
        assert_eq!(for_screen((1600, 900), Some((1920, 1200))), Some((1920, 1080)));
        assert_eq!(for_screen((1600, 900), Some((3440, 1440))), Some((2560, 1440)));
        assert_eq!(for_screen((1600, 900), Some((1366, 768))), None);
    }

    #[test]
    fn a_size_has_the_shape_and_the_factor_asked_for_if_that_can_be() {
        let at = |chosen, aspect, factor, small| {
            let (s, why) = shape(chosen, aspect, factor, small);
            (s.output, s.smaller, why.is_some())
        };
        assert_eq!(at((2560, 1440), 0, 0.0, false), ((2560, 1440), None, false));
        assert_eq!(at((3440, 1440), 0, 0.0, false), ((3440, 1440), None, false));
        assert_eq!(at((2560, 1440), 2, 0.0, false), ((3440, 1440), None, false));
        assert_eq!(at((1920, 1080), 2, 0.0, false), ((1920, 1080), None, true));
        assert_eq!(at((2560, 1440), 3, 0.0, true), ((2560, 1440), None, true));
        // Larger than the window: the engine's largest, or not at all.
        assert_eq!(at((2560, 1440), 0, 1.5, false), ((3840, 2160), Some((2560, 1440)), false));
        assert_eq!(at((2560, 1440), 0, 2.0, false), ((3840, 2160), Some((2560, 1440)), false));
        assert_eq!(at((2560, 1440), 0, 1.25, false), ((2560, 1440), None, true));
        assert_eq!(at((1920, 1080), 0, 2.0, false), ((3840, 2160), Some((1920, 1080)), false));
        assert_eq!(at((1920, 1080), 0, 1.5, true), ((2560, 1440), Some((1920, 1080)), false));
        assert_eq!(at((3840, 2160), 0, 2.0, false), ((3840, 2160), None, true));
        assert_eq!(at((2560, 1440), 1, 2.0, false), ((2304, 1440), None, true));
        assert_eq!([(2560, 1440), (3000, 1600), (800, 600)].map(listed), [(2560, 1440), (2560, 1440), (1280, 720)]);
    }
}
