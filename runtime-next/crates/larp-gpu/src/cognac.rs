//! Cognac Next: what the Cognac project's launch contract asks of the layer
//! beyond VODKA's own switches (`UPSTREAM-VODKA.md` at the root of this tree;
//! VODKA v0.7.4 is the work of skuza and its contributors, GPL-3.0-or-later).
//!
//! The program's entry point (`apps/larp` `src/cognac.rs`) sets these once,
//! first thing in `main` and before any other thread runs; the layer reads
//! them with one relaxed load.
//!
//! - Safe mode (`COGNAC_SAFE_MODE=1`): Reflex 2 Frame Warp
//!   (`crate::framewarp::set_mode`) and DLSS Neural Rendering
//!   (`crate::dlss::nr::ask`) stay off for the run, whatever `settings.ini`,
//!   the F10 menu or another variable asks.
//! - The NVIDIA driver profile (`crate::nvprofile::ensure`) is left as it
//!   is. This program runs under the name `Cognac.exe`, which the Cognac
//!   launcher's own profile ("Cognac (shader heap)") is made for, with the
//!   heap written as a size in bytes (2048 MiB is `0x8000_0000`). VODKA's
//!   write adds a bit (`0x4000_0000`) to the value it finds, so on that
//!   profile it would make `0xC000_0000` and change the driver settings of
//!   the other Cognac runtime too. `COGNAC_NVPROFILE=write` asks for VODKA's
//!   own behaviour again.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static SAFE_MODE: AtomicBool = AtomicBool::new(false);
static WRITE_DRIVER_PROFILE: AtomicBool = AtomicBool::new(false);

/// What the F10 menu says of a feature safe mode holds off.
pub(crate) const SAFE_MODE_STATUS: &str = "Off for this start: safe mode (COGNAC_SAFE_MODE=1).";

/// `COGNAC_SAFE_MODE`, as the entry point read it.
pub fn set_safe_mode(on: bool) {
    SAFE_MODE.store(on, Relaxed);
}

/// Whether this start keeps the experimental features off.
pub fn safe_mode() -> bool {
    SAFE_MODE.load(Relaxed)
}

/// `COGNAC_NVPROFILE=write`, as the entry point read it.
pub fn set_write_driver_profile(on: bool) {
    WRITE_DRIVER_PROFILE.store(on, Relaxed);
}

/// Whether the NVIDIA driver profile is left as it is (the default here).
pub(crate) fn driver_profile_left() -> bool {
    !WRITE_DRIVER_PROFILE.load(Relaxed)
}

#[cfg(test)]
mod tests {
    // No test sets the switches: the tests of this crate share one process,
    // and `dlss::nr`'s own test asks for neural rendering meanwhile. What a
    // switch does is tested where it is read, on values handed in
    // (`framewarp::allowed`, `dlss::nr::allowed`).
    #[test]
    fn safe_mode_is_off_and_the_driver_profile_is_left_alone_unless_asked() {
        assert!(!super::safe_mode());
        assert!(super::driver_profile_left());
    }
}
