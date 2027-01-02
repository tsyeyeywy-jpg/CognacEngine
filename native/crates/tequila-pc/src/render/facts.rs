//! What the panels say of the renderer ([`crate::panels`]), in the words `tequila-overlay` has for it.
use tequila_overlay::Now;

use super::{card, cvv, dlss, frames, generate, hdr, hooks, limit, neural, reflex, rr, upscaler, warp};

/// How things stand, for a picture of this size in a window with so many dots an inch, so high inside.
pub(crate) fn now(output: [u32; 2], window: Option<(u32, u32)>) -> Now {
    let who = upscaler::who();
    let number = match who {
        upscaler::Who::Dlss => tequila_overlay::DLSS,
        upscaler::Who::Fsr => tequila_overlay::FSR,
        upscaler::Who::Xess => tequila_overlay::XESS,
        upscaler::Who::Anr => tequila_overlay::ANR,
        upscaler::Who::Own => 0,
    };
    // The window may show the picture larger than it is made: what is drawn is a part of the picture, not of the window.
    let drawn = upscaler::draws_for(made(output, upscaler::shown_larger()));
    let (memory, kept) = (card::groups(), super::figures::kept());
    let (count, by) = (generate::wanted().unwrap_or(0), generate::asked().1);
    let size = (output[0] > 0).then_some((output[0], output[1]));
    Now {
        drawn_for: drawn.map(|(_, [w, h])| [w, h, output[0], output[1]]),
        output: size,
        upscaler: number,
        model: (who == upscaler::Who::Dlss).then(dlss::model_letter).flatten(),
        upscaler_version: match who {
            upscaler::Who::Fsr => super::fsr::version(),
            upscaler::Who::Xess => super::xess::version(),
            upscaler::Who::Anr => super::anr::version(),
            _ => None,
        },
        ray_tracing: super::finds_with_rays(),
        ray_reconstruction: match who {
            upscaler::Who::Dlss => dlss::last_was_rays(),
            upscaler::Who::Anr => super::anr::last_was_rays(),
            _ => false,
        },
        reconstruction_waits: if who == upscaler::Who::Dlss { rr::waits(dlss::last_was_rays(), super::finds_with_rays()) } else { None },
        neural_asked: neural::asked(),
        neural: neural::works(),
        generated_each: count,
        generator: Some(by.name()),
        hdr: hdr::on(),
        reflex: reflex::now() != 0,
        series_s: std::env::var("LARP_CONSOLE").is_ok_and(|which| which.trim().eq_ignore_ascii_case("series-s")),
        warp: warp::stands(),
        memory,
        pools: [kept.files, kept.drawn, kept.buffers, kept.rays],
        free: kept.free,
        memory_target: memory.and_then(|[[budget, _], _]| limit::target(budget, limit::of(budget), limit::by_hand())),
        card_memory: super::card_memory(),
        gpu_sensors: Default::default(),
        card: {
            let mut name = super::card_name().unwrap_or_default();
            if cvv::using_shared_fallback() && !name.is_empty() {
                name.push_str(" (ReBAR OFF / L0)");
            }
            name
        },
        // (Those of the start that are not even in the queue yet are of its bar, too.)
        pipelines: {
            let [made, making, waiting] = hooks::pipelines();
            [made, making, waiting + super::preload::coming()]
        },
        starting: false,
        world_for: frames::world_for(),
        window,
    }
}

/// How large the picture of a window is made that shows it `larger` times as wide.
fn made(window: [u32; 2], larger: f32) -> [u32; 2] {
    window.map(|n| if larger > 1.0 { (n as f32 / larger).round() as u32 } else { n })
}

#[cfg(test)]
mod tests {
    use super::made;

    #[test]
    fn a_picture_shown_larger_is_said_as_it_is_made() {
        assert_eq!(made([2560, 1440], 1.6), [1600, 900]);
        assert_eq!(made([2560, 1440], 1.0), [2560, 1440]);
        assert_eq!(made([1920, 1080], 1920.0 / 1280.0), [1280, 720]);
        assert_eq!(made([0, 0], 1.6), [0, 0]);
    }
}
