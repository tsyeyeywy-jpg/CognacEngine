//! A launcher that makes a Windows program of the title (larp-more-better 0.9's PC version) has its own hooks built into that
//! program's code, in use or not. With a keyboard and mouse mod in the mods folder it leaves them idle, but the jumps are
//! still where ours go. [`take_back`] puts the title's own bytes there, so that the hooks after it find what they expect.

use larp_loader::callhook::{is_call_to, patch_bytes};

const JUMP: u8 = 0xE9;
const CALL: u8 = 0xE8;

/// A function's place in the title and its first bytes.
pub type Entry = (usize, &'static [u8]);
/// A call's place in the title and the function it calls.
pub type Call = (usize, usize);

/// Puts back the title's bytes in every place this mod hooks that has the launcher's jump or call. The number put back.
///
/// # Safety
/// `base` is the mapped title of build 1.0.2.1, and no title thread runs.
pub unsafe fn take_back(base: usize) -> usize {
    let lookup = &larp_game::KNOWN_BUILDS[0].key_prompts;
    let mut entries = crate::mouselook::ENTRIES.to_vec();
    entries.push((lookup.class_lookup.0 as usize, lookup.class_lookup_entry));
    let mut calls = crate::mouselook::CALLS.to_vec();
    calls.push(crate::vehicle::AUTO_CENTER_CALL);
    // SAFETY: the caller's promise; the places are that build's.
    unsafe { put_back(base, &entries, &calls) }
}

/// # Safety
/// Every place is mapped code at `base` that no thread runs.
unsafe fn put_back(base: usize, entries: &[Entry], calls: &[Call]) -> usize {
    let mut done = 0;
    let mut put = |at: usize, own: &[u8]| {
        // SAFETY: the caller's promise.
        let result = unsafe {
            let there = std::slice::from_raw_parts(at as *const u8, own.len()).to_vec();
            patch_bytes(at, &there, own)
        };
        match result {
            Ok(()) => done += 1,
            Err(e) => tracing::warn!("the launcher's hook at {at:#x} stays: {e}"),
        }
    };
    for &(rva, own) in entries {
        // SAFETY: the caller's promise.
        if unsafe { ((base + rva) as *const u8).read() } == JUMP {
            put(base + rva, own);
        }
    }
    for &(site, target) in calls {
        let at = base + site;
        // SAFETY: the caller's promise.
        let there = unsafe { (at as *const [u8; 5]).read_unaligned() };
        if matches!(there[0], CALL | JUMP) && !is_call_to(&there, at, base + target) {
            let mut own = [CALL; 5];
            own[1..].copy_from_slice(&(target as i32 - (site as i32 + 5)).to_le_bytes());
            put(at, &own);
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};

    #[test]
    fn only_the_launchers_jumps_are_put_back() {
        // SAFETY: a page of our own, given back at the end.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE).cast::<u8>();
            assert!(!page.is_null());
            let set = |at: usize, bytes: &[u8]| std::ptr::copy_nonoverlapping(bytes.as_ptr(), page.add(at), bytes.len());
            let get = |at: usize| (page.add(at) as *const [u8; 7]).read_unaligned();
            const OWN: &[u8] = &[0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x40];
            // The launcher's jump; the title's own; other code, which our hook refuses by itself later.
            set(0x10, &[JUMP, 1, 2, 3, 4, 0x90, 0x90]);
            set(0x20, OWN);
            set(0x30, &[0xc3, 1, 2, 3, 4, 5, 6]);
            // A call elsewhere, and the title's own call to 0x100.
            set(0x40, &[CALL, 9, 9, 0, 0]);
            set(0x50, &[CALL, 0xab, 0, 0, 0]);
            let entries: &[Entry] = &[(0x10, OWN), (0x20, OWN), (0x30, OWN)];
            let calls: &[Call] = &[(0x40, 0x100), (0x50, 0x100)];
            assert_eq!(put_back(page as usize, entries, calls), 2);
            assert_eq!((get(0x10).as_slice(), get(0x20).as_slice()), (OWN, OWN));
            assert_eq!(get(0x30), [0xc3, 1, 2, 3, 4, 5, 6]);
            assert!(is_call_to(&get(0x40), page as usize + 0x40, page as usize + 0x100));
            assert_eq!(get(0x50)[..5], [CALL, 0xab, 0, 0, 0]);
            assert_eq!(put_back(page as usize, entries, calls), 0, "once is enough");
            VirtualFree(page.cast(), 0, MEM_RELEASE);
        }
    }
}
