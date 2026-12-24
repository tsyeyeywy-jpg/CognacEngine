//! The title's variable-rate shading (`RSSetShadingRate`, slot 124 of its
//! lists, vt+0x3f0 on newer ones): one pixel shader run for 1x2, 2x1, 2x2 or
//! more pixels of a draw, at full resolution of depth and edges. The console
//! has it in hardware and so has every card of the layer's (tier 1), but the
//! call was dropped, so the title's own switch (`vrs_enabled`) changed
//! nothing.
//!
//! The rate is the title's draw state, kept by [`crate::draw::State`]. It is
//! put on the host list around each draw it is for and taken off behind it
//! ([`begin`], [`end`]): the layer records work of its own between the
//! title's draws (a depth texture's twin, the overlay), which must run at
//! every pixel.
//!
//! Of the rates a draw may combine, only the list's own is known here: the
//! translated geometry stages export no rate of their own and the title sets
//! no rate image (its slot says so once if it ever does), so those two are
//! 1x1 and the combiners are worked out against that ([`Rate::of`]).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;

use crate::host::HostList;

/// A shading rate of the title's, as its draw state keeps it: a
/// `D3D12_SHADING_RATE`, 0 for every pixel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rate(u8);

/// The rates there are: 1x1, 1x2, 2x1, 2x2, and the ones only some cards
/// have, 2x4, 4x2, 4x4.
const RATES: [u32; 7] = [0, 1, 4, 5, 6, 9, 10];
const TWO_BY_TWO: u8 = 5;

impl Rate {
    /// The rate of a draw after `rate` and `combiners`, with 1x1 from the
    /// geometry stage and from the image. A combiner that keeps the list's
    /// rate against 1x1: PASSTHROUGH, MAX, SUM; one that does not: OVERRIDE,
    /// MIN. A value that is no rate is every pixel.
    pub(crate) fn of(rate: u32, combiners: [u32; 2]) -> Rate {
        let kept = combiners.iter().all(|c| matches!(c, 0 | 3 | 4));
        if kept && RATES.contains(&rate) { Rate(rate as u8) } else { Rate(0) }
    }

    pub(crate) fn coarse(self) -> bool {
        self.0 != 0
    }

    // Only refine the title's own coarse requests. Never coarsen 1x1 or
    // expand along an axis where the title asked for full detail. At native
    // resolution the anti-aliasing builds its picture out of each pixel's
    // own samples, and a heavy scene is held by its geometry and not by its
    // pixels: so every pixel is shaded while the lighter steps do, then two
    // at a time, and four at a time only in the last step where the title
    // asked for more than that (what is farthest or fastest).
    fn bounded(self, step: u8, cut: bool) -> Self {
        match (step, self.0) {
            (0..=2, _) => Rate(0),
            (_, 0 | 1 | 4) => self,
            (3, _) => Rate(4),
            (_, r) if cut || r <= TWO_BY_TWO => Rate(4),
            _ => Rate(TWO_BY_TWO),
        }
    }

    /// The rate the card runs for it: the nearest it has.
    fn on_card(self, additional: bool) -> D3D12_SHADING_RATE {
        let rate = if self.0 > TWO_BY_TWO && !additional { TWO_BY_TWO } else { self.0 };
        D3D12_SHADING_RATE(i32::from(rate))
    }

    /// Its place in [`RATES`].
    fn place(self) -> usize {
        RATES.iter().position(|&r| r == u32::from(self.0)).unwrap_or(0)
    }
}

/// Off by the live command `monitor shading_rate 0`: to compare in one scene.
static ON: AtomicBool = AtomicBool::new(true);
/// Calls of the title's, and draws by the rate they ran at.
static SETS: AtomicU64 = AtomicU64::new(0);
static DRAWS: [AtomicU64; RATES.len()] = [const { AtomicU64::new(0) }; RATES.len()];

pub(crate) fn set_on(on: bool) {
    ON.store(on, Relaxed);
}

/// What the card has: any variable rate, and the rates over 2x2.
fn card() -> (bool, bool) {
    static CARD: OnceLock<(bool, bool)> = OnceLock::new();
    *CARD.get_or_init(|| {
        let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS6::default();
        let ok = crate::host::host().is_some_and(|h| {
            // SAFETY: writes `options` of the given size.
            unsafe {
                h.device
                    .CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS6, (&raw mut options).cast(), size_of_val(&options) as u32)
                    .is_ok()
            }
        });
        let tier = if ok { options.VariableShadingRateTier.0 } else { 0 };
        let additional = ok && options.AdditionalShadingRatesSupported.as_bool();
        tracing::info!(tier, additional, "host device: variable-rate shading");
        (tier >= 1, additional)
    })
}

/// The title's call, counted; its rate.
pub(crate) fn asked(rate: u32, combiners: [u32; 2]) -> Rate {
    SETS.fetch_add(1, Relaxed);
    let made = Rate::of(rate, combiners);
    if made == Rate(0) && rate != 0 {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::info!(rate, ?combiners, "shading rate: a coarse rate of the title's is every pixel after its combiners"));
    }
    made
}

/// Ahead of a draw at `rate`: puts it on the list; whether [`end`] has to
/// take it off.
pub(crate) fn begin(list: &HostList, rate: Rate) -> bool {
    if !rate.coarse() || !ON.load(Relaxed) {
        return false;
    }
    let rate = if crate::cardmem::performance_profile() {
        rate.bounded(crate::frame::quality_step(), crate::frame::cinematic())
    } else {
        rate
    };
    if !rate.coarse() {
        return false;
    }
    let (any, additional) = card();
    if !any {
        return false;
    }
    DRAWS[rate.place()].fetch_add(1, Relaxed);
    // SAFETY: an open list on a card with variable-rate shading.
    unsafe { list.list7.RSSetShadingRate(rate.on_card(additional), None) };
    true
}

pub(crate) fn end(list: &HostList, set: bool) {
    if set {
        // SAFETY: as in `begin`.
        unsafe { list.list7.RSSetShadingRate(D3D12_SHADING_RATE_1X1, None) };
    }
}

/// With the frame line: what the title asked for, if it asked for any.
pub(crate) fn report(frames: f64) {
    let sets = SETS.swap(0, Relaxed);
    let draws: [u64; RATES.len()] = std::array::from_fn(|i| DRAWS[i].swap(0, Relaxed));
    let coarse: u64 = draws.iter().sum();
    static LAST: AtomicU64 = AtomicU64::new(u64::MAX);
    // Said when it starts or stops, and while draws are coarse.
    let state = u64::from(sets > 0) | u64::from(coarse > 0) << 1;
    if LAST.swap(state, Relaxed) == state && coarse == 0 {
        return;
    }
    let a_frame = |n: u64| n as f64 / frames.max(1.0);
    tracing::info!(
        "shading rate, per frame: {:.1} sets of the title's, {:.1} coarse draws (1x2 {:.1}, 2x1 {:.1}, 2x2 {:.1}, over 2x2 {:.1})",
        a_frame(sets),
        a_frame(coarse),
        a_frame(draws[1]),
        a_frame(draws[2]),
        a_frame(draws[3]),
        a_frame(draws[4] + draws[5] + draws[6]),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn performance_only_refines_requested_rates() {
        for r in RATES {
            let rate = Rate::of(r, [0, 0]);
            for step in 0..=2 {
                assert_eq!(rate.bounded(step, false), Rate(0));
            }
            for step in 3..=4 {
                let b = rate.bounded(step, false).0;
                assert!(b <= TWO_BY_TWO && b >> 2 <= rate.0 >> 2 && b & 3 <= rate.0 & 3);
                assert!(rate.bounded(step, true).0 <= 4);
            }
        }
        assert_eq!(Rate(10).bounded(4, false), Rate(5));
        assert_eq!(Rate(10).bounded(3, false), Rate(4));
        assert_eq!(Rate(5).bounded(4, false), Rate(4));
    }

    #[test]
    fn the_lists_rate_holds_against_rates_nothing_sets() {
        // PASSTHROUGH, MAX and SUM keep it; OVERRIDE and MIN take the other's 1x1.
        for keeps in [0, 3, 4] {
            assert_eq!(Rate::of(5, [keeps, 0]), Rate(5));
            assert_eq!(Rate::of(5, [0, keeps]), Rate(5));
        }
        for drops in [1, 2, 7] {
            assert!(!Rate::of(5, [drops, 0]).coarse());
            assert!(!Rate::of(5, [0, drops]).coarse());
        }
    }

    #[test]
    fn only_rates_are_rates() {
        for r in RATES {
            assert_eq!(Rate::of(r, [0; 2]).coarse(), r != 0);
        }
        // 1x4, and an address where a rate was read.
        for r in [2, 3, 7, 8, 11, 0x7ff6_0000] {
            assert_eq!(Rate::of(r, [0; 2]), Rate::default());
        }
    }

    #[test]
    fn a_card_without_the_larger_rates_runs_two_by_two() {
        assert_eq!(Rate(10).on_card(false), D3D12_SHADING_RATE_2X2);
        assert_eq!(Rate(10).on_card(true), D3D12_SHADING_RATE_4X4);
        assert_eq!(Rate(6).on_card(false), D3D12_SHADING_RATE_2X2);
        assert_eq!(Rate(4).on_card(false), D3D12_SHADING_RATE_2X1);
        assert_eq!(Rate(1).on_card(false), D3D12_SHADING_RATE_1X2);
    }
}
