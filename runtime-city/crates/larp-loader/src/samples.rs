//! Where the title's busiest threads are, sample by sample:
//! `COGNAC_CPU_SAMPLES=<file>`. For ten seconds of each minute the four
//! threads that ran the most are looked at a hundred times a second each:
//! suspended for the reading of the registers and the top of the stack
//! alone (some 20 us), unwound from the copy afterwards. The file gets, for
//! each minute and thread, the stacks by how often they were seen, functions
//! by their first byte (`module+rva`), the innermost first.
//! `COGNAC_CPU_SAMPLES_SHARE=100` samples all of the time, not a sixth.
//!
//! What D3D12 compiles beside the title is left out: it waits for nobody.

use std::collections::HashMap;
use std::io::Write;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Diagnostics::Debug::RtlLookupFunctionEntry;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThreadId, GetThreadId, OpenThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION,
    THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME,
};

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtGetNextThread(process: HANDLE, thread: HANDLE, access: u32, attributes: u32, flags: u32, next: *mut HANDLE) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn QueryThreadCycleTime(thread: HANDLE, cycles: *mut u64) -> i32;
}

/// Threads looked at in a round, and one of them after this long.
const THREADS: usize = 4;
const EVERY: Duration = Duration::from_micros(2_500);
const MINUTE: f64 = 60.0;
/// Frames kept of a stack, stacks written of a thread's round, the file's most bytes.
const DEEP: usize = 20;
const WRITTEN: usize = 250;
const FILE_MOST: u64 = 24 << 20;
/// Of the stack: enough for [`DEEP`] frames nearly always.
const STACK_BYTES: usize = 48 << 10;

struct Thread(HANDLE, u32);

impl Drop for Thread {
    fn drop(&mut self) {
        // SAFETY: the handle this owns.
        unsafe { CloseHandle(self.0) };
    }
}

/// Starts the sampling where the variable names a file.
pub fn sample_on_request() {
    let Some(file) = std::env::var_os("COGNAC_CPU_SAMPLES").filter(|f| !f.is_empty()) else { return };
    let share = std::env::var("COGNAC_CPU_SAMPLES_SHARE").ok().and_then(|v| v.trim().parse::<f64>().ok());
    let looks = Duration::from_secs_f64(MINUTE * (share.unwrap_or(100.0 / 6.0) / 100.0).clamp(0.01, 1.0));
    let run = move || {
        let Ok(mut file) = std::fs::File::create(&file) else { return };
        let _ = writeln!(file, "# stacks of the busiest threads, innermost function first; times are UTC seconds");
        let mut written = 0;
        while written < FILE_MOST {
            let began = Instant::now();
            let text = round(looks);
            written += text.len() as u64;
            if file.write_all(text.as_bytes()).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_secs_f64(MINUTE).saturating_sub(began.elapsed()));
        }
    };
    let _ = std::thread::Builder::new().name("larp-samples".into()).spawn(run);
}

fn each_thread(mut each: impl FnMut(u32, HANDLE)) {
    // SAFETY: each handle the walk opens is closed once it has stepped from it.
    unsafe {
        let process = GetCurrentProcess();
        let mut at: HANDLE = std::ptr::null_mut();
        loop {
            let mut next: HANDLE = std::ptr::null_mut();
            let more = NtGetNextThread(process, at, THREAD_QUERY_LIMITED_INFORMATION, 0, 0, &mut next) >= 0 && !next.is_null();
            if !at.is_null() {
                CloseHandle(at);
            }
            if !more {
                return;
            }
            each(GetThreadId(next), next);
            at = next;
        }
    }
}

fn cycles(thread: HANDLE) -> u64 {
    let mut cycles = 0;
    // SAFETY: the caller's live handle.
    unsafe { QueryThreadCycleTime(thread, &mut cycles) };
    cycles
}

/// The busiest threads over one second, but for this one and the driver's.
fn busiest() -> Vec<(Thread, String)> {
    let mut before = HashMap::new();
    each_thread(|id, thread| {
        before.insert(id, cycles(thread));
    });
    std::thread::sleep(Duration::from_secs(1));
    let mut ran = Vec::new();
    each_thread(|id, thread| {
        if let Some(was) = before.get(&id) {
            ran.push((cycles(thread).saturating_sub(*was), id));
        }
    });
    ran.sort_unstable_by(|a, b| b.cmp(a));
    // SAFETY: plain query.
    let me = unsafe { GetCurrentThreadId() };
    let mut out = Vec::new();
    for (_, id) in ran.into_iter().filter(|&(took, id)| took > 0 && id != me) {
        // SAFETY: a thread of this process, closed by its owner.
        let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, 0, id) };
        if thread.is_null() {
            continue;
        }
        let thread = Thread(thread, id);
        let name = crate::stacks::name_of(thread.0);
        if !name.starts_with("D3D Background Thread") {
            out.push((thread, name));
        }
        if out.len() == THREADS {
            break;
        }
    }
    out
}

/// The first byte of the function `address` is in, where its image says so.
fn function(address: u64) -> u64 {
    let mut image = 0;
    // SAFETY: a lookup by address; an entry belongs to `image`.
    unsafe {
        let entry = RtlLookupFunctionEntry(address, &mut image, std::ptr::null_mut());
        if entry.is_null() { address } else { image + u64::from((*entry).BeginAddress) }
    }
}

/// `module+rva`; an image no module of the system's stands for (the title's
/// own) by where it lies.
fn name(at: u64) -> String {
    let said = crate::crash::locate(at as usize);
    if said.contains('+') {
        return said;
    }
    let mut image = 0;
    // SAFETY: as above.
    let entry = unsafe { RtlLookupFunctionEntry(at, &mut image, std::ptr::null_mut()) };
    if entry.is_null() { said } else { format!("image@{image:#x}+{:#x}", at - image) }
}

/// One look at the busiest threads for `looks`, as text.
fn round(looks: Duration) -> String {
    use std::fmt::Write;
    let threads = busiest();
    let mut seen: Vec<HashMap<Vec<u64>, u32>> = threads.iter().map(|_| HashMap::new()).collect();
    if threads.is_empty() {
        return String::new();
    }
    let ran: Vec<u64> = threads.iter().map(|t| cycles(t.0.0)).collect();
    // SAFETY: x86-64 has it.
    let clock = || unsafe { std::arch::x86_64::_rdtsc() };
    let (began, started) = (Instant::now(), clock());
    let mut turn = 0;
    while began.elapsed() < looks {
        let i = turn % threads.len();
        let (frames, _) = crate::stacks::frames_of_top(threads[i].0.0, STACK_BYTES);
        if !frames.is_empty() {
            // (A return address is behind its call, which may end a function.)
            let stack = frames.iter().take(DEEP).enumerate().map(|(n, &pc)| function(pc.saturating_sub(u64::from(n > 0))));
            *seen[i].entry(stack.collect()).or_default() += 1;
        }
        turn += 1;
        std::thread::sleep((EVERY * turn as u32).saturating_sub(began.elapsed()));
    }
    let passed = clock().saturating_sub(started).max(1);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut out = String::new();
    let mut names = HashMap::new();
    for (i, (thread, called)) in threads.iter().enumerate() {
        let all: u32 = seen[i].values().sum();
        let busy = cycles(thread.0).saturating_sub(ran[i]) as f64 / passed as f64;
        let _ = writeln!(out, "= {now} thread {} \"{called}\" samples {all} busy {busy:.3}", thread.1);
        let mut stacks: Vec<_> = seen[i].drain().collect();
        stacks.sort_unstable_by(|a, b| (b.1, &a.0).cmp(&(a.1, &b.0)));
        for (n, (stack, count)) in stacks.into_iter().enumerate() {
            // Of the rare ones where they are, not by which way.
            let kept = if n < WRITTEN { stack.len() } else { 1 };
            let said: Vec<&str> = {
                for &at in &stack[..kept] {
                    names.entry(at).or_insert_with(|| name(at));
                }
                stack[..kept].iter().map(|at| names[at].as_str()).collect()
            };
            let _ = writeln!(out, "{count} {}", said.join(";"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[inline(never)]
    fn spins(stop: &std::sync::atomic::AtomicBool) -> u64 {
        let mut x = 1u64;
        while !stop.load(std::sync::atomic::Ordering::Relaxed) {
            x = std::hint::black_box(x.wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(7));
        }
        x
    }

    /// A busy thread is found, named and seen where it is; it runs on after.
    #[test]
    fn a_busy_thread_is_seen_in_its_function() {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let theirs = stop.clone();
        let worker = std::thread::Builder::new().name("samples-test".into()).spawn(move || spins(&theirs)).unwrap();
        let text = round(Duration::from_millis(700));
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_ne!(worker.join().unwrap(), 0);
        let mine: Vec<&str> = text.split("= ").find(|t| t.contains("\"samples-test\"")).expect(&text).lines().collect();
        let count = |line: &str| line.split(' ').next().unwrap().parse::<u32>().unwrap();
        let all: u32 = mine[1..].iter().map(|l| count(l)).sum();
        assert!(all >= 30, "{all} samples");
        let deep = mine[1].split(';').count();
        assert!(deep >= 3 && mine[1].contains('+'), "{}", mine[1]);
    }
}
