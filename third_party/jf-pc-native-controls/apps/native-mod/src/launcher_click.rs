//! Tequila's own settings menu (F10) takes no clicks while Tequila's keyboard and mouse are off, and they are off beside
//! this mod. The menu does read the mouse then: it only leaves the click function early. Those two checks (rows and tabs,
//! the field of view's slider) are taken out of the running program, its file stays as it is. Where the code is not the
//! code known, nothing is changed and the menu goes by its keys.

use larp_loader::callhook::patch_bytes;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

/// `mov ecx, 2; call rsi; movzx ecx, ax; shr edi, 15; mov edx, ecx; shr edx, 15`: the click function has asked for both
/// buttons.
const BUTTONS: [u8; 18] = [0xb9, 2, 0, 0, 0, 0xff, 0xd6, 0x0f, 0xb7, 0xc8, 0xc1, 0xef, 0x0f, 0x89, 0xca, 0xc1, 0xea, 0x0f];
/// How far behind [`BUTTONS`] its jump to the click itself is looked for, and the slider's check.
const NEAR: usize = 0x100;
/// An instruction that does nothing, in place of a `je` of 6 bytes.
const NOTHING: [u8; 6] = [0x66, 0x0f, 0x1f, 0x44, 0, 0];

/// Lets the menu have its clicks. Before the title runs, so before the menu's thread does.
pub fn install() {
    // SAFETY: the process's own program, which stays loaded.
    let Some((at, code)) = (unsafe { code() }) else { return };
    let Some(checks) = checks(code) else { return };
    for check in checks {
        let was: [u8; 6] = code[check..check + 6].try_into().unwrap_or_default();
        // SAFETY: a `je` of the program's own code; the title and the menu's thread do not run yet.
        if let Err(e) = unsafe { patch_bytes(at + check, &was, &NOTHING) } {
            tracing::warn!("the launcher's settings menu takes no clicks: {e}");
            return;
        }
    }
    tracing::info!("native input: the launcher's settings menu takes clicks");
}

/// The program's first section of code: its address and its bytes.
///
/// # Safety
/// The program's own image, as the loader mapped it.
unsafe fn code() -> Option<(usize, &'static [u8])> {
    // SAFETY: the headers of a loaded 64-bit image.
    unsafe {
        let base = GetModuleHandleW(std::ptr::null()) as usize;
        let long = |at: usize| ((base + at) as *const u32).read_unaligned() as usize;
        let short = |at: usize| ((base + at) as *const u16).read_unaligned() as usize;
        let header = long(0x3c);
        let sections = header + 24 + short(header + 20);
        let section = (0..short(header + 6)).map(|n| sections + n * 40).find(|s| long(s + 36) & 0x2000_0000 != 0)?;
        let at = base + long(section + 12);
        Some((at, std::slice::from_raw_parts(at as *const u8, long(section + 8))))
    }
}

/// Where the two `je` are that leave the function with the keyboard and mouse off; `None` unless all of it is as known.
fn checks(code: &[u8]) -> Option<[usize; 2]> {
    let mut found = code.windows(BUTTONS.len()).enumerate().filter(|(_, w)| **w == BUTTONS).map(|(at, _)| at);
    let (start, None) = (found.next()?, found.next()) else { return None };
    let end = (start + NEAR).min(code.len());
    // The left button newly down: `test sil, 1; je click`.
    let jump = (start..end).find(|&at| code[at..].starts_with(&[0x40, 0xf6, 0xc6, 1, 0x0f, 0x84]))?;
    let (click, click_state) = check(code, target(code, jump + 4)?)?;
    // The slider's, on the way on: the same state is looked at.
    let (slider, slider_state) = (jump..end).find_map(|at| check(code, at))?;
    (click_state == slider_state && click != slider).then_some([click, slider])
}

/// Where a `je` of 6 bytes goes.
fn target(code: &[u8], at: usize) -> Option<usize> {
    (at + 6).checked_add_signed(long(code, at + 2)? as isize).filter(|&to| to < code.len())
}

fn long(code: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(code.get(at..at + 4)?.try_into().ok()?))
}

/// `mov eax, [made]; test eax, eax; jne make; cmp qword [bindings], -1; je out`: whether there are bindings at all.
/// Returns where its `je` is and which bindings.
fn check(code: &[u8], at: usize) -> Option<(usize, i64)> {
    let c = code.get(at..at + 28)?;
    let known = c[..2] == [0x8b, 0x05] && c[6..10] == [0x85, 0xc0, 0x0f, 0x85] && c[14..17] == [0x48, 0x83, 0x3d] && c[21..24] == [0xff, 0x0f, 0x84];
    known.then_some((at + 22, (at + 22) as i64 + i64::from(long(code, at + 17)?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The click function of Tequila 0.7.2 as far as it matters, the bindings at 0x4000.
    fn program() -> Vec<u8> {
        let mut code = vec![0xcc; 0x800];
        let mut put = |at: usize, bytes: &[u8]| code[at..at + bytes.len()].copy_from_slice(bytes);
        let look = |at: usize| {
            let mut c = vec![0x8b, 0x05, 1, 0, 0, 0, 0x85, 0xc0, 0x0f, 0x85, 1, 0, 0, 0, 0x48, 0x83, 0x3d];
            c.extend((0x4000 - (at as i32 + 22)).to_le_bytes());
            c.extend([0xff, 0x0f, 0x84, 9, 0, 0, 0]);
            c
        };
        put(0x100, &BUTTONS);
        put(0x136, &[0x40, 0xf6, 0xc6, 1, 0x0f, 0x84]);
        put(0x13c, &(0x600i32 - 0x140).to_le_bytes());
        put(0x15a, &look(0x15a));
        put(0x600, &look(0x600));
        code
    }

    #[test]
    fn both_checks_are_found() {
        assert_eq!(checks(&program()), Some([0x616, 0x170]));
    }

    #[test]
    fn code_that_is_not_the_known_one_is_left_alone() {
        assert_eq!(checks(&[]), None);
        assert_eq!(checks(&BUTTONS), None, "nothing behind it");
        for at in [0x100, 0x136, 0x15a, 0x600, 0x611] {
            let mut other = program();
            other[at] ^= 1;
            assert_eq!(checks(&other), None, "{at:#x}");
        }
        let mut twice = program();
        twice[0x700..0x700 + BUTTONS.len()].copy_from_slice(&BUTTONS);
        assert_eq!(checks(&twice), None, "which one is not known");
    }

    /// `TEQUILA_EXE=path cargo test ... -- --ignored`: the checks are in that version.
    #[test]
    #[ignore = "needs a Tequila program"]
    fn a_tequila_program_has_them() {
        let file = std::fs::read(std::env::var("TEQUILA_EXE").unwrap()).unwrap();
        let found = checks(&file).expect("both checks");
        println!("{found:#x?}");
        assert!(found.iter().all(|&at| file[at..at + 2] == [0x0f, 0x84]));
    }
}
