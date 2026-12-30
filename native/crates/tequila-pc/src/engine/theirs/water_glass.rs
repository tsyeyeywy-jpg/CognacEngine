// SPDX-License-Identifier: GPL-3.0-or-later
// From Suspect 3.0.1 (apps/suspect/src/water_glass.rs, DKSus17/Suspect, GPL-3.0-or-later), whose head below says whose work it is. Brought to SHI8's native engine on 2026-12-28: the switch's name and the loader's.
//! Windows, windscreens and other glass seen from under water, no longer
//! black. With the camera under water the title draws glass a second time
//! after the water, over a small copy of the scene that is to show through
//! it, and then binds its black picture over that copy. The test that decides
//! it now reads the flag that this pass alone sets, and the copy stays: as
//! many bytes, the same registers, and every other pass as before.
//!
//! From Kelvaroq-Resurrectum 0.4.0 (`hooks/water_glass.rs`, d7c04b8,
//! Copyright (C) 2026 the Kelvaroq contributors), after Coroq
//! (InternalEXE/coroq, 9959c35a, Copyright (C) 2026 the Coroq contributors),
//! both GPL-3.0-or-later. Brought to this engine by Suspect on 2026-12-25,
//! with its switch: `SHI8_WATER_GLASS=0` leaves the title's code as it is.

/// The build the places are for.
const IMAGE: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const SWITCH: &str = "SHI8_WATER_GLASS";

/// The test that decides on the black picture.
const TEST: usize = 0x20_5046;
/// `mov eax, esi; or eax, 20h; cmp eax, 2Bh`: pass 0x0B or 0x2B (glass, a
/// mirror).
const BLACK_BEHIND: [u8; 8] = [0x89, 0xF0, 0x83, 0xC8, 0x20, 0x83, 0xF8, 0x2B];
/// `lea eax, [rsi-0Bh]; and al, 0DFh; or al, dil`: the same, and not drawn
/// again after the water.
const SCENE_BEHIND: [u8; 8] = [0x8D, 0x46, 0xF5, 0x24, 0xDF, 0x40, 0x08, 0xF8];
/// What the code around must be: where the pass (`esi`) and the flag (`edi`)
/// are kept, and the jump behind the test.
const AROUND: [(usize, &[u8]); 3] = [
    (0x20_4CC0, &[0x89, 0xD6]),
    (0x20_4CD8, &[0x44, 0x89, 0xCF, 0x44, 0x89, 0xC5]),
    (0x20_504E, &[0x0F, 0x84, 0xEA, 0x02, 0x00, 0x00, 0x89, 0xE9, 0x89, 0xFA, 0x41, 0x89, 0xD8]),
];

fn wanted(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim).map(str::to_ascii_lowercase).as_deref(), Some("0" | "off" | "false" | "no"))
}

/// Changes the test in the image at `base`, or nothing if any of the code
/// read for it differs.
///
/// # Safety
/// The places of [`AROUND`] and [`TEST`] are mapped at `base`, and no thread
/// runs that code yet.
unsafe fn keep_the_scene(base: usize) -> Result<(), String> {
    for (rva, bytes) in AROUND {
        // SAFETY: mapped code, by contract.
        let got = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, bytes.len()) };
        if got != bytes {
            return Err(format!("the image differs at title+{rva:#x}: {got:02x?}"));
        }
    }
    // SAFETY: by contract. The patch compares its own bytes, and both tests
    // are whole instructions of the same length that change only `eax` and
    // the flags.
    unsafe { larp_loader::patch(base + TEST, &BLACK_BEHIND, &SCENE_BEHIND) }.map_err(|e| e.to_string())
}

/// Puts the correction in the image at `base`, if it is the build we have the
/// places for. Call once, before the title runs.
pub(super) fn install(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "windows seen from under water stay black";
    if !wanted(std::env::var(SWITCH).ok().as_deref()) {
        tracing::info!("title patch: glass under water off ({SWITCH}): {WITHOUT}");
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(IMAGE) {
        tracing::warn!("title patch: none for this build (glass under water): {WITHOUT}");
        return;
    }
    // SAFETY: the places are of this exact image (its hash), mapped at `base`,
    // and no title code runs yet.
    match unsafe { keep_the_scene(base) } {
        Ok(()) => tracing::info!("title patch: glass under water shows what is behind it (title+{TEST:#x})"),
        Err(why) => tracing::warn!("title patch: glass under water not changed, {why}; {WITHOUT}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_no_leaves_the_glass_black() {
        assert!(wanted(None) && wanted(Some("1")) && wanted(Some("")));
        assert!(!wanted(Some("0")) && !wanted(Some(" OFF ")) && !wanted(Some("false")) && !wanted(Some("no")));
    }

    /// The eight bytes run on this processor, the pass in `esi` and the flag
    /// in `edi`, as the title has them.
    #[cfg(windows)]
    fn black_behind(test: &[u8; 8], pass: u32, after_the_water: bool) -> bool {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree,
        };
        // push rsi; push rdi; mov esi, ecx; mov edi, edx; <test>; sete al; movzx eax, al; pop rdi; pop rsi; ret
        let mut code = vec![0x56, 0x57, 0x89, 0xCE, 0x89, 0xD7];
        code.extend_from_slice(test);
        code.extend_from_slice(&[0x0F, 0x94, 0xC0, 0x0F, 0xB6, 0xC0, 0x5F, 0x5E, 0xC3]);
        // SAFETY: a page of our own, with a whole function of that signature.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            assert!(!page.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), page, code.len());
            let run: extern "system" fn(u32, u32) -> u32 = std::mem::transmute(page);
            // The flag is a byte: the rest of its register is anything.
            let taken = run(pass, 0xA5A5_A500 | u32::from(after_the_water));
            VirtualFree(page.cast(), 0, MEM_RELEASE);
            taken != 0
        }
    }

    #[cfg(windows)]
    #[test]
    fn only_the_glass_drawn_again_after_the_water_keeps_the_scene_behind_it() {
        // Opaque, over the screen, glass, a mirror.
        for (pass, glass) in [(0x0C, false), (0x0E, false), (0x0B, true), (0x2B, true)] {
            assert_eq!(black_behind(&BLACK_BEHIND, pass, false), glass, "{pass:#x}");
            assert_eq!(black_behind(&BLACK_BEHIND, pass, true), glass, "{pass:#x}");
            assert_eq!(black_behind(&SCENE_BEHIND, pass, false), glass, "{pass:#x}");
            assert!(!black_behind(&SCENE_BEHIND, pass, true), "{pass:#x}");
        }
    }

    /// The title's code from the first place of [`AROUND`] on, as far as it
    /// is known.
    #[cfg(windows)]
    fn window() -> Vec<u8> {
        let start = AROUND[0].0;
        let mut window = vec![0xCC; 0x400];
        for (rva, bytes) in AROUND.into_iter().chain([(TEST, &BLACK_BEHIND[..])]) {
            window[rva - start..rva - start + bytes.len()].copy_from_slice(bytes);
        }
        window
    }

    #[cfg(windows)]
    #[test]
    fn only_the_test_changes_and_other_code_is_left_alone() {
        let start = AROUND[0].0;
        // SAFETY: the window holds every place that is read or written.
        let keep = |code: &mut Vec<u8>| unsafe { keep_the_scene(code.as_mut_ptr() as usize - start) };
        let mut code = window();
        assert_eq!(keep(&mut code), Ok(()));
        let mut expected = window();
        expected[TEST - start..TEST - start + 8].copy_from_slice(&SCENE_BEHIND);
        assert!(code == expected);
        for rva in [AROUND[0].0, AROUND[1].0 + 2, TEST + 7, AROUND[2].0 + 5] {
            let mut other = window();
            other[rva - start] ^= 1;
            let before = other.clone();
            assert!(keep(&mut other).is_err(), "title+{rva:#x}");
            assert!(other == before, "title+{rva:#x}");
        }
    }
}
