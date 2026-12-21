//! Optional post-upscale DLSS 5 pass. Adapted from LarpMoreBetter 0.8.0
//! crates/larp-gpu/src/nr.rs (GPL-3.0-or-later). The NGX feature number
//! follows Cognac Next (VODKA #479). This is an experimental community ABI.
//! No guessed IDs, host impersonation, unverified plug-ins or capability overrides.
mod compat;
pub(crate) mod digest;
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use crate::barriers::{
    ACCESS_COPY_DEST, ACCESS_COPY_SOURCE, ACCESS_SHADER_RESOURCE, LAYOUT_COMMON,
    LAYOUT_UNORDERED_ACCESS,
};
use crate::dlss::{Map, Ngx, Params, result_text, succeeded};
use crate::host::HostList;

const FIRST: [u32; 6] = [0; 6];
const DLL_NAME: &str = "nvngx_dlssnr.dll";

const MODEL: &str = "2BC19BC09A7B89DD44F73E2AC0108FCC586E2154BDD0830F242F4F040E28789F";
const COMPAT_MODEL: &str = "CDFA6C1EC784867182164C7836F324F087B5C9F374D0C9FE46F54999FEABF3ED";
struct Pinned {
    _files: Vec<File>,
    compat: Option<std::path::PathBuf>,
}
static PIN: OnceLock<Pinned> = OnceLock::new();
static SESSION: Mutex<Option<Arc<compat::Session>>> = Mutex::new(None);
static GIVEN_UP: OnceLock<String> = OnceLock::new();

fn give_up(why: String) {
    if GIVEN_UP.set(why.clone()).is_ok() {
        use std::io::Write;
        let _ = writeln!(std::io::stdout(), "neural  not there: refused ({why})");
        tracing::warn!("neural  not there: refused ({why})");
    }
}

fn requested(mode: Option<&str>, safe: Option<&str>) -> bool {
    mode == Some("1") && !matches!(safe, Some("1" | "on" | "true"))
}

fn route(description: &str) -> Option<bool> {
    let digits = description
        .trim_end_matches(char::from(0))
        .strip_prefix("NVIDIA GeForce RTX ")?
        .split_ascii_whitespace()
        .next()?;
    if digits.len() != 4 || !digits.as_bytes().iter().all(u8::is_ascii_digit) {
        return None;
    }
    match &digits[..2] {
        "30" | "40" => Some(true),
        "50" => Some(false),
        _ => None,
    }
}

fn pin_file(path: &Path, compat: bool) -> Result<File, &'static str> {
    for item in path.ancestors() {
        let meta = item
            .symlink_metadata()
            .map_err(|_| "nvngx_dlssnr.dll missing")?;
        if meta.file_attributes() & 0x400 != 0 {
            return Err("redirected model path");
        }
    }
    let file = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(path)
        .map_err(|_| "cannot pin model")?;
    let size = file.metadata().map_err(|_| "model size")?.len();
    if (compat && !(1..=1_073_741_824).contains(&size))
        || (!compat && size != 266424944)
        || digest::sha256(&file).as_deref() != Some(if compat { COMPAT_MODEL } else { MODEL })
    {
        return Err("DLSS NR model differs from the selected catalogue entry");
    }
    if !compat {
        crate::slfg::verify_signature(path)
            .map_err(|_| "model failed Authenticode verification")?;
    }
    Ok(file)
}

fn pin(model: Option<&str>, compat: bool) -> Result<Pinned, &'static str> {
    let exe = std::env::current_exe().map_err(|_| "no executable path")?;
    let dir = exe.parent().ok_or("no program directory")?;
    let folder = dir.join("dlss");
    if !matches!(dir.join(DLL_NAME).symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
        || model.map(Path::new) != Some(folder.as_path())
        || !matches!(dir.components().next(), Some(std::path::Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_)))
    {
        return Err("only the private bin/dlss model folder is supported");
    }
    let mut files = Vec::new();
    let signed = folder.join(DLL_NAME);
    if !compat
        || !matches!(signed.symlink_metadata(), Err(e) if e.kind()==std::io::ErrorKind::NotFound)
    {
        files.push(pin_file(&signed, false)?);
    }
    let private = compat.then(|| dir.join("dlss-nr-compat").join(DLL_NAME));
    if let Some(path) = &private {
        files.push(pin_file(path, true)?);
    }
    Ok(Pinned {
        _files: files,
        compat: private,
    })
}

pub(crate) fn prepare(model: Option<&str>, host: &crate::host::Host) {
    if !requested(
        std::env::var("COGNAC_NEURAL_RENDERING").ok().as_deref(),
        std::env::var("COGNAC_SAFE_MODE").ok().as_deref(),
    ) {
        return;
    }
    let Some(compat) = host
        .nr_adapter()
        .filter(|d| d.VendorId == 0x10de)
        .and_then(|d| route(&String::from_utf16_lossy(&d.Description)))
    else {
        return give_up("requires GeForce RTX 30, 40 or 50".into());
    };
    if crate::host::on_wine() || !matches!(host.nvidia_driver_version(), Some(61088..)) {
        return give_up("requires native Windows and driver 610.88 or newer".into());
    }
    match pin(model, compat) {
        Ok(file) => {
            let _ = PIN.set(file);
        }
        Err(reason) => give_up(reason.to_owned()),
    }
}

pub(crate) fn on() -> bool {
    PIN.get().is_some() && GIVEN_UP.get().is_none()
}
static RUNS: AtomicU64 = AtomicU64::new(0);

struct Feature {
    session: Option<Arc<compat::Session>>,
    handle: usize,
    params: usize,
    output: [u32; 2],
}

impl Drop for Feature {
    fn drop(&mut self) {
        let Some(ngx) = crate::dlss::ngx() else {
            return;
        };
        let _held = crate::dlss::lock();
        // SAFETY: handle and params came from NGX and no in-flight list references them.
        unsafe {
            (self.session.as_ref().map_or(ngx.release, |s| s.release))(self.handle as *mut c_void);
            (ngx.destroy)(self.params as *mut Params);
        }
    }
}

static MADE: Mutex<Option<Arc<Feature>>> = Mutex::new(None);
static COPY: Mutex<Option<ID3D12Resource>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Capabilities {
    available: Option<i32>,
    needs_newer_driver: Option<i32>,
    init_result: Option<i32>,
}
fn supported(caps: Capabilities) -> bool {
    caps.available == Some(1)
        && caps.needs_newer_driver.unwrap_or(0) == 0
        && caps
            .init_result
            .is_none_or(|v| v == 0 || succeeded(v as u32))
}
fn query_capabilities(ngx: &Ngx) -> Capabilities {
    let mut caps = std::ptr::null_mut();
    // SAFETY: NGX capability export writes the allocated parameter map pointer.
    if !succeeded(unsafe { (ngx.capability)(&mut caps) }) || caps.is_null() {
        return Capabilities::default();
    }
    let map = Map {
        params: caps,
        layout: ngx.layout,
    };
    let info = Capabilities {
        available: map.get_i32(c"DLSSNR.Available"),
        needs_newer_driver: map.get_i32(c"DLSSNR.NeedsUpdatedDriver"),
        init_result: map.get_i32(c"DLSSNR.FeatureInitResult"),
    };
    // SAFETY: capability map owned by caller.
    unsafe { (ngx.destroy)(caps) };
    info
}

fn make(ngx: &Ngx, list: *mut c_void, output: [u32; 2]) -> Option<Feature> {
    let compat = PIN.get()?.compat.as_deref();
    let caps = query_capabilities(ngx);
    if compat.is_none() && !supported(caps) {
        give_up(format!("DLSSNR not supported by NGX {caps:?}"));
        return None;
    }
    let session = if let Some(path) = compat {
        let mut active = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        if active.is_none() {
            match compat::Session::open(path, &crate::host::host()?.device, ngx) {
                Ok(s) => *active = Some(Arc::new(s)),
                Err(reason) => {
                    give_up(reason);
                    return None;
                }
            }
        }
        active.clone()
    } else {
        None
    };
    let feature = 18;
    let mut params = std::ptr::null_mut();
    // SAFETY: NGX parameter map allocation under NGX lock.
    let result = unsafe { (ngx.allocate)(&mut params) };
    if !succeeded(result) || params.is_null() {
        give_up(format!(
            "NGX parameter map allocation failed ({})",
            result_text(result)
        ));
        return None;
    }
    let map = Map {
        params,
        layout: ngx.layout,
    };
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"Width", output[0]);
    map.set_u32(c"Height", output[1]);
    map.set_u32(c"DLSSNR.Width", output[0]);
    map.set_u32(c"DLSSNR.Height", output[1]);
    map.set_i32(c"DLSSNR.Hint.Render.Preset", 2);
    map.set_i32(c"FreeMemOnReleaseFeature", 1);
    let mut handle = std::ptr::null_mut();
    // SAFETY: open host list, valid parameter map, and out pointer under NGX lock.
    let result = unsafe {
        (session.as_ref().map_or(ngx.create, |s| s.create))(list, feature, params, &mut handle)
    };
    if succeeded(result) && !handle.is_null() {
        return Some(Feature {
            session,
            handle: handle as usize,
            params: params as usize,
            output,
        });
    }
    // SAFETY: allocated by NGX above.
    unsafe { (ngx.destroy)(params) };
    give_up(format!("feature creation failed ({})", result_text(result)));
    None
}
fn copy_for(device: &ID3D12Device, desc: &D3D12_RESOURCE_DESC) -> Option<ID3D12Resource> {
    let mut slot = COPY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(c) = slot.as_ref() {
        // SAFETY: live D3D12 resource.
        let d = unsafe { c.GetDesc() };
        if (d.Width, d.Height, d.Format) == (desc.Width, desc.Height, desc.Format) {
            return Some(c.clone());
        }
    }
    let made_desc = D3D12_RESOURCE_DESC {
        MipLevels: 1,
        Alignment: 0,
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: D3D12_RESOURCE_FLAG_NONE,
        ..*desc
    };
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain committed texture creation in COMMON state.
    let result = unsafe {
        device.CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_NONE,
            &made_desc,
            D3D12_RESOURCE_STATE_COMMON,
            None,
            &mut made,
        )
    };
    let made = match (result, made) {
        (Ok(()), Some(t)) => t,
        (result, _) => {
            give_up(format!(
                "color copy allocation failed ({}x{}: {result:?})",
                desc.Width, desc.Height
            ));
            return None;
        }
    };
    crate::hostmem::committed(crate::hostmem::Pool::Sharpen, &heap, &made);
    crate::residency::set_resource(device, &made, crate::residency::Priority::Critical);
    *slot = Some(made.clone());
    Some(made)
}

pub(crate) struct Frame {
    pub output: *mut c_void,
    pub depth: *mut c_void,
    pub vectors: *mut c_void,
    pub render: [u32; 2],
    pub upscale: [u32; 2],
    pub vectors_scale: [f32; 2],
    pub jitter: [f32; 2],
    pub reset: bool,
    pub depth_inverted: bool,
}

pub(crate) fn record(list: &HostList, state: &mut crate::draw::State, ngx: &Ngx, frame: &Frame) {
    if !on() {
        return;
    }
    if frame.output.is_null()
        || frame.depth.is_null()
        || frame.vectors.is_null()
        || frame.render[0] == 0
        || frame.render[1] == 0
    {
        return;
    }
    let Some(host) = crate::host::host() else {
        return;
    };
    // SAFETY: device health query.
    if unsafe { host.device.GetDeviceRemovedReason() }.is_err() {
        return;
    }
    // SAFETY: host texture of the title's output, alive through this call.
    let Some(output) = (unsafe { ID3D12Resource::from_raw_borrowed(&frame.output) }) else {
        return;
    };
    // SAFETY: live D3D12 resource.
    let desc = unsafe { output.GetDesc() };
    let size = [desc.Width as u32, desc.Height];
    if size[0] == 0
        || size[1] == 0
        || desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || desc.DepthOrArraySize != 1
        || desc.SampleDesc.Count != 1
        || desc.MipLevels != 1
        || !desc
            .Flags
            .contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
        || frame.upscale != size
    {
        return;
    }
    let raw = list.list.as_raw();
    let cached = MADE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .filter(|f| f.output == size)
        .cloned();
    let feature = if let Some(f) = cached {
        f
    } else {
        let made = {
            let _held = crate::dlss::lock();
            make(ngx, raw, size)
        };
        state.after_foreign(list);
        let Some(made) = made else { return };
        let made = Arc::new(made);
        let old = MADE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace(made.clone());
        if let Some(old) = old {
            list.hold(Box::new(old));
        }
        made
    };
    let Some(copy) = copy_for(&host.device, &desc) else {
        return;
    };
    let location = |texture: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: borrowed pointer not released by D3D12_TEXTURE_COPY_LOCATION.
        pResource: unsafe { std::mem::transmute_copy(texture) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            SubresourceIndex: 0,
        },
    };
    let [output_there, output_back] =
        crate::barriers::around(output, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_COPY_SOURCE);
    let [copy_there, copy_back] =
        crate::barriers::around(&copy, FIRST, LAYOUT_COMMON, ACCESS_COPY_DEST);
    let [read_there, read_back] =
        crate::barriers::around(&copy, FIRST, LAYOUT_COMMON, ACCESS_SHADER_RESOURCE);
    crate::cardzones::own(list, "layer: DLSS 5 neural rendering");
    let l = &list.list;
    // SAFETY: open command list; output and copy remain live until list execution finishes.
    unsafe {
        crate::barriers::record_textures(l, &[output_there, copy_there]);
        l.CopyTextureRegion(&location(&copy), 0, 0, 0, &location(output), None);
        crate::barriers::record_textures(l, &[output_back, copy_back]);
        crate::barriers::record_textures(l, &[read_there]);
    }
    let map = Map {
        params: feature.params as *mut Params,
        layout: ngx.layout,
    };
    let result = {
        let _held = crate::dlss::lock();
        map.set_resource(c"DLSSNR.Color", copy.as_raw());
        map.set_resource(c"DLSSNR.Output", frame.output);
        map.set_resource(c"DLSSNR.MVec", frame.vectors);
        map.set_resource(c"DLSSNR.Depth", frame.depth);
        for (name, [x, y, w, h]) in [
            ("Color", [0, 0, size[0], size[1]]),
            ("Output", [0, 0, size[0], size[1]]),
            ("MVec", [0, 0, frame.render[0], frame.render[1]]),
            ("Depth", [0, 0, frame.render[0], frame.render[1]]),
        ] {
            let key = |part: &str| {
                std::ffi::CString::new(format!("DLSSNR.{name}Subrect{part}")).unwrap_or_default()
            };
            map.set_u32(&key("BaseX"), x);
            map.set_u32(&key("BaseY"), y);
            map.set_u32(&key("Width"), w);
            map.set_u32(&key("Height"), h);
        }
        let scale = |v: f32| if v == 0.0 { 1.0 } else { v };
        map.set_f32(c"DLSSNR.MVecScaleX", scale(frame.vectors_scale[0]));
        map.set_f32(c"DLSSNR.MVecScaleY", scale(frame.vectors_scale[1]));
        map.set_f32(c"Jitter.Offset.X", frame.jitter[0]);
        map.set_f32(c"Jitter.Offset.Y", frame.jitter[1]);
        map.set_i32(c"DLSSNR.Reset", i32::from(frame.reset));
        map.set_i32(c"DLSSNR.DepthInverted", i32::from(frame.depth_inverted));
        map.set_i32(c"DLSSNR.Enabled", 1);

        map.set_f32(c"DLSSNR.Intensity", 0.09);
        map.set_f32(c"DLSSNR.LocalStructureStrength", 0.26);
        map.set_f32(c"DLSSNR.LocalToneStrength", 0.16);
        map.set_f32(c"DLSSNR.SkinStructureStrength", 0.18);
        map.set_i32(c"DLSSNR.Style", 2);
        map.set_i32(c"DLSSNR.UseAutoMask", 1);
        // SAFETY: the host list and the feature and its parameters are live.
        unsafe {
            (feature
                .session
                .as_ref()
                .map_or(ngx.evaluate, |s| s.evaluate))(
                raw,
                feature.handle as *const c_void,
                map.params,
                std::ptr::null(),
            )
        }
    };
    crate::barriers::record_textures(l, &[read_back]);
    if !succeeded(result) {
        // A failed evaluation may have recorded a partial write. Restore the
        // original SR result before continuing with the normal present path.
        let [dst, dst_back] =
            crate::barriers::around(output, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_COPY_DEST);
        let [src, src_back] =
            crate::barriers::around(&copy, FIRST, LAYOUT_COMMON, ACCESS_COPY_SOURCE);
        crate::barriers::record_textures(l, &[dst, src]);
        // SAFETY: identical formats and extents, resources retained by this list.
        unsafe {
            l.CopyTextureRegion(&location(output), 0, 0, 0, &location(&copy), None);
        }
        crate::barriers::record_textures(l, &[dst_back, src_back]);
    }
    list.keep(&copy);
    list.hold(Box::new(feature));
    state.after_foreign(list);
    if succeeded(result) {
        let n = RUNS.fetch_add(1, Relaxed);
        if n == 0 {
            use std::io::Write;
            let _ = writeln!(std::io::stdout(), "neural  available: working (first frame evaluated)");
            tracing::info!(
                output = format_args!("{}x{}", size[0], size[1]),
                upscale = format_args!("{}x{}", frame.upscale[0], frame.upscale[1]),
                render = format_args!("{}x{}", frame.render[0], frame.render[1]),
                "neural  available: working (first frame evaluated)"
            );
        }
    } else {
        give_up(format!("evaluation failed ({})", result_text(result)));
    }
}

/// Retires any cached DLSS 5 feature and scratch copy once in-flight
/// submissions finish (called when the last upscaler context is destroyed).
pub(crate) fn clear() {
    let old = MADE.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(old) = old {
        crate::host::retire(old);
    }
    let session = SESSION.lock().unwrap_or_else(|e| e.into_inner()).take();
    drop(session);
    let copy = COPY.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(copy) = copy {
        crate::host::retire(copy);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selects_only_geforce_desktop_and_laptop_series() {
        assert_eq!(route("NVIDIA GeForce RTX 3060"), Some(true));
        assert_eq!(route("NVIDIA GeForce RTX 4090 Laptop GPU"), Some(true));
        assert_eq!(route("NVIDIA GeForce RTX 5070 Ti"), Some(false));
        for name in [
            "NVIDIA RTX 4000 Ada",
            "AMD Radeon",
            "NVIDIA GeForce RTX 2080",
            "NVIDIA GeForce RTX 30",
        ] {
            assert_eq!(route(name), None);
        }
        assert!(pin(None, true).is_err());
    }
    #[test]
    fn explicit_opt_in_only_and_safe_mode_wins() {
        assert!(requested(Some("1"), None));
        assert!(!requested(Some("1"), Some("1")));
        assert!(!requested(None, None));
        assert!(!requested(Some("0"), None));
    }
    #[test]
    fn missing_or_refused_support_never_creates_a_feature() {
        let good = Capabilities {
            available: Some(1),
            ..Default::default()
        };
        assert!(supported(good));
        assert!(!supported(Capabilities::default()));
        assert!(!supported(Capabilities {
            available: Some(0),
            ..good
        }));
        assert!(!supported(Capabilities {
            needs_newer_driver: Some(1),
            ..good
        }));
        assert!(!supported(Capabilities {
            init_result: Some(0xBAD00004u32 as i32),
            ..good
        }));
        assert!(pin(None, false).is_err());
        assert_eq!(
            digest::sha256(&b"abc"[..]).as_deref(),
            Some("BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD")
        );
    }
}
