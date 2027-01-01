//! Real hardware, BIOS/motherboard, OS (Windows 10 / Win11 < 24H2 Developer Mode),
//! and NVIDIA DRS profile Resizable BAR detection for Congac Launcher.
//! Uses raw Win32/DXGI/D3D12/NVAPI FFI with zero extra crate dependencies.

use crate::runner::{DetectedGpu, RtxGen, classify_gpu_name};
use std::ffi::c_void;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RebarStatus {
    /// GPU hardware does not support Resizable BAR (e.g. RTX 20, GTX 10/16, RX 5000).
    GpuUnsupported,
    /// Windows 10 or Windows 11 < 24H2 without Developer Mode enabled (GPU upload heaps refused).
    NeedsWin10DevMode { win_build: u32 },
    /// GPU supports ReBAR, OS is ready, but motherboard BIOS has Resizable BAR / Above 4G Decoding OFF.
    BiosDisabled { visible_mb: u64 },
    /// ReBAR is active in hardware, BIOS, and OS, but NVIDIA DRS profile is not yet applied.
    EnabledNeedsNvProfile,
    /// ReBAR is active and ready for Congac Native.
    Ready,
    /// Could not query D3D12/DXGI (fallback).
    Unknown,
}

#[derive(Debug, Clone)]
pub struct RebarProbe {
    pub status: RebarStatus,
    pub gpu_name: String,
    pub vendor_id: u32,
    pub vram_mb: u64,
    pub visible_mb: Option<u64>,
    pub win_build: u32,
    pub gpu_upload_supported: bool,
    pub dev_mode_refused: bool,
}

impl RebarProbe {
    pub fn is_nvidia(&self) -> bool {
        self.vendor_id == 0x10DE
    }

    pub fn is_win10_or_old_win11(&self) -> bool {
        self.win_build > 0 && self.win_build < 26080
    }

    pub fn refresh_profile_state(&mut self, nv_profile_applied: bool) {
        if self.is_nvidia() {
            match self.status {
                RebarStatus::EnabledNeedsNvProfile if nv_profile_applied => {
                    self.status = RebarStatus::Ready;
                }
                RebarStatus::Ready if !nv_profile_applied => {
                    self.status = RebarStatus::EnabledNeedsNvProfile;
                }
                _ => {}
            }
        }
    }
}

/// Checks if the GPU model family lacks hardware Resizable BAR support.
pub fn gpu_model_lacks_rebar(name: &str, vendor_id: u32) -> bool {
    let lower = name.to_ascii_lowercase();
    let rtx_gen = classify_gpu_name(name);
    if rtx_gen == RtxGen::Rtx20 {
        return true;
    }
    if vendor_id == 0x10DE || lower.contains("nvidia") || lower.contains("geforce") {
        if lower.contains("gtx")
            || lower.contains("titan rtx")
            || lower.contains("titan v")
            || lower.contains("titan x")
            || lower.contains("quadro rtx")
            || lower.contains("quadro p")
            || lower.contains("quadro m")
        {
            return true;
        }
    }
    if vendor_id == 0x1002 || lower.contains("radeon") {
        if lower.contains("rx 5") && !lower.contains("rx 50") {
            // RX 5500 / 5600 / 5700 (RDNA 1) or RX 570 / 580 / 590 (Polaris)
            if lower.contains("5500")
                || lower.contains("5600")
                || lower.contains("5700")
                || lower.contains("rx 570")
                || lower.contains("rx 580")
                || lower.contains("rx 590")
                || lower.contains("rx 560")
                || lower.contains("rx 550")
            {
                return true;
            }
        }
        if lower.contains("rx 4") || lower.contains("vega") {
            return true;
        }
    }
    false
}

#[cfg(windows)]
pub fn probe_rebar(fallback_gpu: &DetectedGpu, nv_profile_applied: bool) -> RebarProbe {
    let win_build = query_windows_build().unwrap_or(0);
    let mut dev_mode_refused = false;

    // On Windows 10 / Win11 < 24H2 (build < 26080), request experimental GPU upload heaps
    // before creating a D3D12 device. Succeeds only when Windows Developer Mode is enabled.
    if win_build > 0 && win_build < 26080 && !is_wine() {
        if !try_enable_gpu_upload_heaps_experimental() {
            dev_mode_refused = true;
        }
    }

    match probe_d3d12_adapter() {
        Some(hw) => {
            let lacks_hw = gpu_model_lacks_rebar(&hw.gpu_name, hw.vendor_id);
            let rebar_active_os = hw.gpu_upload_supported
                || hw.visible_mb.is_some_and(|mb| mb > 256);

            let status = if lacks_hw && !rebar_active_os {
                RebarStatus::GpuUnsupported
            } else if rebar_active_os {
                if hw.vendor_id == 0x10DE && !nv_profile_applied {
                    RebarStatus::EnabledNeedsNvProfile
                } else {
                    RebarStatus::Ready
                }
            } else if win_build > 0 && win_build < 26080 && dev_mode_refused {
                RebarStatus::NeedsWin10DevMode { win_build }
            } else {
                RebarStatus::BiosDisabled {
                    visible_mb: hw.visible_mb.unwrap_or(256),
                }
            };

            RebarProbe {
                status,
                gpu_name: hw.gpu_name,
                vendor_id: hw.vendor_id,
                vram_mb: hw.vram_mb,
                visible_mb: hw.visible_mb,
                win_build,
                gpu_upload_supported: hw.gpu_upload_supported,
                dev_mode_refused,
            }
        }
        None => {
            let vendor_id = if fallback_gpu.is_nvidia() { 0x10DE } else { 0 };
            let status = if !fallback_gpu.supports_rebar() {
                RebarStatus::GpuUnsupported
            } else if win_build > 0 && win_build < 26080 && dev_mode_refused {
                RebarStatus::NeedsWin10DevMode { win_build }
            } else {
                RebarStatus::Unknown
            };
            RebarProbe {
                status,
                gpu_name: fallback_gpu.name.clone(),
                vendor_id,
                vram_mb: 0,
                visible_mb: None,
                win_build,
                gpu_upload_supported: false,
                dev_mode_refused,
            }
        }
    }
}

#[cfg(not(windows))]
pub fn probe_rebar(fallback_gpu: &DetectedGpu, _nv_profile_applied: bool) -> RebarProbe {
    RebarProbe {
        status: RebarStatus::Unknown,
        gpu_name: fallback_gpu.name.clone(),
        vendor_id: 0,
        vram_mb: 0,
        visible_mb: None,
        win_build: 0,
        gpu_upload_supported: false,
        dev_mode_refused: false,
    }
}

#[cfg(windows)]
struct HwProbeResult {
    gpu_name: String,
    vendor_id: u32,
    vram_mb: u64,
    visible_mb: Option<u64>,
    gpu_upload_supported: bool,
}

#[cfg(windows)]
#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[cfg(windows)]
const IID_IDXGIFACTORY1: Guid = Guid {
    data1: 0x770aae78,
    data2: 0xf26f,
    data3: 0x4dba,
    data4: [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87],
};

#[cfg(windows)]
const IID_ID3D12DEVICE: Guid = Guid {
    data1: 0x189819f1,
    data2: 0x1db6,
    data3: 0x4b57,
    data4: [0xbe, 0x54, 0x18, 0x21, 0x33, 0x9b, 0x85, 0xf7],
};

/// `D3D12GPUUploadHeapsOnUnsupportedOS`: `{45dc51f3-767f-4588-b206-0baa2b16fbae}`
#[cfg(windows)]
const GUID_GPU_UPLOAD_UNSUPPORTED_OS: Guid = Guid {
    data1: 0x45dc51f3,
    data2: 0x767f,
    data3: 0x4588,
    data4: [0xb2, 0x06, 0x0b, 0xaa, 0x2b, 0x16, 0xfb, 0xae],
};

#[cfg(windows)]
#[repr(C)]
struct DxgiAdapterDesc1 {
    description: [u16; 128],
    vendor_id: u32,
    device_id: u32,
    sub_sys_id: u32,
    revision: u32,
    dedicated_video_memory: usize,
    dedicated_system_memory: usize,
    shared_system_memory: usize,
    adapter_luid_low: u32,
    adapter_luid_high: i32,
    flags: u32,
}

#[cfg(windows)]
#[repr(C)]
struct D3d12Options16 {
    dynamic_depth_bias_supported: i32,
    gpu_upload_heap_supported: i32,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryA(lp_lib_file_name: *const u8) -> *mut c_void;
    fn GetModuleHandleA(lp_module_name: *const u8) -> *mut c_void;
    fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *const c_void;
}

#[cfg(windows)]
#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlGetVersion(version: *mut OsVersionInfoW) -> i32;
}

#[cfg(windows)]
#[repr(C)]
struct OsVersionInfoW {
    dw_os_version_info_size: u32,
    dw_major_version: u32,
    dw_minor_version: u32,
    dw_build_number: u32,
    dw_platform_id: u32,
    sz_csd_version: [u16; 128],
}

#[cfg(windows)]
fn query_windows_build() -> Option<u32> {
    let mut info = OsVersionInfoW {
        dw_os_version_info_size: std::mem::size_of::<OsVersionInfoW>() as u32,
        dw_major_version: 0,
        dw_minor_version: 0,
        dw_build_number: 0,
        dw_platform_id: 0,
        sz_csd_version: [0; 128],
    };
    let status = unsafe { RtlGetVersion(&mut info) };
    if status >= 0 && info.dw_build_number > 0 {
        Some(info.dw_build_number)
    } else {
        None
    }
}

#[cfg(windows)]
fn is_wine() -> bool {
    unsafe {
        let ntdll = GetModuleHandleA(b"ntdll.dll\0".as_ptr());
        !ntdll.is_null() && !GetProcAddress(ntdll, b"wine_get_version\0".as_ptr()).is_null()
    }
}

#[cfg(windows)]
fn try_enable_gpu_upload_heaps_experimental() -> bool {
    type EnableExpFn = unsafe extern "system" fn(u32, *const Guid, *mut c_void, *mut u32) -> i32;
    unsafe {
        let d3d12 = LoadLibraryA(b"d3d12.dll\0".as_ptr());
        if d3d12.is_null() {
            return false;
        }
        let proc = GetProcAddress(d3d12, b"D3D12EnableExperimentalFeatures\0".as_ptr());
        if proc.is_null() {
            return false;
        }
        let enable: EnableExpFn = std::mem::transmute(proc);
        enable(1, &GUID_GPU_UPLOAD_UNSUPPORTED_OS, std::ptr::null_mut(), std::ptr::null_mut()) >= 0
    }
}

#[cfg(windows)]
unsafe fn com_release(obj: *mut c_void) {
    if obj.is_null() {
        return;
    }
    type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
    unsafe {
        let vtbl = *(obj as *const *const *const c_void);
        let release: ReleaseFn = std::mem::transmute(*vtbl.add(2));
        release(obj);
    }
}

#[cfg(windows)]
fn is_integrated_adapter(desc: &DxgiAdapterDesc1, name: &str) -> bool {
    let vram = desc.dedicated_video_memory as u64;
    // (As the renderer tells them apart, `card_probe.rs`: both have to come to the same card.)
    let lower = name.to_ascii_lowercase().replace("(tm)", "").replace('™', "");
    match desc.vendor_id {
        0x8086 => {
            lower.contains("uhd")
                || lower.contains("iris")
                || lower.contains("arc graphics")
                || (vram < (6u64 << 30)
                    && (lower.contains("arc") || vram <= (desc.shared_system_memory as u64) / 2))
        }
        0x1002 => {
            lower.contains("radeon graphics")
                || (lower.contains("radeon vega") && lower.ends_with(" graphics"))
                // (Radeon 680M, 780M and the like.)
                || lower.split_once("radeon ").is_some_and(|(_, model)| {
                    matches!(model.as_bytes(), [b'0'..=b'9', b'0'..=b'9', b'0'..=b'9', b'm', ..])
                })
        }
        _ => false,
    }
}

#[cfg(windows)]
fn probe_d3d12_adapter() -> Option<HwProbeResult> {
    type CreateFactory1Fn = unsafe extern "system" fn(*const Guid, *mut *mut c_void) -> i32;
    type EnumAdapters1Fn = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
    type GetDesc1Fn = unsafe extern "system" fn(*mut c_void, *mut DxgiAdapterDesc1) -> i32;
    type CreateDeviceFn = unsafe extern "system" fn(*mut c_void, u32, *const Guid, *mut *mut c_void) -> i32;
    type CheckFeatureFn = unsafe extern "system" fn(*mut c_void, u32, *mut c_void, u32) -> i32;

    unsafe {
        let dxgi = LoadLibraryA(b"dxgi.dll\0".as_ptr());
        let d3d12 = LoadLibraryA(b"d3d12.dll\0".as_ptr());
        if dxgi.is_null() || d3d12.is_null() {
            return None;
        }
        let create_factory_p = GetProcAddress(dxgi, b"CreateDXGIFactory1\0".as_ptr());
        let create_device_p = GetProcAddress(d3d12, b"D3D12CreateDevice\0".as_ptr());
        if create_factory_p.is_null() || create_device_p.is_null() {
            return None;
        }
        let create_factory: CreateFactory1Fn = std::mem::transmute(create_factory_p);
        let create_device: CreateDeviceFn = std::mem::transmute(create_device_p);

        let mut factory: *mut c_void = std::ptr::null_mut();
        if create_factory(&IID_IDXGIFACTORY1, &mut factory) < 0 || factory.is_null() {
            return None;
        }

        let factory_vtbl = *(factory as *const *const *const c_void);
        let enum_adapters1: EnumAdapters1Fn = std::mem::transmute(*factory_vtbl.add(12));

        let mut best: Option<(*mut c_void, String, u32, u64, bool)> = None;
        for idx in 0..16u32 {
            let mut adapter: *mut c_void = std::ptr::null_mut();
            if enum_adapters1(factory, idx, &mut adapter) < 0 || adapter.is_null() {
                break;
            }
            let avtbl = *(adapter as *const *const *const c_void);
            let get_desc1: GetDesc1Fn = std::mem::transmute(*avtbl.add(10));
            let mut desc: DxgiAdapterDesc1 = std::mem::zeroed();
            if get_desc1(adapter, &mut desc) < 0 {
                com_release(adapter);
                continue;
            }
            // Skip WARP / software adapters (DXGI_ADAPTER_FLAG_SOFTWARE = 2)
            if (desc.flags & 2) != 0 {
                com_release(adapter);
                continue;
            }
            let end = desc.description.iter().position(|&c| c == 0).unwrap_or(desc.description.len());
            let name = String::from_utf16_lossy(&desc.description[..end]).trim().to_string();
            let vram = desc.dedicated_video_memory as u64;
            let integrated = is_integrated_adapter(&desc, &name) || vram < (2u64 << 30);

            let take = match &best {
                None => true,
                Some((_, _, _, best_vram, best_int)) => {
                    (*best_int && !integrated) || (*best_int == integrated && vram > *best_vram)
                }
            };
            if take {
                if let Some((old, _, _, _, _)) = best.replace((adapter, name, desc.vendor_id, vram, integrated)) {
                    com_release(old);
                }
            } else {
                com_release(adapter);
            }
        }
        com_release(factory);

        let (adapter, gpu_name, vendor_id, vram_bytes, _) = best?;
        let mut device: *mut c_void = std::ptr::null_mut();
        // D3D_FEATURE_LEVEL_11_0 = 0xB000
        let hr = create_device(adapter, 0xB000, &IID_ID3D12DEVICE, &mut device);
        com_release(adapter);
        if hr < 0 || device.is_null() {
            return Some(HwProbeResult {
                gpu_name,
                vendor_id,
                vram_mb: vram_bytes >> 20,
                visible_mb: None,
                gpu_upload_supported: false,
            });
        }

        let dvtbl = *(device as *const *const *const c_void);
        let check_feature: CheckFeatureFn = std::mem::transmute(*dvtbl.add(13));
        let mut opts16 = D3d12Options16 {
            dynamic_depth_bias_supported: 0,
            gpu_upload_heap_supported: 0,
        };
        // D3D12_FEATURE_D3D12_OPTIONS16 = 39
        let gpu_upload_supported = check_feature(
            device,
            39,
            (&mut opts16 as *mut D3d12Options16).cast(),
            std::mem::size_of::<D3d12Options16>() as u32,
        ) >= 0
            && opts16.gpu_upload_heap_supported != 0;

        let visible_mb = if vendor_id == 0x10DE {
            query_nvapi_cpu_visible_vidmem(device).map(|b| b >> 20)
        } else {
            None
        };

        com_release(device);
        Some(HwProbeResult {
            gpu_name,
            vendor_id,
            vram_mb: vram_bytes >> 20,
            visible_mb,
            gpu_upload_supported,
        })
    }
}

#[cfg(windows)]
fn query_nvapi_cpu_visible_vidmem(device: *mut c_void) -> Option<u64> {
    type InterfaceFn = unsafe extern "C" fn(u32) -> *const c_void;
    type InitFn = unsafe extern "C" fn() -> i32;
    type QueryCvvFn = unsafe extern "C" fn(*mut c_void, *mut u64, *mut u64) -> i32;

    unsafe {
        let dll = LoadLibraryA(b"nvapi64.dll\0".as_ptr());
        if dll.is_null() {
            return None;
        }
        let get_p = GetProcAddress(dll, b"nvapi_QueryInterface\0".as_ptr());
        if get_p.is_null() {
            return None;
        }
        let get: InterfaceFn = std::mem::transmute(get_p);
        let init_p = get(0x0150_e828);
        if init_p.is_null() {
            return None;
        }
        let init: InitFn = std::mem::transmute(init_p);
        if init() != 0 {
            return None;
        }
        let query_p = get(0x2632_2bc3);
        if query_p.is_null() {
            return None;
        }
        let query: QueryCvvFn = std::mem::transmute(query_p);
        let (mut all, mut free) = (0u64, 0u64);
        if query(device, &mut all, &mut free) == 0 {
            Some(all)
        } else {
            None
        }
    }
}
