//! What the machine says of itself: the card through NVIDIA's management
//! library (`nvml.dll` of the installed driver, its public interface) or,
//! for another maker's card and for what NVML does not have, through the
//! kernel's own statistics (`D3DKMT*`, what the Task Manager shows); the
//! process's threads and memory. Read on the monitor's thread alone, each
//! as often as it changes, never while the panel is hidden.

use std::ffi::{c_char, c_void};
use std::time::{Duration, Instant};

use windows_sys::Wdk::Graphics::Direct3D as kmt;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LUID};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetThreadId, THREAD_QUERY_LIMITED_INFORMATION};

/// A figure when it could be read.
type Maybe = Option<f32>;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Card {
    /// Of the time, in percent: the card ran work of any program.
    pub load: Maybe,
    pub memory_load: Maybe,
    pub watts: Maybe,
    pub limit_watts: Maybe,
    pub core_mhz: Maybe,
    pub memory_mhz: Maybe,
    pub celsius: Maybe,
    pub memory_celsius: Maybe,
    pub fan: Maybe,
    pub millivolts: Maybe,
    /// Why the clocks are held down now, if they are, and whether it is heat.
    pub held: Option<(&'static str, bool)>,
    /// The whole card's memory: used by all programs, and there is.
    pub memory: Option<(u64, u64)>,
    /// Where the figures come from.
    pub source: &'static str,
}

/// The time the card's engines ran this process's work, since the last reading.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Engines {
    /// Milliseconds of the 3D engine, the compute engines and the copy engines.
    pub graphics: f32,
    pub compute: f32,
    pub copy: f32,
    /// Milliseconds of the 3D engine for other programs: the desktop, a
    /// recorder, a browser. The title stands for them.
    pub others: f32,
    pub over_ms: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Threads {
    pub all: usize,
    pub active: usize,
    /// The busiest one's name, and the CPU time it took of the time passed.
    pub busiest: Option<(String, f32)>,
    /// The [`TOP`] busiest, the busiest first.
    pub top: Vec<(String, f32)>,
    /// The CPU time of all, of the time passed (1: one processor's).
    pub sum: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Memory {
    pub resident: u64,
    pub commit: u64,
    pub installed: u64,
    pub used: u64,
    pub commit_limit: u64,
    pub commit_all: u64,
}

// NVML's public functions and constants (nvml.h).
type Device = *mut c_void;
type Get1 = unsafe extern "C" fn(Device, *mut u32) -> i32;
type Get2 = unsafe extern "C" fn(Device, u32, *mut u32) -> i32;
type Reasons = unsafe extern "C" fn(Device, *mut u64) -> i32;

#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
#[derive(Default)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

/// `nvmlFieldValue_t`.
#[repr(C)]
#[derive(Default)]
struct Field {
    id: u32,
    scope: u32,
    timestamp: i64,
    latency: i64,
    kind: u32,
    status: i32,
    value: u64,
}

const FIELD_MEMORY_TEMP: u32 = 82;
const CLOCK_GRAPHICS: u32 = 0;
const CLOCK_MEMORY: u32 = 2;

struct Nvml {
    device: Device,
    utilization: Option<unsafe extern "C" fn(Device, *mut Utilization) -> i32>,
    memory: Option<unsafe extern "C" fn(Device, *mut NvmlMemory) -> i32>,
    fields: Option<unsafe extern "C" fn(Device, i32, *mut Field) -> i32>,
    clock: Option<Get2>,
    temperature: Option<Get2>,
    power: Option<Get1>,
    limit: Option<Get1>,
    fan: Option<Get1>,
    reasons: Option<Reasons>,
}

/// The driver's library, never one beside the game.
fn nvml_module() -> Option<windows::Win32::Foundation::HMODULE> {
    use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    // SAFETY: a terminated name, looked for in the system's folder alone.
    unsafe { LoadLibraryExW(windows::core::w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.ok()
}

impl Nvml {
    /// NVML's device at the PCI address of the card the title is drawn on.
    fn load(address: [u32; 3]) -> Option<Nvml> {
        use windows::Win32::System::LibraryLoader::GetProcAddress;
        let module = nvml_module()?;
        let find = |name: &'static [u8]| {
            debug_assert_eq!(name.last(), Some(&0));
            // SAFETY: a loaded module and a terminated name.
            unsafe { GetProcAddress(module, windows::core::PCSTR(name.as_ptr())) }
        };
        // SAFETY (for each): the function's type as nvml.h declares it.
        macro_rules! get {
            ($name:literal as $t:ty) => {
                find(concat!($name, "\0").as_bytes()).map(|f| unsafe { std::mem::transmute::<_, $t>(f) })
            };
        }
        let init = get!("nvmlInit_v2" as unsafe extern "C" fn() -> i32)?;
        let by_bus = get!("nvmlDeviceGetHandleByPciBusId_v2" as unsafe extern "C" fn(*const c_char, *mut Device) -> i32)?;
        // SAFETY: the calls as declared; the id is terminated.
        let device = unsafe {
            if init() != 0 {
                return None;
            }
            let [bus, slot, function] = address;
            let id = format!("00000000:{bus:02X}:{slot:02X}.{function}\0");
            let mut device = std::ptr::null_mut();
            (by_bus(id.as_ptr().cast(), &mut device) == 0 && !device.is_null()).then_some(device)?
        };
        Some(Nvml {
            device,
            utilization: get!("nvmlDeviceGetUtilizationRates" as unsafe extern "C" fn(Device, *mut Utilization) -> i32),
            memory: get!("nvmlDeviceGetMemoryInfo" as unsafe extern "C" fn(Device, *mut NvmlMemory) -> i32),
            fields: get!("nvmlDeviceGetFieldValues" as unsafe extern "C" fn(Device, i32, *mut Field) -> i32),
            clock: get!("nvmlDeviceGetClockInfo" as Get2),
            temperature: get!("nvmlDeviceGetTemperature" as Get2),
            power: get!("nvmlDeviceGetPowerUsage" as Get1),
            limit: get!("nvmlDeviceGetEnforcedPowerLimit" as Get1),
            fan: get!("nvmlDeviceGetFanSpeed" as Get1),
            reasons: get!("nvmlDeviceGetCurrentClocksThrottleReasons" as Reasons),
        })
    }

    fn one(&self, f: Option<Get1>) -> Maybe {
        let mut v = 0;
        // SAFETY: the device's handle and room for the value.
        f.filter(|f| unsafe { f(self.device, &mut v) } == 0).map(|_| v as f32)
    }

    fn two(&self, f: Option<Get2>, what: u32) -> Maybe {
        let mut v = 0;
        // SAFETY: as above.
        f.filter(|f| unsafe { f(self.device, what, &mut v) } == 0).map(|_| v as f32)
    }

    /// The load, twice a second at most.
    fn load_now(&self, card: &mut Card) {
        let mut u = Utilization::default();
        // SAFETY: as above.
        let there = self.utilization.is_some_and(|f| unsafe { f(self.device, &mut u) } == 0);
        (card.load, card.memory_load) = if there { (Some(u.gpu as f32), Some(u.memory as f32)) } else { (None, None) };
    }

    fn power_and_clocks(&self, card: &mut Card) {
        card.watts = self.one(self.power).map(|mw| mw / 1000.0);
        card.core_mhz = self.two(self.clock, CLOCK_GRAPHICS);
        card.memory_mhz = self.two(self.clock, CLOCK_MEMORY);
        let mut bits = 0u64;
        // SAFETY: as above.
        let known = self.reasons.is_some_and(|f| unsafe { f(self.device, &mut bits) } == 0);
        card.held = known.then(|| held_by(bits)).flatten();
        let mut m = NvmlMemory::default();
        // SAFETY: as above.
        card.memory = self.memory.is_some_and(|f| unsafe { f(self.device, &mut m) } == 0).then_some((m.used, m.total));
    }

    fn slow(&self, card: &mut Card) {
        card.celsius = self.two(self.temperature, 0);
        card.fan = self.one(self.fan);
        card.limit_watts = self.one(self.limit).map(|mw| mw / 1000.0);
        let mut field = Field { id: FIELD_MEMORY_TEMP, ..Field::default() };
        // SAFETY: one field of the structure's own size.
        let there = self.fields.is_some_and(|f| unsafe { f(self.device, 1, &mut field) } == 0) && field.status == 0;
        // (Cards that have no such sensor answer 0.)
        card.memory_celsius = (there && (1..150).contains(&(field.value as u32))).then_some(field.value as u32 as f32);
    }
}

/// `nvmlClocksEventReason*`: what holds the clocks down, the gravest first.
fn held_by(bits: u64) -> Option<(&'static str, bool)> {
    [
        (0x40, "Hardware thermal limit", true),
        (0x20, "Temperature limit", true),
        (0x80, "External power brake", false),
        (0x08, "Hardware slowdown", true),
        (0x04, "Power limit", false),
        (0x10, "Synchronized boost", false),
        (0x02, "Application clocks", false),
        (0x100, "Display clocks", false),
    ]
    .into_iter()
    .find(|(bit, _, _)| bits & bit != 0)
    .map(|(_, name, heat)| (name, heat))
}

/// The kernel's handle to the card and what its engines are.
struct Kernel {
    luid: LUID,
    adapter: u32,
    /// By node: what kind of engine it is.
    nodes: Vec<Engine>,
    ran: Vec<i64>,
    /// The same for every program together.
    ran_all: Vec<i64>,
    at: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Engine {
    Graphics,
    Compute,
    Copy,
    Other,
}

impl Kernel {
    fn open(luid: LUID) -> Option<Kernel> {
        let mut open = kmt::D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: luid, hAdapter: 0 };
        // SAFETY: a structure of the call's own.
        if unsafe { kmt::D3DKMTOpenAdapterFromLuid(&mut open) } < 0 {
            return None;
        }
        let mut k = Kernel { luid, adapter: open.hAdapter, nodes: Vec::new(), ran: Vec::new(), ran_all: Vec::new(), at: None };
        // SAFETY: zeroed is a valid state for these plain structures; the
        // query says which member is read.
        let count = unsafe {
            let mut q: kmt::D3DKMT_QUERYSTATISTICS = std::mem::zeroed();
            (q.Type, q.AdapterLuid) = (kmt::D3DKMT_QUERYSTATISTICS_ADAPTER, luid);
            if kmt::D3DKMTQueryStatistics(&q) < 0 { 0 } else { q.QueryResult.AdapterInformation.NodeCount }
        };
        for node in 0..count.min(32) {
            // SAFETY: as above.
            let mut data: kmt::D3DKMT_NODEMETADATA = unsafe { std::mem::zeroed() };
            data.NodeOrdinalAndAdapterIndex = node;
            let kind = k.query(kmt::KMTQAITYPE_NODEMETADATA, &mut data).then_some(data.NodeData.EngineType);
            k.nodes.push(match kind {
                Some(kmt::DXGK_ENGINE_TYPE_3D) => Engine::Graphics,
                Some(kmt::DXGK_ENGINE_TYPE_COPY) => Engine::Copy,
                Some(kmt::DXGK_ENGINE_TYPE_OTHER) => {
                    // NVIDIA names its compute engines so.
                    let name = String::from_utf16_lossy(&{ data.NodeData.FriendlyName });
                    if name.to_ascii_lowercase().contains("compute") { Engine::Compute } else { Engine::Other }
                }
                _ => Engine::Other,
            });
        }
        k.ran = vec![0; k.nodes.len()];
        k.ran_all = vec![0; k.nodes.len()];
        Some(k)
    }

    fn query<T>(&self, what: i32, data: &mut T) -> bool {
        let mut q = kmt::D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.adapter,
            Type: what,
            pPrivateDriverData: std::ptr::from_mut(data).cast(),
            PrivateDriverDataSize: size_of::<T>() as u32,
        };
        // SAFETY: the structure the query's type fills, with its size.
        unsafe { kmt::D3DKMTQueryAdapterInfo(&mut q) >= 0 }
    }

    /// Bus, device and function.
    fn address(&self) -> Option<[u32; 3]> {
        let mut a = kmt::D3DKMT_ADAPTERADDRESS { BusNumber: 0, DeviceNumber: 0, FunctionNumber: 0 };
        self.query(kmt::KMTQAITYPE_ADAPTERADDRESS, &mut a).then_some([a.BusNumber, a.DeviceNumber, a.FunctionNumber])
    }

    fn running_time(&self, node: u32) -> Option<i64> {
        // SAFETY: the pseudo handle is this process.
        self.running_time_of(unsafe { GetCurrentProcess() }, node)
    }

    fn running_time_of(&self, process: HANDLE, node: u32) -> Option<i64> {
        // SAFETY: as in `open`; the caller's handle is live.
        unsafe {
            let mut q: kmt::D3DKMT_QUERYSTATISTICS = std::mem::zeroed();
            (q.Type, q.AdapterLuid) = (kmt::D3DKMT_QUERYSTATISTICS_PROCESS_NODE, self.luid);
            q.hProcess = process;
            q.Anonymous.QueryProcessNode.NodeId = node;
            (kmt::D3DKMTQueryStatistics(&q) >= 0).then(|| q.QueryResult.ProcessNodeInformation.RunningTime)
        }
    }

    /// Of every program together.
    fn running_time_of_all(&self, node: u32) -> Option<i64> {
        // SAFETY: as in `open`.
        unsafe {
            let mut q: kmt::D3DKMT_QUERYSTATISTICS = std::mem::zeroed();
            (q.Type, q.AdapterLuid) = (kmt::D3DKMT_QUERYSTATISTICS_NODE, self.luid);
            q.Anonymous.QueryNode.NodeId = node;
            (kmt::D3DKMTQueryStatistics(&q) >= 0).then(|| q.QueryResult.NodeInformation.GlobalInformation.RunningTime)
        }
    }

    /// The programs beside this one that had the 3D engine for a twentieth of
    /// `over` and more, the first in need of it first: their names and shares.
    /// Opens every process once: for a thread nobody waits for, seldom.
    fn who(&self, over: Duration) -> Vec<(String, f32)> {
        use windows_sys::Win32::System::ProcessStatus::EnumProcesses;
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcessId, OpenProcess, PROCESS_QUERY_INFORMATION, QueryFullProcessImageNameW,
        };
        let Some(node) = self.nodes.iter().position(|n| *n == Engine::Graphics) else { return Vec::new() };
        let mut ids = vec![0u32; 2048];
        let mut bytes = 0;
        // SAFETY: room of the size given.
        if unsafe { EnumProcesses(ids.as_mut_ptr(), (ids.len() * 4) as u32, &mut bytes) } == 0 {
            return Vec::new();
        }
        ids.truncate(bytes as usize / 4);
        struct Open(HANDLE, i64);
        impl Drop for Open {
            fn drop(&mut self) {
                // SAFETY: the handle this owns.
                unsafe { CloseHandle(self.0) };
            }
        }
        // SAFETY: plain queries.
        let me = unsafe { GetCurrentProcessId() };
        let open: Vec<Open> = ids
            .into_iter()
            .filter(|&id| id != 0 && id != me)
            .filter_map(|id| {
                // SAFETY: closed by its owner. (The system's own refuse: they are not named.)
                let handle = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, 0, id) };
                if handle.is_null() {
                    return None;
                }
                let mut one = Open(handle, 0);
                one.1 = self.running_time_of(one.0, node as u32)?;
                (one.1 > 0).then_some(one)
            })
            .collect();
        let began = Instant::now();
        std::thread::sleep(over);
        let mut out: Vec<(String, f32)> = open
            .iter()
            .filter_map(|p| {
                let ran = self.running_time_of(p.0, node as u32)? - p.1;
                let share = ran as f32 / 1e7 / began.elapsed().as_secs_f32();
                if share < 0.05 {
                    return None;
                }
                let mut name = [0u16; 512];
                let mut len = name.len() as u32;
                // SAFETY: room of the length given.
                let told = unsafe { QueryFullProcessImageNameW(p.0, 0, name.as_mut_ptr(), &mut len) } != 0;
                let path = String::from_utf16_lossy(&name[..if told { len as usize } else { 0 }]);
                Some((path.rsplit('\\').next().filter(|n| !n.is_empty()).unwrap_or("?").to_owned(), share))
            })
            .collect();
        out.sort_by(|a, b| b.1.total_cmp(&a.1));
        out
    }

    /// The engines' time since the last call.
    fn engines(&mut self) -> Option<Engines> {
        let now = Instant::now();
        let mut out = Engines::default();
        let mut any = false;
        for node in 0..self.nodes.len() {
            if self.nodes[node] == Engine::Other {
                continue;
            }
            let Some(ran) = self.running_time(node as u32) else { continue };
            any = true;
            let ms = (ran - self.ran[node]).max(0) as f32 / 10_000.0;
            self.ran[node] = ran;
            match self.nodes[node] {
                Engine::Graphics => {
                    out.graphics += ms;
                    if let Some(all) = self.running_time_of_all(node as u32) {
                        let theirs = (all - self.ran_all[node]).max(0) as f32 / 10_000.0 - ms;
                        self.ran_all[node] = all;
                        out.others += theirs.max(0.0);
                    }
                }
                Engine::Compute => out.compute += ms,
                _ => out.copy += ms,
            }
        }
        let before = self.at.replace(now)?;
        out.over_ms = (now - before).as_secs_f32() * 1000.0;
        (any && out.over_ms > 1.0).then_some(out)
    }

    /// What Windows knows of any maker's card, where NVML said nothing.
    fn fill(&self, card: &mut Card) {
        // SAFETY: zeroed is a valid state for these plain structures.
        let mut a: kmt::D3DKMT_ADAPTER_PERFDATA = unsafe { std::mem::zeroed() };
        if self.query(kmt::KMTQAITYPE_ADAPTERPERFDATA, &mut a) {
            // Tenths of a degree, hertz.
            card.celsius = card.celsius.or((a.Temperature > 0).then_some(a.Temperature as f32 / 10.0));
            card.memory_mhz = card.memory_mhz.or((a.MemoryFrequency > 0).then_some(a.MemoryFrequency as f32 / 1e6));
        }
        let node = self.nodes.iter().position(|n| *n == Engine::Graphics).unwrap_or(0) as u32;
        // SAFETY: as above.
        let mut n: kmt::D3DKMT_NODE_PERFDATA = unsafe { std::mem::zeroed() };
        n.NodeOrdinal = node;
        if self.query(kmt::KMTQAITYPE_NODEPERFDATA, &mut n) {
            card.core_mhz = card.core_mhz.or((n.Frequency > 0).then_some(n.Frequency as f32 / 1e6));
            card.millivolts = (n.Voltage > 0).then_some(n.Voltage as f32);
        }
    }
}

impl Drop for Kernel {
    fn drop(&mut self) {
        // SAFETY: the handle this owns.
        unsafe { kmt::D3DKMTCloseAdapter(&kmt::D3DKMT_CLOSEADAPTER { hAdapter: self.adapter }) };
    }
}

/// Threads named in a reading.
const TOP: usize = 8;

struct Thread {
    id: u32,
    handle: HANDLE,
    cycles: u64,
}

impl Drop for Thread {
    fn drop(&mut self) {
        // SAFETY: the handle this owns.
        unsafe { CloseHandle(self.handle) };
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn QueryThreadCycleTime(thread: HANDLE, cycles: *mut u64) -> i32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    /// The thread of `process` after `thread` (null: the first), opened.
    fn NtGetNextThread(process: HANDLE, thread: HANDLE, access: u32, attributes: u32, flags: u32, next: *mut HANDLE) -> i32;
}

/// Every thread of this process in turn, opened to read its times; its
/// handle closes behind `each`. (Not a snapshot of the whole system's
/// threads: see [`LIST_EVERY`].)
pub(crate) fn own_threads(mut each: impl FnMut(u32, HANDLE)) {
    // SAFETY: each handle the walk opens is closed once the walk has stepped from it.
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

/// The process's threads: listed every few seconds, their time read more often.
struct Watch {
    threads: Vec<Thread>,
    listed: Option<Instant>,
    at: Option<(Instant, u64)>,
}

/// Processor cycles as threads' times count them.
fn cycles() -> u64 {
    // SAFETY: x86-64 has it.
    unsafe { std::arch::x86_64::_rdtsc() }
}

/// What the thread of a handle open for queries has run so far, in the same.
pub(crate) fn thread_cycles(thread: HANDLE) -> u64 {
    let mut cycles = 0;
    // SAFETY: the caller's live handle.
    unsafe { QueryThreadCycleTime(thread, &mut cycles) };
    cycles
}

/// (The process's own threads alone, one after the other. A snapshot of the
/// whole system's, as before, took 86 to 163 ms beside the title on a Ryzen 7
/// 5700X with 10,000 to 15,000 page faults, and the frames beside it ran long.)
const LIST_EVERY: Duration = Duration::from_secs(30);

impl Watch {
    fn list(&mut self) {
        let mut ids = Vec::with_capacity(self.threads.len() + 16);
        // SAFETY: each handle the walk opens is closed here or kept by a `Thread`.
        unsafe {
            let process = GetCurrentProcess();
            let mut at: HANDLE = std::ptr::null_mut();
            // The handle the walk stands on is not a kept one: that is a second.
            let mut held: Option<Thread> = None;
            loop {
                let mut next: HANDLE = std::ptr::null_mut();
                if NtGetNextThread(process, at, THREAD_QUERY_LIMITED_INFORMATION, 0, 0, &mut next) < 0 || next.is_null() {
                    break;
                }
                let id = GetThreadId(next);
                let mut cycles = 0;
                QueryThreadCycleTime(next, &mut cycles);
                ids.push(id);
                // The one before has been stepped from: new ones are kept.
                self.keep(held.replace(Thread { id, handle: next, cycles }));
                at = next;
            }
            self.keep(held);
        }
        self.threads.retain(|t| ids.contains(&t.id));
        self.listed = Some(Instant::now());
    }

    /// Keeps `thread` if it is not known yet; its handle closes otherwise.
    fn keep(&mut self, thread: Option<Thread>) {
        if let Some(t) = thread
            && self.threads.iter().all(|known| known.id != t.id)
        {
            self.threads.push(t);
        }
    }

    fn read(&mut self) -> Option<Threads> {
        let (now, clock) = (Instant::now(), cycles());
        if self.listed.is_none_or(|at| at.elapsed() > LIST_EVERY) {
            self.list();
        }
        let mut out = Threads { all: self.threads.len(), ..Threads::default() };
        let passed = self.at.map(|(_, c)| clock.saturating_sub(c)).filter(|&c| c > 0);
        let mut all: Vec<(u64, u32)> = Vec::with_capacity(self.threads.len());
        let mut sum = 0u64;
        for t in &mut self.threads {
            let mut c = 0;
            // SAFETY: the thread's handle, held here.
            if unsafe { QueryThreadCycleTime(t.handle, &mut c) } == 0 {
                continue;
            }
            let took = c.saturating_sub(t.cycles);
            t.cycles = c;
            out.active += usize::from(took > 0);
            sum += took;
            if took > 0 {
                all.push((took, t.id));
            }
        }
        self.at = Some((now, clock));
        let passed = passed? as f64;
        out.sum = (sum as f64 / passed) as f32;
        all.sort_unstable_by(|a, b| b.cmp(a));
        let named = |&(took, id): &(u64, u32)| {
            let name = crate::stall::name_of(id);
            let name = if name.is_empty() { format!("#{id}") } else { name };
            (name, (took as f64 / passed).min(1.0) as f32)
        };
        out.top = all.iter().take(TOP).map(named).collect();
        out.busiest = out.top.first().cloned();
        Some(out)
    }
}

pub(super) struct Sensors {
    kernel: Option<Kernel>,
    nvml: Option<Nvml>,
    watch: Watch,
    /// The shared readings: every half second, second.
    half: Option<Instant>,
    whole: Option<Instant>,
    pub card: Card,
    pub engines: Option<Engines>,
    pub threads: Option<Threads>,
    pub memory: Memory,
    /// [`Memory`] and page faults: the process's count, and per second.
    faults: Option<(Instant, u64)>,
    pub faults_a_second: Maybe,
}

impl Sensors {
    /// For the adapter with this LUID: the one the title is drawn on.
    pub(super) fn new(luid: windows::Win32::Foundation::LUID) -> Sensors {
        let kernel = Kernel::open(LUID { LowPart: luid.LowPart, HighPart: luid.HighPart });
        let nvml = kernel.as_ref().and_then(Kernel::address).and_then(Nvml::load);
        let source = match (&nvml, &kernel) {
            (Some(_), _) => "NVML",
            (None, Some(_)) => "Windows",
            _ => "none",
        };
        Sensors {
            kernel,
            nvml,
            watch: Watch { threads: Vec::new(), listed: None, at: None },
            half: None,
            whole: None,
            card: Card { source, ..Card::default() },
            engines: None,
            threads: None,
            memory: Memory::default(),
            faults: None,
            faults_a_second: None,
        }
    }

    /// [`Kernel::who`]; the calling thread sleeps for `over`.
    pub(super) fn who_else(&self, over: Duration) -> Vec<(String, f32)> {
        self.kernel.as_ref().map(|k| k.who(over)).unwrap_or_default()
    }

    /// Reads what is due. `threads`: whether the panel shows them; `all`:
    /// also what only the detailed form shows.
    pub(super) fn read(&mut self, threads: bool, all: bool) {
        let due = |at: &mut Option<Instant>, every: u64| {
            let now = Instant::now();
            let due = at.is_none_or(|t| now - t >= Duration::from_millis(every));
            if due {
                *at = Some(now);
            }
            due
        };
        if due(&mut self.half, 480) {
            if let Some(n) = &self.nvml {
                timed("NVML: load, power, clocks", || {
                    n.load_now(&mut self.card);
                    n.power_and_clocks(&mut self.card);
                });
            }
            if let Some(k) = &mut self.kernel {
                self.engines = timed("the kernel's engine times", || k.engines());
                if self.nvml.is_none() {
                    self.card.load = self.engines.map(|e| (100.0 * e.graphics / e.over_ms).min(100.0));
                }
            }
            if threads {
                self.threads = timed("the threads", || self.watch.read());
            }
            self.memory = memory();
        }
        if due(&mut self.whole, 1980) {
            if self.nvml.is_none() {
                (self.card.celsius, self.card.memory_mhz, self.card.core_mhz) = (None, None, None);
            }
            if let Some(n) = &self.nvml {
                timed("NVML: temperatures, fan, limits", || n.slow(&mut self.card));
            }
            // (The kernel's own look at the adapter waits for the driver, and
            // with it whatever the title asks of the card: only where there is
            // no NVML, or for the voltage of the detailed form.)
            if let Some(k) = self.kernel.as_ref().filter(|_| self.nvml.is_none() || all) {
                timed("the kernel's look at the adapter", || k.fill(&mut self.card));
            }
            let (faults, _, _) = crate::frametimes::process_memory();
            let now = Instant::now();
            self.faults_a_second = self
                .faults
                .map(|(at, was)| (faults as u32).wrapping_sub(was as u32) as f32 / (now - at).as_secs_f32().max(0.001));
            self.faults = Some((now, faults));
        }
    }
}

/// Does a reading; one that took long is said, the first dozens of them: the
/// driver answers under a lock that the title's own calls may wait for.
fn timed<T>(what: &'static str, read: impl FnOnce() -> T) -> T {
    static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let began = Instant::now();
    let got = read();
    let us = began.elapsed().as_micros() as u64;
    if us >= 4_000 && SAID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 40 {
        tracing::info!(us, "F9 monitor: a slow reading: {what}");
    }
    got
}

fn memory() -> Memory {
    let (_, resident, commit) = crate::frametimes::process_memory();
    let mut s = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: a structure of the size it names.
    unsafe { GlobalMemoryStatusEx(&mut s) };
    Memory {
        resident,
        commit,
        installed: s.ullTotalPhys,
        used: s.ullTotalPhys.saturating_sub(s.ullAvailPhys),
        commit_limit: s.ullTotalPageFile,
        commit_all: s.ullTotalPageFile.saturating_sub(s.ullAvailPageFile),
    }
}

/// The processor's name as it gives it itself.
pub(super) fn processor() -> String {
    use std::arch::x86_64::__cpuid;
    let mut bytes = Vec::with_capacity(48);
    if __cpuid(0x8000_0000).eax >= 0x8000_0004 {
        for leaf in 0x8000_0002u32..=0x8000_0004 {
            let r = __cpuid(leaf);
            for v in [r.eax, r.ebx, r.ecx, r.edx] {
                bytes.extend(v.to_le_bytes());
            }
        }
    }
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gravest_reason_is_said() {
        assert_eq!(held_by(0), None);
        // Idle clocks (1) are no limit.
        assert_eq!(held_by(1), None);
        assert_eq!(held_by(0x4 | 0x20), Some(("Temperature limit", true)));
        assert_eq!(held_by(0x4), Some(("Power limit", false)));
    }

    /// On a PC with a card: every figure lies where such a figure can. Says
    /// what was read (`--nocapture`).
    #[test]
    fn this_pcs_figures_are_sound() {
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
        // SAFETY: plain DXGI queries.
        let desc = unsafe {
            let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return };
            let Ok(adapter) = factory.EnumAdapters1(0) else { return };
            adapter.GetDesc1().unwrap()
        };
        let mut s = Sensors::new(desc.AdapterLuid);
        s.read(true, true);
        std::thread::sleep(Duration::from_millis(1000));
        s.read(true, true);
        println!("others on the card: {:?}", s.who_else(Duration::from_millis(1000)));
        println!("{:?}\n{:?}\n{:?}\n{:?}\nfaults {:?}/s\n{}", s.card, s.engines, s.threads, s.memory, s.faults_a_second, processor());
        let c = &s.card;
        for (v, most) in [(c.load, 100.0), (c.memory_load, 100.0), (c.fan, 200.0), (c.celsius, 120.0), (c.watts, 1500.0), (c.core_mhz, 6000.0)] {
            assert!(v.is_none_or(|v| (0.0..=most).contains(&v)), "{v:?}");
        }
        assert!(s.engines.is_none_or(|e| (0.0..=e.over_ms * 1.1).contains(&e.others)), "{:?}", s.engines);
        let t = s.threads.expect("this process's threads");
        assert!(t.all >= 1 && t.busiest.is_none_or(|(_, share)| share <= 1.0));
        assert!(s.memory.resident > 0 && s.memory.used <= s.memory.installed);
        assert!(!processor().is_empty());
    }
}
