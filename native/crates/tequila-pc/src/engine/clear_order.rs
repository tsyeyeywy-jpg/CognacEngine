//! The world is cleared after the people of a frame are placed in it, not meanwhile (`LARP_WORLD_CLEAR`).
//!
//! The title makes the steps of a frame's simulation into a graph once (`+0x2E1_D060`): each step names those it waits for. One places people in
//! the world, one clears the world where a teleport or a script asked for that, and a later one waits for both (`+0x2E1_F1C7`, `+0x2E1_F1EA`).
//! But neither of the two waits for the other, so they can run at once on two threads. The clearing then gives back entries of a pool that the
//! other is filling, and meets some that are half made.
//!
//! The clearing now waits for the placing: the graph gets that one edge as it is made, by the title's own function (`+0x190_2FD0`). It goes where
//! the title, with the clearing's step just made and on top of its stack, asks for the step on top (`+0x2E1_DD38`). The placing's step lies in the
//! frame of the function that makes the graph (`[rsp+50h]`, from `+0x2E1_DB5F` on). It was made before the clearing's and waits for none made
//! later, so the edge closes no circle.
//!
//! On unless `LARP_WORLD_CLEAR=0`: both steps run in every frame as they did.
//!
//! From Mandy (`55f211f5d`, `world_clear.rs`, GPL-3.0-or-later).

use super::image;

const SWITCH: &str = "LARP_WORLD_CLEAR";

/// Where in its frame the function that makes the graph keeps the placing's step.
const KEPT: u32 = 0x50;
/// From the stub's stack to that frame: the return address, and the room for its own calls.
const DEEPER: u32 = 8 + 0x28;

/// The call of [`CURRENT`] right behind the making of the clearing's step.
const ASKS: usize = 0x2E1_DD38;
const ASKS_CODE: [u8; 5] = [0xE8, 0xB3, 0xE4, 0x4C, 0xFE];
/// `(step, 1)`: the step on top of the stack waits for `step` too.
const WAITS_FOR: usize = 0x190_2FD0;
/// The step on top of the stack.
const CURRENT: usize = 0x12E_C1F0;

/// The code all this rests on: where, how many bytes, and their FNV-1a.
const RESTS_ON: [(usize, usize, u64); 4] = [
    // The placing's step is kept at `[rsp+50h]`.
    (0x2E1_DB5F, 10, 0x20c4_c967_7540_d595),
    // The clearing's step is made, and the step on top asked for.
    (0x2E1_DCFB, 69, 0x6369_89af_8d60_ba6a),
    (WAITS_FOR, 16, 0xe5bc_0d28_c2ff_5132),
    (CURRENT, 16, 0x689c_b5fb_2b8c_34b9),
];

const _: () = {
    let mut i = 0;
    while i < RESTS_ON.len() {
        assert!(RESTS_ON[i].0 + RESTS_ON[i].1 <= image::BYTES);
        i += 1;
    }
};

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// What is called in place of [`CURRENT`]: `waits_for(the step at [frame + kept], 1)`, and then that one.
fn stub(kept: u32, waits_for: usize, current: usize) -> Vec<u8> {
    let mut code = vec![0x48, 0x83, 0xEC, 0x28]; // sub rsp, 28h
    code.extend([0x48, 0x8B, 0x8C, 0x24]); // mov rcx, [rsp + kept + DEEPER]
    code.extend((kept + DEEPER).to_le_bytes());
    code.extend([0xBA, 1, 0, 0, 0]); // mov edx, 1
    for of in [waits_for, current] {
        code.extend([0x48, 0xB8]); // mov rax, of
        code.extend((of as u64).to_le_bytes());
        code.extend([0xFF, 0xD0]); // call rax
    }
    code.extend([0x48, 0x83, 0xC4, 0x28, 0xC3]); // add rsp, 28h; ret (the answer is the last call's)
    code
}

fn verified(base: usize, sites: &[(usize, usize, u64)]) -> Result<(), String> {
    for &(rva, len, hash) in sites {
        let mut code = vec![0; len];
        if !image::read(base + rva, &mut code) || fnv1a(&code) != hash {
            return Err(format!("the engine: the order of the world's clearing: +{rva:#x} is not the code expected"));
        }
    }
    Ok(())
}

/// # Safety
/// As [`install`].
unsafe fn place(base: usize) -> Result<(), String> {
    verified(base, &RESTS_ON)?;
    let code = stub(KEPT, base + WAITS_FOR, base + CURRENT);
    // SAFETY: a direct call, compared there again. The stub makes it with the stack aligned as the title's, after a call of a function of the
    // title's that is called at this very place for other steps.
    unsafe { larp_loader::call_stub(base + ASKS, &ASKS_CODE, &code) }.map_err(|e| format!("the engine: the order of the world's clearing: +{ASKS:#x}: {e}"))
}

/// # Safety
/// The program of this build is mapped at `base`, and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    if !super::enabled(SWITCH) {
        tracing::info!("the engine: the world is cleared while people are placed in it, as the title has it ({SWITCH}=0)");
        return Ok(());
    }
    // SAFETY: by contract.
    unsafe { place(base) }?;
    tracing::info!("the engine: the world is cleared after people are placed in it ({SWITCH})");
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    #[test]
    fn it_is_on_unless_it_is_turned_off() {
        use crate::engine::enabled_with;
        for on in [None, Some("1"), Some("on")] {
            assert!(enabled_with(SWITCH, on.map(OsStr::new)), "{on:?}");
        }
        for off in ["0", " 0 ", "OFF", "false", "no"] {
            assert!(!enabled_with(SWITCH, Some(OsStr::new(off))), "{off:?}");
        }
    }

    #[test]
    fn the_call_is_that_of_the_step_on_top_and_lies_in_the_code_compared() {
        let distance = i32::from_le_bytes(ASKS_CODE[1..].try_into().unwrap());
        assert_eq!((ASKS_CODE[0], (ASKS + 5).wrapping_add_signed(distance as isize)), (0xE8, CURRENT));
        let (at, len, _) = RESTS_ON[1];
        assert!(at <= ASKS && ASKS + ASKS_CODE.len() <= at + len);
    }

    #[test]
    fn the_hash_is_fnv1a() {
        // (The reference values of the function's authors.)
        assert_eq!([&b""[..], b"a", b"foobar"].map(fnv1a), [0xcbf2_9ce4_8422_2325, 0xaf63_dc4c_8601_ec8c, 0x8594_4171_f739_67e8]);
    }

    #[test]
    fn one_other_byte_is_found() {
        let mut image = vec![0x90u8; 0x60];
        image[0x10..0x15].copy_from_slice(&[0x48, 0x89, 0x44, 0x24, 0x50]);
        image[0x30..0x36].copy_from_slice(&[0x53, 0x48, 0x83, 0xEC, 0x20, 0xC3]);
        let sites = [(0x10, 5, fnv1a(&image[0x10..0x15])), (0x30, 6, fnv1a(&image[0x30..0x36]))];
        assert!(verified(image.as_ptr() as usize, &sites).is_ok());
        image[0x32] ^= 1;
        assert!(verified(image.as_ptr() as usize, &sites).is_err());
        assert!(verified(0, &sites).is_err(), "nothing is mapped there");
    }

    /// The stub, called as the title calls: the step kept in the caller's frame is named first, then the step on top is asked for.
    #[test]
    fn the_kept_step_is_waited_for_and_the_answer_is_the_step_on_top() {
        use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};

        static NAMED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
        extern "system" fn waits_for(step: u64, how: u32) {
            NAMED[0].store(step, Relaxed);
            NAMED[1].store(u64::from(how), Relaxed);
        }
        extern "system" fn current() -> u64 {
            assert_eq!(NAMED[0].load(Relaxed), 0x1234, "asked for behind it");
            0x5678
        }

        let code = stub(KEPT, waits_for as *const () as usize, current as *const () as usize);
        // SAFETY: a page of our own, freed below.
        let page = unsafe { VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) };
        assert!(!page.is_null());
        // SAFETY: as above, and it is larger than the stub.
        unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), page.cast(), code.len()) };
        let answer: u64;
        // SAFETY: the stub, with a frame of ours that has the step where the title's has it; aligned as a caller's is.
        unsafe {
            std::arch::asm!(
                "push rbx",
                "mov rbx, rsp",
                "sub rsp, 0x80",
                "and rsp, -16",
                "mov qword ptr [rsp + 0x50], 0x1234",
                "call r11",
                "mov rsp, rbx",
                "pop rbx",
                in("r11") page,
                lateout("rax") answer,
                clobber_abi("system"),
            );
            VirtualFree(page, 0, MEM_RELEASE);
        }
        assert_eq!((answer, NAMED[1].load(Relaxed)), (0x5678, 1));
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_programs_graph_gets_the_edge_and_nothing_else() {
        let laid = crate::engine::program_tests::lay_out();
        let before = laid.code().to_vec();
        // SAFETY: the program of this build, of which nothing ever runs.
        unsafe { place(laid.base) }.unwrap();
        laid.assert_changed_only_in(&before, ASKS + 1..ASKS + 5);
        // The call goes to a stub with the two functions' addresses in it.
        // SAFETY: the program's code, and the page the loader has made.
        let code = unsafe {
            let distance = ((laid.base + ASKS + 1) as *const i32).read_unaligned();
            std::slice::from_raw_parts((laid.base + ASKS + 5).wrapping_add_signed(distance as isize) as *const u8, 46)
        };
        assert_eq!(code, stub(KEPT, laid.base + WAITS_FOR, laid.base + CURRENT));
    }
}
