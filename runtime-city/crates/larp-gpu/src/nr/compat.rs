//! Feature 18 compatibility ABI adapted from Cognac Next, larpcity/larp
//! #3157 by Git-Uzair and morphberry, GPL-3.0-or-later. The pinned model answers
//! only a caller named `nvngx.dll` (0xBAD00002 otherwise, seen on an RTX 3060
//! with driver 610.88): [`super::caller`] gives it that name, to this one
//! DLL and only inside our calls. All calls are made under the NGX lock;
//! [`Session::open`] takes it itself, once the file is read and mapped.
use crate::dlss::{
    CreateFeature, DestroyParams, EvaluateFeature, Map, NGX_VERSION_API, Ngx, Params,
    ReleaseFeature, export, succeeded,
};
use std::ffi::{OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use windows::Win32::Graphics::Direct3D12::ID3D12Device;
use windows::core::Interface;
use windows_sys::Win32::Foundation::FreeLibrary;
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleFileNameW, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

type Init = unsafe extern "C" fn(u64, *const u16, *mut c_void, u32, *mut Params) -> u32;
type Shutdown = unsafe extern "C" fn(*mut c_void) -> u32;

struct Library(usize);
impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: one successful load for this owner.
        unsafe { FreeLibrary(self.0 as _) };
    }
}

struct Parameters(usize, DestroyParams);
impl Drop for Parameters {
    fn drop(&mut self) {
        // SAFETY: private map allocated by this NGX core.
        unsafe { (self.1)(self.0 as *mut Params) };
    }
}

pub(super) struct Session {
    pub create: CreateFeature,
    pub evaluate: EvaluateFeature,
    pub release: ReleaseFeature,
    shutdown: Shutdown,
    device: ID3D12Device,
    params: Option<Parameters>,
    // Dropped in this order: the imports are put back before the DLL goes.
    _imports: super::caller::Imports,
    _library: Library,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _held = crate::dlss::lock();
        // SAFETY: all in-flight features hold this session until release.
        super::caller::scoped(|| unsafe { (self.shutdown)(self.device.as_raw()) });
        drop(self.params.take());
    }
}

impl Session {
    /// With how long the NGX lock was held, which the title's upscaling waits for.
    pub(super) fn open(path: &Path, device: &ID3D12Device, ngx: &Ngx) -> Result<(Self, std::time::Duration), String> {
        let name: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // Recheck immediately before loading. The original read lock is retained for the session.
        let _pin = super::pin_file(path, true)?;
        // SAFETY: absolute pinned path. Dependencies limited to the Windows system directory.
        let module = unsafe {
            LoadLibraryExW(
                name.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if module.is_null() {
            return Err(format!(
                "openNR load failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        let library = Library(module as usize);
        let mut loaded = vec![0u16; 32768];
        // SAFETY: loaded module and writable path buffer.
        let n = unsafe { GetModuleFileNameW(module, loaded.as_mut_ptr(), loaded.len() as u32) }
            as usize;
        if n == 0 || n >= loaded.len() || PathBuf::from(OsString::from_wide(&loaded[..n])) != path {
            return Err("unexpected openNR module location".into());
        }
        // SAFETY: these x64 exports belong to the exact, pinned compatibility build.
        let (init, create, evaluate, release, shutdown) = unsafe {
            (
                std::mem::transmute::<usize, Init>(export(library.0, c"NVSDK_NGX_D3D12_Init_Ext")?),
                std::mem::transmute::<usize, CreateFeature>(export(
                    library.0,
                    c"NVSDK_NGX_D3D12_CreateFeature",
                )?),
                std::mem::transmute::<usize, EvaluateFeature>(export(
                    library.0,
                    c"NVSDK_NGX_D3D12_EvaluateFeature",
                )?),
                std::mem::transmute::<usize, ReleaseFeature>(export(
                    library.0,
                    c"NVSDK_NGX_D3D12_ReleaseFeature",
                )?),
                std::mem::transmute::<usize, Shutdown>(export(
                    library.0,
                    c"NVSDK_NGX_D3D12_Shutdown1",
                )?),
            )
        };
        // SAFETY: the live, hash-pinned module; dropped before the library, on errors too.
        let imports = unsafe { super::caller::Imports::install(module) }?;
        let data: Vec<_> = std::env::temp_dir()
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        let _held = crate::dlss::lock();
        let began = std::time::Instant::now();
        let mut raw = std::ptr::null_mut();
        // SAFETY: valid out pointer, under the DLSS lock.
        if !succeeded(unsafe { (ngx.capability)(&mut raw) }) || raw.is_null() {
            return Err("no NGX parameter map".into());
        }
        let params = Parameters(raw as usize, ngx.destroy);
        let map = Map {
            params: raw,
            layout: ngx.layout,
        };
        if map.get_i32(c"DLSSNR.NeedsUpdatedDriver").unwrap_or(0) != 0
            || map.get_i32(c"DLSSNR.FeatureInitResult").map(|v| v as u32) == Some(0xBAD0_000C)
        {
            return Err("driver update required".into());
        }
        // SAFETY: the live device and private capability map are retained until shutdown.
        let result = super::caller::scoped(|| unsafe {
            init(
                0x2448_0451,
                data.as_ptr(),
                device.as_raw(),
                NGX_VERSION_API,
                raw,
            )
        });
        if !succeeded(result) {
            return Err(format!("openNR init failed ({result:#x})"));
        }
        tracing::info!("neural: openNR compat-fp16-310.9.16 initialized");
        let session = Self {
            create,
            evaluate,
            release,
            shutdown,
            device: device.clone(),
            params: Some(params),
            _imports: imports,
            _library: library,
        };
        Ok((session, began.elapsed()))
    }
}
