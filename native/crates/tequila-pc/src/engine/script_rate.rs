//! A script that asks for the frame rate is told 60 where there is no limit, not 1,000 (`LARP_SCRIPT_RATE`).
//!
//! One of the title's script commands (`+0x3E8_7E50`) gives the frame rate the title aims at (`+0x3EA_F5D0`: a second by the time of a frame).
//! On the consoles that is 30, 40 or 60, and scripts make numbers of frames out of seconds with it. Without a limit the title aims at 1,000, and
//! such a script waits many times too long.
//!
//! The command's own call goes through [`rate`]: any limit a player can set is told as it is, and none as 60, the fastest of the title's own modes.
//! The title's number is not changed, so neither are the pictures a second, nor what its other reader (`+0x23_4490`) makes of it.
//!
//! On unless `LARP_SCRIPT_RATE=0`.
//!
//! From Xiaohu v4.1.0 (`3e0a7d7a`, `native/crates/xiaohu-native-pc/src/engine/mends/script_rate.rs`, GPL-3.0-or-later), by way of Suspect 3.1.0;
//! Coroq found it.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use larp_loader::DetourError;

use super::image;

const SWITCH: &str = "LARP_SCRIPT_RATE";

/// The call of [`RATE`] in the script command.
const ASKS: usize = 0x3E8_7E6E;
const ASKS_CODE: [u8; 5] = [0xE8, 0x5D, 0x77, 0x02, 0x00];
/// A million by the microseconds of a frame.
const RATE: usize = 0x3EA_F5D0;

#[rustfmt::skip]
const RESTS_ON: [(usize, &[u8]); 2] = [
    (0x3E8_7E66, &[
        0x48, 0x89, 0xF9, 0xE8, 0xD2, 0xCC, 0x17, 0xFC, // mov rcx, rdi; call the lock
        0xE8, 0x5D, 0x77, 0x02, 0x00,                   // call the rate
        0x48, 0x8B, 0x4E, 0x08,                         // mov rcx, [rsi+8]: where the script wants it
        0x48, 0x98, 0x48, 0x89, 0x01,                   // cdqe; mov [rcx], rax
    ]),
    (RATE, &[
        0x8B, 0x05, 0xD6, 0x8E, 0xA4, 0x05,             // mov eax, [the time of a frame]
        0xC5, 0xFA, 0x10, 0x0D, 0x36, 0xA8, 0x2A, 0x02, // vmovss xmm1, [a second]
        0xC4, 0xE1, 0xFA, 0x2A, 0xC0,                   // vcvtsi2ss xmm0, xmm0, rax
        0xC5, 0xF2, 0x5E, 0xC0,                         // vdivss xmm0, xmm1, xmm0
        0xC4, 0xE1, 0xFA, 0x2C, 0xC0, 0xC3,             // vcvttss2si rax, xmm0; ret
    ]),
];

/// The highest limit a player can set.
const HIGHEST: i32 = 300;
/// The fastest of the title's own modes.
const FASTEST: i32 = 60;

static TITLES: AtomicUsize = AtomicUsize::new(0);

const fn told(asked: i32) -> i32 {
    if asked > HIGHEST { FASTEST } else { asked }
}

/// In place of [`RATE`], for this one call.
///
/// # Safety
/// [`TITLES`] is the title's function.
unsafe extern "system" fn rate() -> i32 {
    static SAID: AtomicBool = AtomicBool::new(false);
    // SAFETY: by contract; it takes nothing.
    let asked = unsafe { std::mem::transmute::<usize, unsafe extern "system" fn() -> i32>(TITLES.load(Ordering::Acquire))() };
    let told = told(asked);
    if !SAID.swap(true, Ordering::Relaxed) {
        tracing::info!("the engine: a script asked for the frame rate and was told {told}; the title aims at {asked}");
    }
    told
}

/// # Safety
/// The code at [`ASKS`] is the title's (it is compared), that at [`RATE`] can be called, and nothing runs either now.
unsafe fn place(base: usize) -> Result<(), DetourError> {
    TITLES.store(base.wrapping_add(RATE), Ordering::Release);
    // SAFETY: a direct call, compared there, of a function with the signature of ours.
    unsafe { larp_loader::call_site(base.wrapping_add(ASKS), &ASKS_CODE, rate as *const () as usize) }
}

fn verified(base: usize) -> Result<(), String> {
    match RESTS_ON.iter().find(|(rva, code)| !image::matches(base, *rva, code)) {
        Some((rva, _)) => Err(format!("the engine: the frame rate scripts are told: +{rva:#x} is not the code expected")),
        None => Ok(()),
    }
}

/// # Safety
/// The program of this build is mapped at `base`, stays so, and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    if !super::enabled(SWITCH) {
        tracing::info!("the engine: scripts are told the title's own frame rate ({SWITCH}=0)");
        return Ok(());
    }
    verified(base)?;
    // SAFETY: by contract, and both were compared.
    unsafe { place(base) }.map_err(|e| format!("the engine: the frame rate scripts are told: +{ASKS:#x}: {e}"))?;
    tracing::info!("the engine: scripts are told {FASTEST} pictures a second where there is no limit ({SWITCH})");
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::sync::{Mutex, PoisonError};

    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};

    use super::*;

    /// [`TITLES`] is the process's: one test at a time has it.
    static ONE: Mutex<()> = Mutex::new(());

    /// Pieces of code at the distances they have in the title.
    struct Pieces {
        base: usize,
        pages: usize,
    }

    impl Pieces {
        fn of(places: &[(usize, &[u8])]) -> Self {
            let first = places.iter().map(|p| p.0).min().unwrap() & !0xFFFF;
            let len = places.iter().map(|p| p.0 + p.1.len()).max().unwrap() - first;
            // SAFETY: memory of our own.
            let pages = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
            assert_ne!(pages, 0);
            for &(at, code) in places {
                // SAFETY: inside those pages.
                unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), (pages + at - first) as *mut u8, code.len()) };
            }
            Self { base: pages.wrapping_sub(first), pages }
        }
    }

    impl Drop for Pieces {
        fn drop(&mut self) {
            // SAFETY: what `of` took; nothing runs in it.
            unsafe { VirtualFree(self.pages as *mut _, 0, MEM_RELEASE) };
        }
    }

    #[test]
    fn it_is_on_unless_it_is_turned_off() {
        use crate::engine::enabled_with;
        for on in [None, Some("1"), Some("yes")] {
            assert!(enabled_with(SWITCH, on.map(OsStr::new)), "{on:?}");
        }
        for off in ["0", "off", "False", " no "] {
            assert!(!enabled_with(SWITCH, Some(OsStr::new(off))), "{off:?}");
        }
    }

    #[test]
    fn the_call_is_that_of_the_rate() {
        let distance = i32::from_le_bytes(ASKS_CODE[1..].try_into().unwrap());
        assert_eq!((ASKS + 5).wrapping_add_signed(distance as isize), RATE);
        assert_eq!(RESTS_ON[0].1[ASKS - RESTS_ON[0].0..][..5], ASKS_CODE);
    }

    #[test]
    fn a_limit_is_told_as_it_is() {
        assert_eq!([0, 30, 40, 60, 120, 300, 301, 1000].map(told), [0, 30, 40, 60, 120, 300, 60, 60]);
    }

    #[test]
    fn one_other_byte_is_found() {
        for (at, code) in RESTS_ON {
            let mut other = code.to_vec();
            *other.last_mut().unwrap() ^= 1;
            let all = Pieces::of(&RESTS_ON);
            assert!(verified(all.base).is_ok());
            // SAFETY: inside the pieces, which nothing runs.
            unsafe { std::ptr::copy_nonoverlapping(other.as_ptr(), all.base.wrapping_add(at) as *mut u8, other.len()) };
            assert!(verified(all.base).is_err(), "+{at:#x}");
        }
    }

    /// The command's own instructions, with another rate behind them.
    #[test]
    fn a_script_hears_the_limit_and_without_one_the_fastest_mode() {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let before = [0x56u8, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE]; // push rsi; sub rsp, 20h; mov rsi, rcx
        let after = [0x48u8, 0x83, 0xC4, 0x20, 0x5E, 0xC3]; // add rsp, 20h; pop rsi; ret
        for (asked, want) in [(30u32, 30i64), (300, 300), (1000, 60)] {
            let [a, b, c, d] = asked.to_le_bytes();
            let answers = [0xB8, a, b, c, d, 0xC3]; // mov eax, asked; ret
            let image = Pieces::of(&[(ASKS - before.len(), &before[..]), (ASKS, &RESTS_ON[0].1[8..]), (ASKS + 14, &after[..]), (RATE, &answers[..])]);
            let hears = || {
                let mut answer = i64::MIN;
                let call = [0usize, &raw mut answer as usize];
                // SAFETY: the pieces above make this function, and it writes the answer where its argument says.
                unsafe { std::mem::transmute::<usize, extern "system" fn(*const usize)>(image.base.wrapping_add(ASKS - before.len()))(call.as_ptr()) };
                answer
            };
            assert_eq!(hears(), i64::from(asked));
            // SAFETY: the call is there, and nothing runs it now.
            unsafe { place(image.base) }.unwrap();
            assert_eq!(hears(), want);
        }
    }

    /// The program's own function, by the time of a frame it keeps.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_programs_rate_without_a_limit_is_a_thousand_and_told_as_sixty() {
        const FRAME_TIME: usize = 0x98F_84AC;
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let laid = crate::engine::program_tests::lay_out();
        let before = laid.code().to_vec();
        verified(laid.base).unwrap();
        // SAFETY: the program of this build, of which only the rate runs: it reads two of its variables.
        unsafe {
            place(laid.base).unwrap();
            laid.assert_changed_only_in(&before, ASKS + 1..ASKS + 5);
            for (microseconds, title, script) in [(33_333u32, 30, 30), (25_000, 40, 40), (16_666, 60, 60), (8_333, 120, 120), (1_000, 1_000, 60)] {
                ((laid.base + FRAME_TIME) as *mut u32).write_unaligned(microseconds);
                let titles = std::mem::transmute::<usize, extern "system" fn() -> i32>(laid.base + RATE);
                assert_eq!((titles(), rate()), (title, script), "{microseconds} us");
            }
        }
    }
}
