
use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::host::Host;
use crate::hostmem::{Place, Pool};
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

use super::limit::Verdict;
use super::notice::{self, HeldUp, Memory};
use super::threads::{self, Thread};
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
    /// The system's list of threads ([`threads`]) and, of the last reading,
    /// when each of the process's was made and how long it had run.
    list: threads::List,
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

    /// How many of the process's threads ran since the last reading, `elapsed`
    /// before (100 ns), and which ran longest.
    fn read_threads(&mut self, elapsed: Option<f64>) {
        let Some(list) = self.list.read() else {
            self.state.threads = None;
            self.state.hottest = None;
            return;
        };
        let mut next = HashMap::with_capacity(self.threads.len());
        let mut count = 0;
        let mut active = 0;
        let mut compared = 0;
        let mut hottest = (0, 0);
        for Thread { id, birth, cpu } in threads::of_process(list, std::process::id()) {
            count += 1;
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

#[cfg(test)]
mod tests {
    use super::super::threads::tests::{Sleepers, walked};
    use super::*;

    #[test]
    fn a_second_reading_compares_the_threads_with_the_first() {
        let sleepers = Sleepers::new(8);
        let mut system = System::default();
        // The first has nothing to compare with.
        system.read_threads(None);
        assert_eq!((system.state.threads, system.state.hottest.is_none()), (None, true));
        assert!(sleepers.ids.iter().all(|id| system.threads.contains_key(id)));
        // This thread runs, for two of the system's ticks at least however
        // busy the PC is, the others sleep.
        let ran = || {
            let [mut birth, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
            // SAFETY: the thread's pseudohandle and four writable FILETIME values.
            let ok = unsafe {
                use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
                GetThreadTimes(GetCurrentThread(), &mut birth, &mut end, &mut kernel, &mut user)
            };
            assert_ne!(ok, 0);
            file_ticks(kernel) + file_ticks(user)
        };
        let (at, before) = (Instant::now(), ran());
        while ran() < before + 320_000 {
            std::hint::spin_loop();
        }
        system.read_threads(Some(at.elapsed().as_secs_f64() * 1e7));
        let (active, count) = system.state.threads.expect("two readings");
        assert!(active >= 1 && count > sleepers.ids.len(), "{active} of {count}");
        // (Another test's thread may be the busiest.)
        let (id, _, share) = system.state.hottest.clone().expect("a thread ran");
        assert!(id != 0 && !sleepers.ids.contains(&id) && share > 0.0 && share <= 100.0, "{id}: {share}%");
        // A thread of the same id made at another time is another thread:
        // what it ran is not compared.
        for (birth, _) in system.threads.values_mut() {
            *birth += 1;
        }
        system.read_threads(Some(1e7));
        assert_eq!((system.state.threads, system.state.hottest.is_none()), (None, true));
        assert!(walked(std::process::id()).len() >= sleepers.ids.len());
    }
}
