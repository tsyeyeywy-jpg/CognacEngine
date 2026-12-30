//! Ported from Darner (darner-loader `callhook.rs`, v2026.12.04.01).
//!
//! Small hooks in the title's code: a `call rel32` redirected to a thunk
//! (call-site redirect), or a function entry turned into a jump to one
//! (entry hook). Same mechanism as the static TLS redirect (`crate::tls`):
//! generated code on a page within `rel32` reach of the image, the title's
//! bytes rewritten while no title code runs, after checking them.
//!
//! The thunk saves every volatile register, the flags and xmm0-5, calls a
//! routine of ours with a pointer to the saved general registers
//! ([`Regs`]), restores everything, runs the bytes it replaced (an entry
//! hook's prologue; nothing for a call site) and jumps on to the original
//! code: the title sees the same registers, flags and stack as without it.
//! The routine runs on a 16-byte aligned stack with its shadow space.
//!
//! A routine may replace [`Regs::ret`] (the return address of the call
//! being made) with an [`after_stub`]: the function then returns there,
//! the stub calls a second routine with the function's `rax` and a slot to
//! put the real return address in, and returns there with `rax` and xmm0
//! as the function left them.

use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Result, bail};
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// The general registers as the thunk saved them, lowest address first;
/// `ret` is the return address on the stack (writable: see the module).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Regs {
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rax: u64,
    pub flags: u64,
    pub ret: u64,
}

/// Called before the hooked code, with the saved registers.
pub type Before = unsafe extern "C" fn(*mut Regs);
/// Called when a function whose return an [`after_stub`] took returns:
/// its `rax`, and the slot to write the real return address into.
pub type After = unsafe extern "C" fn(u64, *mut u64);

/// Whether `code` (5 bytes at address `site`) is `call target`.
pub fn is_call_to(code: &[u8], site: usize, target: usize) -> bool {
    code.len() >= 5
        && code[0] == 0xE8
        && (site as i64 + 5 + i64::from(i32::from_le_bytes([code[1], code[2], code[3], code[4]]))) as usize == target
}

/// The thunk: saves, calls `before`, restores, runs `replaced`, jumps to
/// `resume`. Position independent.
fn before_thunk(before: usize, replaced: &[u8], resume: usize) -> Vec<u8> {
    let mut c = vec![0x9C, 0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53];
    c.extend([0x48, 0x81, 0xEC, 0x88, 0, 0, 0]); // sub rsp, 0x88
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x7F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu [rsp+..], xmmN
    }
    c.extend([0x48, 0x8D, 0x8C, 0x24, 0x88, 0, 0, 0]); // lea rcx, [rsp+0x88]: the saved registers
    c.extend([0x48, 0xB8]);
    c.extend((before as u64).to_le_bytes()); // mov rax, before
    c.extend([0xFF, 0xD0]); // call rax
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x6F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu xmmN, [rsp+..]
    }
    c.extend([0x48, 0x81, 0xC4, 0x88, 0, 0, 0]); // add rsp, 0x88
    c.extend([0x41, 0x5B, 0x41, 0x5A, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x59, 0x58, 0x9D]);
    c.extend(replaced);
    c.extend([0xFF, 0x25, 0, 0, 0, 0]); // jmp [rip]
    c.extend((resume as u64).to_le_bytes());
    c
}

/// The stub a function returns to when a [`Before`] routine took its
/// return ([`after_stub`]).
fn after_code(after: usize) -> Vec<u8> {
    let mut c = vec![0x48, 0x83, 0xEC, 0x08, 0x50, 0x48, 0x83, 0xEC, 0x30]; // sub rsp,8; push rax; sub rsp,0x30
    c.extend([0xF3, 0x0F, 0x7F, 0x44, 0x24, 0x20]); // movdqu [rsp+0x20], xmm0
    c.extend([0x48, 0x89, 0xC1, 0x48, 0x8D, 0x54, 0x24, 0x38]); // mov rcx, rax; lea rdx, [rsp+0x38]
    c.extend([0x48, 0xB8]);
    c.extend((after as u64).to_le_bytes());
    c.extend([0xFF, 0xD0]); // call rax
    c.extend([0xF3, 0x0F, 0x6F, 0x44, 0x24, 0x20]); // movdqu xmm0, [rsp+0x20]
    c.extend([0x48, 0x83, 0xC4, 0x30, 0x58, 0xC3]); // add rsp,0x30; pop rax; ret
    c
}

/// Our code on a fresh page near `near_to`, made executable.
fn place(near_to: usize, code: &[u8]) -> Result<usize> {
    if code.len() > 4096 {
        bail!("hook thunk too large");
    }
    let page = crate::tls::near(near_to, 0)?;
    // SAFETY: a fresh writable page of ours, 4096 bytes.
    unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), page, code.len()) };
    let mut old = 0;
    // SAFETY: our page.
    if unsafe { VirtualProtect(page as _, 4096, PAGE_EXECUTE_READ, &mut old) } == 0 {
        bail!("VirtualProtect(hook thunk) failed: {}", std::io::Error::last_os_error());
    }
    Ok(page as usize)
}

/// Writes `bytes` over the code at `at`.
///
/// # Safety
/// `at..at + bytes.len()` is mapped code no thread is running.
unsafe fn write_code(at: usize, bytes: &[u8]) -> Result<()> {
    let mut old = 0;
    // SAFETY: the caller's range.
    if unsafe { VirtualProtect(at as _, bytes.len(), PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
        bail!("VirtualProtect(code) failed: {}", std::io::Error::last_os_error());
    }
    // SAFETY: writable now; see the caller's promise.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len());
        VirtualProtect(at as _, bytes.len(), old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as _, bytes.len());
    }
    Ok(())
}

fn rel32(from_end: usize, to: usize) -> Result<[u8; 4]> {
    let rel = to as i64 - from_end as i64;
    match i32::try_from(rel) {
        Ok(r) => Ok(r.to_le_bytes()),
        Err(_) => bail!("hook thunk out of rel32 reach"),
    }
}

/// Redirects the `call target` at `site` to a thunk that runs `before`,
/// then `target`. Refuses (and changes nothing) unless the 5 bytes there
/// are that call.
///
/// # Safety
/// `site` is mapped title code that no thread runs yet.
pub unsafe fn redirect_call(site: usize, target: usize, before: Before) -> Result<()> {
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(site as *const u8, 5) };
    if !is_call_to(found, site, target) {
        bail!("bytes at {site:#x} are {found:02x?}, not a call to {target:#x}");
    }
    let thunk = place(site, &before_thunk(before as usize, &[], target))?;
    let mut call = vec![0xE8];
    call.extend(rel32(site + 5, thunk)?);
    // SAFETY: the caller's promise.
    unsafe { write_code(site, &call) }
}

/// Makes the `call target` at `site` a call to `to` instead. Refuses (and changes nothing) unless the 5 bytes there are
/// that call.
///
/// # Safety
/// `site` is mapped title code that no thread runs yet, and `to` has `target`'s signature.
pub unsafe fn replace_call(site: usize, target: usize, to: usize) -> Result<()> {
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(site as *const u8, 5) };
    if !is_call_to(found, site, target) {
        bail!("bytes at {site:#x} are {found:02x?}, not a call to {target:#x}");
    }
    let mut jump = vec![0xFF, 0x25, 0, 0, 0, 0]; // jmp [rip]
    jump.extend((to as u64).to_le_bytes());
    let thunk = place(site, &jump)?;
    let mut call = vec![0xE8];
    call.extend(rel32(site + 5, thunk)?);
    // SAFETY: the caller's promise.
    unsafe { write_code(site, &call) }
}

/// Turns the function entry at `entry`, whose first bytes must be
/// `prologue` (whole instructions, position independent, at least 5
/// bytes), into a jump to a thunk that runs `before`, then the prologue,
/// then the function from `entry + prologue.len()`. Refuses (and changes
/// nothing) if the bytes differ.
///
/// # Safety
/// `entry` is mapped title code that no thread runs yet, and no code jumps
/// into the middle of the prologue.
pub unsafe fn hook_entry(entry: usize, prologue: &[u8], before: Before) -> Result<()> {
    if prologue.len() < 5 {
        bail!("a prologue of {} bytes has no room for a jump", prologue.len());
    }
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(entry as *const u8, prologue.len()) };
    if found != prologue {
        bail!("bytes at {entry:#x} are {found:02x?}, expected {prologue:02x?}");
    }
    let thunk = place(entry, &before_thunk(before as usize, prologue, entry + prologue.len()))?;
    let mut jump = vec![0xE9];
    jump.extend(rel32(entry + 5, thunk)?);
    jump.resize(prologue.len(), 0x90);
    // SAFETY: the caller's promise.
    unsafe { write_code(entry, &jump) }
}

/// Makes the function at `entry`, whose first bytes must be `prologue` (as for [`hook_entry`]), a jump to `to`, and puts the way
/// to the function itself, to be called as it was, in `way` first. Refuses (and changes nothing) if the bytes differ.
///
/// # Safety
/// As [`hook_entry`]; `to` has the function's signature.
pub unsafe fn detour(entry: usize, prologue: &[u8], to: usize, way: &AtomicUsize) -> Result<()> {
    if prologue.len() < 5 {
        bail!("a prologue of {} bytes has no room for a jump", prologue.len());
    }
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(entry as *const u8, prologue.len()) };
    if found != prologue {
        bail!("bytes at {entry:#x} are {found:02x?}, expected {prologue:02x?}");
    }
    let jump_to = |to: usize| [&[0xFF, 0x25, 0, 0, 0, 0][..], &(to as u64).to_le_bytes()].concat(); // jmp [rip]
    let own = place(entry, &[prologue, &jump_to(entry + prologue.len())].concat())?;
    let thunk = place(entry, &jump_to(to))?;
    let mut jump = vec![0xE9];
    jump.extend(rel32(entry + 5, thunk)?);
    jump.resize(prologue.len(), 0x90);
    way.store(own, Ordering::Release);
    // SAFETY: the caller's promise.
    unsafe { write_code(entry, &jump) }
}

/// Makes the function at `entry`, of any module and whatever its first bytes, a jump to `to`. Nothing of it runs
/// any more: the caller has to have another way to what it did.
///
/// # Safety
/// `entry` starts a function of at least 8 bytes, 8-byte aligned, and `to` has its signature.
pub unsafe fn replace_function(entry: usize, to: usize) -> Result<()> {
    if !entry.is_multiple_of(8) {
        bail!("the function at {entry:#x} is not aligned");
    }
    let mut jump = vec![0xFF, 0x25, 0, 0, 0, 0]; // jmp [rip]
    jump.extend((to as u64).to_le_bytes());
    let thunk = place(entry, &jump)?;
    // SAFETY: the caller's function.
    let mut bytes = unsafe { (entry as *const u64).read_volatile() }.to_le_bytes();
    bytes[0] = 0xE9;
    bytes[1..5].copy_from_slice(&rel32(entry + 5, thunk)?);
    let mut old = 0;
    // SAFETY: the caller's function; written in one piece, as other threads may call it now.
    unsafe {
        if VirtualProtect(entry as _, 8, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            bail!("VirtualProtect(function) failed: {}", std::io::Error::last_os_error());
        }
        (entry as *mut u64).write_volatile(u64::from_le_bytes(bytes));
        VirtualProtect(entry as _, 8, old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), entry as _, 8);
    }
    Ok(())
}

/// Writes `new` over the code at `at` if the bytes there are `expected`
/// (refuses, changing nothing, otherwise; the error names what is there).
///
/// # Safety
/// `at` is mapped title code that no thread runs yet.
pub unsafe fn patch_bytes(at: usize, expected: &[u8], new: &[u8]) -> Result<()> {
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(at as *const u8, expected.len()) };
    if found != expected {
        bail!("bytes at {at:#x} are {found:02x?}, expected {expected:02x?}");
    }
    // SAFETY: the caller's promise.
    unsafe { write_code(at, new) }
}

/// The address of a stub that calls `after` (see the module); one per
/// routine, made once.
pub fn after_stub(after: After) -> Result<usize> {
    static MADE: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());
    static NEAR: AtomicUsize = AtomicUsize::new(0);
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(_, stub)) = made.iter().find(|m| m.0 == after as usize) {
        return Ok(stub);
    }
    // Anywhere does: the stub is reached by a return, not a rel32.
    let near_to = match NEAR.load(Ordering::Relaxed) {
        0 => after as usize,
        n => n,
    };
    let stub = place(near_to, &after_code(after as usize))?;
    NEAR.store(stub, Ordering::Relaxed);
    made.push((after as usize, stub));
    Ok(stub)
}

#[cfg(test)]
mod replace_call_tests {
    use super::*;

    extern "win64" fn ours(a: usize, b: u32) -> u32 {
        a as u32 * 100 + b
    }

    #[test]
    fn a_call_goes_to_ours_with_its_arguments_and_comes_back() {
        // sub rsp,0x28; call +7 (to 16); add rsp,0x28; ret; int3..; 16: xor eax,eax; ret
        let mut code = vec![0x48, 0x83, 0xEC, 0x28, 0xE8, 7, 0, 0, 0, 0x48, 0x83, 0xC4, 0x28, 0xC3, 0xCC, 0xCC, 0x31, 0xC0, 0xC3];
        code.resize(32, 0xCC);
        let at = place(ours as *const () as usize, &code).unwrap();
        // SAFETY: the code above, of this signature, run by this thread only.
        unsafe {
            let f: extern "win64" fn(usize, u32) -> u32 = std::mem::transmute(at);
            assert_eq!(f(3, 7), 0);
            assert!(replace_call(at + 4, at + 17, ours as *const () as usize).is_err(), "another target is refused");
            assert_eq!(f(3, 7), 0);
            replace_call(at + 4, at + 16, ours as *const () as usize).unwrap();
            assert_eq!(f(3, 7), 307);
        }
    }
}

#[cfg(test)]
mod detour_tests {
    use super::*;

    static WAY: AtomicUsize = AtomicUsize::new(0);

    extern "win64" fn ours(a: u32, x: f32) -> u32 {
        // SAFETY: the function below, by the way `detour` left.
        let own: extern "win64" fn(u32, f32) -> u32 = unsafe { std::mem::transmute(WAY.load(Ordering::Relaxed)) };
        own(a, x) + x as u32
    }

    #[test]
    fn a_function_goes_to_ours_and_can_still_be_called() {
        // mov eax,1000; add eax,ecx; ret
        let mut code = vec![0xB8, 0xE8, 3, 0, 0, 0x01, 0xC8, 0xC3];
        code.resize(16, 0xCC);
        let at = place(ours as *const () as usize, &code).unwrap();
        // SAFETY: the code above, of this signature, run by this thread only.
        unsafe {
            assert!(detour(at, &[0x90; 5], ours as *const () as usize, &WAY).is_err(), "other bytes are refused");
            detour(at, &[0xB8, 0xE8, 3, 0, 0], ours as *const () as usize, &WAY).unwrap();
            let f: extern "win64" fn(u32, f32) -> u32 = std::mem::transmute(at);
            assert_eq!(f(5, 20.0), 1025);
        }
    }
}
