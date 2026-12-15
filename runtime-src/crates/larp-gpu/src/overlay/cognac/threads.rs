//! The processor time of each of this process's threads, for the full panel's
//! "Active threads" and "Busiest thread".
//!
//! One system call copies the list of the PC's processes and their threads
//! into a buffer that is kept, and the process's own record is read out of
//! it. Before 2026-12-16 the panel walked a toolhelp snapshot instead, which
//! takes the same list into a section and maps and unmaps that section at
//! every `Thread32Next`, for each thread of the PC, the other programs' too.
//! With 8,700 of them that is 85 ms and 17,400 page faults in the game's
//! address space, against 5 ms and none (2026-12-16, the reference PC;
//! `what_reading_the_threads_costs` below), once a second while the panel was
//! open. All twelve longer sessions recorded with the panel have that
//! burst in their frame times, about once every 1.2 s, and the frames under
//! one are together 9 ms longer than the ones beside them at the mean, 24 ms
//! at the 90th percentile.
//!
//! Adapted from VODKA v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later),
//! crates/larp-gpu/src/overlay/perf.rs (`threads`, `process_threads`: the
//! "`NtQuery` overlay telemetry" of its 0.5.0, with its correction #315 of
//! where the process id stands). New here: a thread's creation time, which
//! tells a thread from an earlier one of the same id.

/// One of the process's threads in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Thread {
    pub(super) id: u32,
    /// When it was made, and the time it has run, the system's part and its
    /// own together (both in 100 ns).
    pub(super) birth: u64,
    pub(super) cpu: u64,
}

/// What a process's record takes before its threads' (64-bit Windows'
/// `SYSTEM_PROCESS_INFORMATION`), and each thread's record
/// (`SYSTEM_THREAD_INFORMATION`).
const PROCESS: usize = 0x100;
const THREAD: usize = 0x50;

fn word(of: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(of[at..at + 4].try_into().expect("four bytes"))
}

fn long(of: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(of[at..at + 8].try_into().expect("eight bytes"))
}

/// The threads of the process `pid` in `list` (`SystemProcessInformation`);
/// none if it is not in it. Nothing is read past a record's end, whatever the
/// records say of themselves.
pub(super) fn of_process(mut list: &[u8], pid: u32) -> impl Iterator<Item = Thread> {
    let mut threads: &[u8] = &[];
    while list.len() >= PROCESS {
        // How far the next process's record is, 0 in the last one.
        let next = word(list, 0) as usize;
        let end = if next == 0 { list.len() } else { next };
        if !(PROCESS..=list.len()).contains(&end) {
            break;
        }
        // The process id; the process's key stands at 0x68.
        if long(list, 0x50) == u64::from(pid) {
            let count = (word(list, 4) as usize).min((end - PROCESS) / THREAD);
            threads = &list[PROCESS..PROCESS + count * THREAD];
            break;
        }
        list = &list[end..];
    }
    threads.chunks_exact(THREAD).map(|t| Thread {
        id: long(t, 0x30) as u32,
        birth: long(t, 0x10),
        cpu: long(t, 0).saturating_add(long(t, 8)),
    })
}

/// The buffer the system's list is copied into, kept from one reading to the
/// next: its pages are touched for the first time once.
#[derive(Default)]
pub(super) struct List {
    /// (Words of 8 bytes: the system writes its records at such places.)
    buffer: Vec<u64>,
}

impl List {
    /// Room for some 8,000 threads, and the most that is asked for.
    const FIRST: usize = 1 << 20;
    const MOST: usize = 32 << 20;

    /// The PC's processes and their threads as they are now; `None` if the
    /// system does not say.
    pub(super) fn read(&mut self) -> Option<&[u8]> {
        #[link(name = "ntdll")]
        unsafe extern "system" {
            fn NtQuerySystemInformation(
                class: u32,
                info: *mut std::ffi::c_void,
                length: u32,
                returned: *mut u32,
            ) -> i32;
        }
        const PROCESSES: u32 = 5;
        /// `STATUS_INFO_LENGTH_MISMATCH`: the buffer is too small.
        const TOO_SMALL: i32 = 0xC000_0004_u32 as i32;
        if self.buffer.is_empty() {
            self.buffer.resize(Self::FIRST / 8, 0);
        }
        let mut returned = 0u32;
        for _ in 0..4 {
            let room = self.buffer.len() * 8;
            // SAFETY: the buffer and its length in bytes describe writable memory.
            let status = unsafe {
                NtQuerySystemInformation(PROCESSES, self.buffer.as_mut_ptr().cast(), room as u32, &mut returned)
            };
            if status >= 0 {
                let length = (returned as usize).min(room);
                // SAFETY: `length` bytes of the buffer, every one of them written.
                return Some(unsafe { std::slice::from_raw_parts(self.buffer.as_ptr().cast(), length) });
            }
            if status != TOO_SMALL || room >= Self::MOST {
                break;
            }
            // Twice the room, or what it asked for and some more: threads
            // start while it is asked again.
            let wanted = (room * 2).max(returned as usize + (64 << 10)).min(Self::MOST);
            self.buffer = vec![0; wanted.div_ceil(8)];
        }
        None
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering::*};
    use std::time::{Duration, Instant};

    /// The reading this replaced: a toolhelp snapshot walked over every
    /// thread of the PC, the times of the process's own asked one by one.
    pub(in crate::overlay::cognac) fn walked(pid: u32) -> Vec<Thread> {
        use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
        };
        use windows_sys::Win32::System::Threading::{GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
        let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        let mut out = Vec::new();
        // SAFETY: a snapshot and thread handles opened and closed here, and writable structures of their sizes.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            assert_ne!(snapshot, INVALID_HANDLE_VALUE);
            let mut entry = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
            let mut ok = Thread32First(snapshot, &mut entry);
            while ok != 0 {
                if entry.th32OwnerProcessID == pid {
                    let id = entry.th32ThreadID;
                    let handle = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, id);
                    if !handle.is_null() {
                        let [mut birth, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
                        if GetThreadTimes(handle, &mut birth, &mut end, &mut kernel, &mut user) != 0 {
                            out.push(Thread { id, birth: ticks(birth), cpu: ticks(kernel) + ticks(user) });
                        }
                        CloseHandle(handle);
                    }
                }
                entry.dwSize = size_of::<THREADENTRY32>() as u32;
                ok = Thread32Next(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
        }
        out
    }

    /// Threads that sleep until they are dropped.
    pub(in crate::overlay::cognac) struct Sleepers {
        stop: Arc<AtomicBool>,
        threads: Vec<std::thread::JoinHandle<()>>,
        pub(in crate::overlay::cognac) ids: Vec<u32>,
    }

    impl Sleepers {
        pub(in crate::overlay::cognac) fn new(n: usize) -> Sleepers {
            let stop = Arc::new(AtomicBool::new(false));
            let (said, ids) = std::sync::mpsc::channel();
            let threads = (0..n)
                .map(|_| {
                    let (stop, said) = (stop.clone(), said.clone());
                    std::thread::spawn(move || {
                        // SAFETY: plain query.
                        let _ = said.send(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() });
                        while !stop.load(Acquire) {
                            std::thread::park();
                        }
                    })
                })
                .collect();
            Sleepers { stop, threads, ids: ids.iter().take(n).collect() }
        }
    }

    impl Drop for Sleepers {
        fn drop(&mut self) {
            self.stop.store(true, Release);
            for thread in self.threads.drain(..) {
                thread.thread().unpark();
                let _ = thread.join();
            }
        }
    }

    /// A process's record with `threads`, saying it has `count` of them.
    fn process(pid: u64, key: u64, count: u32, threads: &[Thread], last: bool) -> Vec<u8> {
        let mut out = vec![0u8; PROCESS + threads.len() * THREAD];
        if !last {
            let next = out.len() as u32;
            out[..4].copy_from_slice(&next.to_le_bytes());
        }
        out[4..8].copy_from_slice(&count.to_le_bytes());
        out[0x50..0x58].copy_from_slice(&pid.to_le_bytes());
        out[0x68..0x70].copy_from_slice(&key.to_le_bytes());
        for (k, t) in threads.iter().enumerate() {
            let at = PROCESS + k * THREAD;
            // The system's part and the thread's own.
            out[at..at + 8].copy_from_slice(&(t.cpu / 3).to_le_bytes());
            out[at + 8..at + 16].copy_from_slice(&(t.cpu - t.cpu / 3).to_le_bytes());
            out[at + 16..at + 24].copy_from_slice(&t.birth.to_le_bytes());
            out[at + 0x28..at + 0x30].copy_from_slice(&pid.to_le_bytes());
            out[at + 0x30..at + 0x38].copy_from_slice(&u64::from(t.id).to_le_bytes());
        }
        out
    }

    #[test]
    fn the_threads_are_the_process_s_own_and_stay_within_its_record() {
        let thread = |id, birth, cpu| Thread { id, birth, cpu };
        let (a, b, c) = (thread(17, 900, 18), thread(21, 901, 7), thread(99, 902, 5));
        // Another process whose key is the process's id, the process, and one behind it.
        let mut list = process(1, 42, 1, &[c], false);
        list.extend(process(42, 7, 2, &[a, b], false));
        list.extend(process(43, 8, 1, &[c], true));
        assert_eq!(of_process(&list, 42).collect::<Vec<_>>(), [a, b]);
        assert_eq!(of_process(&list, 43).collect::<Vec<_>>(), [c]);
        assert_eq!(of_process(&list, 44).count(), 0);
        // It says it has more threads than its record holds: only those are read.
        let mut list = process(42, 7, 1_000, &[a], false);
        list.extend(process(43, 8, 1, &[c], true));
        assert_eq!(of_process(&list, 42).collect::<Vec<_>>(), [a]);
        // Cut off anywhere, or with a distance to the next record that leads
        // nowhere: an end, not a read outside.
        for end in 0..list.len() {
            assert!(of_process(&list[..end], 43).count() <= 1);
        }
        for next in [1u32, 0xFF, 0x101, 1 << 20, u32::MAX] {
            let mut broken = list.clone();
            broken[..4].copy_from_slice(&next.to_le_bytes());
            assert!(of_process(&broken, 43).count() <= 1, "{next:#x}");
        }
        assert_eq!(of_process(&[], 42).count(), 0);
    }

    #[test]
    fn the_system_s_list_says_the_same_as_the_threads_themselves() {
        let pid = std::process::id();
        let sleepers = Sleepers::new(24);
        let mut list = List::default();
        let before: HashMap<u32, Thread> = walked(pid).into_iter().map(|t| (t.id, t)).collect();
        let read: HashMap<u32, Thread> =
            of_process(list.read().expect("the system says"), pid).map(|t| (t.id, t)).collect();
        let after: HashMap<u32, Thread> = walked(pid).into_iter().map(|t| (t.id, t)).collect();
        // (The other tests' threads come and go: these stay.)
        for id in &sleepers.ids {
            let (then, now, later) = (before[id], read[id], after[id]);
            assert_eq!(now.birth, then.birth, "thread {id}");
            assert!((then.cpu..=later.cpu).contains(&now.cpu), "thread {id}: {then:?} {now:?} {later:?}");
        }
        // The buffer stays: the next reading takes no new memory.
        let at = list.buffer.as_ptr();
        assert!(of_process(list.read().expect("the system says"), pid).count() >= sleepers.ids.len());
        assert_eq!(at, list.buffer.as_ptr());
    }

    #[test]
    fn a_buffer_too_small_for_the_list_grows() {
        let mut list = List { buffer: vec![0; 64] };
        let pid = std::process::id();
        assert!(of_process(list.read().expect("the system says"), pid).count() >= 1);
        assert!(list.buffer.len() * 8 >= 64 << 10);
    }

    /// What a reading costs, the old way and this one, in a process of 200
    /// threads, and what it costs the process's other threads meanwhile: one
    /// that makes and touches memory all the time, as a frame does, with the
    /// time of each of its rounds. `cargo test -p larp-gpu --lib --
    /// --ignored --nocapture --test-threads=1 what_reading_the_threads_costs`.
    #[test]
    #[ignore = "a measurement"]
    fn what_reading_the_threads_costs() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        let faults = || crate::frametimes::process_memory().0 as u32;
        let pid = std::process::id();
        let _sleepers = Sleepers::new(200);
        let mut list = List::default();
        let mut new = || of_process(list.read().expect("the system says"), pid).count();
        let mut old = || walked(pid).len();
        println!("threads of the process: {} by the list, {} by the walk", new(), old());
        let measure = |name: &str, read: &mut dyn FnMut() -> usize| {
            let mut times: Vec<f64> = Vec::new();
            let before = faults();
            for _ in 0..20 {
                let at = Instant::now();
                std::hint::black_box(read());
                times.push(at.elapsed().as_secs_f64() * 1000.0);
            }
            let faults = faults().wrapping_sub(before);
            times.sort_by(f64::total_cmp);
            println!("{name}: {:.2} ms at the median ({:.2} to {:.2}), {} page faults each", times[10], times[0], times[19], faults / 20);
        };
        measure("walk of the snapshot", &mut old);
        measure("one system call", &mut new);
        // The rounds of a thread that does nothing but make, touch and give
        // back 256 KB, as many as fit in half a second, beside each way.
        let beside = |name: &str, read: Option<&mut dyn FnMut() -> usize>| {
            let stop = AtomicBool::new(false);
            std::thread::scope(|s| {
                let worker = s.spawn(|| {
                    let mut rounds: Vec<f64> = Vec::with_capacity(1 << 20);
                    while !stop.load(Relaxed) {
                        let at = Instant::now();
                        // SAFETY: memory of its own, made, written and given back.
                        unsafe {
                            let p = VirtualAlloc(std::ptr::null(), 256 << 10, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).cast::<u8>();
                            assert!(!p.is_null());
                            for page in 0..64 {
                                p.add(page << 12).write_volatile(1);
                            }
                            VirtualFree(p.cast(), 0, MEM_RELEASE);
                        }
                        rounds.push(at.elapsed().as_secs_f64() * 1e6);
                    }
                    rounds
                });
                let began = Instant::now();
                let mut readings = 0u32;
                let mut busy = Duration::ZERO;
                match read {
                    Some(read) => {
                        while began.elapsed() < Duration::from_millis(500) {
                            let at = Instant::now();
                            std::hint::black_box(read());
                            busy += at.elapsed();
                            readings += 1;
                        }
                    }
                    None => std::thread::sleep(Duration::from_millis(500)),
                }
                stop.store(true, Relaxed);
                let mut rounds = worker.join().expect("it ran");
                let mean = rounds.iter().sum::<f64>() / rounds.len() as f64;
                rounds.sort_by(f64::total_cmp);
                let at = |q: f64| rounds[((rounds.len() - 1) as f64 * q) as usize];
                println!(
                    "a thread that makes memory, beside {name}: {} rounds, {mean:.0} us each at the mean, {:.0} at the median, {:.0} at the 99th percentile, {:.0} at most ({readings} readings in {:.0} ms)",
                    rounds.len(), at(0.5), at(0.99), at(1.0), busy.as_secs_f64() * 1000.0
                );
            });
        };
        for _ in 0..2 {
            beside("nothing", None);
            beside("the walk of the snapshot", Some(&mut old));
            beside("the one system call", Some(&mut new));
        }
    }
}
