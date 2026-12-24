//! `Cognac nv-profile`: NVIDIA's shader heap for the game, through the driver's own profiles.
//!
//! Ported from Darner (`nvprofile.rs`, GPL-3.0-or-later).
//! The driver keeps the compiled code of every pipeline in a heap of 512 MiB by default.
//! Setting `0x001ABC0F` to 1024 or 2048 MiB prevents `0x887A0005` (`-2005270523`) Device Lost
//! crashes without needing NVIDIA Profile Inspector manually.
//!
//! `--disk-cache-mb` sets the driver's shader disk cache limit for the same executables
//! (`0x00AC8497`, "Shader disk cache maximum size", MiB; the driver's default is 4096). The
//! title's pipelines fill those 4 GiB: past them the driver drops cached code, and every
//! pipeline made from a dropped entry is compiled again in play (100-450 ms each, measured).
//!
//! `--driver-cache off` turns the driver's shader disk cache off for them (`0x00198FFF`,
//! "Shader Cache", 0 off and 1 on as driver 610.88 lists its values; `on` puts it back). On
//! native Windows larp keeps every pipeline's blob itself, and a pipeline loads from its blob
//! without the driver's cache: on an RTX 3060 (610.88) 200 graphics pipelines took 4.4 ms each
//! from their blobs with that cache deleted, 0.4 ms with it warm and 118 ms compiled with
//! neither. The driver writes each load into its cache all the same, maps every file of it into
//! the process whole, and one PC's files for Cognac.exe had grown to 8 and 4 GiB: about 8 GB of
//! that PC's 32 held twice, read back from the disk under memory pressure while a pipeline was
//! made (`larp_gpu`'s `drivercache` says so in `play.log`). Off, a load from a blob costs about
//! 4 ms more for a vertex and pixel shader pipeline.
//!
//! Mesh pipelines are another matter: NVIDIA's blob does not carry the compiled mesh stage, and with
//! the cache off every load compiles it again (22 to 136 ms by the shader's size, on the draw thread
//! in play; 1.2 to 3.6 ms with the cache on). The title draws its world with them, so leave the cache
//! on and bound it with `--disk-cache-mb` instead.

use std::ffi::c_void;

use anyhow::{Context, Result, bail};

/// The driver setting: the size of the shader heap, in bytes (a DWORD).
pub const SHADER_HEAP_SETTING: u32 = 0x001A_BC0F;
/// The driver setting: the most the shader disk cache of an application
/// may hold, in MiB (a DWORD; `PS_SHADERDISKCACHE_MAX_SIZE_ID` in NVIDIA's
/// `NvApiDriverSettings.h`, whose default `0x1000` is the driver's 4 GiB).
pub const DISK_CACHE_SETTING: u32 = 0x00AC_8497;
/// The driver's own limit of the shader disk cache, MiB.
pub const DISK_CACHE_DEFAULT_MB: u32 = 0x1000;
/// The limits `--disk-cache-mb` accepts, MiB: from the driver's default to 100 GiB.
pub const DISK_CACHE_RANGE_MB: std::ops::RangeInclusive<u32> = DISK_CACHE_DEFAULT_MB..=102_400;
/// The driver setting: its shader disk cache on (1) or off (0) for the
/// profile's applications (`PS_SHADERDISKCACHE_ID`; "Shader Cache", whose
/// values driver 610.88 lists as 0 and 1, 1 by default).
pub const SHADER_CACHE_SETTING: u32 = 0x0019_8FFF;
/// The driver settings of G-SYNC (`NvApiDriverSettings.h`): the global
/// switch (`VRRFEATUREINDICATOR_ID`, 1 on) and the state asked for
/// (`VRRREQUESTSTATE_ID`: 0 off, 1 full screen only, the default, 2 full
/// screen and windowed). The game's borderless window is "windowed".
pub const VRR_FEATURE_SETTING: u32 = 0x1094_F157;
pub const VRR_REQUEST_SETTING: u32 = 0x1094_F1F7;
/// Our profile's name.
pub const PROFILE: &str = "Cognac (shader heap)";
/// The sizes offered, MiB.
pub const SIZES_MB: [u32; 2] = [1024, 2048];

const UNICODE_LEN: usize = 2048;
type Unicode = [u16; UNICODE_LEN];

const OK: i32 = 0;
const SETTING_NOT_FOUND: i32 = -160;
const PROFILE_NOT_FOUND: i32 = -163;
const EXECUTABLE_NOT_FOUND: i32 = -166;
const INVALID_USER_PRIVILEGE: i32 = -137;

/// What a refused write of the driver's settings says to the user: NvAPI
/// answers [`INVALID_USER_PRIVILEGE`] outside an administrator prompt, and
/// depending on the driver it does so already at the first write (setting,
/// profile, application), not only when the session is saved.
fn write_failed(call: &str, status: i32) -> anyhow::Error {
    if status == INVALID_USER_PRIVILEGE {
        anyhow::anyhow!(
            "{call}: the driver refused the change ({status}): run this from an administrator prompt (right-click Terminal or PowerShell, Run as administrator)"
        )
    } else {
        anyhow::anyhow!("{call} failed ({status})")
    }
}

const fn version<T>(v: u32) -> u32 {
    size_of::<T>() as u32 | (v << 16)
}

#[repr(C)]
struct Profile {
    version: u32,
    name: Unicode,
    gpu_support: u32,
    is_predefined: u32,
    num_apps: u32,
    num_settings: u32,
}

#[repr(C)]
struct Application {
    version: u32,
    is_predefined: u32,
    app_name: Unicode,
    friendly_name: Unicode,
    launcher: Unicode,
}

#[repr(C)]
struct Setting {
    version: u32,
    name: Unicode,
    id: u32,
    kind: u32,
    location: u32,
    is_current_predefined: u32,
    is_predefined_valid: u32,
    predefined: [u8; 4100],
    current: [u8; 4100],
}

const _: () = assert!(size_of::<Profile>() == 4116);
const _: () = assert!(size_of::<Application>() == 12296);
const _: () = assert!(size_of::<Setting>() == 12320);

fn unicode(s: &str) -> Box<Unicode> {
    let mut out = Box::new([0u16; UNICODE_LEN]);
    for (slot, unit) in out.iter_mut().take(UNICODE_LEN - 1).zip(s.encode_utf16()) {
        *slot = unit;
    }
    out
}

fn from_unicode(s: &Unicode) -> String {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}

fn zeroed<T>() -> Box<T> {
    // SAFETY: every structure here is plain integers and arrays of them; all zero is valid.
    unsafe { Box::new(std::mem::zeroed()) }
}

pub fn bytes_of(mb: u32) -> u32 {
    mb << 20
}

/// Capture the real executable before `COGNAC_HOST_NAME` masks it for mods.
pub fn own_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "Cognac.exe".to_owned())
}

pub fn exe_names(own: Option<&str>, extra: &[String]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let candidates = std::iter::once("Cognac.exe")
        .chain(own)
        .chain(extra.iter().map(String::as_str));
    for name in candidates {
        let name = name.rsplit(['\\', '/']).next().unwrap_or(name).trim();
        if name.is_empty() {
            continue;
        }
        let name = if name.to_ascii_lowercase().ends_with(".exe") {
            name.to_owned()
        } else {
            format!("{name}.exe")
        };
        if !names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            names.push(name);
        }
    }
    names
}

/// NvAPI only promises the profile used at launch for a fully qualified path.
/// Its application key is a NUL-terminated NvAPI_UnicodeString, not a Win32 device path.
fn lookup_name(exe: &str) -> Result<String> {
    use std::path::{Component, Path, Prefix};

    let mut name = exe.replace('/', "\\");
    if name.starts_with(r"\\?\") && name.split('\\').any(|part| part.ends_with(['.', ' '])) {
        bail!("stripping the verbatim path prefix would change the executable name");
    }
    let path = Path::new(&name);
    match path.components().next() {
        Some(Component::Prefix(p)) if path.is_absolute() => match p.kind() {
            Prefix::VerbatimDisk(_) => name.replace_range(..4, ""),
            Prefix::VerbatimUNC(_, _) => name.replace_range(..8, r"\\"),
            Prefix::Disk(_) | Prefix::UNC(_, _) => (),
            _ => bail!("not a DOS or UNC executable path"),
        },
        Some(Component::Normal(_)) if !name.contains(['\\', ':']) => {
            if !name.to_ascii_lowercase().ends_with(".exe") {
                name.push_str(".exe");
            }
        }
        _ => bail!("use a full executable path or a bare executable name"),
    }
    if name.contains('\0') || name.encode_utf16().count() >= UNICODE_LEN {
        bail!("executable name does not fit the driver's {UNICODE_LEN}-unit NUL-terminated string");
    }
    Ok(name)
}

pub fn own_path() -> Result<String> {
    let path = std::env::current_exe()?;
    lookup_name(path.to_str().context("executable path is not valid Unicode")?)
}

fn status_names(own: &str, extra: &[String]) -> Result<Vec<String>> {
    let mut names = vec![lookup_name(own)?];
    for exe in extra {
        let name = lookup_name(exe)?;
        if !names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            names.push(name);
        }
    }
    Ok(names)
}

type Session = *mut c_void;
type Handle = *mut c_void;

struct MatchedApp {
    profile: Handle,
    name: String,
}

/// Keep the path's match even if the basename used by `install` is ambiguous.
fn effective_application(
    exe: &str,
    mut find: impl FnMut(&str) -> Result<Option<MatchedApp>>,
) -> Result<(Option<MatchedApp>, bool)> {
    let effective = find(exe)?;
    let same_profile = exe.rsplit_once('\\').is_none_or(|(_, bare)| {
        find(bare).is_ok_and(|other| other.map(|a| a.profile) == effective.as_ref().map(|a| a.profile))
    });
    Ok((effective, same_profile))
}

struct Api {
    create_session: unsafe extern "C" fn(*mut Session) -> i32,
    destroy_session: unsafe extern "C" fn(Session) -> i32,
    load_settings: unsafe extern "C" fn(Session) -> i32,
    save_settings: unsafe extern "C" fn(Session) -> i32,
    find_profile: unsafe extern "C" fn(Session, *const u16, *mut Handle) -> i32,
    create_profile: unsafe extern "C" fn(Session, *mut Profile, *mut Handle) -> i32,
    delete_profile: unsafe extern "C" fn(Session, Handle) -> i32,
    create_application: unsafe extern "C" fn(Session, Handle, *mut Application) -> i32,
    find_application: unsafe extern "C" fn(Session, *const u16, *mut Handle, *mut Application) -> i32,
    set_setting: unsafe extern "C" fn(Session, Handle, *mut Setting) -> i32,
    get_setting: unsafe extern "C" fn(Session, Handle, u32, *mut Setting) -> i32,
    get_profile_info: unsafe extern "C" fn(Session, Handle, *mut Profile) -> i32,
}

impl Api {
    fn load() -> Result<Self> {
        use windows_sys::Win32::System::LibraryLoader::{
            GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
        };
        let name: Vec<u16> = "nvapi64.dll\0".encode_utf16().collect();
        let module = unsafe {
            LoadLibraryExW(
                name.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if module.is_null() {
            bail!("nvapi64.dll is not on this PC: no NVIDIA driver, nothing to do");
        }
        let query = unsafe { GetProcAddress(module, c"nvapi_QueryInterface".as_ptr().cast()) }
            .context("nvapi64.dll has no nvapi_QueryInterface")?;
        let query: unsafe extern "C" fn(u32) -> *mut c_void = unsafe { std::mem::transmute(query) };
        let get = |id: u32, what: &str| -> Result<*mut c_void> {
            let f = unsafe { query(id) };
            if f.is_null() {
                bail!("this NVIDIA driver does not give {what}")
            } else {
                Ok(f)
            }
        };
        let initialize = get(0x0150_E828, "NvAPI_Initialize")?;
        let status =
            unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> i32>(initialize)() };
        if status != OK {
            bail!("NvAPI_Initialize failed ({status}): no NVIDIA card in use?");
        }
        unsafe {
            Ok(Self {
                create_session: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut Session) -> i32>(get(0x0694_D52E, "NvAPI_DRS_CreateSession")?),
                destroy_session: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Session) -> i32>(get(0xDAD9_CFF8, "NvAPI_DRS_DestroySession")?),
                load_settings: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Session) -> i32>(get(0x375D_BD6B, "NvAPI_DRS_LoadSettings")?),
                save_settings: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Session) -> i32>(get(0xFCBC_7E14, "NvAPI_DRS_SaveSettings")?),
                find_profile: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Session, *const u16, *mut Handle) -> i32>(get(0x7E4A_9A0B, "NvAPI_DRS_FindProfileByName")?),
                create_profile: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Session, *mut Profile, *mut Handle) -> i32>(get(0xCC17_6068, "NvAPI_DRS_CreateProfile")?),
                delete_profile: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Session, Handle) -> i32>(get(0x1709_3206, "NvAPI_DRS_DeleteProfile")?),
                create_application: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Session, Handle, *mut Application) -> i32>(get(0x4347_A9DE, "NvAPI_DRS_CreateApplication")?),
                find_application: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Session, *const u16, *mut Handle, *mut Application) -> i32>(get(0xEEE5_66B2, "NvAPI_DRS_FindApplicationByName")?),
                set_setting: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Session, Handle, *mut Setting) -> i32>(get(0x577D_D202, "NvAPI_DRS_SetSetting")?),
                get_setting: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Session, Handle, u32, *mut Setting) -> i32>(get(0x73BF_8338, "NvAPI_DRS_GetSetting")?),
                get_profile_info: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Session, Handle, *mut Profile) -> i32>(get(0x61CD_6FD6, "NvAPI_DRS_GetProfileInfo")?),
            })
        }
    }
}

struct Drs {
    api: Api,
    session: Session,
}

impl Drs {
    fn open() -> Result<Self> {
        let api = Api::load()?;
        let mut session: Session = std::ptr::null_mut();
        let status = unsafe { (api.create_session)(&mut session) };
        if status != OK {
            bail!("NvAPI_DRS_CreateSession failed ({status})");
        }
        let drs = Self { api, session };
        let status = unsafe { (drs.api.load_settings)(drs.session) };
        if status != OK {
            bail!("NvAPI_DRS_LoadSettings failed ({status})");
        }
        Ok(drs)
    }

    fn find_profile(&self, name: &str) -> Result<Option<Handle>> {
        let name = unicode(name);
        let mut handle: Handle = std::ptr::null_mut();
        match unsafe { (self.api.find_profile)(self.session, name.as_ptr(), &mut handle) } {
            OK => Ok(Some(handle)),
            PROFILE_NOT_FOUND => Ok(None),
            status => bail!("NvAPI_DRS_FindProfileByName failed ({status})"),
        }
    }

    fn application(&self, exe: &str) -> Result<Option<MatchedApp>> {
        let name = unicode(exe);
        let mut handle: Handle = std::ptr::null_mut();
        let mut app = zeroed::<Application>();
        app.version = version::<Application>(1);
        match unsafe { (self.api.find_application)(self.session, name.as_ptr(), &mut handle, &mut *app) } {
            OK => Ok(Some(MatchedApp { profile: handle, name: from_unicode(&app.app_name) })),
            EXECUTABLE_NOT_FOUND => Ok(None),
            status => bail!("NvAPI_DRS_FindApplicationByName({exe}) failed ({status})"),
        }
    }

    fn profile_of(&self, exe: &str) -> Result<Option<(Handle, String)>> {
        self.application(exe)?.map(|a| Ok((a.profile, self.profile_name(a.profile)?))).transpose()
    }

    fn report_heap(&self, exe: &str, label: Option<&str>) -> Result<(Option<u32>, bool, bool)> {
        let (app, same_profile) = effective_application(exe, |key| self.application(key))?;
        // A basename status row may be used to verify --mb, but never for a different profile.
        let label = label.unwrap_or_else(|| if same_profile { exe.rsplit('\\').next().unwrap_or(exe) } else { exe });
        // The driver's shader cache is on where no profile says otherwise.
        let mut driver_cache = true;
        let bytes = if let Some(app) = app {
            let name = self.profile_name(app.profile)?;
            let bytes = self.heap(app.profile)?;
            let cache = self.dword_at(app.profile, DISK_CACHE_SETTING)?;
            let on = self.dword_at(app.profile, SHADER_CACHE_SETTING)?;
            driver_cache = driver_cache_on(on.map(|o| o.0));
            println!(
                "{label}: profile \"{name}\", matched application \"{}\" (lookup \"{exe}\"), shader heap {}, shader disk cache {}{}, {}{}",
                app.name,
                describe(bytes),
                describe_cache(cache.map(|c| c.0)),
                cache.map_or("", |c| location(c.1)),
                describe_driver_cache(on.map(|o| o.0)),
                on.map_or("", |o| location(o.1))
            );
            let feature = self.dword_at(app.profile, VRR_FEATURE_SETTING)?;
            let request = self.dword_at(app.profile, VRR_REQUEST_SETTING)?;
            println!(
                "{label}: G-SYNC switch {}{}, asked for {}{}",
                feature.map_or("not set (on)", |f| if f.0 == 0 { "off" } else { "on" }),
                feature.map_or("", |f| location(f.1)),
                describe_vrr(request.map(|r| r.0)),
                request.map_or("", |r| location(r.1))
            );
            bytes
        } else {
            println!("{label}: in no profile, shader heap not set (the driver's 512 MiB); lookup \"{exe}\"");
            None
        };
        if !same_profile {
            eprintln!("{label}: the basename lookup did not identify the same profile. `nv-profile --mb` uses basenames; check the application's path in NVIDIA Profile Inspector instead.");
        }
        Ok((bytes.map(|b| b >> 20), same_profile, driver_cache))
    }

    fn profile_name(&self, handle: Handle) -> Result<String> {
        let mut info = zeroed::<Profile>();
        info.version = version::<Profile>(1);
        let status = unsafe { (self.api.get_profile_info)(self.session, handle, &mut *info) };
        if status != OK {
            bail!("NvAPI_DRS_GetProfileInfo failed ({status})");
        }
        Ok(from_unicode(&info.name))
    }

    fn heap(&self, profile: Handle) -> Result<Option<u32>> {
        self.dword(profile, SHADER_HEAP_SETTING)
    }

    fn set_heap(&self, profile: Handle, bytes: u32) -> Result<()> {
        self.set_dword(profile, SHADER_HEAP_SETTING, bytes)
    }

    /// A DWORD setting of `profile`: none when the profile does not set it.
    fn dword(&self, profile: Handle, id: u32) -> Result<Option<u32>> {
        Ok(self.dword_at(profile, id)?.map(|(value, _)| value))
    }

    /// A DWORD setting as `profile` sees it, with where it comes from
    /// (`NVDRS_SETTING_LOCATION`: 0 the profile, 1 the global profile, 2 the
    /// base profile, 3 the driver's default).
    fn dword_at(&self, profile: Handle, id: u32) -> Result<Option<(u32, u32)>> {
        let mut setting = zeroed::<Setting>();
        setting.version = version::<Setting>(1);
        match unsafe { (self.api.get_setting)(self.session, profile, id, &mut *setting) } {
            OK => Ok(Some((
                u32::from_le_bytes(setting.current[..4].try_into().expect("4 bytes")),
                setting.location,
            ))),
            SETTING_NOT_FOUND => Ok(None),
            status => bail!("NvAPI_DRS_GetSetting failed ({status})"),
        }
    }

    fn set_dword(&self, profile: Handle, id: u32, value: u32) -> Result<()> {
        let mut setting = zeroed::<Setting>();
        setting.version = version::<Setting>(1);
        setting.id = id;
        setting.kind = 0; // NVDRS_DWORD_TYPE
        setting.current[..4].copy_from_slice(&value.to_le_bytes());
        let status = unsafe { (self.api.set_setting)(self.session, profile, &mut *setting) };
        if status != OK {
            return Err(write_failed("NvAPI_DRS_SetSetting", status));
        }
        Ok(())
    }

    fn create_profile(&self, name: &str) -> Result<Handle> {
        let mut profile = zeroed::<Profile>();
        profile.version = version::<Profile>(1);
        profile.name = *unicode(name);
        let mut handle: Handle = std::ptr::null_mut();
        let status = unsafe { (self.api.create_profile)(self.session, &mut *profile, &mut handle) };
        if status != OK {
            return Err(write_failed("NvAPI_DRS_CreateProfile", status));
        }
        Ok(handle)
    }

    fn add_app(&self, profile: Handle, exe: &str) -> Result<()> {
        let mut app = zeroed::<Application>();
        app.version = version::<Application>(1);
        app.app_name = *unicode(exe);
        app.friendly_name = *unicode(exe);
        let status = unsafe { (self.api.create_application)(self.session, profile, &mut *app) };
        if status != OK {
            let call = format!("NvAPI_DRS_CreateApplication({exe})");
            return Err(write_failed(&call, status));
        }
        Ok(())
    }

    fn delete_profile(&self, profile: Handle) -> Result<()> {
        let status = unsafe { (self.api.delete_profile)(self.session, profile) };
        if status != OK {
            return Err(write_failed("NvAPI_DRS_DeleteProfile", status));
        }
        Ok(())
    }

    fn save(&self) -> Result<()> {
        match unsafe { (self.api.save_settings)(self.session) } {
            OK => Ok(()),
            status => Err(write_failed("NvAPI_DRS_SaveSettings", status)),
        }
    }
}

impl Drop for Drs {
    fn drop(&mut self) {
        unsafe { (self.api.destroy_session)(self.session) };
    }
}

fn describe(value: Option<u32>) -> String {
    match value {
        Some(bytes) => format!("{} MiB (0x{bytes:08X})", bytes >> 20),
        None => "not set (the driver's 512 MiB)".to_owned(),
    }
}

fn describe_cache(value: Option<u32>) -> String {
    match value {
        Some(u32::MAX) => "unlimited".to_owned(),
        Some(mb) => format!("up to {mb} MiB"),
        None => format!("not set here (the global setting, by default {DISK_CACHE_DEFAULT_MB} MiB)"),
    }
}

/// Whether the driver's shader disk cache is on, given [`SHADER_CACHE_SETTING`] as read: only a
/// 0 turns it off.
fn driver_cache_on(value: Option<u32>) -> bool {
    value != Some(0)
}

/// The driver's shader disk cache switch ([`SHADER_CACHE_SETTING`]) as read.
fn describe_driver_cache(value: Option<u32>) -> &'static str {
    match value {
        Some(0) => "the driver's own shader cache off",
        Some(_) | None => "the driver's own shader cache on (`nv-profile --driver-cache off` turns it off for larp)",
    }
}

fn describe_vrr(request: Option<u32>) -> &'static str {
    match request {
        Some(0) => "nothing (off)",
        Some(1) | None => "full screen only (a borderless window gets none)",
        Some(2) => "full screen and windowed",
        Some(_) => "an unknown state",
    }
}

fn location(at: u32) -> &'static str {
    match at {
        0 => " (set in this profile)",
        1 => " (from the global profile)",
        2 => " (from the base profile, the control panel's global settings)",
        3 => " (the driver's default)",
        _ => "",
    }
}

/// `--disk-cache-mb`: within [`DISK_CACHE_RANGE_MB`].
pub fn check_disk_cache_mb(mb: u32) -> Result<u32> {
    if DISK_CACHE_RANGE_MB.contains(&mb) {
        Ok(mb)
    } else {
        bail!(
            "--disk-cache-mb {mb}: use {} to {} (MiB; 10240 is 10 GiB)",
            DISK_CACHE_RANGE_MB.start(),
            DISK_CACHE_RANGE_MB.end()
        )
    }
}

pub fn status(extra: &[String]) -> Result<()> {
    let names = status_names(&own_path()?, extra)?;
    let drs = Drs::open()?;
    for exe in names {
        drs.report_heap(&exe, None)?;
    }
    Ok(())
}

/// Effective heap in MiB (unset means driver default), whether a basename write targets it, and
/// whether the driver's own shader cache is on.
/// An unavailable driver or failed lookup is unknown, not the 512 MiB default.
pub fn startup_heap(exe: Result<String>) -> Option<(Option<u32>, bool, bool)> {
    let drs = Drs::open().ok()?;
    match exe.and_then(|key| drs.report_heap(&key, Some("nvidia         effective application"))) {
        Ok(read) => Some(read),
        Err(error) => {
            eprintln!("nvidia         effective shader heap unknown: {error}");
            None
        }
    }
}

/// Sets the shader heap (`mb`), the shader disk cache limit (`cache_mb`)
/// and/or the driver's shader cache switch (`driver_cache`: on or off) in
/// our profile, with `exes` in it (or in the profile that already has
/// them); a setting not asked for is left as it is.
pub fn install(mb: Option<u32>, cache_mb: Option<u32>, driver_cache: Option<bool>, exes: &[String]) -> Result<()> {
    if let Some(mb) = mb
        && !SIZES_MB.contains(&mb)
    {
        bail!("--mb {mb}: use 1024 or 2048");
    }
    if let Some(cache_mb) = cache_mb {
        check_disk_cache_mb(cache_mb)?;
    }
    if mb.is_none() && cache_mb.is_none() && driver_cache.is_none() {
        bail!("nothing to set: give --mb, --disk-cache-mb and/or --driver-cache");
    }
    let drs = Drs::open()?;
    let set = |profile: Handle| -> Result<()> {
        if let Some(mb) = mb {
            drs.set_heap(profile, bytes_of(mb))?;
        }
        if let Some(cache_mb) = cache_mb {
            drs.set_dword(profile, DISK_CACHE_SETTING, cache_mb)?;
        }
        if let Some(on) = driver_cache {
            drs.set_dword(profile, SHADER_CACHE_SETTING, u32::from(on))?;
        }
        Ok(())
    };
    let ours = match drs.find_profile(PROFILE)? {
        Some(handle) => handle,
        None => drs.create_profile(PROFILE)?,
    };
    set(ours)?;
    for exe in exes {
        match drs.profile_of(exe)? {
            Some((_, name)) if name == PROFILE => println!("{exe}: already in \"{PROFILE}\""),
            Some((handle, name)) => {
                set(handle)?;
                println!(
                    "{exe}: is in the profile \"{name}\"; the settings are set there (remove will not undo that one)"
                );
            }
            None => {
                drs.add_app(ours, exe)?;
                println!("{exe}: added to \"{PROFILE}\"");
            }
        }
    }
    drs.save()?;
    if let Some(mb) = mb {
        println!("shader heap set to {mb} MiB.");
    }
    if let Some(cache_mb) = cache_mb {
        println!("shader disk cache limit set to {cache_mb} MiB (the driver's default is {DISK_CACHE_DEFAULT_MB} MiB).");
    }
    match driver_cache {
        Some(false) => println!(
            "the driver's own shader cache is off for these executables: larp loads every pipeline from its own blobs. \
             Its old files can be deleted once the game is closed: %LOCALAPPDATA%\\NVIDIA\\DXCache (other games' files \
             there are made again by the driver as they run)."
        ),
        Some(true) => println!("the driver's own shader cache is on again for these executables."),
        None => {}
    }
    println!("Start the game again for it to apply; `Cognac nv-profile --remove` takes it away.");
    Ok(())
}

pub fn remove() -> Result<()> {
    let drs = Drs::open()?;
    match drs.find_profile(PROFILE)? {
        Some(handle) => {
            drs.delete_profile(handle)?;
            drs.save()?;
            println!(
                "removed the profile \"{PROFILE}\"; the driver's own settings apply again"
            );
        }
        None => println!("there is no profile \"{PROFILE}\": nothing to remove"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_driver_cache_is_off_only_where_a_profile_says_so() {
        assert!(driver_cache_on(None));
        assert!(driver_cache_on(Some(1)));
        assert!(!driver_cache_on(Some(0)));
    }

    #[test]
    fn the_disk_cache_limit_is_between_the_drivers_default_and_100_gib() {
        assert_eq!(DISK_CACHE_SETTING, 0x00AC_8497);
        assert_eq!(check_disk_cache_mb(10_240).unwrap(), 10_240);
        assert_eq!(check_disk_cache_mb(4096).unwrap(), 4096);
        assert_eq!(check_disk_cache_mb(102_400).unwrap(), 102_400);
        for refused in [0, 1, 4095, 102_401, u32::MAX] {
            assert!(check_disk_cache_mb(refused).is_err(), "{refused}");
        }
        assert_eq!(describe_cache(None), "not set here (the global setting, by default 4096 MiB)");
        assert_eq!(describe_cache(Some(10_240)), "up to 10240 MiB");
        assert_eq!(describe_cache(Some(u32::MAX)), "unlimited");
    }

    #[test]
    fn the_driver_cache_switch_is_its_own_setting_and_reads_back() {
        // "Shader Cache" as driver 610.88 names it, beside the size limit.
        assert_eq!(SHADER_CACHE_SETTING, 0x0019_8FFF);
        assert_ne!(SHADER_CACHE_SETTING, DISK_CACHE_SETTING);
        assert_eq!(describe_driver_cache(Some(0)), "the driver's own shader cache off");
        for on in [None, Some(1)] {
            assert!(describe_driver_cache(on).starts_with("the driver's own shader cache on"), "{on:?}");
        }
    }

    #[test]
    fn status_distinguishes_two_installations_from_the_bare_name() {
        let own = r"C:\Games\Cognac.exe";
        let extra = [r"D:\Games\Cognac.exe".to_owned(), "Cognac.exe".to_owned()];
        assert_eq!(status_names(own, &extra).unwrap(), [own, r"D:\Games\Cognac.exe", "Cognac.exe"]);
        assert_eq!(exe_names(Some(own), &extra), ["Cognac.exe"]); // --mb still registers basenames
    }

    #[test]
    fn driver_keys_use_dos_and_unc_paths_without_verbatim_prefixes() {
        for (input, expected) in [
            (r"\\?\C:\Games ü\Cognac.exe", r"C:\Games ü\Cognac.exe"),
            ("C:/Games ü/Cognac.exe", r"C:\Games ü\Cognac.exe"),
            (r"\\?\UNC\server\share\Cognac.exe", r"\\server\share\Cognac.exe"),
            ("//server/share/Cognac.exe", r"\\server\share\Cognac.exe"),
            ("runner", "runner.exe"),
        ] {
            assert_eq!(lookup_name(input).unwrap(), expected);
        }
        for invalid in [r"C:Cognac.exe", r"\Games\Cognac.exe", r"\\.\pipe\larp", r"\\?\GLOBALROOT\Device\larp", r"\\?\C:\Games.\Cognac.exe", "foo\0bar.exe"] {
            assert!(lookup_name(invalid).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn a_driver_key_needs_room_for_its_utf16_terminator() {
        let fits = format!("C:\\{}🦀.exe", "a".repeat(2038)); // 2047 UTF-16 units
        assert_eq!(lookup_name(&fits).unwrap(), fits);
        assert!(lookup_name(&format!("{fits}x")).is_err());
    }

    #[test]
    fn the_effective_match_is_not_replaced_by_the_install_targets_match() {
        let path = r"C:\Games\Cognac.exe";
        let app = |id, name: &str| MatchedApp { profile: std::ptr::without_provenance_mut(id), name: name.to_owned() };
        for (actual, bare, same) in [(1, 2, false), (2, 1, false), (1, 1, true), (0, 1, false), (1, 0, false), (0, 0, true)] {
            let (found, can_install) = effective_application(path, |key| {
                let id = if key == path { actual } else { assert_eq!(key, "Cognac.exe"); bare };
                Ok((id != 0).then(|| app(id, key)))
            }).unwrap();
            assert_eq!(found.as_ref().map(|a| a.name.as_str()), (actual != 0).then_some(path));
            assert_eq!(can_install, same);
        }
        let (found, can_install) = effective_application(path, |key| {
            if key == path { Ok(Some(app(1, path))) } else { bail!("ambiguous basename") }
        }).unwrap();
        assert_eq!(found.unwrap().name, path);
        assert!(!can_install);
        assert!(effective_application(path, |_| bail!("effective lookup failed")).is_err());
    }

    #[test]
    fn a_refused_write_asks_for_an_administrator_prompt() {
        let refused = write_failed("NvAPI_DRS_SetSetting", INVALID_USER_PRIVILEGE).to_string();
        assert!(refused.contains("administrator prompt"), "{refused}");
        assert!(refused.starts_with("NvAPI_DRS_SetSetting"), "{refused}");
        let other = write_failed("NvAPI_DRS_SetSetting", SETTING_NOT_FOUND).to_string();
        assert_eq!(other, "NvAPI_DRS_SetSetting failed (-160)");
    }
}
