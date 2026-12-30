//! Shaping: text to positioned glyphs, with a plan kept per font and settings.

use std::ops::Range;

use harfrust::{Buffer, Direction, Feature, Script, ShapeOptions, ShapePlan, ShaperFont, Tag};
use skrifa::Font;

use crate::cache::FastMap;

/// A shaped glyph: ID, offsets right and up, and advance.
pub(crate) type ShapedGlyph = (u16, f32, f32, f32);

/// What a shaping plan depends on besides the text.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Settings {
    /// The slot of the face, which fixes the font and its weight.
    pub(crate) slot: u8,
    /// The optical-size coordinate the face is shaped at.
    pub(crate) optical: i16,
    pub(crate) script: Script,
    pub(crate) rtl: bool,
    /// Whether the `liga` and `calt` features are on.
    pub(crate) ligatures: bool,
}

/// Maximum plans kept; cleared when full.
const PLANS: usize = 256;

#[derive(Default)]
pub(crate) struct Shaper {
    /// Reused between calls, as are the two below.
    buffer: Buffer,
    plans: FastMap<Settings, ShapePlan>,
    /// The glyphs of the last call, in the order shaped.
    glyphs: Vec<ShapedGlyph>,
    /// Its clusters in that order: the first byte and the glyphs of each.
    clusters: Vec<(u32, Range<usize>)>,
}

impl Shaper {
    /// Shapes `text` in `font` and passes each cluster to `each` from left to right: its byte
    /// range in `text` and its glyphs, with distances in font units times `scale`.
    pub(crate) fn shape(
        &mut self,
        font: &Font,
        settings: Settings,
        text: &str,
        scale: f32,
        mut each: impl FnMut(Range<u32>, &[ShapedGlyph]),
    ) {
        let direction = match settings.rtl {
            true => Direction::RightToLeft,
            false => Direction::LeftToRight,
        };
        let value = u32::from(settings.ligatures);
        let features = [
            Feature::new(Tag::new(b"liga"), value, ..),
            Feature::new(Tag::new(b"calt"), value, ..),
        ];
        if self.plans.len() >= PLANS && !self.plans.contains_key(&settings) {
            self.plans.clear();
        }
        let plan = self.plans.entry(settings).or_insert_with(|| {
            ShapePlan::new(font, direction, Some(settings.script), None, &features)
        });
        let buffer = &mut self.buffer;
        buffer.clear();
        buffer.push_str(text);
        buffer.set_direction(direction);
        buffer.set_script(Some(settings.script));
        let options = ShapeOptions::new().plan(Some(plan)).features(&features);
        self.glyphs.clear();
        self.clusters.clear();
        // Positions in 64ths of a font unit keep the fractions of variable fonts.
        let shaper = ShaperFont::new(font).with_scale(i32::from(font.units_per_em()) * 64);
        if harfrust::shape(&shaper, buffer, options).is_err() {
            return;
        }
        let scale = scale / 64.0;
        let infos = buffer.glyph_infos();
        for (at, (info, position)) in infos.iter().zip(buffer.glyph_positions()).enumerate() {
            self.glyphs.push((
                info.glyph_id as u16,
                position.x_offset as f32 * scale,
                position.y_offset as f32 * scale,
                position.x_advance as f32 * scale,
            ));
            // Glyphs of a cluster are adjacent.
            match self.clusters.last_mut() {
                Some((cluster, glyphs)) if *cluster == info.cluster => glyphs.end = at + 1,
                _ => self.clusters.push((info.cluster, at..at + 1)),
            }
        }
        // A cluster ends where the next in the text starts: to the left in right-to-left text.
        let clusters = &self.clusters;
        for (at, (start, glyphs)) in clusters.iter().enumerate() {
            let next = match settings.rtl {
                true => at.checked_sub(1).map(|at| &clusters[at]),
                false => clusters.get(at + 1),
            };
            let end = next.map_or(text.len() as u32, |next| next.0);
            each(*start..end, &self.glyphs[glyphs.clone()]);
        }
    }
}
