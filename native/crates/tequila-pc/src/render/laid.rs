//! What the player wants of the finished picture (`docs/PC_RENDER.md`, "Present"): the present's draw goes by it ([`super::screen`]).
use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

use super::frames;
use super::textures::Shape;
use crate::engine::hud_width;
use larp_game::settings::ColorControl;

/// In EV, the bits of it.
static EXPOSURE: AtomicU32 = AtomicU32::new(0);
/// The bits of how large the radar is.
static RADAR: AtomicU32 = AtomicU32::new(1f32.to_bits());
static AT_EDGE: AtomicBool = AtomicBool::new(false);
/// How many frames had been shown when the engine last drew its radar, and one more; 0: never yet.
static DREW_RADAR: AtomicU64 = AtomicU64::new(0);

// Congac full SDR/HDR scene color grading controls (synced 1:1 with settings.ini & Classic).
static GRADE_ENABLED: AtomicBool = AtomicBool::new(false);
static GRADE_EXPOSURE: AtomicU32 = AtomicU32::new(0);
static GRADE_BRIGHTNESS: AtomicU32 = AtomicU32::new(0);
static GRADE_CONTRAST: AtomicU32 = AtomicU32::new(1f32.to_bits());
static GRADE_GAMMA: AtomicU32 = AtomicU32::new(1f32.to_bits());
static GRADE_SHADOWS: AtomicU32 = AtomicU32::new(0);
static GRADE_HIGHLIGHTS: AtomicU32 = AtomicU32::new(0);
static GRADE_BLACK_LEVEL: AtomicU32 = AtomicU32::new(0);
static GRADE_SATURATION: AtomicU32 = AtomicU32::new(1f32.to_bits());
static GRADE_VIBRANCE: AtomicU32 = AtomicU32::new(0);
static GRADE_TEMPERATURE: AtomicU32 = AtomicU32::new(0);
static GRADE_TINT: AtomicU32 = AtomicU32::new(0);
static GRADE_RED_GAIN: AtomicU32 = AtomicU32::new(1f32.to_bits());
static GRADE_GREEN_GAIN: AtomicU32 = AtomicU32::new(1f32.to_bits());
static GRADE_BLUE_GAIN: AtomicU32 = AtomicU32::new(1f32.to_bits());
static GRADE_CLARITY: AtomicU32 = AtomicU32::new(0);
static GRADE_HDR_KNEE: AtomicU32 = AtomicU32::new(0);

pub(crate) fn set_color(control: ColorControl, value: Option<f64>) {
    let f = |lo: f32, hi: f32, def: f32| -> f32 {
        match value {
            Some(v) if v.is_finite() => (v as f32).clamp(lo, hi),
            _ => def,
        }
    };
    match control {
        ColorControl::Enabled => GRADE_ENABLED.store(value.is_some_and(|v| v >= 0.5), Relaxed),
        ColorControl::Exposure => GRADE_EXPOSURE.store(f(-2.0, 2.0, 0.0).to_bits(), Relaxed),
        ColorControl::Brightness => GRADE_BRIGHTNESS.store(f(-0.5, 0.5, 0.0).to_bits(), Relaxed),
        ColorControl::Contrast => GRADE_CONTRAST.store(f(0.5, 2.0, 1.0).to_bits(), Relaxed),
        ColorControl::Gamma => GRADE_GAMMA.store(f(0.5, 2.0, 1.0).to_bits(), Relaxed),
        ColorControl::Shadows => GRADE_SHADOWS.store(f(-0.5, 1.0, 0.0).to_bits(), Relaxed),
        ColorControl::Highlights => GRADE_HIGHLIGHTS.store(f(-0.5, 1.0, 0.0).to_bits(), Relaxed),
        ColorControl::BlackLevel => GRADE_BLACK_LEVEL.store(f(-0.2, 0.2, 0.0).to_bits(), Relaxed),
        ColorControl::Saturation => GRADE_SATURATION.store(f(0.0, 2.0, 1.0).to_bits(), Relaxed),
        ColorControl::Vibrance => GRADE_VIBRANCE.store(f(-1.0, 1.0, 0.0).to_bits(), Relaxed),
        ColorControl::Temperature => GRADE_TEMPERATURE.store(f(-1.0, 1.0, 0.0).to_bits(), Relaxed),
        ColorControl::Tint => GRADE_TINT.store(f(-1.0, 1.0, 0.0).to_bits(), Relaxed),
        ColorControl::RedGain => GRADE_RED_GAIN.store(f(0.5, 1.5, 1.0).to_bits(), Relaxed),
        ColorControl::GreenGain => GRADE_GREEN_GAIN.store(f(0.5, 1.5, 1.0).to_bits(), Relaxed),
        ColorControl::BlueGain => GRADE_BLUE_GAIN.store(f(0.5, 1.5, 1.0).to_bits(), Relaxed),
        ColorControl::Clarity => GRADE_CLARITY.store(f(0.0, 1.0, 0.0).to_bits(), Relaxed),
        ColorControl::HdrKnee => GRADE_HDR_KNEE.store(f(0.0, 1.0, 0.0).to_bits(), Relaxed),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GradeParams {
    pub(super) active: bool,
    pub(super) brightness: f32,
    pub(super) contrast: f32,
    pub(super) gamma: f32,
    pub(super) shadows: f32,
    pub(super) highlights: f32,
    pub(super) black_level: f32,
    pub(super) saturation: f32,
    pub(super) vibrance: f32,
    pub(super) tint: f32,
    pub(super) red_gain: f32,
    pub(super) green_gain: f32,
    pub(super) blue_gain: f32,
    pub(super) clarity: f32,
    pub(super) hdr_knee: f32,
}

impl GradeParams {
    pub(super) const OFF: Self = Self {
        active: false,
        brightness: 0.0,
        contrast: 1.0,
        gamma: 1.0,
        shadows: 0.0,
        highlights: 0.0,
        black_level: 0.0,
        saturation: 1.0,
        vibrance: 0.0,
        tint: 0.0,
        red_gain: 1.0,
        green_gain: 1.0,
        blue_gain: 1.0,
        clarity: 0.0,
        hdr_knee: 0.0,
    };

    fn now() -> Self {
        if !GRADE_ENABLED.load(Relaxed) {
            return Self::OFF;
        }
        let g = Self {
            active: false,
            brightness: f32::from_bits(GRADE_BRIGHTNESS.load(Relaxed)),
            contrast: f32::from_bits(GRADE_CONTRAST.load(Relaxed)),
            gamma: f32::from_bits(GRADE_GAMMA.load(Relaxed)),
            shadows: f32::from_bits(GRADE_SHADOWS.load(Relaxed)),
            highlights: f32::from_bits(GRADE_HIGHLIGHTS.load(Relaxed)),
            black_level: f32::from_bits(GRADE_BLACK_LEVEL.load(Relaxed)),
            saturation: f32::from_bits(GRADE_SATURATION.load(Relaxed)),
            vibrance: f32::from_bits(GRADE_VIBRANCE.load(Relaxed)),
            tint: f32::from_bits(GRADE_TINT.load(Relaxed)),
            red_gain: f32::from_bits(GRADE_RED_GAIN.load(Relaxed)),
            green_gain: f32::from_bits(GRADE_GREEN_GAIN.load(Relaxed)),
            blue_gain: f32::from_bits(GRADE_BLUE_GAIN.load(Relaxed)),
            clarity: f32::from_bits(GRADE_CLARITY.load(Relaxed)),
            hdr_knee: f32::from_bits(GRADE_HDR_KNEE.load(Relaxed)),
        };
        let eps = 1e-4;
        let non_neutral = g.brightness.abs() > eps
            || (g.contrast - 1.0).abs() > eps
            || (g.gamma - 1.0).abs() > eps
            || g.shadows.abs() > eps
            || g.highlights.abs() > eps
            || g.black_level.abs() > eps
            || (g.saturation - 1.0).abs() > eps
            || g.vibrance.abs() > eps
            || g.tint.abs() > eps
            || (g.red_gain - 1.0).abs() > eps
            || (g.green_gain - 1.0).abs() > eps
            || (g.blue_gain - 1.0).abs() > eps
            || g.clarity.abs() > eps
            || g.hdr_knee.abs() > eps;
        Self { active: non_neutral, ..g }
    }
}

/// The picture under the interface is brighter by so many EV (0: as the engine made it).
pub(crate) fn set_exposure(ev: f32) {
    EXPOSURE.store(if ev.is_finite() { ev.clamp(-2.0, 2.0) } else { 0.0 }.to_bits(), Relaxed);
}

/// Scene tint from Darner's render/laid.rs (b71ed85, GPL-3.0-or-later).
static WARMTH: AtomicU32 = AtomicU32::new(0);

/// The picture under the interface is bluer (down to -1) or yellower (up to 1; 0: as the engine made it).
pub(crate) fn set_warmth(warmth: f32) {
    WARMTH.store(if warmth.is_finite() { warmth.clamp(-1.0, 1.0) } else { 0.0 }.to_bits(), Relaxed);
}

/// How large the radar is, of its usual size.
pub(crate) fn set_radar_scale(scale: f32) {
    RADAR.store(if scale.is_finite() { scale.clamp(0.5, 1.5) } else { 1.0 }.to_bits(), Relaxed);
}

/// The radar goes to the edge of a picture that is wider than the interface.
pub(crate) fn set_radar_at_edge(edge: bool) {
    AT_EDGE.store(edge, Relaxed);
}

/// The engine draws into a texture and into nothing else. The radar has one of its own, which no other is as large as (seen in a capture of the
/// console's program). While the engine draws into it there is a radar on the screen, and not a menu in its place.
pub(super) fn drawn_into(shape: &Shape) {
    if is_radar(shape.width as u32, shape.height, shape.format) {
        DREW_RADAR.store(frames::so_far() + 1, Relaxed);
        static FIRST: Once = Once::new();
        FIRST.call_once(|| tracing::info!("PC renderer: the engine draws its radar; hud_scale and hud_placement are for it"));
    }
}

fn is_radar(width: u32, height: u32, format: u32) -> bool {
    (width, height) == (994, 624) && matches!(format, 87 | 90 | 91)
}

/// How much lighter the dark parts of it get, the bits of it.
static LIFT: AtomicU32 = AtomicU32::new(0);

/// 0 (not at all) to 0.3 of the screen's white. (On an ordinary screen only.)
pub(crate) fn set_lift(lift: f32) {
    LIFT.store(if lift.is_finite() { lift.clamp(0.0, 0.3) } else { 0.0 }.to_bits(), Relaxed);
}

/// All of it, as it is for one present.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Wanted {
    /// EV.
    pub(super) exposure: f32,
    /// -1 to 1.
    pub(super) warmth: f32,
    pub(super) scale: f32,
    pub(super) at_edge: bool,
    /// There is a radar.
    pub(super) radar: bool,
    pub(super) lift: f32,
    /// The part of the interface's width that the player's safe zone takes.
    pub(super) zone: f32,
    pub(super) grade: GradeParams,
}

impl Wanted {
    pub(super) fn now() -> Wanted {
        // (Lists are recorded ahead of what the window shows.)
        const LATELY: u64 = 4;
        let drew = DREW_RADAR.load(Relaxed);
        let grade_on = GRADE_ENABLED.load(Relaxed);
        let base_exp = f32::from_bits(EXPOSURE.load(Relaxed));
        let grade_exp = if grade_on { f32::from_bits(GRADE_EXPOSURE.load(Relaxed)) } else { 0.0 };
        let base_warmth = f32::from_bits(WARMTH.load(Relaxed));
        let grade_temp = if grade_on { f32::from_bits(GRADE_TEMPERATURE.load(Relaxed)) } else { 0.0 };
        Wanted {
            exposure: (base_exp + grade_exp).clamp(-2.0, 2.0),
            warmth: (base_warmth + grade_temp).clamp(-1.0, 1.0),
            scale: f32::from_bits(RADAR.load(Relaxed)),
            at_edge: AT_EDGE.load(Relaxed),
            lift: f32::from_bits(LIFT.load(Relaxed)),
            zone: hud_width::zone(),
            radar: drew != 0 && frames::so_far() <= drew + LATELY,
            grade: GradeParams::now(),
        }
    }

    /// What light is multiplied by; exactly 1: nothing is done to it.
    pub(super) fn times(&self) -> f32 {
        self.exposure.exp2()
    }

    /// What its red, green and blue are multiplied by for how warm it is, as light; grey stays as bright as it was (BT.709's weights, or BT.2020's
    /// for a `bright` picture). Exactly 1 each: nothing is done to it.
    pub(super) fn tint(&self, bright: bool) -> [f32; 3] {
        if self.warmth == 0.0 {
            return [1.0; 3];
        }
        // At the ends red and blue are a little less than a stop apart.
        let red = (0.45 * self.warmth).exp2();
        let of = [red, 1.0, 1.0 / red];
        let weights = if bright { [0.2627, 0.6780, 0.0593] } else { [0.2126, 0.7152, 0.0722] };
        let grey: f32 = of.iter().zip(weights).map(|(c, w)| c * w).sum();
        of.map(|c| c / grey)
    }

    /// How an interface of the size `of` lies on a picture of `size`: how much of its width it takes (in the middle), how large the radar is
    /// (0: it is where it is), and where the radar's left end is.
    pub(super) fn places(&self, size: [u32; 2], of: [u32; 2]) -> [f32; 3] {
        let wide = |[w, h]: [u32; 2]| w as f32 / h.max(1) as f32;
        let fit = if wide(size) > wide(of) * 1.001 { wide(of) / wide(size) } else { 1.0 };
        let middle = (1.0 - fit) / 2.0;
        let edge = if self.at_edge { 0.0 } else { middle };
        let moved = self.radar && (self.scale != 1.0 || edge != middle);
        [fit, if moved { self.scale } else { 0.0 }, edge]
    }

    /// Where the radar and what belongs to it are in an interface of the size `of`, from and to, as parts of its width. In a zone narrower than the
    /// engine has it the radar is further in, and this is no wider than the radar needs: subtitles may be beside it.
    pub(super) fn across(&self, [width, height]: [u32; 2]) -> [f32; 2] {
        const PART: f32 = 0.2;
        if self.zone >= hud_width::SLIDER_LEAST {
            return [0.0, PART];
        }
        let edge = (1.0 - self.zone) / 2.0;
        let usual = 16.0 / 9.0 * height as f32 / width.max(1) as f32;
        [edge, edge + PART * usual.min(1.0)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tint_preserves_neutral_luminance_in_both_colour_spaces() {
        for (bright, weights) in [(false, [0.2126, 0.7152, 0.0722]), (true, [0.2627, 0.678, 0.0593])] {
            let tint = |warmth| Wanted { grade: crate::render::laid::GradeParams::OFF, exposure: 0.0, warmth, lift: 0.0, scale: 1.0, at_edge: false, radar: false, zone: 1.0 }.tint(bright);
            assert_eq!(tint(0.0), [1.0; 3]);
            for warmth in [-1.0, -0.25, 0.25, 1.0] {
                let rgb = tint(warmth);
                let light: f32 = rgb.into_iter().zip(weights).map(|(c, w)| c * w).sum();
                assert!((light - 1.0).abs() < 1e-5);
                assert_eq!(rgb[0] > rgb[2], warmth > 0.0);
            }
        }
    }

    #[test]
    fn the_radar_moves_only_if_it_is_there_and_somebody_wants_it() {
        let w = |scale, at_edge, radar| Wanted { grade: crate::render::laid::GradeParams::OFF, exposure: 0.0, warmth: 0.0, lift: 0.0, scale, at_edge, radar, zone: 1.0 };
        let (own, usual, ultra) = ([3840, 2160], [2560, 1440], [3440, 1440]);
        assert_eq!(w(1.0, false, true).places(usual, own), [1.0, 0.0, 0.0]);
        assert_eq!(w(1.0, true, true).places(usual, own), [1.0, 0.0, 0.0], "the edges are the same");
        assert_eq!(w(0.75, false, true).places(usual, own), [1.0, 0.75, 0.0]);
        assert_eq!(w(0.75, false, false).places(usual, own), [1.0, 0.0, 0.0], "a menu");
        let [fit, radar, edge] = w(1.0, false, true).places(ultra, own);
        assert!((fit - 2560.0 / 3440.0).abs() < 1e-5 && radar == 0.0 && (edge - 440.0 / 3440.0).abs() < 1e-5);
        assert_eq!(w(1.0, true, true).places(ultra, own)[1..], [1.0, 0.0]);
        // An interface laid out for the wide picture covers all of it.
        assert_eq!(w(1.0, false, true).places(ultra, [5160, 2160])[0], 1.0);
        assert!(is_radar(994, 624, 87) && !is_radar(994, 624, 28) && !is_radar(3840, 2160, 87));
    }

    #[test]
    fn the_radar_is_found_in_a_narrow_zone() {
        let across = |zone, of| Wanted { grade: crate::render::laid::GradeParams::OFF, exposure: 0.0, warmth: 0.0, lift: 0.0, scale: 0.5, at_edge: false, radar: true, zone }.across(of);
        let wide = [7680, 2160];
        for zone in [1.0, 0.95, 0.93] {
            assert_eq!(across(zone, wide), [0.0, 0.2]);
        }
        // Seen at 5120x1440 in a zone of 43:18: the radar is from 0.172 to 0.254 of the width. In one of 16:9 it is as much further in.
        for (zone, from, to) in [(0.671875, 0.172, 0.254), (0.5, 0.258, 0.340)] {
            let [first, last] = across(zone, wide);
            assert!(first < from && to < last && last < 0.36, "{zone}: {first} to {last}");
            // Smaller, it is still at the zone's edge, below what else is there.
            assert!(from - (first + (from - first) * 0.75) < 0.005, "{zone}: {first}");
        }
    }
}
