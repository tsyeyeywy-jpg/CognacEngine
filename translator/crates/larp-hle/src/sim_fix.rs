//! Native surgical simulation-step cap fix for low-FPS slow motion.
//!
//! The stock title clamps its simulation delta-time (`dt`) to `1/15 s`
//! (`66.67 ms`) via two `vminss` sites in `.text` that load `0.06666667f`
//! from a compiler-pooled `.rdata` constant (`0x06159EC0`). Because 62 other
//! unrelated instructions in `.text` also reference that `.rdata` slot as a
//! `1/15` scale factor, overwriting `0x06159EC0` directly would perturb those
//! callers.
//!
//! Instead, when the mapped title image matches the verified build size and
//! instruction signatures, we place a dedicated `f32` slot in the unused RW
//! alignment tail of `.data` (`0x0ABCEFF0`, before `.pdata` at `0x0ABCF000`)
//! and redirect only the two `dt`-clamp `vmovss` displacements to that slot.
//! Toggling `simulation_fix` on/off at runtime is then a single lock-free
//! `AtomicU32` store with zero collateral side effects.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

const EXPECTED_IMAGE_SIZE: usize = 0x0B06_D000;
const CAP_RVA: usize = 0x0615_9EC0;
const CLAMP_A_RVA: usize = 0x0222_6045;
const CLAMP_B_RVA: usize = 0x0222_6833;
const DATA_SLOT_RVA: usize = 0x0ABC_EFF0;

/// Stock `1/15 s` (`66.67 ms`) simulation-step cap.
pub const STOCK_CAP_SECS: f32 = 1.0 / 15.0;
/// Raised `150 ms` (~6.7 FPS floor) simulation-step cap when Simulation Fix is enabled.
pub const FIXED_CAP_SECS: f32 = 0.150;

const CLAMP_A_EXPECTED: [u8; 8] = [0xC5, 0xFA, 0x10, 0x1D, 0x73, 0x3E, 0xF3, 0x03];
const CLAMP_B_EXPECTED: [u8; 8] = [0xC5, 0xFA, 0x10, 0x05, 0x85, 0x36, 0xF3, 0x03];

static ENABLED: AtomicBool = AtomicBool::new(false);
static SLOT_ADDR: AtomicUsize = AtomicUsize::new(0);

#[cfg(windows)]
unsafe extern "system" {
    fn VirtualProtect(
        addr: *mut std::ffi::c_void,
        size: usize,
        new_protect: u32,
        old_protect: *mut u32,
    ) -> i32;
    fn FlushInstructionCache(
        process: *mut std::ffi::c_void,
        base: *const std::ffi::c_void,
        size: usize,
    ) -> i32;
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
}

/// Computes the 32-bit RIP-relative displacement from an 8-byte `vmovss`
/// instruction at `inst_rva` to `target_rva`.
#[inline]
const fn rip_disp32(inst_rva: usize, target_rva: usize) -> i32 {
    (target_rva as isize - (inst_rva + 8) as isize) as i32
}

#[cfg(windows)]
unsafe fn patch_disp32(addr: usize, new_disp: i32) -> bool {
    const PAGE_EXECUTE_READWRITE: u32 = 0x40;
    let ptr = addr as *mut std::ffi::c_void;
    let mut old_prot: u32 = 0;
    // SAFETY: caller verified `addr` lies inside the mapped title `.text`.
    unsafe {
        if VirtualProtect(ptr, 4, PAGE_EXECUTE_READWRITE, &mut old_prot) == 0 {
            return false;
        }
        (addr as *mut i32).write_unaligned(new_disp);
        let mut ignored: u32 = 0;
        let _ = VirtualProtect(ptr, 4, old_prot, &mut ignored);
        let _ = FlushInstructionCache(GetCurrentProcess(), ptr, 4);
    }
    true
}

/// Inspects the newly mapped title image and, if it matches the verified
/// build signatures, redirects the two simulation `dt`-clamp loads to our
/// dedicated RW slot in `.data` padding. Must be called before the title
/// entry point executes.
pub fn init(base: usize, size_of_image: usize) {
    #[cfg(not(windows))]
    {
        let _ = (base, size_of_image);
        return;
    }

    #[cfg(windows)]
    {
        if base == 0 || size_of_image != EXPECTED_IMAGE_SIZE {
            return;
        }

        // SAFETY: `size_of_image == 0x0B06_D000` guarantees all RVAs below lie
        // within the mapped title image.
        unsafe {
            let stock_cap = f32::from_bits(((base + CAP_RVA) as *const u32).read_unaligned());
            if (stock_cap - STOCK_CAP_SECS).abs() > 1e-4 {
                tracing::debug!("sim_fix: cap constant mismatch ({stock_cap}), skipping");
                return;
            }

            let mut a_bytes = [0u8; 8];
            let mut b_bytes = [0u8; 8];
            std::ptr::copy_nonoverlapping((base + CLAMP_A_RVA) as *const u8, a_bytes.as_mut_ptr(), 8);
            std::ptr::copy_nonoverlapping((base + CLAMP_B_RVA) as *const u8, b_bytes.as_mut_ptr(), 8);
            if a_bytes != CLAMP_A_EXPECTED || b_bytes != CLAMP_B_EXPECTED {
                tracing::debug!("sim_fix: clamp instruction signatures did not match, skipping");
                return;
            }

            let slot_ptr = (base + DATA_SLOT_RVA) as *const AtomicU32;
            let initial = if ENABLED.load(Ordering::Acquire) {
                FIXED_CAP_SECS
            } else {
                STOCK_CAP_SECS
            };
            (*slot_ptr).store(initial.to_bits(), Ordering::Release);

            let disp_a = rip_disp32(CLAMP_A_RVA, DATA_SLOT_RVA);
            let disp_b = rip_disp32(CLAMP_B_RVA, DATA_SLOT_RVA);
            if !patch_disp32(base + CLAMP_A_RVA + 4, disp_a) {
                tracing::warn!("sim_fix: VirtualProtect failed for clamp site A");
                return;
            }
            if !patch_disp32(base + CLAMP_B_RVA + 4, disp_b) {
                // Roll back site A to its original displacement.
                let orig_a = i32::from_le_bytes([
                    CLAMP_A_EXPECTED[4],
                    CLAMP_A_EXPECTED[5],
                    CLAMP_A_EXPECTED[6],
                    CLAMP_A_EXPECTED[7],
                ]);
                let _ = patch_disp32(base + CLAMP_A_RVA + 4, orig_a);
                tracing::warn!("sim_fix: VirtualProtect failed for clamp site B (rolled back A)");
                return;
            }

            SLOT_ADDR.store(base + DATA_SLOT_RVA, Ordering::Release);
            tracing::info!(
                "sim_fix: armed surgical dt-clamp redirect (slot={:#x}, cap={:.2} ms)",
                base + DATA_SLOT_RVA,
                initial * 1000.0
            );
        }
    }
}

/// Live-toggles the simulation-step cap (`true` = 150 ms, `false` = stock 66.67 ms).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Release);
    let slot = SLOT_ADDR.load(Ordering::Acquire);
    if slot != 0 {
        let cap = if on { FIXED_CAP_SECS } else { STOCK_CAP_SECS };
        // SAFETY: `SLOT_ADDR` is only set after verifying the RW `.data` tail slot.
        unsafe {
            (*(slot as *const AtomicU32)).store(cap.to_bits(), Ordering::Release);
        }
        tracing::info!(
            "sim_fix: simulation-step cap set to {:.2} ms ({})",
            cap * 1000.0,
            if on { "on" } else { "stock" }
        );
    }
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Acquire)
}

pub fn status() -> String {
    if SLOT_ADDR.load(Ordering::Acquire) == 0 {
        return "standby (image signature not matched)".to_owned();
    }
    if ENABLED.load(Ordering::Acquire) {
        format!("active ({:.0} ms cap, surgical)", FIXED_CAP_SECS * 1000.0)
    } else {
        format!("off (stock {:.2} ms cap)", STOCK_CAP_SECS * 1000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disp32_math_matches_original_and_redirected_targets() {
        let orig_a = i32::from_le_bytes([
            CLAMP_A_EXPECTED[4],
            CLAMP_A_EXPECTED[5],
            CLAMP_A_EXPECTED[6],
            CLAMP_A_EXPECTED[7],
        ]);
        let orig_b = i32::from_le_bytes([
            CLAMP_B_EXPECTED[4],
            CLAMP_B_EXPECTED[5],
            CLAMP_B_EXPECTED[6],
            CLAMP_B_EXPECTED[7],
        ]);
        assert_eq!((CLAMP_A_RVA + 8) as isize + orig_a as isize, CAP_RVA as isize);
        assert_eq!((CLAMP_B_RVA + 8) as isize + orig_b as isize, CAP_RVA as isize);

        let new_a = rip_disp32(CLAMP_A_RVA, DATA_SLOT_RVA);
        let new_b = rip_disp32(CLAMP_B_RVA, DATA_SLOT_RVA);
        assert_eq!((CLAMP_A_RVA + 8) as isize + new_a as isize, DATA_SLOT_RVA as isize);
        assert_eq!((CLAMP_B_RVA + 8) as isize + new_b as isize, DATA_SLOT_RVA as isize);
    }
}
