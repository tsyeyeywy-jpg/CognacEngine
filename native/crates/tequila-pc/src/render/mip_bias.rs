//! What is added to the level at which surfaces are read (`LARP_MIP_BIAS`): the scene has fewer pixels than the screen under an upscaler, and textures
//! would be read a level too coarse for it. From Tequila's `mip_bias.rs` and `sampler.rs`, in part after larp-more-better v0.7.0 (GPL-3.0-or-later).
//!
//! The engine has marked some of its samplers for its own upscaler with a second number below nought. That is made softer, whatever the mode, and
//! nothing comes on top of it but a number the player chose.
use std::sync::OnceLock;

use larp_game::settings::{MIP_AUTO, MIP_AUTO_SOFT, MIP_STABLE};

/// `LARP_TEXTURE_BIAS=nvidia`: the marked ones go by the numbers of NVIDIA's guide.
fn nvidia() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_TEXTURE_BIAS").is_ok_and(|v| v.trim().eq_ignore_ascii_case("nvidia")))
}

/// `wanted`: the player's levels or mode, nought for the engine's own; `part`: how much of the output's width is drawn for an upscaler of ours; `own` and
/// `second`: the sampler's two numbers. `screen`: more is made of the picture than the player's size has ([`crate::settings::is_for_screen`]). A number
/// that was chosen for a picture as large as it is drawn is too little then: the textures go as fine as the part asks for, or as the player, whichever
/// is finer. Both together are too much: of cloth drawn in 1600x900 and made 2560x1440, -0.68 comes to 36.6 dB of what is right, -0.93 to 35.6 and
/// -0.25 to 35.3 (`picture_bench.rs`).
pub(super) fn added(wanted: f32, part: Option<f32>, own: f32, second: f32, screen: bool) -> f32 {
    if wanted == 0.0 {
        return 0.0;
    }
    let second = if second.is_finite() { second.clamp(-2.0, 31.0 / 16.0) } else { 0.0 };
    let part = part.filter(|p| p.is_finite() && *p > 0.0);
    let level = |own: f32| match f64::from(wanted) {
        // (NVIDIA's guide for DLSS wants one level more on top.)
        MIP_AUTO => part.map_or(0.0, |p| p.log2() - 1.0),
        MIP_AUTO_SOFT => part.map_or(0.0, f32::log2),
        // (Only where the engine has not asked for finer ones already.)
        MIP_STABLE => part.filter(|&p| p < 1.0 && own >= 0.0).map_or(0.0, f32::log2),
        larp_game::settings::MIP_ZERO => 0.0,
        // (Those the engine marked are finer by the part already.)
        _ if screen && wanted < 0.0 && own >= 0.0 && second >= 0.0 => part.filter(|&p| p < 1.0).map_or(wanted, |p| wanted.min(p.log2())),
        _ => wanted,
    };
    let mode = [MIP_AUTO, MIP_AUTO_SOFT, MIP_STABLE].contains(&f64::from(wanted));
    match (second < 0.0, mode) {
        (true, true) => softer(second, part, nvidia()),
        (true, false) => softer(second, part, nvidia()) + level(own),
        (false, true) => second + level(own + second),
        (false, false) => second + level(own),
    }
}

/// The engine's mark, which is log2 of the part less one, at least -2.
fn softer(second: f32, part: Option<f32>, nvidia: bool) -> f32 {
    let part = part.filter(|&p| p > 0.2);
    let by = if nvidia {
        // The guide's within 0.05, less and less of it towards the full size.
        let part = part.unwrap_or_else(|| 2f32.powf((second + 1.0).min(0.0)));
        if part >= 0.99 {
            1.0
        } else {
            let coarser = part.log2();
            let wants = coarser - ((0.99 - part) / (0.99 - 0.85)).clamp(0.0, 1.0) * 0.95;
            (wants - (coarser - 1.0).clamp(-2.0, 0.0)).clamp(-1.0, 1.0)
        }
    } else {
        let coarser = part.filter(|&p| p <= 1.0).map_or((-(second + 1.0)).max(0.0), |p| -p.log2());
        let by = if coarser <= 1.0 { coarser } else { 1.0 + (coarser - 1.0) * (0.25 / 0.585) };
        ((by * 100.0).round() / 100.0).max(0.58)
    };
    (second + by).clamp(-3.0, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STABLE: f32 = MIP_STABLE as f32;

    #[test]
    fn zero_offset_keeps_the_secondary_bias_and_off_skips_it() {
        assert_eq!(added(larp_game::settings::MIP_ZERO as f32, None, 0.0, 0.5, true), 0.5);
        assert_eq!(added(0.0, None, 0.0, 0.5, true), 0.0);
    }

    #[test]
    fn a_number_for_the_full_size_is_no_less_than_a_larger_screen_needs() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} {b}");
        let of = |wanted, own, second, screen| added(wanted, Some(0.625), own, second, screen);
        near(of(-0.25, 0.0, 0.0, true), -0.678);
        near(of(-1.0, 0.0, 0.0, true), -1.0);
        // Coarser is what the player meant, and a sampler of the engine's that is finer already gets no more than that number.
        assert_eq!([of(0.5, 0.0, 0.0, true), of(-0.25, -0.5, 0.0, true), of(-0.25, 0.0, 0.0, false)], [0.5, -0.25, -0.25]);
        assert_eq!(of(-0.25, 0.0, -1.678, true), of(-0.25, 0.0, -1.678, false));
        assert_eq!(added(-0.25, Some(1.0), 0.0, 0.0, true), -0.25);
    }

    #[test]
    fn a_mode_follows_what_is_drawn_and_never_asks_twice() {
        let added = |wanted, part, own, second| super::added(wanted, part, own, second, false);
        let [auto, soft] = [MIP_AUTO as f32, MIP_AUTO_SOFT as f32];
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} {b}");
        near(added(auto, Some(2.0 / 3.0), 0.0, 0.0), -1.585);
        near(added(soft, Some(0.5), -1.0, 0.0), -1.0);
        near(added(STABLE, Some(2.0 / 3.0), 0.0, 0.0), -0.585);
        near(added(STABLE, Some(0.5), 0.25, 0.0), -1.0);
        for (part, own) in [(Some(0.5), -0.25), (Some(1.0), 0.0), (Some(1.5), 0.0), (None, 0.0)] {
            assert_eq!(added(STABLE, part, own, 0.0), 0.0);
        }
        assert_eq!([added(auto, None, 0.0, 0.0), added(-1.5, None, 0.0, 0.0), added(0.5, Some(0.5), 0.0, 0.0), added(0.0, Some(0.5), 0.0, -2.0)], [0.0, -1.5, 0.5, 0.0]);
        assert_eq!(added(STABLE, None, 0.25, 0.5), 0.5);
    }

    /// The numbers of Tequila's own test.
    #[test]
    fn what_the_engine_marked_is_made_softer() {
        for (part, second, plain, guide) in
            [(1.0, -1.0, -0.42, 0.0), (2.0 / 3.0, -1.585, -1.005, -1.535), (0.5, -2.0, -1.0, -1.95), (1.0 / 3.0, -2.0, -0.75, -2.534_962_4), (0.5, -0.5, 0.0, -0.45)]
        {
            let is = [false, true].map(|nvidia| softer(second, Some(part), nvidia));
            assert!((is[0] - plain).abs() < 1e-3 && (is[1] - guide).abs() < 1e-3, "{part} {second}: {is:?}");
        }
        if !nvidia() {
            assert!((added(STABLE, Some(0.5), 0.0, -2.0, false) + 1.0).abs() < 1e-5 && (added(0.5, Some(0.5), 0.0, -2.0, false) + 0.5).abs() < 1e-5);
        }
    }
}
