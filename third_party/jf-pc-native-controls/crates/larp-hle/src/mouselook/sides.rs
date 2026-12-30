//! The sides of the pause menu's page of the two characters on a screen wider than 16:9. Their room is built for
//! 16:9: past its walls the world shows, or nothing. The page has an empty layer over the room and under its words;
//! this has it drawn, in the purple the walls have, fading into them.

use super::*;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// The page and its empty layer, by their names' hashes.
pub(super) const PAGE: u32 = 0x7a20_8355;
pub(super) const LAYER: u32 = 0x80bb_f69b;
const PAGE_VTABLE: u64 = 0x0631_12e0;
/// How far the walls reach on each side of the middle at the top, where they are narrowest, in heights of the screen.
const WALLS: f32 = 1.225;
/// Over how much more of them the shade fades out.
const FADE: f32 = 0.26;
const STEPS: u32 = 32;
/// The walls' purple where the shade starts (0xRRGGBB).
const SHADE: u32 = 0x002e_2546;

/// The layer to draw on now, 0 for none, and the one last asked to be drawn.
static NOW: AtomicU64 = AtomicU64::new(0);
static ASKED: AtomicU64 = AtomicU64::new(0);

/// The pieces of the left side on a screen `w` by `h`: x, width and how solid (0 to 255). None at 16:9.
fn pieces(w: f32, h: f32) -> Vec<(f32, f32, u32)> {
    let edge = w / 2.0 - WALLS * h;
    if h <= 0.0 || edge <= 0.0 {
        return Vec::new();
    }
    // Whole pixels at any usual size, or the seams would show.
    let step = (FADE * h / STEPS as f32 / 12.0).ceil() * 12.0;
    let edge = (edge / 12.0).ceil() * 12.0;
    let fade = (0..STEPS).map(|i| {
        let left = 1.0 - (i as f32 + 0.5) / STEPS as f32;
        (edge + step * i as f32, step, (left * left * (3.0 - 2.0 * left) * 255.0).round() as u32)
    });
    std::iter::once((0.0, edge, 255)).chain(fade).collect()
}

/// In the menus' frame: finds the page's layer under `root`, if the page shows.
pub(super) unsafe fn find(base: usize, root: u64) {
    // SAFETY: sane widgets only.
    unsafe fn page(base: usize, w: u64, depth: u32) -> Option<u64> {
        // SAFETY: as above.
        unsafe {
            if depth > 8 || !widget_sane(base, w) || !widget_visible(w) {
                return None;
            }
            if (w as *const u64).read_unaligned() == base as u64 + PAGE_VTABLE && ((w + 0x134) as *const u32).read_unaligned() == PAGE {
                return Some(w);
            }
            widget_kids(base, w).into_iter().find_map(|c| page(base, c, depth + 1))
        }
    }
    // SAFETY: as above.
    let layer = unsafe {
        page(base, root, 0).and_then(|p| {
            widget_kids(base, p)
                .into_iter()
                .flat_map(|c| widget_kids(base, c))
                .find(|&c| ((c + 0x134) as *const u32).read_unaligned() == LAYER && widget_kids(base, c).is_empty())
        })
    };
    set(layer.unwrap_or(0));
}

/// The box on each side of the page, and the one in it that shows what there is to know of
/// the character on the other side, while that one is up close.
const LEFT_BOX: u32 = 0x5858_d29a;
const RIGHT_BOX: u32 = 0x1d43_2354;
const ABOUT: u32 = 0x5e7f_7788;

/// With a character up close, the arrow back to both: the way of the box that shows.
pub(super) unsafe fn close_up(base: usize, root: u64) -> Option<i32> {
    // SAFETY: sane widgets only.
    unsafe fn walk(base: usize, w: u64, depth: u32) -> Option<i32> {
        // SAFETY: as above.
        unsafe {
            if depth > 14 || !widget_sane(base, w) || !widget_visible(w) {
                return None;
            }
            let id = |w: u64| ((w + 0x134) as *const u32).read_unaligned();
            let way = match id(w) {
                LEFT_BOX => Some(-1),
                RIGHT_BOX => Some(1),
                _ => None,
            };
            let kids = widget_kids(base, w);
            if let Some(way) = way {
                return kids.into_iter().any(|c| widget_sane(base, c) && id(c) == ABOUT && widget_visible(c)).then_some(way);
            }
            kids.into_iter().find_map(|c| walk(base, c, depth + 1))
        }
    }
    // SAFETY: as above.
    unsafe { walk(base, root, 0) }
}

/// The rectangle behind the four tabs, and the widget it is in.
const BAR: u32 = 0x0455_49bb;
const BAR_IN: u32 = 0xba87_1c60;
const BAR_VTABLE: u64 = 0x061a_0f90;

/// As `w` is about to be painted: the bar behind the tabs, laid out for the middle 16:9, is made
/// as wide as the screen.
pub(super) fn widen_bar(base: usize, w: u64) {
    // SAFETY: the widget being painted, on the thread that lays it out and paints it: its id, its table and
    // its parent are looked at before its own place (`+0x120`) and size (`+0x118`) are set.
    unsafe {
        let id = |w: u64| ((w + 0x134) as *const u32).read_unaligned();
        if w == 0 || id(w) != BAR || (w as *const u64).read_unaligned() != base as u64 + BAR_VTABLE {
            return;
        }
        let parent = |w: u64| Some(((w + 0x70) as *const u64).read_unaligned()).filter(|&p| p != w && widget_sane(base, p));
        let Some(mut root) = parent(w).filter(|&p| id(p) == BAR_IN) else { return };
        for _ in 0..32 {
            match parent(root) {
                Some(p) => root = p,
                None => break,
            }
        }
        let (Some(bar), Some(screen)) = (widget_bounds(base, w), widget_bounds(base, root)) else { return };
        let Some((x, width)) = wide(bar, screen) else { return };
        let (at, size) = ((w + 0x120) as *mut f32, (w + 0x118) as *mut f32);
        at.write_unaligned(at.read_unaligned() + x - bar[0]);
        size.write_unaligned(width);
        static LOGGED: AtomicU32 = AtomicU32::new(0);
        if LOGGED.fetch_add(1, Ordering::Relaxed) < 4 {
            tracing::debug!(?bar, ?screen, "menu: the bar of the tabs is made as wide as the screen");
        }
    }
}

/// Where the bar starts and how wide it is to go past both edges of `screen`, `None` if it does.
fn wide(bar: [f32; 4], screen: [f32; 4]) -> Option<(f32, f32)> {
    let (x, width) = (screen[0] - 4.0, screen[2] + 8.0);
    (bar[0] > x + 1.0 || bar[0] + bar[2] < x + width - 1.0).then_some((x, width))
}

pub(super) fn set(layer: u64) {
    NOW.store(layer, Ordering::Release);
    if layer == 0 {
        ASKED.store(0, Ordering::Relaxed);
    }
}

/// The layer, if it still has to be asked for.
pub(super) fn wanted() -> Option<u64> {
    let layer = NOW.load(Ordering::Acquire);
    (layer != 0 && ASKED.load(Ordering::Relaxed) != layer).then_some(layer)
}

pub(super) fn asked(layer: u64) {
    ASKED.store(layer, Ordering::Relaxed);
}

/// What to draw on `widget` as it is painted: place, size and colour (0xAARRGGBB). `None` when it is not the layer.
pub(super) fn fills(base: usize, widget: u64) -> Option<Vec<([f32; 2], [f32; 2], u32)>> {
    if widget == 0 || widget != NOW.load(Ordering::Acquire) {
        return None;
    }
    // SAFETY: the widget being painted.
    let [_, _, w, h] = unsafe { widget_bounds(base, widget) }?;
    static LOGGED: AtomicU32 = AtomicU32::new(0);
    if LOGGED.fetch_add(1, Ordering::Relaxed) < 4 {
        tracing::debug!(w, h, "menu: draws the sides of the characters' page");
    }
    let left = pieces(w, h);
    let right = left.iter().map(|&(x, width, solid)| (w - x - width, width, solid)).collect::<Vec<_>>();
    Some(left.into_iter().chain(right).map(|(x, width, solid)| ([x, 0.0], [width, h], solid << 24 | SHADE)).collect())
}

#[cfg(test)]
mod tests {
    use super::{pieces, wide};

    #[test]
    fn the_bar_goes_from_edge_to_edge_once() {
        let screen = [0.0, 0.0, 7680.0, 2160.0];
        assert_eq!(wide([1916.0, 56.0, 3848.0, 368.0], screen), Some((-4.0, 7688.0)));
        assert_eq!(wide([-4.0, 56.0, 7688.0, 368.0], screen), None);
        assert_eq!(wide([-4.0, 56.0, 3848.0, 368.0], [0.0, 0.0, 3840.0, 2160.0]), None);
    }

    #[test]
    fn the_sides_are_only_drawn_past_the_walls_and_fade_out() {
        assert!(pieces(3840.0, 2160.0).is_empty());
        assert!(pieces(3440.0, 1440.0).len() <= 33);
        let wide = pieces(7680.0, 2160.0);
        assert_eq!((wide[0].0, wide[0].2), (0.0, 255));
        assert!(wide.windows(2).all(|p| (p[0].0 + p[0].1 - p[1].0).abs() < 0.01 && p[1].2 <= p[0].2));
        // Well short of the characters.
        assert!(wide.last().is_some_and(|p| p.0 + p.1 < 7680.0 * 0.3 && p.2 < 4));
    }
}
