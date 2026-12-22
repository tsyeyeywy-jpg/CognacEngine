//! The monitor's letters: outlines of the bundled fonts (`assets/fonts`,
//! OFL), smoothed once per letter and size and kept, laid out by the
//! height of their capitals so that a text's box is known beforehand. The
//! digits of every face share one width: a live figure does not move as it
//! changes.

use std::collections::HashMap;
use std::rc::Rc;

use ab_glyph::{Font, FontRef, PxScale, point};

use super::canvas::Canvas;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Face {
    Text = 0,
    Bold = 1,
    /// The large figures.
    Heavy = 2,
    /// The name at the top: only its letters.
    Logo = 3,
    Mono = 4,
    /// The names in capitals.
    Medium = 5,
}

const FILES: [&[u8]; 6] = [
    include_bytes!("../../../assets/fonts/monitor-text.ttf"),
    include_bytes!("../../../assets/fonts/monitor-bold.ttf"),
    include_bytes!("../../../assets/fonts/monitor-heavy.ttf"),
    include_bytes!("../../../assets/fonts/monitor-logo.ttf"),
    include_bytes!("../../../assets/fonts/monitor-mono.ttf"),
    include_bytes!("../../../assets/fonts/monitor-medium.ttf"),
];

/// A face, the height of its capitals and what is put between two letters,
/// as a share of that height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Style {
    pub face: Face,
    pub cap: f32,
    pub track: f32,
}

pub(super) const fn style(face: Face, cap: f32, track: f32) -> Style {
    Style { face, cap, track }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Align {
    /// The first letter's own edge at the place given.
    Left,
    /// The last digit's edge there, whichever digit it is.
    Right,
    Middle,
}

struct Glyph {
    /// The mask's corner from the pen, and its size.
    at: (i32, i32),
    size: (u32, u32),
    mask: Vec<u8>,
}

struct Loaded {
    font: FontRef<'static>,
    /// Of a pixel of the font's height: the capitals' height, and a unit's.
    cap: f32,
    unit: f32,
}

/// The fonts and the letters smoothed so far. Kept by the monitor's thread.
pub(super) struct Letters {
    faces: Vec<Loaded>,
    kept: HashMap<(Face, u32, u32, char, u8), Option<Rc<Glyph>>>,
}

/// Places between two pixels a letter is smoothed at.
const BETWEEN: f32 = 4.0;

impl Letters {
    pub(super) fn new() -> Option<Letters> {
        let faces = FILES
            .iter()
            .map(|bytes| {
                let font = FontRef::try_from_slice(bytes).ok()?;
                let tall = font.height_unscaled();
                // (The name's face has no H; its N is as tall.)
                let id = [font.glyph_id('H'), font.glyph_id('N')].into_iter().find(|g| g.0 != 0)?;
                let bounds = font.outline(id)?.bounds;
                Some(Loaded { cap: (bounds.max.y - bounds.min.y).abs() / tall, unit: 1.0 / tall, font })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Letters { faces, kept: HashMap::new() })
    }

    /// The scale at which `style`'s capitals are a whole number of pixels
    /// high, and that number: their edges are then sharp.
    fn scale(&self, style: Style) -> (f32, f32) {
        let cap = style.cap.round().max(4.0);
        (cap / self.faces[style.face as usize].cap, cap)
    }

    fn advance(&self, face: Face, scale: f32, c: char) -> f32 {
        let f = &self.faces[face as usize];
        f.font.h_advance_unscaled(f.font.glyph_id(c)) * f.unit * scale
    }

    /// How far a letter's ink stands in from its cell, on the left and on
    /// the right.
    fn bearings(&self, face: Face, scale: f32, c: char) -> (f32, f32) {
        let f = &self.faces[face as usize];
        let id = f.font.glyph_id(c);
        let Some(o) = f.font.outline(id) else { return (0.0, 0.0) };
        let k = f.unit * scale;
        (o.bounds.min.x * k, (f.font.h_advance_unscaled(id) - o.bounds.max.x) * k)
    }

    /// A text's width from its first letter's ink to its last one's,
    /// `squeeze` as wide as it is made.
    pub(super) fn width(&self, style: Style, squeeze: f32, text: &str) -> f32 {
        self.natural(style, text) * squeeze
    }

    fn natural(&self, style: Style, text: &str) -> f32 {
        let (scale, cap) = self.scale(style);
        let n = text.chars().count();
        if n == 0 {
            return 0.0;
        }
        let all: f32 = text.chars().map(|c| self.advance(style.face, scale, c)).sum();
        let first = self.bearings(style.face, scale, text.chars().next().unwrap_or(' ')).0;
        let last = self.bearings(style.face, scale, text.chars().next_back().unwrap_or(' ')).1;
        all - first - last + (n - 1) as f32 * style.track * cap
    }

    fn glyph(&mut self, face: Face, scale: f32, squeeze: f32, c: char, part: u8) -> Option<Rc<Glyph>> {
        let key = (face, (scale * 64.0).round() as u32, (squeeze * 4096.0) as u32, c, part);
        if let Some(found) = self.kept.get(&key) {
            return found.clone();
        }
        if self.kept.len() > 4096 {
            self.kept.clear();
        }
        let font = &self.faces[face as usize].font;
        let id = font.glyph_id(c);
        let made = font
            .outline_glyph(id.with_scale_and_position(PxScale { x: scale * squeeze, y: scale }, point(f32::from(part) / BETWEEN, 0.0)))
            .map(|o| {
                let b = o.px_bounds();
                let (w, h) = (b.width() as u32, b.height() as u32);
                let mut mask = vec![0u8; (w * h) as usize];
                o.draw(|x, y, cover| {
                    // (Light strokes on a dark ground blended as they are look thin: lifted a little.)
                    if let Some(m) = mask.get_mut((y * w + x) as usize) {
                        *m = (cover.clamp(0.0, 1.0).powf(0.86) * 255.0).round() as u8;
                    }
                });
                Rc::new(Glyph { at: (b.min.x as i32, b.min.y as i32), size: (w, h), mask })
            });
        self.kept.insert(key, made.clone());
        made
    }

    /// Draws `text` with its capitals standing on `baseline`; returns the
    /// place of its ink's left and right edge.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &mut self,
        canvas: &mut Canvas,
        style: Style,
        squeeze: f32,
        (x, baseline): (f32, f32),
        align: Align,
        colour: [u8; 3],
        text: &str,
    ) -> (f32, f32) {
        let (Some(first), Some(last)) = (text.chars().next(), text.chars().next_back()) else { return (x, x) };
        let (scale, cap) = self.scale(style);
        let width = self.width(style, squeeze, text);
        let left = self.bearings(style.face, scale, first).0 * squeeze;
        let start = match align {
            Align::Left => x - left,
            Align::Middle => x - width / 2.0 - left,
            Align::Right => {
                let own = self.bearings(style.face, scale, last).1;
                let edge = if last.is_ascii_digit() { self.bearings(style.face, scale, '0').1 } else { own };
                x - width - left + (own - edge).clamp(-1.0, 1.0) * squeeze
            }
        };
        let base = baseline.round() as i32;
        let mut pen = start;
        for c in text.chars() {
            let whole = pen.floor();
            let part = ((pen - whole) * BETWEEN).round() as u8;
            let (whole, part) = if part as f32 >= BETWEEN { (whole + 1.0, 0) } else { (whole, part) };
            if let Some(g) = self.glyph(style.face, scale, squeeze, c, part) {
                canvas.mask(whole as i32 + g.at.0, base + g.at.1, g.size, &g.mask, colour);
            }
            pen += (self.advance(style.face, scale, c) + style.track * cap) * squeeze;
        }
        (start + left, start + left + width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_share_one_width_and_both_alphabets_are_there() {
        let l = Letters::new().expect("the bundled fonts");
        for face in [Face::Text, Face::Bold, Face::Heavy, Face::Mono] {
            let w = l.advance(face, 40.0, '0');
            assert!("123456789".chars().all(|c| (l.advance(face, 40.0, c) - w).abs() < 0.01), "{face:?}");
        }
        for face in [Face::Text, Face::Bold, Face::Mono] {
            let f = &l.faces[face as usize].font;
            assert!("Series X Performance × GiB % Кадр Щёткаэюя".chars().all(|c| f.glyph_id(c).0 != 0), "{face:?}");
        }
        assert!("COGNAC".chars().all(|c| l.faces[Face::Logo as usize].font.glyph_id(c).0 != 0));
    }

    #[test]
    fn a_right_aligned_figure_ends_at_its_place() {
        let mut l = Letters::new().expect("the bundled fonts");
        let mut c = Canvas::new(200, 60);
        for text in ["60.7", "11.1", "99.8"] {
            let (_, right) = l.draw(&mut c, style(Face::Bold, 20.0, 0.05), 1.0, (180.0, 40.0), Align::Right, [255; 3], text);
            assert!((right - 180.0).abs() <= 1.01, "{text} ends at {right}");
        }
        assert!(c.px.chunks_exact(4).any(|p| p[3] == 255));
    }
}
