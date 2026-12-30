// SPDX-License-Identifier: GPL-3.0-or-later
// From Suspect 3.0.1 (apps/suspect/src/model_check.rs, DKSus17/Suspect, GPL-3.0-or-later), whose head below says whose work it is. Brought to SHI8's native engine on 2026-12-28: the switch's name and the loader's.
// Copyright (C) 2026 the Kelvaroq contributors.

//! The title's check "is this model loaded", asked about the handle that means no model.
//!
//! The check (title+0x4E68560, five callers) takes a handle whose low 28 bits index a table of four-byte entries (the one
//! at title+0xABCC598, which `hooks::tupdate_hle` reads too). For the handle that means no model (those 28 bits all set) it
//! makes the index 0xFFFFFFFF and reads the table all the same, 16 GB past it: the game ends with a read of memory that is
//! reserved and never committed, at title+0x4E68581. By its authors' reading of the title, the loop over the objects to draw
//! (title+0x266A16E) asks about an object without a look at its model first; the later passes over the same objects do look.
//!
//! The branch taken for that handle now answers "not loaded", which is the title's own answer for a model that has not
//! arrived yet: the loop marks the object and goes on to the next. Only the seven bytes of that branch change, into a call
//! of a stub that counts its answers and leaves by the check's own way out. A handle that names a model never comes there.
//!
//! Whose work this is: the site, its bytes and the stub are of Kelvaroq-Resurrectum 0.4.0 (its build 9, `model_check.rs`,
//! read at e7ba556), GPL-3.0-or-later. Changed here by Suspect on 2026-12-24:
//!
//! - the count is said by the frame's callback ([`frame`]) and not by a thread of its own, the first time and each time it
//!   has doubled;
//! - the tests run the patched check in memory laid out as the title's.
//!
//! `SHI8_MODEL_NONE_GUARD=0` leaves the title's check as it is.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// The image these bytes were read in.
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const SWITCH: &str = "SHI8_MODEL_NONE_GUARD";

/// The check, from its entry to its read of the table.
const CHECK: usize = 0x4E6_8560;
const CHECK_BYTES: [u8; 38] = [
    0x56, // push rsi
    0x53, // push rbx
    0x48, 0x83, 0xEC, 0x28, // sub rsp, 28h
    0x89, 0xC8, // mov eax, ecx
    0x89, 0xCE, // mov esi, ecx
    0x25, 0xFF, 0xFF, 0xFF, 0x0F, // and eax, 0FFFFFFFh
    0x3D, 0xFF, 0xFF, 0xFF, 0x0F, // cmp eax, 0FFFFFFFh
    0x74, 0x4B, // je title+0x4E685C1: the branch for no model
    0x48, 0x8B, 0x0D, 0x1B, 0x40, 0xD6, 0x05, // mov rcx, [title+0xABCC598]: the table
    0x89, 0xC0, // mov eax, eax
    0xB3, 0x01, // mov bl, 1
    0x66, 0x83, 0x3C, 0x81, 0xFF, // cmp word ptr [rcx+rax*4], 0FFFFh: the read
];
/// What `sub rsp, 28h` takes for the check's frame.
const FRAME: u8 = CHECK_BYTES[5];
/// The check's way out: `mov eax, ebx; add rsp, 28h; pop rbx; pop rsi; ret`.
const LEAVE: usize = 0x4E6_8593;
const LEAVE_BYTES: [u8; 9] = [0x89, 0xD8, 0x48, 0x83, 0xC4, FRAME, 0x5B, 0x5E, 0xC3];
/// The branch for no model: `mov eax, 0FFFFFFFFh; jmp title+0x4E68576`, back to the read.
const NONE: usize = 0x4E6_85C1;
const NONE_BYTES: [u8; 7] = [0xB8, 0xFF, 0xFF, 0xFF, 0xFF, 0xEB, 0xAE];

/// How many times the branch answered "not loaded": each would have ended the game.
static ANSWERS: AtomicU64 = AtomicU64::new(0);
/// The count at which the log says it next.
static SAY_AT: AtomicU64 = AtomicU64::new(1);

fn wanted(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim).map(str::to_ascii_lowercase).as_deref(), Some("0" | "off" | "false" | "no"))
}

/// What the branch calls: counts in `answers`, answers "not loaded" and leaves by the check's own way out, with the
/// return address of that call dropped with the check's frame. No register is touched but rax, the answer's.
fn stub(answers: usize) -> Vec<u8> {
    let mut code = vec![0x48, 0xB8]; // mov rax, answers
    code.extend((answers as u64).to_le_bytes());
    code.extend([0xF0, 0x48, 0xFF, 0x00]); // lock inc qword ptr [rax]
    code.extend([0x31, 0xC0]); // xor eax, eax: not loaded
    code.extend([0x48, 0x83, 0xC4, FRAME + 8]); // add rsp, 30h
    code.extend([0x5B, 0x5E, 0xC3]); // pop rbx; pop rsi; ret
    code
}

/// Compares the check, its way out and the branch, and then puts the call in the branch.
///
/// # Safety
/// `base` is a mapped image that reaches past the branch, and nothing runs the check yet.
unsafe fn place(base: usize, answers: &'static AtomicU64) -> Result<(), String> {
    for (rva, bytes) in [(CHECK, &CHECK_BYTES[..]), (LEAVE, &LEAVE_BYTES), (NONE, &NONE_BYTES)] {
        // SAFETY: inside the image, by the contract.
        if unsafe { std::slice::from_raw_parts((base + rva) as *const u8, bytes.len()) } != bytes {
            return Err(format!("title+{rva:#x} is not the code this guard was written for"));
        }
    }
    // SAFETY: two whole instructions, whose bytes `call_stub` compares again; the only branch to them is the check's je,
    // to the first. The stub does not come back: it returns to the check's caller.
    unsafe { larp_loader::call_stub(base + NONE, &NONE_BYTES, &stub(answers.as_ptr() as usize)) }.map_err(|e| e.to_string())
}

/// Puts the guard in the image at `base`, if it is the build it was written for. Call before the title runs.
pub(super) fn install(blake3_hex: &str, base: usize) {
    if !wanted(std::env::var(SWITCH).ok().as_deref()) {
        tracing::info!("model check: the title's own ({SWITCH}=0)");
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(BUILD) {
        tracing::debug!("hook: none for this build (model check)");
        return;
    }
    // SAFETY: the mapped image of the build, before any title thread runs.
    match unsafe { place(base, &ANSWERS) } {
        Ok(()) => tracing::info!("model check: title+{CHECK:#x} answers \"not loaded\" for the handle of no model ({SWITCH}=0: as the title has it)"),
        Err(why) => tracing::warn!("model check: left as the title has it: {why}"),
    }
}

/// The count to say now, if it has come to the one it is said at.
fn due(answers: u64, say_at: &AtomicU64) -> Option<u64> {
    if answers < say_at.load(Relaxed) {
        return None;
    }
    say_at.store(answers.saturating_mul(2), Relaxed);
    Some(answers)
}

/// Once a frame: says in the log how often the guard answered.
pub(super) fn frame() {
    if let Some(answers) = due(ANSWERS.load(Relaxed), &SAY_AT) {
        tracing::warn!(
            "model check: the title asked {answers} times so far whether the handle of no model is loaded and was told it is not; \
             each would have ended the game at title+0x4e68581 (said the first time and each time the number has doubled)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stub_counts_answers_not_loaded_and_leaves_by_the_checks_way_out() {
        let code = stub(0x1122_3344_5566_7788);
        assert_eq!(code.len(), 23);
        assert_eq!(code[..2], [0x48, 0xB8]);
        assert_eq!(code[2..10], 0x1122_3344_5566_7788u64.to_le_bytes());
        assert_eq!(code[10..14], [0xF0, 0x48, 0xFF, 0x00]);
        assert_eq!(code[14..16], [0x31, 0xC0]);
        assert_eq!(CHECK_BYTES[..6], [0x56, 0x53, 0x48, 0x83, 0xEC, 0x28]);
        assert_eq!(LEAVE_BYTES[2..], [0x48, 0x83, 0xC4, 0x28, 0x5B, 0x5E, 0xC3]);
        assert_eq!(code[16..], [0x48, 0x83, 0xC4, 0x28 + 8, 0x5B, 0x5E, 0xC3]);
    }

    #[test]
    fn the_branch_replaced_is_the_one_taken_for_no_model() {
        // The je after `cmp eax, 0FFFFFFFh` lands on it, and its own jmp goes back to the load of the table.
        assert_eq!(CHECK_BYTES[15..22], [0x3D, 0xFF, 0xFF, 0xFF, 0x0F, 0x74, 0x4B]);
        assert_eq!(CHECK + 22 + CHECK_BYTES[21] as usize, NONE);
        let back = (NONE + NONE_BYTES.len()).checked_add_signed(isize::from(NONE_BYTES[6] as i8));
        assert_eq!(back, Some(CHECK + 22));
        // The read that ended the game is the last instruction compared.
        assert_eq!(CHECK + CHECK_BYTES.len() - 5, 0x4E6_8581);
    }

    #[test]
    fn the_guard_is_on_unless_turned_off() {
        for on in [None, Some(""), Some("1"), Some("on")] {
            assert!(wanted(on), "{on:?}");
        }
        for off in ["0", "off", " OFF ", "false", "no"] {
            assert!(!wanted(Some(off)), "{off}");
        }
    }

    #[test]
    fn the_count_is_said_at_the_first_and_each_time_it_doubled() {
        let say_at = AtomicU64::new(1);
        let said: Vec<u64> = [0, 0, 1, 1, 2, 3, 3, 9, 17, 18, 40].into_iter().filter_map(|answers| due(answers, &say_at)).collect();
        assert_eq!(said, [1, 2, 9, 18, 40]);
    }

    /// The bytes in the retail image itself: every one this guard compares, and what follows the branch.
    #[test]
    #[ignore = "requires SHI8_TEST_SCARLETT_EXE pointing to the retail Scarlett PE binary"]
    fn the_bytes_are_those_of_the_retail_image() {
        let image = std::fs::read(std::env::var("SHI8_TEST_SCARLETT_EXE").expect("set SHI8_TEST_SCARLETT_EXE")).expect("read the PE image");
        assert_eq!(blake3::hash(&image).to_hex().as_str(), BUILD);
        let info = larp_pe::ImageInfo::parse(&image).expect("parse the PE image");
        for (rva, bytes) in [(CHECK, &CHECK_BYTES[..]), (LEAVE, &LEAVE_BYTES), (NONE, &NONE_BYTES), (NONE + NONE_BYTES.len(), &[0xCC; 8])] {
            let at = info.rva_to_file_offset(rva as u32).expect("in the image") as usize;
            assert_eq!(&image[at..at + bytes.len()], bytes, "title+{rva:#x}");
        }
    }

    #[cfg(windows)]
    mod run {
        use super::*;
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_NOACCESS, PAGE_READWRITE, VirtualAlloc, VirtualFree,
        };

        /// Where the check finds the address of its table, as its own bytes say.
        const TABLE: usize = 0xABC_C598;
        const PAGE: usize = 0x1000;

        /// The two pages of an image that the check needs, as far from each other as in the title, with its own bytes in the
        /// first. Between the read and the way out, which the guard does not name, stands `setne bl`: an entry whose low
        /// half is not 0xFFFF is a loaded model.
        struct Image {
            pages: usize,
            base: usize,
        }

        impl Image {
            fn new(table: &[u32]) -> Self {
                let (first, last) = (CHECK & !(PAGE - 1), TABLE & !(PAGE - 1));
                // SAFETY: addresses kept for this test alone, two pages of them made.
                let pages = unsafe { VirtualAlloc(std::ptr::null(), last + PAGE - first, MEM_RESERVE, PAGE_NOACCESS) } as usize;
                assert_ne!(pages, 0);
                let image = Self { pages, base: pages.wrapping_sub(first) };
                for (page, protection) in [(first, PAGE_EXECUTE_READWRITE), (last, PAGE_READWRITE)] {
                    // SAFETY: a page of those kept above.
                    let made = unsafe { VirtualAlloc((image.at(page)) as *const _, PAGE, MEM_COMMIT, protection) };
                    assert!(!made.is_null());
                }
                image.write(CHECK, &[0x90; NONE - CHECK]);
                image.write(CHECK, &CHECK_BYTES);
                image.write(CHECK + CHECK_BYTES.len(), &[0x0F, 0x95, 0xC3]);
                image.write(LEAVE, &LEAVE_BYTES);
                image.write(NONE, &NONE_BYTES);
                image.write(TABLE, &(table.as_ptr() as u64).to_le_bytes());
                image
            }

            fn at(&self, rva: usize) -> usize {
                self.base.wrapping_add(rva)
            }

            fn write(&self, rva: usize, bytes: &[u8]) {
                // SAFETY: inside one of the two pages made.
                unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.at(rva) as *mut u8, bytes.len()) };
            }

            fn code(&self) -> Vec<u8> {
                // SAFETY: inside the first page.
                unsafe { std::slice::from_raw_parts(self.at(CHECK) as *const u8, NONE + 16 - CHECK) }.to_vec()
            }

            /// Asks the check as the title does; the answer (al: above it the check leaves its caller's rbx), and rbx, rsi
            /// and how far the stack moved after it.
            fn ask(&self, handle: u32) -> (u8, u64, u64, u64) {
                let (answer, rbx, rsi, moved): (u32, u64, u64, u64);
                // SAFETY: the check with the calling convention it was compiled for; rbx is given back here, rsp too.
                unsafe {
                    std::arch::asm!(
                        "mov r12, rbx",
                        "mov r13, rsp",
                        "and rsp, -16",
                        "sub rsp, 32",
                        "mov r15, rsp",
                        "mov ebx, 0x1B1B",
                        "call r14",
                        "sub r15, rsp",
                        "mov rsp, r13",
                        "xchg rbx, r12",
                        in("ecx") handle,
                        in("r14") self.at(CHECK),
                        inlateout("rsi") 0x5151u64 => rsi,
                        lateout("eax") answer,
                        out("r12") rbx,
                        out("r13") _,
                        out("r15") moved,
                        clobber_abi("win64"),
                    );
                }
                (answer as u8, rbx, rsi, moved)
            }
        }

        impl Drop for Image {
            fn drop(&mut self) {
                // SAFETY: made in `new`, and nothing runs in it any more.
                unsafe { VirtualFree(self.pages as *mut _, 0, MEM_RELEASE) };
            }
        }

        const ENTRIES: [u32; 4] = [0x0003_0001, 0x0007_FFFF, 0x0000_0000, 0xFFFF_FFFF];

        #[test]
        fn no_model_is_not_loaded_and_every_other_handle_is_checked_as_before() {
            static COUNT: AtomicU64 = AtomicU64::new(0);
            let image = Image::new(&ENTRIES);
            let handles = || (0..16u32).flat_map(|top| (0..4).map(move |index| top << 28 | index));
            let before: Vec<_> = handles().map(|handle| image.ask(handle)).collect();
            assert_eq!(before[..4], [(1, 0x1B1B, 0x5151, 0), (0, 0x1B1B, 0x5151, 0), (1, 0x1B1B, 0x5151, 0), (0, 0x1B1B, 0x5151, 0)]);

            // SAFETY: the code of the test's own image, which nothing runs now.
            unsafe { place(image.base, &COUNT) }.unwrap();
            assert_eq!(handles().map(|handle| image.ask(handle)).collect::<Vec<_>>(), before);
            assert_eq!(COUNT.load(Relaxed), 0, "a handle that names a model never comes to the guard");

            // Whatever its top four bits: without the guard each of these reads 16 GB past the table.
            for (n, top) in (1..).zip(0..16u32) {
                assert_eq!(image.ask(top << 28 | 0x0FFF_FFFF), (0, 0x1B1B, 0x5151, 0));
                assert_eq!(COUNT.load(Relaxed), n);
            }
        }

        #[test]
        fn other_code_at_any_of_the_three_places_is_left_as_it_is() {
            static COUNT: AtomicU64 = AtomicU64::new(0);
            for at in [CHECK, CHECK + 37, LEAVE + 5, NONE, NONE + 6] {
                let image = Image::new(&ENTRIES);
                // SAFETY: inside the page of code.
                let was = unsafe { (image.at(at) as *const u8).read() };
                image.write(at, &[was ^ 1]);
                let before = image.code();
                // SAFETY: as above.
                let why = unsafe { place(image.base, &COUNT) }.unwrap_err();
                assert!(why.contains("not the code"), "{why}");
                assert_eq!(image.code(), before, "title+{at:#x}");
            }
        }

        #[test]
        fn only_the_seven_bytes_of_the_branch_change() {
            static COUNT: AtomicU64 = AtomicU64::new(0);
            let image = Image::new(&ENTRIES);
            let before = image.code();
            // SAFETY: as above.
            unsafe { place(image.base, &COUNT) }.unwrap();
            let after = image.code();
            let branch = NONE - CHECK..NONE - CHECK + NONE_BYTES.len();
            assert_eq!((after[branch.start], &after[branch.end - 2..branch.end]), (0xE8, &[0x90, 0x90][..]));
            for (at, (was, is)) in before.iter().zip(&after).enumerate() {
                assert!(was == is || branch.contains(&at), "title+{:#x}", CHECK + at);
            }
            // SAFETY: as above.
            assert!(unsafe { place(image.base, &COUNT) }.is_err(), "not twice");
        }
    }
}
