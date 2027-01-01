//! F9 and frame-table sensors. One reader for all consumers, once per second while requested.
//! Read-only System32 NVML queries run off the render and panel threads.
//! `LARP_PANEL_GPU_SENSORS=0` prevents loading the library altogether.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Once, OnceLock};
use std::time::{Duration, Instant};

use tequila_overlay::GpuSensors;

/// NVIDIA's PCI vendor id.
const NVIDIA: u32 = 0x10de;
/// How long after the panel last asked the reader keeps reading.
const ASKED_WITHIN: Duration = Duration::from_secs(3);
/// The time between two readings.
const EVERY: Duration = Duration::from_secs(1);
/// Failed readings in a row after which the reader gives up (the row goes).
const GIVE_UP_AFTER: u32 = 5;

/// Held only to copy one complete sample. Never held during a driver call.
static LATEST: Mutex<Option<(Instant, GpuSensors)>> = Mutex::new(None);
/// When the panel last asked, in milliseconds after [`epoch`] (plus one: 0 is never).
static ASKED: AtomicU64 = AtomicU64::new(0);
static STARTED: Once = Once::new();

fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

fn millis() -> u64 {
    epoch().elapsed().as_millis() as u64 + 1
}

/// Drop stale samples on reopening the panel, or if a driver call gets stuck.
fn fresh(sample: Option<(Instant, GpuSensors)>, now: Instant) -> GpuSensors {
    sample.filter(|(at, _)| now.saturating_duration_since(*at) < EVERY * 2).map(|(_, values)| values).unwrap_or_default()
}

pub(in crate::panels) fn gpu() -> GpuSensors {
    sample().0
}

/// The age is relative to the start of the NVML query. No driver calls on the consumer.
pub(in crate::panels) fn sample() -> (GpuSensors, Option<u32>) {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    let enabled = ENABLED.get_or_init(|| !std::env::var("LARP_PANEL_GPU_SENSORS").is_ok_and(|v| v.trim() == "0"));
    if !*enabled || crate::render::card_memory() == 0 {
        return (GpuSensors::default(), None);
    }
    ASKED.store(millis(), Ordering::Relaxed);
    STARTED.call_once(start);
    let snapshot = LATEST.try_lock().ok().and_then(|sample| *sample);
    let now = Instant::now();
    let values = fresh(snapshot, now);
    let age = snapshot.filter(|_| values != GpuSensors::default()).map(|(at, _)| now.saturating_duration_since(at).as_millis() as u32);
    (values, age)
}

/// A die temperature as NVML gives it, if it can be one: 0 and anything past what a card
/// survives are a failed sensor or a misread, not a temperature to show.
fn plausible(celsius: u32) -> Option<u32> {
    (1..=125).contains(&celsius).then_some(celsius)
}

/// Match the PCI address of the rendering adapter as well as its device id
/// (`device << 16 | vendor`) and subsystem id. Reject ambiguous results.
fn pick(cards: &[(u32, u32, [u32; 3])], (vendor, device, subsystem): (u32, u32, u32), address: [u32; 3]) -> Option<usize> {
    let want = device << 16 | vendor;
    let mut matches = cards.iter().enumerate().filter(|&(_, &(id, sub, pci))| {
        pci == address && id == want && (subsystem == 0 || sub == 0 || sub == subsystem)
    });
    let first = matches.next()?.0;
    matches.next().is_none().then_some(first)
}

/// NVML exposes PCI addresses. Resolve the rendering device's LUID to that same address.
fn address(luid: windows::Win32::Foundation::LUID) -> Option<[u32; 3]> {
    use windows_sys::Wdk::Graphics::Direct3D::{
        D3DKMT_ADAPTERADDRESS, D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO,
        D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo, KMTQAITYPE_ADAPTERADDRESS,
    };
    use windows_sys::Win32::Foundation::LUID;
    let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: LUID { LowPart: luid.LowPart, HighPart: luid.HighPart }, hAdapter: 0 };
    // SAFETY: writable output handle for this LUID.
    if unsafe { D3DKMTOpenAdapterFromLuid(&mut open) } != 0 {
        return None;
    }
    let mut pci = D3DKMT_ADAPTERADDRESS::default();
    let mut query = D3DKMT_QUERYADAPTERINFO {
        hAdapter: open.hAdapter,
        Type: KMTQAITYPE_ADAPTERADDRESS,
        pPrivateDriverData: (&raw mut pci).cast(),
        PrivateDriverDataSize: size_of::<D3DKMT_ADAPTERADDRESS>() as u32,
    };
    // SAFETY: matching output buffer and size. Close the handle even when the query fails.
    let status = unsafe { D3DKMTQueryAdapterInfo(&mut query) };
    // SAFETY: the handle opened above is closed once.
    unsafe { D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter }) };
    (status == 0).then_some([pci.BusNumber, pci.DeviceNumber, pci.FunctionNumber])
}

fn give_up(why: &str) {
    tracing::info!("panel: no GPU sensors ({why})");
}

fn start() {
    if std::thread::Builder::new().name("pc-gpu-sensors".into()).spawn(run).is_err() {
        give_up("no thread");
    }
}

fn run() {
    if super::super::f1::base::rig::on_wine() {
        return give_up("Wine");
    }
    let Some(card) = crate::render::figures::card_desc() else { return give_up("no card") };
    if card.VendorId != NVIDIA {
        return give_up("not an NVIDIA card");
    }
    let Some(pci) = address(card.AdapterLuid) else { return give_up("unknown adapter PCI address") };
    let Some(nvml) = Nvml::load() else { return give_up("NVML unavailable") };
    let Some(device) = nvml.device((card.VendorId, card.DeviceId, card.SubSysId), pci) else { return give_up("no unique PCI match in NVML") };
    tracing::info!("panel: NVML sensors for rendering adapter at PCI {:02x}:{:02x}.{}", pci[0], pci[1], pci[2]);
    let mut failed = 0;
    loop {
        let asked = ASKED.load(Ordering::Relaxed);
        if millis().saturating_sub(asked) <= ASKED_WITHIN.as_millis() as u64 {
            let at = Instant::now();
            let sample = nvml.sample(device);
            *LATEST.lock().unwrap_or_else(|e| e.into_inner()) = Some((at, sample));
            failed = if sample == GpuSensors::default() { failed + 1 } else { 0 };
            if failed >= GIVE_UP_AFTER {
                return give_up("NVML stopped answering");
            }
        }
        std::thread::sleep(EVERY);
    }
}

/// NVML's `nvmlPciInfo_t`.
#[repr(C)]
#[derive(Default)]
struct PciInfo {
    bus_id_legacy: [u8; 16],
    domain: u32,
    bus: u32,
    device: u32,
    pci_device_id: u32,
    pci_subsystem_id: u32,
    bus_id: [u8; 32],
}

impl PciInfo {
    fn address(&self) -> Option<[u32; 3]> {
        let id = self.bus_id.split(|&c| c == 0).next()?;
        let (_, function) = std::str::from_utf8(id).ok()?.rsplit_once('.')?;
        let function = u32::from_str_radix(function, 16).ok()?;
        (function < 8).then_some([self.bus, self.device, function])
    }
}

#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: u32,
    memory: u32,
}

fn watts(milliwatts: u32) -> Option<u32> {
    (1..=10_000_000).contains(&milliwatts).then(|| (milliwatts + 500) / 1000)
}

type Device = *mut c_void;
type Init = unsafe extern "C" fn() -> i32;
type Count = unsafe extern "C" fn(*mut u32) -> i32;
type ByIndex = unsafe extern "C" fn(u32, *mut Device) -> i32;
type Pci = unsafe extern "C" fn(Device, *mut PciInfo) -> i32;
type Counter = unsafe extern "C" fn(Device, u32, *mut u32) -> i32;
type Power = unsafe extern "C" fn(Device, *mut u32) -> i32;
type Rates = unsafe extern "C" fn(Device, *mut Utilization) -> i32;

/// NVML's `NVML_SUCCESS` and `NVML_TEMPERATURE_GPU` (the die's sensor).
const SUCCESS: i32 = 0;
const SENSOR_GPU: u32 = 0;
const CLOCK_GRAPHICS: u32 = 0;

/// The parts of NVML the reader calls, from the driver's library, kept loaded for the process's
/// life (and initialised once; never shut down while the reader may call it).
struct Nvml {
    count: Count,
    by_index: ByIndex,
    pci: Pci,
    temperature: Option<Counter>,
    clock: Option<Counter>,
    power: Option<Power>,
    utilization: Option<Rates>,
}

impl Nvml {
    fn load() -> Option<Nvml> {
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
        // SAFETY: NUL-terminated names; System32 alone searched for the bare name.
        let module = unsafe { LoadLibraryExW(windows::core::w!("nvml.dll").as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            return None;
        }
        // SAFETY: names of NVML's exports, each cast to its declared signature (nvml.h).
        unsafe {
            let get = |name: &std::ffi::CStr| GetProcAddress(module, name.as_ptr().cast());
            let init: Init = std::mem::transmute(get(c"nvmlInit_v2")?);
            let count: Count = std::mem::transmute(get(c"nvmlDeviceGetCount_v2")?);
            let by_index: ByIndex = std::mem::transmute(get(c"nvmlDeviceGetHandleByIndex_v2")?);
            let pci: Pci = std::mem::transmute(get(c"nvmlDeviceGetPciInfo_v3")?);
            let temperature: Option<Counter> = std::mem::transmute(get(c"nvmlDeviceGetTemperature"));
            let clock: Option<Counter> = std::mem::transmute(get(c"nvmlDeviceGetClockInfo"));
            let power: Option<Power> = std::mem::transmute(get(c"nvmlDeviceGetPowerUsage"));
            let utilization: Option<Rates> = std::mem::transmute(get(c"nvmlDeviceGetUtilizationRates"));
            (init() == SUCCESS).then_some(Nvml { count, by_index, pci, temperature, clock, power, utilization })
        }
    }

    /// Our card among NVML's ([`pick`]).
    fn device(&self, card: (u32, u32, u32), address: [u32; 3]) -> Option<Device> {
        let mut n = 0u32;
        // SAFETY: NVML initialised; room for the answer.
        if unsafe { (self.count)(&mut n) } != SUCCESS || n > 64 {
            return None;
        }
        let mut handles = Vec::new();
        let mut cards = Vec::new();
        for i in 0..n {
            let mut handle: Device = std::ptr::null_mut();
            let mut info = PciInfo::default();
            // SAFETY: an index below NVML's count; room for the answers.
            let ok = unsafe { (self.by_index)(i, &mut handle) == SUCCESS && !handle.is_null() && (self.pci)(handle, &mut info) == SUCCESS };
            if !ok {
                return None;
            }
            handles.push(handle);
            cards.push((info.pci_device_id, info.pci_subsystem_id, info.address()?));
        }
        pick(&cards, card, address).map(|i| handles[i])
    }

    fn sample(&self, device: Device) -> GpuSensors {
        let counter = |read: Counter, kind| {
            let mut value = 0;
            // SAFETY: the selected NVML handle, declared counter type and writable output.
            (unsafe { read(device, kind, &mut value) } == SUCCESS).then_some(value)
        };
        let temp_c = self.temperature.and_then(|read| counter(read, SENSOR_GPU)).and_then(plausible);
        let clock_mhz = self.clock.and_then(|read| counter(read, CLOCK_GRAPHICS)).filter(|v| (1..=20_000).contains(v));
        let power_w = self.power.and_then(|read| {
            let mut mw = 0;
            // SAFETY: the selected NVML handle and writable milliwatts.
            (unsafe { read(device, &mut mw) } == SUCCESS).then_some(mw).and_then(watts)
        });
        let utilization_pct = self.utilization.and_then(|read| {
            let mut rates = Utilization::default();
            // SAFETY: the selected NVML handle and writable nvmlUtilization_t.
            (unsafe { read(device, &mut rates) } == SUCCESS && rates.gpu <= 100).then_some(rates.gpu)
        });
        GpuSensors { temp_c, clock_mhz, power_w, utilization_pct }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_old_samples_do_not_linger_on_reopening() {
        let at = Instant::now();
        let sample = GpuSensors { temp_c: Some(64), utilization_pct: Some(0), ..Default::default() };
        assert_eq!(fresh(None, at), GpuSensors::default());
        assert_eq!(fresh(Some((at, sample)), at + EVERY), sample);
        assert_eq!(fresh(Some((at, sample)), at + EVERY * 2), GpuSensors::default());
    }

    #[test]
    fn watts_from_milliwatts_round_and_ignore_sentinel_values() {
        assert_eq!(watts(149_499), Some(149));
        assert_eq!(watts(149_500), Some(150));
        assert_eq!(watts(0), None);
        assert_eq!(watts(u32::MAX), None);
    }

    #[test]
    fn pci_function_is_required_to_identify_the_card() {
        let mut pci = PciInfo { bus: 10, device: 2, ..Default::default() };
        assert_eq!(pci.address(), None);
        let id = b"00000000:0A:02.1";
        pci.bus_id[..id.len()].copy_from_slice(id);
        assert_eq!(pci.address(), Some([10, 2, 1]));
    }

    #[test]
    fn only_readings_a_card_can_have_are_shown() {
        assert_eq!(plausible(0), None);
        assert_eq!(plausible(1), Some(1));
        assert_eq!(plausible(72), Some(72));
        assert_eq!(plausible(125), Some(125));
        assert_eq!(plausible(126), None);
        assert_eq!(plausible(u32::MAX), None);
    }

    #[test]
    fn our_card_is_the_one_nvml_card_with_its_ids() {
        let address = [8, 0, 0];
        let dxgi = (NVIDIA, 0x2c05, 0x1234_10de);
        let rtx = (dxgi.1 << 16 | NVIDIA, dxgi.2, address);
        let same_model = (rtx.0, rtx.1, [3, 0, 0]);
        assert_eq!(pick(&[same_model, rtx], dxgi, address), Some(1));
        assert_eq!(pick(&[same_model], dxgi, address), None);
        assert_eq!(pick(&[rtx], dxgi, [8, 0, 1]), None);
        assert_eq!(pick(&[rtx], (NVIDIA, 0x2c05, 0), address), Some(0));
        assert_eq!(pick(&[(rtx.0, 0, address)], dxgi, address), Some(0));
        assert_eq!(pick(&[rtx], (NVIDIA, 0x2c05, 0x9999_10de), address), None);
        assert_eq!(pick(&[rtx], (NVIDIA, 0x2684, 0x1234_10de), address), None);
        assert_eq!(pick(&[rtx, rtx], dxgi, address), None);
        assert_eq!(pick(&[], dxgi, address), None);
    }

    #[test]
    fn the_pci_info_has_nvml_s_layout() {
        assert_eq!(size_of::<PciInfo>(), 68);
        assert_eq!(std::mem::offset_of!(PciInfo, pci_device_id), 28);
        assert_eq!(std::mem::offset_of!(PciInfo, bus_id), 36);
        assert_eq!(size_of::<Utilization>(), 8);
    }
}
