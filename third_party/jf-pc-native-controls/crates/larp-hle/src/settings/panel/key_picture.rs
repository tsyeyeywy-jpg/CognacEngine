//! The prompts' pictures of keys and of a mouse (`larp_game::prompts::key_picture`) in the panel's own pixels.

use larp_formats::gfx::{Contour, Edge};
use larp_game::prompts::{CELL_TWIPS, key_picture};

/// Closed outlines, in pixels.
type Outlines = Vec<Vec<(f32, f32)>>;

/// A key cap and its sign, or a mouse and what to press on it. Its middle is at y 0.
pub(super) struct Drawn {
    pub cap: Outlines,
    pub mark: Outlines,
    /// The mark's own colour, if it has one.
    pub colour: Option<[u8; 4]>,
    /// The left edge is at x 0.
    pub wide: f32,
}

/// The picture for a prompt label (`LMB`), in a cell `size` pixels high.
pub(super) fn drawn(label: &str, size: f32) -> Option<Drawn> {
    let scale = size / CELL_TWIPS as f32;
    let picture = key_picture(label)?;
    let [mut cap, mut mark] = [picture.cap, picture.mark].map(|shape| shape.iter().map(|c| flat(c, scale)).collect::<Outlines>());
    let ends = |of: fn(&(f32, f32)) -> f32| cap.iter().chain(&mark).flatten().map(of).fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v), h.max(v)));
    // The wheel's arrow is outside the mouse, so the cell's middle is not always the picture's.
    let ((left, right), (top, bottom)) = (ends(|p| p.0), ends(|p| p.1));
    for p in cap.iter_mut().chain(&mut mark).flatten() {
        *p = (p.0 - left, p.1 - (top + bottom) / 2.0);
    }
    Some(Drawn { cap, mark, colour: picture.colour, wide: right - left })
}

impl Drawn {
    /// The middle of the mark alone, from the left edge.
    pub(super) fn mark_middle(&self) -> f32 {
        let (left, right) = self.mark.iter().flatten().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p.0), h.max(p.0)));
        (left + right) / 2.0
    }
}

/// An outline with its curves as short lines.
fn flat(c: &Contour, scale: f32) -> Vec<(f32, f32)> {
    const STEPS: u8 = 6;
    let at = |p: larp_formats::gfx::Point| (p.x as f32 * scale, p.y as f32 * scale);
    let mut points = vec![at(c.start)];
    for edge in &c.edges {
        match *edge {
            Edge::Line(to) => points.push(at(to)),
            Edge::Curve { control, to } => {
                let (a, b, c) = (points[points.len() - 1], at(control), at(to));
                points.extend((1..=STEPS).map(|n| {
                    let t = f32::from(n) / f32::from(STEPS);
                    let on = |a: f32, b: f32, c: f32| (1.0 - t).powi(2) * a + 2.0 * t * (1.0 - t) * b + t * t * c;
                    (on(a.0, b.0, c.0), on(a.1, b.1, c.1))
                }));
            }
        }
    }
    points
}

/// How much of each pixel `outlines`, moved by `(dx, dy)`, cover: `each` gets those they touch. An outline in another
/// that turns the other way is a hole, as in the title's movie.
pub(super) fn cover(outlines: &[Vec<(f32, f32)>], (dx, dy): (f32, f32), mut each: impl FnMut(i32, i32, f32)) {
    /// Lines looked at in a row of pixels.
    const LINES: i32 = 8;
    let points = || outlines.iter().flatten();
    let side = |of: fn(&(f32, f32)) -> f32, by: f32| {
        let (low, high) = points().map(of).fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v), h.max(v)));
        ((low + by).floor() as i32, (high + by).ceil() as i32)
    };
    if points().next().is_none() {
        return;
    }
    let ((left, right), (top, bottom)) = (side(|p| p.0, dx), side(|p| p.1, dy));
    let mut row = vec![0.0f32; (right - left).max(0) as usize];
    let mut crossed: Vec<(f32, i32)> = Vec::new();
    for y in top..bottom {
        row.fill(0.0);
        for line in 0..LINES {
            let at = y as f32 + (line as f32 + 0.5) / LINES as f32 - dy;
            crossed.clear();
            for outline in outlines {
                for (a, b) in outline.iter().zip(outline.iter().cycle().skip(1)) {
                    if (a.1 <= at) != (b.1 <= at) {
                        crossed.push((a.0 + (at - a.1) / (b.1 - a.1) * (b.0 - a.0) + dx - left as f32, if a.1 < b.1 { 1 } else { -1 }));
                    }
                }
            }
            crossed.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut turns = 0;
            for pair in crossed.windows(2) {
                turns += pair[0].1;
                if turns == 0 {
                    continue;
                }
                let (from, to) = (pair[0].0, pair[1].0);
                for x in from.floor() as usize..(to.ceil() as usize).min(row.len()) {
                    row[x] += (to.min(x as f32 + 1.0) - from.max(x as f32)).max(0.0) / LINES as f32;
                }
            }
        }
        for (x, &much) in row.iter().enumerate().filter(|(_, much)| **much > 0.0) {
            each(left + x as i32, y, much.min(1.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{cover, drawn};

    #[test]
    fn a_hole_stays_empty_and_an_edge_is_covered_in_part() {
        let square = |a: f32, b: f32| vec![(a, a), (b, a), (b, b), (a, b)];
        let mut hole = square(1.0, 3.0);
        hole.reverse();
        let mut found = std::collections::HashMap::new();
        cover(&[square(0.0, 4.5), hole], (10.0, 20.0), |x, y, much| {
            found.insert((x - 10, y - 20), (much * 100.0).round() as i32);
        });
        let much = |x, y| found.get(&(x, y)).copied().unwrap_or(0);
        assert_eq!((much(0, 0), much(1, 1), much(2, 2), much(3, 3), much(4, 1), much(4, 4), much(5, 0)), (100, 0, 0, 100, 50, 25, 0));
    }

    #[test]
    fn the_keys_of_the_menu_have_pictures_inside_their_cells() {
        use super::super::binds::{cap_text, picture_label};
        let named = ["Mouse1", "mouse2", "Mouse3", "Mouse4", "Mouse5", "WheelUp", "WheelDown", "Backspace", "Tab", "Enter", "Shift", "Ctrl", "Alt", "Esc", "Space", "Left", "Up", "Right", "Down"];
        let coded = [0x14, 0x21, 0x22, 0x23, 0x24, 0x2D, 0x2E, 0x70, 0x7B, 0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xC0, 0xDB, 0xDC, 0xDD, 0xDE].map(|vk: u8| format!("0x{vk:02X}"));
        let plain = (b'0'..=b'9').chain(b'A'..=b'Z').map(|c| char::from(c).to_string());
        for key in named.map(str::to_owned).into_iter().chain(coded).chain(plain) {
            let picture = drawn(picture_label(&cap_text(&key)), 30.0).expect(&key);
            assert!(picture.wide > 13.0 && picture.wide <= 30.0, "{key}: {}", picture.wide);
            assert!(!picture.cap.is_empty() && !picture.mark.is_empty(), "{key}");
            assert!(picture.cap.iter().chain(&picture.mark).flatten().all(|p| p.0 >= 0.0 && p.1.abs() <= 15.0), "{key}");
            assert_eq!(picture.colour.is_some(), key.to_lowercase().starts_with("mouse") || key.starts_with("Wheel"), "{key}");
        }
        for key in ["Numpad0", "Numpad4", "Numpad9", "0x6A", "0x6B", "0x6D", "0x6E", "0x6F"] {
            let numpad = drawn(picture_label(&cap_text(key)), 30.0).expect(key);
            assert!(numpad.mark.len() > drawn("4", 30.0).expect("4").mark.len(), "{key}: no grid");
        }
    }
}
