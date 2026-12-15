
use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::host::Host;
use crate::hostmem::{Place, Pool};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION,
};

use super::limit::Verdict;
use super::notice::{self, HeldUp, Memory};
use super::{CPU_PREP, DRAW_CALLS, GPU_BUSY, GPU_MS, Relaxed, Timings};

#[derive(Clone, Default)]
pub(super) struct Cpu {
    pub(super) usage: Option<f64>,
    pub(super) threads: Option<(usize, usize)>,
    pub(super) hottest: Option<(u32, String, f64)>,
}

#[derive(Clone, Copy)]
pub(super) struct Vram {
    pub(super) used: u64,
    pub(super) budget: u64,
    pub(super) available: u64,
    pub(super) shared: u64,
    pub(super) atlas: u64,
    pub(super) heap: u64,
    pub(super) objects: u64,
    pub(super) streaming: u64,
    pub(super) geometry: u64,
    pub(super) copies: u64,
    pub(super) bind: u64,
    pub(super) ray_tracing: u64,
    pub(super) free: u64,
    pub(super) other: u64,
    pub(super) unnamed: u64,
}

pub(super) struct Pipeline {
    pub(super) resident: u64,
    pub(super) cached: Option<usize>,
    pub(super) pending: u64,
    pub(super) hit_rate: Option<f64>,
    pub(super) compiling: u32,
    pub(super) translation_ms: f64,
    pub(super) psos_ms: f64,
    pub(super) errors: u64,
    pub(super) blocked: u64,
}

pub(super) struct Snapshot {
    pub(super) timing: Timings,
    /// The title's clock and weather, if the settings ask for them
    /// (`game_clock`).
    pub(super) clock: Option<String>,
    pub(super) reflex: super::words::Reflex,
    /// What limits the frame rate.
    pub(super) limit: Verdict,
    /// The memory left, and the frames a wait for a pipeline held up.
    pub(super) left: Memory,
    pub(super) held_up: HeldUp,
    pub(super) cpu: Cpu,
    pub(super) memory: Option<(u64, u64)>,
    pub(super) vram: Option<Vram>,
    pub(super) gpu_busy: Option<f32>,
    pub(super) gpu_ms: Option<f32>,
    pub(super) cpu_prep: Option<f32>,
    pub(super) draw_calls: u64,
    /// The upscaler's sizes, or why a chosen one does not run; `None` for the title's own.
    pub(super) upscaler: Option<String>,
    pub(super) pipeline: Pipeline,
}

#[derive(Default)]
pub(super) struct System {
    last: Option<(Instant, Option<u64>)>,
    threads: HashMap<u32, (u64, u64)>,
    state: Cpu,
    memory: Option<(u64, u64)>,
    vram: Option<Vram>,
}

impl System {
    pub(super) fn read(&mut self, host: &Host, timing: Timings, limit: Verdict) -> Snapshot {
        let now = Instant::now();
        if self.last.is_none_or(|(before, _)| now.duration_since(before) >= Duration::from_secs(1)) {
            let cpu = process_times();
            let elapsed = self.last.map(|(before, _)| now.duration_since(before).as_secs_f64() * 1e7);
            if let (Some(elapsed), Some((_, Some(old))), Some(current)) = (elapsed, self.last, cpu)
                && current >= old && elapsed > 0.0
            {
                let processors = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
                self.state.usage = Some(((current - old) as f64 / elapsed / processors * 100.0).clamp(0.0, 100.0));
            }
            self.read_threads(elapsed);
            let (_, ram, commit) = crate::frametimes::process_memory();
            self.memory = (ram != 0 || commit != 0).then_some((ram, commit));
            self.vram = Vram::read(host);
            self.last = Some((now, cpu));
        }
        let [graphics, compute, _] = crate::pipeline::kept_and_capped();
        let [_, _, _, pending] = crate::pipeline::host_counts();
        let (loaded, made, psos_ms, blocked, cached) = crate::pipeline::overlay_cache_counts();
        let (compiling, errors, translation_ns) = crate::pipeline::overlay_shader_counts();
        let value = |bits| {
            let value = f32::from_bits(bits);
            value.is_finite().then_some(value)
        };
        Snapshot {
            timing,
            clock: crate::overlay::perf::game_clock(),
            reflex: super::words::Reflex::now(),
            limit,
            left: notice::memory(),
            held_up: notice::held_up(),
            cpu: self.state.clone(),
            memory: self.memory,
            vram: self.vram,
            gpu_busy: value(GPU_BUSY.load(Relaxed)),
            gpu_ms: value(GPU_MS.load(Relaxed)),
            cpu_prep: value(CPU_PREP.load(Relaxed)),
            draw_calls: DRAW_CALLS.load(Relaxed),
            upscaler: crate::dlss::overlay_text(),
            pipeline: Pipeline {
                resident: graphics + compute,
                cached,
                pending,
                hit_rate: (loaded + made != 0).then(|| 100.0 * loaded as f64 / (loaded + made) as f64),
                compiling,
                translation_ms: translation_ns as f64 / 1_000_000.0,
                psos_ms,
                errors,
                blocked,
            },
        }
    }

    fn read_threads(&mut self, elapsed: Option<f64>) {
        let pid = std::process::id();
        // SAFETY: a read-only system snapshot and handles closed in this scope.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            self.state.threads = None;
            self.state.hottest = None;
            return;
        }
        let mut entry = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut next = HashMap::with_capacity(self.threads.len());
        let mut count = 0;
        let mut active = 0;
        let mut compared = 0;
        let mut hottest = (0, 0);
        // SAFETY: entry matches the API's structure size and is writable.
        let mut ok = unsafe { Thread32First(snapshot, &mut entry) };
        while ok != 0 {
            if entry.th32OwnerProcessID == pid {
                count += 1;
                let id = entry.th32ThreadID;
                if let Some((birth, cpu)) = thread_times(id) {
                    next.insert(id, (birth, cpu));
                    if let Some(&(original, previous)) = self.threads.get(&id)
                        && birth == original && cpu >= previous
                    {
                        let delta = cpu - previous;
                        compared += 1;
                        if delta != 0 {
                            active += 1;
                        }
                        if delta > hottest.1 {
                            hottest = (id, delta);
                        }
                    }
                }
            }
            entry.dwSize = size_of::<THREADENTRY32>() as u32;
            // SAFETY: as for the first entry.
            ok = unsafe { Thread32Next(snapshot, &mut entry) };
        }
        // SAFETY: the snapshot was opened above.
        unsafe { CloseHandle(snapshot) };
        self.threads = next;
        self.state.threads = (compared != 0).then_some((active, count));
        self.state.hottest = elapsed.filter(|&n| hottest.0 != 0 && n > 0.0).map(|n| {
            (hottest.0, crate::stall::name_of(hottest.0), (100.0 * hottest.1 as f64 / n).min(100.0))
        });
    }
}

fn file_ticks(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

fn process_times() -> Option<u64> {
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: a process pseudohandle and four writable FILETIME values.
    (unsafe { GetProcessTimes(GetCurrentProcess(), &mut start, &mut end, &mut kernel, &mut user) } != 0)
        .then(|| file_ticks(kernel) + file_ticks(user))
}

fn thread_times(id: u32) -> Option<(u64, u64)> {
    // SAFETY: read-only handle to a thread from the current process's snapshot.
    let handle = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, id) };
    if handle.is_null() {
        return None;
    }
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: opened handle and writable outputs.
    let ok = unsafe { GetThreadTimes(handle, &mut start, &mut end, &mut kernel, &mut user) } != 0;
    unsafe { CloseHandle(handle) };
    ok.then(|| (file_ticks(start), file_ticks(kernel) + file_ticks(user)))
}

impl Vram {
    fn read(host: &Host) -> Option<Self> {
        let [local, shared] = host.video_memory_groups()?;
        let account = crate::hostmem::now();
        let bytes = |p: Pool| account.pools[p as usize][Place::Card as usize];
        let named_pools = [Pool::AliasPool, Pool::FedHeap, Pool::Textures, Pool::Streamed, Pool::Geometry, Pool::RayTracing, Pool::Copies, Pool::Bind];
        let other = crate::hostmem::POOLS.iter().copied().filter(|p| !named_pools.contains(p)).map(bytes).sum();
        // The partition of accounted local memory includes heap slack once,
        // and DXGI's remainder is computed after subtracting that partition.
        Some(Self {
            budget: local[0], used: local[1], available: local[0].saturating_sub(local[1]), shared: shared[1],
            atlas: bytes(Pool::AliasPool), heap: bytes(Pool::FedHeap), objects: bytes(Pool::Textures),
            streaming: bytes(Pool::Streamed), geometry: bytes(Pool::Geometry), free: account.free[Place::Card as usize],
            ray_tracing: bytes(Pool::RayTracing), copies: bytes(Pool::Copies), bind: bytes(Pool::Bind), other,
            unnamed: local[1].saturating_sub(account.total(Place::Card)),
        })
    }
}

