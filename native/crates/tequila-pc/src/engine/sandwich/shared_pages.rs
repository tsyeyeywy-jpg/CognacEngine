// SPDX-License-Identifier: GPL-3.0-or-later
// From LarpSandwich Native 0.2.0 by MochaMishu (hustler-pc/src/engine/shared_pages.rs, GPL-3.0-or-later); what its head says of others' work stands. Brought to SHI8 on 2026-12-28.
//! Which of the engine's pictures share memory, found out quickly (`SHI8_SHARED_PAGES`, on unless it is said to be off).
//!
//! After a change of the resolution, of DLSS's mode and the like the engine makes all its pictures anew, and lays them over one another in a pool of pages of
//! 64 KiB (`+0x2473E20`). At the end it writes down for each picture which others lie on some of its pages, for its barriers. For that it compares every page
//! of the one with every page of the other, picture by picture: with 4 GB of pictures (2560x1440 drawn for 3840x2160) that are 65,000 pages, and some two
//! thousand million comparisons. The game stood still for a second, for more than two where all of 3840x2160 is drawn, and at every size as long as the
//! square of the pages says (147 changes were timed). It waited for nothing: neither for the card nor for a clock.
//!
//! Here only the question is answered in another way, whether two pictures share a page: the pages of the one are marked, those of the other looked up. The
//! answers are the same, and all else is the engine's: what it waits for before it gives the old pictures up, where the new ones lie, and its lists.
use std::sync::Mutex;

/// Where the engine has both pictures and how many pages each has (`rax`, `r9`: their numbers; `r8d`, `r11d`: their pages), and where `r15b` says whether they
/// share one. Between the two are its loops, which nobody enters elsewhere.
const ASKS: usize = 0x247_423D;
const ANSWERED: usize = 0x247_4288;
const LOOPS: usize = ANSWERED - ASKS;
/// All that is relied on, from where the engine takes the numbers of pages to where it goes on with the next picture, and its sum (BLAKE3): the code itself is the
/// game's.
const RELIED_ON: std::ops::Range<usize> = 0x247_4223..0x247_42B5;
const SUM: &str = "1373676c01cbc6debea340f08290ed9cda7a9333af0e27d0090a0002aa3e1a96";

/// The code in the loops' place: [`share`] is asked. What the engine goes on with is kept (`rax`, `rdx`, `r8`, `r9`, `r10`); what its loops changed (`rbx`,
/// `rcx`, `rdi`, `r11`, `r12`, `r13`) it sets anew behind them. (The stack is as a call wants it there, and the function finds its frame by `rbp`.)
fn asks(share: usize) -> [u8; LOOPS] {
    let mut code = vec![
        0x50, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x52, // push rax, rdx, r8, r9, r10, r10
        0x48, 0x8B, 0x4D, 0x10, // mov rcx, [rbp+10h]: each picture's list of pages
        0x44, 0x89, 0xC2, // mov edx, r8d
        0x4E, 0x8B, 0x04, 0xC9, // mov r8, [rcx+r9*8]
        0x48, 0x8B, 0x0C, 0xC1, // mov rcx, [rcx+rax*8]
        0x45, 0x89, 0xD9, // mov r9d, r11d
        0x48, 0x83, 0xEC, 0x20, // sub rsp, 20h
        0x48, 0xB8, // mov rax, share
    ];
    code.extend((share as u64).to_le_bytes());
    code.extend([
        0xFF, 0xD0, // call rax
        0x48, 0x83, 0xC4, 0x20, // add rsp, 20h
        0x41, 0x89, 0xC7, // mov r15d, eax
        0x41, 0x5A, 0x41, 0x5A, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x58, // pop r10, r10, r9, r8, rdx, rax
    ]);
    // jmp to where the loops end; nobody comes to what is left.
    code.extend([0xEB, (LOOPS - code.len() - 2) as u8]);
    code.resize(LOOPS, 0xCC);
    code.try_into().expect("as many bytes")
}

/// Pages that can be marked: twice as many as the pool has at the most.
const PAGES: usize = 1 << 16;

/// The pages of one picture, marked.
struct Marks {
    of: Vec<u64>,
    set: [u64; PAGES / 64],
}

static MARKS: Mutex<Marks> = Mutex::new(Marks { of: Vec::new(), set: [0; PAGES / 64] });

impl Marks {
    /// Marks these and no others. `false`: one of them has a number there is no room for.
    fn are(&mut self, pages: &[u64]) -> bool {
        // (The engine asks for one picture and each of the others in turn. That it is the same one is seen by its pages: those of the last change may have
        // lain at the same address.)
        if self.of == pages {
            return true;
        }
        if pages.iter().any(|&p| p >= PAGES as u64) {
            return false;
        }
        self.of.iter().for_each(|&p| self.set[p as usize / 64] = 0);
        self.of.clear();
        self.of.extend_from_slice(pages);
        pages.iter().for_each(|&p| self.set[p as usize / 64] |= 1 << (p % 64));
        true
    }

    fn has(&self, page: u64) -> bool {
        self.set.get(page as usize / 64).is_some_and(|w| w >> (page % 64) & 1 != 0)
    }
}

fn shares(a: &[u64], b: &[u64]) -> bool {
    if a.len() * b.len() > 64 {
        let mut marks = MARKS.lock().unwrap_or_else(|e| e.into_inner());
        if marks.are(a) {
            return b.iter().any(|&p| marks.has(p));
        }
    }
    a.iter().any(|p| b.contains(p))
}

/// Whether two pictures share a page.
///
/// # Safety
/// Both are lists of so many pages.
unsafe extern "system" fn share(a: *const u64, pages: u32, b: *const u64, others: u32) -> u32 {
    // SAFETY: by contract.
    let (a, b) = unsafe { (std::slice::from_raw_parts(a, pages as usize), std::slice::from_raw_parts(b, others as usize)) };
    shares(a, b).into()
}

fn wanted(said: Option<&str>) -> bool {
    !said.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// # Safety
/// The program of this build is mapped at `base`, and nothing of it runs yet.
unsafe fn put_in(base: usize) -> Result<(), String> {
    // SAFETY: in the mapped program.
    let (code, mut loops) = (unsafe { std::slice::from_raw_parts((base + RELIED_ON.start) as *const u8, RELIED_ON.len()) }, [0; LOOPS]);
    if blake3::hash(code).to_hex().as_str() != SUM {
        return Err(format!("another code at +{:#x}", RELIED_ON.start));
    }
    loops.copy_from_slice(&code[ASKS - RELIED_ON.start..][..LOOPS]);
    // SAFETY: by contract; the loops are entered at their first byte only, and end where the new code goes.
    unsafe { super::change(base, ASKS, &loops, &asks(share as *const () as usize), "which pictures share memory") }
}

/// # Safety
/// As [`put_in`].
pub(super) unsafe fn install(base: usize) {
    if !wanted(std::env::var("SHI8_SHARED_PAGES").ok().as_deref()) {
        tracing::info!("the engine: which pictures share memory it finds out itself (SHI8_SHARED_PAGES)");
        return;
    }
    // SAFETY: by contract.
    match unsafe { put_in(base) } {
        Ok(()) => tracing::info!("the engine: which pictures share memory is found out quickly"),
        Err(why) => tracing::warn!("the engine: which pictures share memory it finds out itself, slowly: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_on_unless_somebody_says_no() {
        assert!([None, Some(""), Some("on"), Some("1")].into_iter().all(wanted));
        assert!(![Some("0"), Some(" Off ")].into_iter().any(wanted));
    }

    #[test]
    fn the_new_code_ends_where_the_loops_did() {
        let code = asks(0x1122_3344_5566_7788);
        let jump = code.iter().rposition(|&b| b != 0xCC).expect("some code") - 1;
        assert_eq!((code[jump], ASKS + jump + 2 + code[jump + 1] as usize), (0xEB, ANSWERED));
        assert!(code[jump + 2..].iter().all(|&b| b == 0xCC));
        // As much is pushed as is popped, in the opposite order.
        assert_eq!((&code[..10], &code[jump - 10..jump]), (&[0x50, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x52][..], &[0x41, 0x5A, 0x41, 0x5A, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x58][..]));
    }

    /// Numbers that are always the same.
    struct Dice(u64);
    impl Dice {
        fn next(&mut self, below: usize) -> usize {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) as usize % below
        }
    }

    #[test]
    fn two_lists_share_a_page_or_they_do_not() {
        let mut dice = Dice(7);
        let mut yes = 0;
        for round in 0..4000 {
            // (Some numbers are beyond what can be marked.)
            let most = if round % 10 == 0 { PAGES + 400 } else { 3000 };
            let mut list = |n: usize| -> Vec<u64> { (0..n).map(|_| (most - 1 - dice.next(most.min(3000))) as u64).collect() };
            let (a, b) = (list(1 + round % 90), list(1 + round % 37));
            let want = a.iter().any(|p| b.contains(p));
            yes += u32::from(want);
            assert_eq!((shares(&a, &b), shares(&b, &a), shares(&a, &b)), (want, want, want), "{a:?} {b:?}");
        }
        assert!((400..3600).contains(&yes), "{yes}");
    }
}
