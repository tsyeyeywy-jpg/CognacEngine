//! Opt-in, process-local Windows working set samples. A working set addition
//! is not necessarily disk I/O, nor does Windows report every page fault.
//! Drain at each present so recorded additions belong to one frame interval.
//! Do not walk stacks, read game data or resolve symbols on the render path.
use windows_sys::Win32::System::{
    LibraryLoader::GetModuleFileNameW,
    Memory::{MEM_IMAGE, MEM_MAPPED, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, VirtualQuery},
    ProcessStatus::{
        GetWsChangesEx, InitializeProcessForWsWatch, PSAPI_WS_WATCH_INFORMATION_EX as Entry,
    },
    Threading::{GetCurrentProcess, GetCurrentThreadId, GetProcessIoCounters, IO_COUNTERS},
};

fn region(addr: usize) -> MEMORY_BASIC_INFORMATION {
    let mut m = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: query metadata only, no address from the sample is dereferenced.
    unsafe {
        VirtualQuery(addr as _, &mut m, size_of_val(&m));
    }
    m
}

fn site(pc: usize) -> String {
    let m = region(pc);
    let mut path = [0u16; 512];
    if m.Type == MEM_IMAGE && !m.AllocationBase.is_null() {
        // SAFETY: Windows checks the module handle and bounds the output.
        let n = unsafe { GetModuleFileNameW(m.AllocationBase, path.as_mut_ptr(), path.len() as _) };
        if n > 0 {
            let path = String::from_utf16_lossy(&path[..n as usize]);
            let name = path.rsplit('\\').next().unwrap_or("?");
            return format!("{name}+{:#x}", pc.saturating_sub(m.AllocationBase as usize));
        }
    }
    format!("unresolved@{pc:#x}")
}

fn io() -> Option<(u64, u64)> {
    let mut c = IO_COUNTERS::default();
    // SAFETY: current process, sized output.
    (unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut c) } != 0)
        .then_some((c.ReadTransferCount, c.WriteTransferCount))
}

pub(super) struct Watch {
    // Keep plain words, not pointers, across frames. Windows writes four
    // pointer-sized fields per entry, including a terminal record.
    buf: Vec<[usize; 4]>,
    before: Option<(u64, u64)>,
    active: bool,
}
const _: () = assert!(
    size_of::<Entry>() == size_of::<[usize; 4]>() && align_of::<Entry>() == align_of::<usize>()
);

impl Watch {
    pub(super) fn start() -> Option<Self> {
        if std::env::var("LARP_FAULT_SITES").as_deref() != Ok("1") || crate::host::on_wine() {
            return None;
        }
        let buf = vec![[0; 4]; 8192];
        // SAFETY: current process only. Windows keeps the watch until exit.
        if unsafe { InitializeProcessForWsWatch(GetCurrentProcess()) } == 0 {
            tracing::warn!(
                "fault sites unavailable: {}",
                std::io::Error::last_os_error()
            );
            return None;
        }
        tracing::info!(
            "fault sites enabled (LARP_FAULT_SITES): sampled working set additions per present"
        );
        Some(Self {
            buf,
            before: io(),
            active: true,
        })
    }

    pub(super) fn drain(&mut self, frame: u64, report: bool) {
        if !self.active {
            return;
        }
        let mut bytes = (self.buf.len() * size_of::<Entry>()) as u32;
        // SAFETY: compatible layout checked above, byte capacity supplied.
        let ok = unsafe {
            GetWsChangesEx(
                GetCurrentProcess(),
                self.buf.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        let err = if ok == 0 {
            std::io::Error::last_os_error().raw_os_error()
        } else {
            None
        };
        let now = io();
        let activity = crate::memsrc::activity();
        if report {
            tracing::info!("fault activity frame {frame}: bytes [DS title, DS mip buffer, DS cache subset, save writes] {activity:?}");
        }
        let delta = now
            .zip(self.before)
            .map(|((r, w), (a, b))| (r.saturating_sub(a), w.saturating_sub(b)));
        self.before = now;
        if ok == 0 {
            if !matches!(err, Some(232 | 259)) {
                // ERROR_NO_DATA or ERROR_NO_MORE_ITEMS
                self.active = false;
                tracing::warn!("fault sites disabled after query error {err:?}");
            } else if report {
                tracing::info!(
                    "fault sites frame {frame}: no samples, process IO bytes (read,write) {delta:?}"
                );
            }
            return;
        }
        if !report {
            return;
        }
        let n = (bytes as usize / size_of::<Entry>()).min(self.buf.len());
        let rows = &mut self.buf[..n];
        let end = rows.iter().position(|e| e[0] == 0).unwrap_or(n);
        let lost = rows.get(end).map(|e| e[1]);
        let rows = &mut rows[..end];
        rows.sort_unstable_by_key(|e| (e[2], e[0]));
        let mut top = [(0usize, 0usize, 0usize, 0usize); 5];
        for group in rows.chunk_by(|a, b| a[2] == b[2] && a[0] == b[0]) {
            let [pc, va, tid, _] = group[0];
            if group.len() > top[4].0 {
                top[4] = (group.len(), tid, pc, va);
                top.sort_unstable_by_key(|e| std::cmp::Reverse(e.0));
            }
        }
        let mut summary = String::new();
        for (count, tid, pc, va) in top {
            if count == 0 {
                break;
            }
            use std::fmt::Write;
            let m = region(va);
            let kind = match m.Type {
                MEM_PRIVATE => "private",
                MEM_MAPPED => "mapped",
                MEM_IMAGE => "image",
                _ => "gone",
            };
            let name = crate::stall::name_of(tid as u32);
            let _ = write!(
                summary,
                " [{count} at {}, thread {tid} {name:?}, first sample {kind} base={:p} region={} KiB]",
                site(pc),
                m.AllocationBase,
                m.RegionSize >> 10
            );
        }
        // SAFETY: no arguments.
        let present = unsafe { GetCurrentThreadId() };
        tracing::info!(
            "fault sites frame {frame}: samples={end} overflow={lost:?} present={present} process IO bytes (read,write) {delta:?}{summary}"
        );
    }
}
