//! The launchers' own first-person option (their F7, menu row or settings file) holds the title's
//! view mode at first person from a hook at the entry of its camera selector, each frame: the view
//! key could never leave it. The hook is taken out, so the key alone decides.

use std::sync::atomic::{AtomicU64, Ordering};

use larp_game::hooks::FirstPerson;
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// The eight bytes at a function's start with `entry` back in place of a jump; `None` if there is
/// no jump, or the entry does not fit in one write.
fn restored(now: u64, entry: &[u8]) -> Option<u64> {
    let mut bytes = now.to_le_bytes();
    if bytes[0] != 0xE9 || !(5..=8).contains(&entry.len()) {
        return None;
    }
    bytes[..entry.len()].copy_from_slice(entry);
    Some(u64::from_le_bytes(bytes))
}

/// Puts the camera selector's entry back as the title has it, if a launcher hooked it.
///
/// # Safety
/// `base` is the mapped title `view` is for, and the launcher has placed its hooks. The title may
/// be running: the write is one aligned store, and a thread already in the hook returns past it.
pub unsafe fn release(base: usize, view: &FirstPerson) {
    let at = base + view.select.rva;
    if !at.is_multiple_of(8) {
        return;
    }
    // SAFETY: the function's first bytes, aligned, in the mapped title.
    let code = unsafe { &*(at as *const AtomicU64) };
    let now = code.load(Ordering::Acquire);
    let Some(own) = restored(now, view.select.entry) else {
        tracing::info!("first person: the launcher holds no view of its own");
        return;
    };
    // SAFETY: those bytes, which stay executable throughout.
    unsafe {
        let mut was = 0;
        if VirtualProtect(at as *const _, 8, PAGE_EXECUTE_READWRITE, &mut was) == 0 {
            tracing::warn!("first person: the launcher's hold on the view stays: {}", std::io::Error::last_os_error());
            return;
        }
        let put = code.compare_exchange(now, own, Ordering::AcqRel, Ordering::Acquire).is_ok();
        VirtualProtect(at as *const _, 8, was, &mut was);
        FlushInstructionCache(GetCurrentProcess(), at as *const _, 8);
        if put {
            tracing::info!("first person: the launcher's own option (F7) is off, the view key decides");
        } else {
            tracing::warn!("first person: the launcher's hold on the view stays: its hook changed meanwhile");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRY: [u8; 7] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53];

    #[test]
    fn a_hooked_entry_is_put_back_and_the_byte_after_it_kept() {
        let hooked = u64::from_le_bytes([0xE9, 1, 2, 3, 4, 0xCC, 0xCC, 0x48]);
        let own = restored(hooked, &ENTRY).unwrap();
        assert_eq!(own.to_le_bytes(), [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48]);
        assert_eq!(restored(own, &ENTRY), None, "nothing to put back");
        assert_eq!(restored(hooked, &[0; 9]), None, "too long for one write");
    }
}
