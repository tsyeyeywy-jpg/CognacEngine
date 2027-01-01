//! Native mods: every `.dll` and `.asi` in Tequila's `mods` folder (beside `tequila.exe`, or beside this program), and before it in `LARP_MODS_DIR`,
//! is loaded before the title starts. Ported from Tequila's `apps/larp/src/mods.rs` and Darner's. `LARP_NO_MODS=1` turns it off.
//!
//! Each mods folder is read with its enabled subfolders (`larp_modman::mod_folders`, as Congac Classic), so launcher-installed mods keep their layout
//! (`mods\<mod_id>\mods\ViceHook.dll`); every such folder is registered with `AddDllDirectory`, and proxy shims and support libraries found there
//! (`xinput1_4.dll`, `SDL3.dll`, ..) are not loaded as mods.
//!
//! The folder is managed with `larp-modman` (`tequila-mods`, the launcher): `load-order.txt` in a mods folder sets the order, the mods in `disabled\`
//! are reported and never loaded, and `all-off.txt` turns mods off.
//!
//! A classic drop-in proxy beside `tequila.exe` (`xinput1_4.dll`, `winmm.dll`, `dinput8.dll`, `version.dll`), one folder up from this program,
//! is loaded by its full path before them ([`load_root_proxies`]).
//! `LARP_HOST_NAME=<file name>` ([`host_name`]): the main module goes by that
//! name while all of this loads.
//!
//! Classic-to-Native mod compatibility (LARP_MOD_COMPAT=0 restores the legacy loader and disables hook chaining):
//! - Registered DLL search directories include `<tequila_root>` and every active mods folder via `AddDllDirectory`.
//! - When loading mods from `<tequila_root>` (not `native\`), `PEB.Ldr` `FullDllName` is temporarily redirected to `<tequila_root>\tequila.exe`
//!   (`LARP_MOD_COMPAT_PATH=0` disables; `LARP_HOST_NAME` always takes precedence).
//! - If VISE (`vise_core.dll`) is loaded or present beside `<tequila_root>\tequila.exe`, hands it the mapped HUSTLER2 `(base, mapped_size_of_image)`
//!   via `vise_core_set_game_image` (and calls `vise_core_bootstrap` when loaded directly without `xinput1_4.dll`).
//! - When VISE is NOT present and non-VISE classic mods are about to load, `LARP_MOD_PE_COMPAT` (default `auto`) restores the
//!   original title `OptionalHeader.SizeOfImage` and `AddressOfEntryPoint` in memory so classic 1.0.2.1 scanners match the native process.
//!   (`LARP_MOD_PE_COMPAT=1` forces; `LARP_MOD_PE_COMPAT=0` disables.)
//!
//! The `.asi` files beside a plugin host ([`ASI_HOSTS`], ViceHook) are left
//! to that host, which loads them itself once it has loaded; if it fails to
//! load, they are loaded here as without it.
//!
//! Homestead goes first, and the others wait until it has found the game ([`homestead`]; `TEQUILA_HOMESTEAD_START=0` turns that off).
//!
//! Congac PC Controls (`<root>\bin\congac_controls.dll`) is part of Congac, not a mod: it loads before all of the above whenever
//! `NATIVE_INPUT` is not `0`, also with `LARP_NO_MODS=1` or `all-off.txt` ([`load_builtin_controls`]). A stale `mods\native_input.dll` (the
//! user-mod copy it replaces) is then skipped, so it never loads twice.
//!
//! With a mod loaded, our changes to how the engine's threads wait and wake are left out ([`JOB_HOOKS`]): most `.asi` mods clash with them, as Tequila's
//! testers found (0.4.3). `LARP_MODS_KEEP_JOB_HOOKS=1` keeps them, and so does a switch of theirs that the player sets for that one;
//! `LARP_MODS_DISABLE_JOB_HOOKS=<name>,..` leaves out only those, to find the one that clashes.
//!
//! The game's program is there already when a mod loads. If one changes a place in it that we change too, ours finds other bytes there and the game does
//! not start: then [`blamed`] names the proxies and the mods.
//! Classic proxy and VISE compatibility adapted from Ememas07/tequila (GPL-3.0-or-later).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

mod homestead;
mod host_name;
pub(crate) mod truekeys;

/// What was loaded, by the files' names.
#[derive(Default)]
struct Loaded {
    /// Of [`ROOT_PROXIES`].
    proxies: Vec<String>,
    /// From the mods folders, with those left to a plugin host.
    mods: Vec<String>,
}

static LOADED: OnceLock<Loaded> = OnceLock::new();

/// Congac PC Controls, built in: `<root>\bin\congac_controls.dll`.
const BUILTIN_CONTROLS: &str = "congac_controls.dll";

/// What a mods folder may still hold of Congac PC Controls (the old user-mod copy), skipped once [`BUILTIN_CONTROLS`] is loaded.
const SUPERSEDED_BY_BUILTIN: &[&str] = &["native_input.dll", BUILTIN_CONTROLS];

/// Whether [`load_builtin_controls`] loaded [`BUILTIN_CONTROLS`].
static BUILTIN_CONTROLS_LOADED: AtomicBool = AtomicBool::new(false);

/// Whether `NATIVE_INPUT` (its value, if set) leaves Congac PC Controls on: anything but `0` / `off`.
fn controls_wanted(value: Option<&str>) -> bool {
    !value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off"))
}

/// Whether `path`, in a mods folder, is a copy of Congac PC Controls that the built-in one stands for.
fn is_superseded(path: &Path, builtin_loaded: bool) -> bool {
    builtin_loaded && path.file_name().is_some_and(|n| SUPERSEDED_BY_BUILTIN.iter().any(|s| n.eq_ignore_ascii_case(s)))
}

/// Loads Congac PC Controls from `<root>\bin\` (`root`: the folder of `congac.exe`), before any mod and whether mods are on or not, unless
/// `NATIVE_INPUT=0`; tells `tequila_input` that the keyboard and mouse are its. Whether it was loaded.
fn load_builtin_controls(root: Option<&Path>, compat: bool) -> bool {
    if !controls_wanted(std::env::var("NATIVE_INPUT").ok().as_deref()) {
        tracing::info!("Congac PC Controls: off (NATIVE_INPUT=0)");
        return false;
    }
    let Some(path) = root.map(|root| root.join("bin").join(BUILTIN_CONTROLS)).filter(|path| path.is_file()) else {
        return false;
    };
    match load_library_ex(&path, compat) {
        Ok(()) => {
            tracing::info!(path = %path.display(), "Congac PC Controls: built-in component loaded");
            tequila_input::note_external_input_mod(BUILTIN_CONTROLS);
            BUILTIN_CONTROLS_LOADED.store(true, Ordering::Release);
            true
        }
        Err(code) => {
            let meaning = error_meaning(code).unwrap_or("Windows says no more");
            tracing::warn!(path = %path.display(), error = code, "Congac PC Controls: built-in component failed to load: {meaning}");
            false
        }
    }
}

/// Plugin hosts that load the `.asi` files beside them themselves.
const ASI_HOSTS: &[&str] = &["vicehook.dll"];

/// Classic drop-in proxy DLLs beside root `tequila.exe` (one folder above `native\`).
const ROOT_PROXIES: &[&str] = &["xinput1_4.dll", "winmm.dll", "dinput8.dll", "version.dll"];

/// Runtime support libraries shipped inside mod folders (e.g. `mods\kerosene\sdl3\SDL3.dll`). They are never loaded as mods; their folders are
/// registered with `AddDllDirectory` so the plugins that import them resolve them.
const SUPPORT_DLLS: &[&str] = &["sdl3.dll"];

/// Whether `path` is a proxy shim or support library that a mods folder carries for Classic or for a plugin, not a mod to load itself. A mod's own
/// `bin\xinput1_4.dll` is a proxy that would load its plugin host a second time, beside the one loaded from its `mods\` folder (as Classic skips it).
fn is_skipped_in_mods(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    ROOT_PROXIES.contains(&name.as_str()) || SUPPORT_DLLS.contains(&name.as_str())
}

/// The mods folders `roots` with each one's enabled subfolders ([`larp_modman::mod_folders`]), each once, in order: launcher-installed mods keep their
/// own layout (`mods\<mod_id>\mods\ViceHook.dll`, `mods\<mod_id>\sdl3\SDL3.dll`), as in Congac Classic.
fn expand_mod_folders(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for root in roots {
        // Each folder once, also where one mods root lies inside another or is named two ways.
        larp_modman::push_folders_once(&mut dirs, larp_modman::mod_folders(root));
    }
    dirs
}

/// The host program in `root`: `congac.exe` when it is there (the Congac layout), else `tequila.exe`.
fn root_exe(root: &Path) -> PathBuf {
    let congac = root.join("congac.exe");
    if congac.is_file() { congac } else { root.join("tequila.exe") }
}

/// What happened to one mod file in [`load_folders`].
#[derive(Debug, PartialEq, Eq)]
enum ModEvent {
    /// Loaded.
    Loaded(PathBuf),
    /// `LoadLibraryW` failed with this Windows error.
    Failed(PathBuf, u32),
    /// An `.asi` beside a plugin host that loaded: the host loads it. Loaded
    /// here as well, it would run twice, or fail with error 126 when it sorts
    /// before the host DLL it imports.
    LeftToHost { asi: PathBuf, host: PathBuf },
    /// In `disabled\`: not loaded.
    Disabled(PathBuf),
    /// Mods are off: this marker file exists.
    Off(PathBuf),
    /// The counts, after all of the above; none when there were no mods.
    Summary { loaded: usize, failed: usize, disabled: usize },
}

/// Disable classic mod compatibility independently of the regular mods folder.
pub(crate) fn compat_enabled() -> bool {
    !std::env::var("LARP_MOD_COMPAT").is_ok_and(|v| asks_off(&v))
}

fn compat_path_enabled() -> bool {
    !std::env::var("LARP_MOD_COMPAT_PATH").is_ok_and(|v| asks_off(&v))
}

fn should_patch_pe_compat(env_val: Option<&str>, vise_present: bool) -> bool {
    match env_val.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "yes") => true,
        Some("0" | "off" | "false" | "no") => false,
        _ => !vise_present,
    }
}

#[cfg(windows)]
fn process_base() -> usize {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut std::ffi::c_void;
    }
    // SAFETY: returns the process's own main module handle without adding a reference.
    unsafe { GetModuleHandleW(std::ptr::null()) as usize }
}

#[cfg(not(windows))]
fn process_base() -> usize {
    0
}

#[cfg(windows)]
fn without_load_dialogs<T>(load: impl FnOnce() -> Result<T, u32>) -> Result<T, u32> {
    const SEM_FAILCRITICALERRORS: u32 = 0x0001;
    const SEM_NOOPENFILEERRORBOX: u32 = 0x8000;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLastError() -> u32;
        fn GetThreadErrorMode() -> u32;
        fn SetThreadErrorMode(new_mode: u32, old_mode: *mut u32) -> i32;
    }

    struct RestoreErrorMode(u32);
    impl Drop for RestoreErrorMode {
        fn drop(&mut self) {
            // SAFETY: restores the mode saved on this thread.
            unsafe {
                let _ = SetThreadErrorMode(self.0, std::ptr::null_mut());
            }
        }
    }

    let mut previous = 0u32;
    // SAFETY: valid thread error-mode flags and live out pointer.
    unsafe {
        let mode = GetThreadErrorMode() | SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX;
        if SetThreadErrorMode(mode, &mut previous) == 0 {
            return Err(GetLastError());
        }
    }
    let _restore = RestoreErrorMode(previous);
    load()
}

#[cfg(windows)]
fn add_dll_dir(dir: &Path) {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AddDllDirectory(new_directory: *const u16) -> *mut std::ffi::c_void;
    }
    if !dir.is_dir() {
        return;
    }
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: NUL-terminated UTF-16 directory path; cookie is intentionally leaked for process lifetime.
    let cookie = unsafe { AddDllDirectory(wide.as_ptr()) };
    if cookie.is_null() {
        tracing::warn!(dir = %dir.display(), error = %std::io::Error::last_os_error(), "mods: cannot register DLL search directory");
    }
}

#[cfg(not(windows))]
fn add_dll_dir(_dir: &Path) {}

/// Use the original title's imports. The Windows-facing table omits GameInput.
fn gameinput_rva(imports: &[larp_pe::ImportModule], size: u32) -> Option<u32> {
    let slot = imports.iter()
        .filter(|module| module.dll.eq_ignore_ascii_case("gameinput.dll"))
        .flat_map(|module| &module.entries)
        .find(|entry| entry.symbol == larp_pe::ImportSymbol::Ordinal(1))?
        .iat_slot_rva;
    (slot != 0 && slot.is_multiple_of(8) && slot.checked_add(8)? <= size).then_some(slot)
}

/// A mod can chain GameInputCreate in its DLL initializer, before system::install.
/// Resolve and bind it once, without touching the IAT when no library is loaded.
#[cfg(windows)]
fn prepare_gameinput() {
    let Some(own) = crate::system::program::own() else { return };
    if blake3::Hash::from_bytes(own.hash).to_hex().as_str() != crate::title::BUILD {
        tracing::warn!("mods: skipping GameInput binding for an unknown title build");
        return;
    }
    let info = &own.info;
    let Some(rva) = gameinput_rva(&info.imports, info.size_of_image) else {
        tracing::warn!("mods: no valid GameInput.dll ordinal 1 import in the title");
        return;
    };
    let base = process_base();
    if base == 0 || !info.sections.iter().any(|section| {
        section.characteristics & 0x4000_0000 != 0 && rva >= section.rva
            && section.rva.checked_add(section.virtual_size).is_some_and(|end| rva + 8 <= end)
    }) {
        tracing::warn!("mods: GameInput import outside a readable title section");
        return;
    }
    // SAFETY: the verified program's aligned import lies in its mapped data,
    // before the first library is loaded and before the title starts.
    if let Err(error) = unsafe { tequila_input::bind_gameinput((base + rva as usize) as *mut usize) } {
        tracing::warn!(%error, "mods: could not bind GameInput before loading mods");
    }
}

#[cfg(windows)]
fn load_library_ex(path: &Path, compat: bool) -> Result<(), u32> {
    use std::os::windows::ffi::OsStrExt;
    static GAMEINPUT: std::sync::Once = std::sync::Once::new();
    GAMEINPUT.call_once(prepare_gameinput);
    const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x0000_0100;
    const LOAD_LIBRARY_SEARCH_DEFAULT_DIRS: u32 = 0x0000_1000;
    const LOAD_LIBRARY_SEARCH_USER_DIRS: u32 = 0x0000_0400;
    const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 0x0000_0008;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut std::ffi::c_void, flags: u32) -> *mut std::ffi::c_void;
        fn GetLastError() -> u32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    if !compat {
        // SAFETY: flags zero uses the original LoadLibraryW search order.
        let handle = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), 0) };
        return if handle.is_null() { Err(unsafe { GetLastError() }) } else { Ok(()) };
    }
    without_load_dialogs(|| {
        // First try modern search dirs (DLL dir + AddDllDirectory folders + System32).
        // SAFETY: NUL-terminated UTF-16 path; module stays loaded for the process.
        let handle = unsafe {
            LoadLibraryExW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_USER_DIRS | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            )
        };
        if !handle.is_null() {
            return Ok(());
        }
        let code = unsafe { GetLastError() };
        // Do not run a failing DLL initializer twice. Only retry a missing dependency or unsupported flags.
        if !matches!(code, 126 | 87) {
            return Err(code);
        }
        // Fallback to LOAD_WITH_ALTERED_SEARCH_PATH for legacy DLLs expecting standard search order.
        let handle = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
        if handle.is_null() {
            // SAFETY: plain query of this thread's last error.
            Err(unsafe { GetLastError() })
        } else {
            Ok(())
        }
    })
}

#[cfg(not(windows))]
fn load_library_ex(_path: &Path, _compat: bool) -> Result<(), u32> {
    Err(0)
}

/// Reads the mapped PE header's `OptionalHeader.SizeOfImage` from `base`.
fn mapped_image_size(base: usize) -> Option<u64> {
    // SAFETY: `base` is the mapped PE module image of this process.
    unsafe {
        let head = std::slice::from_raw_parts(base as *const u8, 0x1000);
        let e_lfanew = u32::from_le_bytes(head.get(0x3c..0x40)?.try_into().ok()?) as usize;
        let size_of_image = u32::from_le_bytes(head.get(e_lfanew + 0x50..e_lfanew + 0x54)?.try_into().ok()?);
        Some(u64::from(size_of_image))
    }
}

/// Patches the in-memory PE optional header's `SizeOfImage` and `AddressOfEntryPoint`
/// in `head` (at least 0x400 bytes) to match the original title PE.
fn patch_pe_header_bytes(head: &mut [u8], original_size_of_image: u32, original_entry_rva: u32) -> Result<(), String> {
    let e_lfanew = u32::from_le_bytes(head.get(0x3c..0x40).ok_or("header too small")?.try_into().unwrap()) as usize;
    let sig = head.get(e_lfanew..e_lfanew + 4).ok_or("NT header out of bounds")?;
    if sig != b"PE\0\0" {
        return Err("missing PE signature".into());
    }
    let entry_off = e_lfanew + 0x28;
    let size_off = e_lfanew + 0x50;
    if size_off + 4 > head.len() {
        return Err("OptionalHeader out of bounds".into());
    }
    head[entry_off..entry_off + 4].copy_from_slice(&original_entry_rva.to_le_bytes());
    head[size_off..size_off + 4].copy_from_slice(&original_size_of_image.to_le_bytes());
    Ok(())
}

/// Patches only the in-memory PE optional header's `SizeOfImage` in `head`
/// (leaving `AddressOfEntryPoint` untouched) so `.pcdata` stays inside the
/// advertised image bounds after mod loaders finish scanning.
/// Ported from Ememas07/tequila PR #66 (`411b8f3`, GPL-3.0-or-later).
#[cfg(test)]
fn patch_pe_size_of_image_bytes(head: &mut [u8], size_of_image: u32) -> Result<(), String> {
    let e_lfanew = u32::from_le_bytes(head.get(0x3c..0x40).ok_or("header too small")?.try_into().unwrap()) as usize;
    let sig = head.get(e_lfanew..e_lfanew + 4).ok_or("NT header out of bounds")?;
    if sig != b"PE\0\0" {
        return Err("missing PE signature".into());
    }
    let size_off = e_lfanew + 0x50;
    if size_off + 4 > head.len() {
        return Err("OptionalHeader out of bounds".into());
    }
    head[size_off..size_off + 4].copy_from_slice(&size_of_image.to_le_bytes());
    Ok(())
}

#[cfg(windows)]
fn patch_pe_header_compat(base: usize, original_size_of_image: u32, original_entry_rva: u32) -> Result<(), String> {
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    let mut old = 0u32;
    // SAFETY: first page of the mapped main module image; restored immediately after editing two u32 fields.
    unsafe {
        if VirtualProtect(base as *const _, 0x1000, PAGE_READWRITE, &mut old) == 0 {
            return Err(format!("VirtualProtect failed: {}", std::io::Error::last_os_error()));
        }
        let head = std::slice::from_raw_parts_mut(base as *mut u8, 0x1000);
        let res = patch_pe_header_bytes(head, original_size_of_image, original_entry_rva);
        if VirtualProtect(base as *const _, 0x1000, old, &mut old) == 0 {
            tracing::warn!(error = %std::io::Error::last_os_error(), "mods: could not restore PE header protection");
        }
        res
    }
}

#[cfg(not(windows))]
fn patch_pe_header_compat(_base: usize, _original_size_of_image: u32, _original_entry_rva: u32) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
fn patch_pe_size_of_image(base: usize, size_of_image: u32) -> Result<(), String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    if base == 0 {
        return Err("null module base".into());
    }
    // Validate offsets via immutable reads before changing page protection.
    // SAFETY: first page of the mapped main module image.
    let size_off = unsafe {
        let head = std::slice::from_raw_parts(base as *const u8, 0x1000);
        let e_lfanew = u32::from_le_bytes(head.get(0x3c..0x40).ok_or("header too small")?.try_into().unwrap()) as usize;
        let sig = head.get(e_lfanew..e_lfanew + 4).ok_or("NT header out of bounds")?;
        if sig != b"PE\0\0" {
            return Err("missing PE signature".into());
        }
        let off = e_lfanew + 0x50;
        if off + 4 > head.len() || (base + off) % align_of::<AtomicU32>() != 0 {
            return Err("OptionalHeader SizeOfImage out of bounds or unaligned".into());
        }
        off
    };
    let mut old = 0u32;
    // SAFETY: first page of the mapped main module image; atomic u32 store avoids `&mut [u8]` aliasing UB.
    unsafe {
        if VirtualProtect(base as *const _, 0x1000, PAGE_READWRITE, &mut old) == 0 {
            return Err(format!("VirtualProtect failed: {}", std::io::Error::last_os_error()));
        }
        AtomicU32::from_ptr((base + size_off) as *mut u32).store(size_of_image, Ordering::Release);
        if VirtualProtect(base as *const _, 0x1000, old, &mut old) == 0 {
            tracing::warn!(error = %std::io::Error::last_os_error(), "mods: could not restore PE header protection");
        }
        Ok(())
    }
}

#[cfg(not(windows))]
fn patch_pe_size_of_image(_base: usize, _size_of_image: u32) -> Result<(), String> {
    Ok(())
}

struct PeSizeRestore {
    base: usize,
    mapped_size: u32,
}

impl Drop for PeSizeRestore {
    fn drop(&mut self) {
        match patch_pe_size_of_image(self.base, self.mapped_size) {
            Ok(()) => tracing::info!(
                size_of_image = format_args!("{:#x}", self.mapped_size),
                "mods: restored PE SizeOfImage after mod load so .pcdata import directory stays readable"
            ),
            Err(why) => tracing::warn!(
                error = %why,
                size_of_image = format_args!("{:#x}", self.mapped_size),
                "mods: failed to restore PE SizeOfImage after mod load"
            ),
        }
    }
}

/// Checks if VISE (`vise_core.dll`) is already loaded (via `xinput1_4.dll`) or exists beside root
/// `tequila.exe`, hands it the mapped `(base, mapped_size_of_image)` via `vise_core_set_game_image`,
/// and calls `vise_core_bootstrap(root_dir)` if it was loaded directly without the proxy.
/// Returns `true` if VISE is active in the process.
#[cfg(windows)]
fn vise_handoff(base: usize, root_dir: Option<&Path>, vise_proxy_loaded: bool) -> bool {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }

    type SetGameImageFn = unsafe extern "C" fn(*const c_void, u64);
    type BootstrapFn = unsafe extern "C" fn(*const u16) -> i32;

    let core_name: Vec<u16> = "vise_core.dll".encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: NUL-terminated ASCII module name.
    let mut core = unsafe { GetModuleHandleW(core_name.as_ptr()) };
    let mut loaded_directly = false;

    if core.is_null()
        && let Some(root) = root_dir
    {
        let candidate = root.join("vise_core.dll");
        if candidate.is_file() {
            let _path_guard = if compat_path_enabled() && host_name::configured().is_none() {
                Some(host_name::apply_path(&root_exe(root)))
            } else {
                None
            };
            match load_library_ex(&candidate, true) {
                Ok(()) => {
                    core = unsafe { GetModuleHandleW(core_name.as_ptr()) };
                    loaded_directly = !core.is_null();
                    tracing::info!(path = %candidate.display(), "mods: loaded vise_core.dll directly from tequila root");
                }
                Err(code) => {
                    tracing::warn!(path = %candidate.display(), error = code, "mods: failed to load vise_core.dll from tequila root");
                }
            }
        }
    }

    if core.is_null() {
        return vise_proxy_loaded;
    }

    let Some(mapped_size) = (base != 0).then(|| mapped_image_size(base)).flatten() else {
        tracing::warn!("mods: VISE detected but mapped SizeOfImage could not be read");
        return true;
    };

    // SAFETY: VISE ABI exports with exact C signatures (see VISE core/src/core_dll.cpp).
    unsafe {
        let set_img = GetProcAddress(core, c"vise_core_set_game_image".as_ptr().cast());
        if !set_img.is_null() {
            let set_img: SetGameImageFn = std::mem::transmute(set_img);
            set_img(base as *const c_void, mapped_size);
            tracing::info!(base = format_args!("{base:#x}"), mapped_size = format_args!("{mapped_size:#x}"), "mods: handed HUSTLER2 image to vise_core_set_game_image");
        } else {
            tracing::warn!("mods: vise_core.dll has no vise_core_set_game_image export");
        }
        if loaded_directly
            && let Some(root) = root_dir
        {
            let bootstrap = GetProcAddress(core, c"vise_core_bootstrap".as_ptr().cast());
            if !bootstrap.is_null() {
                let bootstrap: BootstrapFn = std::mem::transmute(bootstrap);
                let root_wide: Vec<u16> = root.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
                let rc = bootstrap(root_wide.as_ptr());
                tracing::info!(root = %root.display(), rc, "mods: called vise_core_bootstrap");
            } else {
                tracing::warn!("mods: vise_core.dll has no vise_core_bootstrap export");
            }
        }
    }
    true
}

#[cfg(not(windows))]
fn vise_handoff(_base: usize, _root_dir: Option<&Path>, vise_proxy_loaded: bool) -> bool {
    vise_proxy_loaded
}

fn has_ext(path: &Path, ext: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn file_stem(path: &Path) -> String {
    path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn is_external_input_mod_name(name: &str) -> bool {
    tequila_input::EXTERNAL_INPUT_MODS.iter().any(|known| name.eq_ignore_ascii_case(known))
}

/// Loads the mods of `folders` (each one's load order and its `.dll` and
/// `.asi` files, the folders in search order) with `load`, within a folder in
/// load order and then by file name, a file name already seen in an earlier folder skipped, and tells `event` what
/// happened to each. In a folder with a plugin host, the `.asi` files wait
/// for the host's result: left to the host once it has loaded, else loaded
/// after it, as without a host.
fn load_folders(folders: Vec<(Vec<String>, Vec<PathBuf>)>, mut load: impl FnMut(&Path) -> Result<(), u32>, mut event: impl FnMut(ModEvent)) {
    let lower = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase());
    let mut seen: HashSet<String> = HashSet::new();
    let mut load_one = |path: PathBuf, event: &mut dyn FnMut(ModEvent)| -> bool {
        match load(&path) {
            Ok(()) => {
                event(ModEvent::Loaded(path));
                true
            }
            Err(code) => {
                event(ModEvent::Failed(path, code));
                false
            }
        }
    };
    for (order, mut files) in folders {
        larp_modman::apply_order(&order, &mut files);
        let host = files
            .iter()
            .find(|p| lower(p).is_some_and(|n| ASI_HOSTS.contains(&n.as_str()) && !seen.contains(&n)))
            .cloned();
        let mut waiting: Vec<PathBuf> = Vec::new();
        let mut host_loaded = false;
        for path in files {
            let Some(name) = lower(&path) else { continue };
            if !seen.insert(name) {
                continue;
            }
            if host.is_some() && has_ext(&path, "asi") {
                waiting.push(path);
            } else if host.as_ref() == Some(&path) {
                host_loaded = load_one(path, &mut event);
            } else {
                load_one(path, &mut event);
            }
        }
        for asi in waiting {
            match &host {
                Some(host) if host_loaded => event(ModEvent::LeftToHost { asi, host: host.clone() }),
                _ => {
                    load_one(asi, &mut event);
                }
            }
        }
    }
}

/// Loads the mods of the mods folders `dirs` ([`load_folders`]), then reports
/// the disabled ones and the counts. An `all-off.txt` in any of the folders
/// turns all of them off. Folders that are missing or empty report nothing.
/// `homestead_first`: it is before all others of the first folder, whatever that one's load order says.
fn load_from(dirs: &[PathBuf], homestead_first: bool, load: impl FnMut(&Path) -> Result<(), u32>, mut event: impl FnMut(ModEvent)) {
    if let Some(dir) = dirs.iter().find(|dir| larp_modman::is_all_off(dir)) {
        event(ModEvent::Off(dir.join(larp_modman::OFF_MARKER)));
        return;
    }
    let skip_truekeys = larp_modman::truekeys::asked() == Some(false);
    let builtin_controls = BUILTIN_CONTROLS_LOADED.load(Ordering::Acquire);
    let files_in = |dir: &Path| {
        let mut files = larp_modman::mod_files(dir).unwrap_or_else(|why| {
            if dir.is_dir() {
                tracing::warn!(dir = %dir.display(), error = %why, "mods: could not list files");
            }
            Vec::new()
        });
        files.retain(|path| {
            let skipped = is_skipped_in_mods(path);
            if skipped {
                tracing::debug!(path = %path.display(), "mods: proxy shim or support library in a mods folder, not loaded as a mod");
            }
            !skipped
        });
        files.retain(|path| {
            let superseded = is_superseded(path, builtin_controls);
            if superseded {
                tracing::info!(path = %path.display(), "mods: skipped, Congac PC Controls is built in (bin\\congac_controls.dll)");
            }
            !superseded
        });
        if skip_truekeys {
            files.retain(|path| {
                let is_tk = path.file_name().is_some_and(|n| truekeys::is_its_name(&n.to_string_lossy()));
                if is_tk {
                    tracing::info!(path = %path.display(), "TrueKeys: skipped in mods folder (LARP_TRUEKEYS=0)");
                }
                !is_tk
            });
        }
        files
    };
    let mut folders: Vec<_> = dirs.iter().map(|dir| (larp_modman::read_order(dir), files_in(dir))).collect();
    if let Some((order, _)) = folders.first_mut().filter(|_| homestead_first) {
        homestead::first(order);
    }
    // A renamed second copy of a mod (`Menu (1).asi`) is the same mod: it loads once.
    for (order, files) in folders.iter_mut() {
        larp_modman::apply_order(order, files);
    }
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
    let mut lists: Vec<&mut Vec<PathBuf>> = folders.iter_mut().map(|(_, files)| files).collect();
    for path in larp_modman::drop_identical(&mut lists, size, |p| std::fs::read(p).ok()) {
        tracing::info!(path = %path.display(), "mods: skipped, the same file is loaded already under another name");
    }
    let (mut loaded, mut failed, mut left, mut disabled) = (0, 0, 0, 0);
    load_folders(folders, load, |e| {
        match e {
            ModEvent::Loaded(_) => loaded += 1,
            ModEvent::Failed(..) => failed += 1,
            ModEvent::LeftToHost { .. } => left += 1,
            _ => {}
        }
        event(e);
    });
    for dir in dirs {
        let mut files = files_in(&dir.join(larp_modman::DISABLED_DIR));
        files.sort();
        for path in files {
            disabled += 1;
            event(ModEvent::Disabled(path));
        }
    }
    if loaded + failed + left + disabled > 0 {
        event(ModEvent::Summary { loaded, failed, disabled });
    }
}

/// What the usual `LoadLibraryW` errors mean for a mod.
fn error_meaning(code: u32) -> Option<&'static str> {
    match code {
        126 => Some("a DLL it depends on was not found"),
        127 => Some("a function it needs is missing from a DLL it depends on"),
        193 => Some("not a valid 64-bit Windows DLL"),
        _ => None,
    }
}

/// The folder of this program's parts beside `tequila.exe`.
const NATIVE: &str = "native";

/// The folder `tequila.exe` is in: the one above `program`, this program's, if that is called [`NATIVE`]; else this program stands where it would.
fn tequilas(program: &Path) -> Option<&Path> {
    if program.file_name().is_some_and(|name| name.eq_ignore_ascii_case(NATIVE)) { program.parent() } else { Some(program) }
}

/// The folder `name` that lies beside `tequila.exe`, or else beside this program; where neither has it, the first.
pub(crate) fn beside(name: &str) -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?.parent()?.to_owned();
    Some(beside_of(&program, name, Path::is_dir))
}

fn beside_of(program: &Path, name: &str, there: impl Fn(&Path) -> bool) -> PathBuf {
    let [tequilas, own] = [tequilas(program).unwrap_or(program), program].map(|dir| dir.join(name));
    if !there(&tequilas) && there(&own) { own } else { tequilas }
}

/// The folders mods are read from, in order, each once: `named` (`LARP_MODS_DIR`); `mods` beside `tequila.exe`; and `mods` beside this program, whose
/// folder is `program`.
fn dirs_of(named: Option<PathBuf>, program: Option<&Path>) -> Vec<PathBuf> {
    let beside = [program.and_then(tequilas), program].into_iter().flatten().map(|dir| dir.join("mods"));
    let mut dirs: Vec<PathBuf> = Vec::new();
    // (`LARP_MODS_DIR` is often the very `mods` beside `tequila.exe`, written another way.)
    larp_modman::push_folders_once(&mut dirs, named.into_iter().chain(beside));
    dirs
}

/// Loads classic drop-in proxy DLLs (`xinput1_4.dll`, `winmm.dll`, `dinput8.dll`, `version.dll`)
/// that lie beside root `tequila.exe` (one folder above `native\`), skipping any that also exist
/// inside `native\` (which Windows loads directly). Returns `(loaded_names, xinput_loaded)`.
fn load_root_proxies(program: &Path, compat: bool, compat_path: bool) -> (Vec<String>, bool) {
    let Some(root) = tequilas(program).filter(|&dir| dir != program) else {
        return (Vec::new(), false);
    };
    let mut loaded = Vec::new();
    let mut xinput_loaded = false;
    let root_exe = root_exe(root);
    for name in if compat { ROOT_PROXIES } else { &["winmm.dll"] } {
        let proxy = root.join(name);
        if !proxy.is_file() || program.join(name).is_file() {
            continue;
        }
        let _path_guard = if compat_path { Some(host_name::apply_path(&root_exe)) } else { None };
        match load_library_ex(&proxy, compat) {
            Ok(()) => {
                tracing::info!(path = %proxy.display(), "mods: classic root proxy beside tequila.exe loaded");
                loaded.push((*name).to_owned());
                if name.eq_ignore_ascii_case("xinput1_4.dll") {
                    xinput_loaded = true;
                }
            }
            Err(code) => {
                tracing::warn!(path = %proxy.display(), error = code, "mods: classic root proxy beside tequila.exe failed to load");
            }
        }
    }
    (loaded, xinput_loaded)
}

/// Loads classic root proxies beside `tequila.exe`, hands off to VISE if present (or enables
/// classic PE header compat otherwise), and loads the `.dll` and `.asi` mods ([`dirs_of`],
/// [`load_folders`]) unless `LARP_NO_MODS=1`.
pub fn load_mods(original_size_of_image: u32, original_entry_rva: u32) {
    let program = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_owned()));
    let root_dir = program.as_deref().and_then(tequilas).map(Path::to_owned);
    let folder = |variable: &str| std::env::var_os(variable).filter(|value| !value.is_empty()).map(PathBuf::from);
    let root_dirs = dirs_of(folder("LARP_MODS_DIR"), program.as_deref());
    // Part of Congac, not a mod: before them, and whatever turns them off.
    load_builtin_controls(root_dir.as_deref(), compat_enabled());
    if larp_modman::env_off() {
        tracing::info!("mods: off (LARP_NO_MODS=1)");
        return;
    }
    if let Some(dir) = root_dirs.iter().find(|dir| larp_modman::is_all_off(dir)) {
        report(ModEvent::Off(dir.join(larp_modman::OFF_MARKER)));
        return;
    }
    // Each mods root with its enabled `mods\<mod_id>\..` subfolders (the first stays first, for Homestead).
    let dirs = expand_mod_folders(&root_dirs);
    let _name = host_name::apply();
    let compat = compat_enabled();
    let compat_path = compat && compat_path_enabled() && host_name::configured().is_none();
    if compat {
        for dir in root_dir.iter().chain(&dirs) {
            add_dll_dir(dir);
        }
    }
    let mut homestead = homestead::layout(program.as_deref(), &root_dirs).filter(|_| compat);
    if homestead.is_some() && std::env::var("TEQUILA_HOMESTEAD_START").is_ok_and(|v| asks_off(&v)) {
        tracing::info!("mods: Homestead is loaded in its turn, and nobody waits for it (TEQUILA_HOMESTEAD_START=0)");
        homestead = None;
    }
    if let Some(layout) = homestead {
        tracing::info!(
            ?layout,
            "mods: Homestead goes first, whatever load-order.txt says (the file stays as it is), and the other mods wait until it has found the game, 3 s at \
             most; TEQUILA_HOMESTEAD_START=0 turns this off"
        );
    }
    let bridge = homestead == Some(homestead::Layout::Bridge);
    let compat_path = compat_path && !bridge;
    let (proxies, vise_proxy_loaded) = match program.as_deref() {
        Some(prog) => load_root_proxies(prog, compat, compat_path),
        None => (Vec::new(), false),
    };
    let mut loaded = Loaded { proxies, mods: Vec::new() };
    let there: Vec<String> = dirs.iter().filter(|dir| dir.is_dir()).map(|dir| dir.display().to_string()).collect();
    tracing::info!("mods: folders read: {}", if there.is_empty() { "none is there".to_owned() } else { there.join(", ") });

    let has_mod_files = compat && dirs.iter().any(|dir| larp_modman::mod_files(dir).is_ok_and(|f| !f.is_empty()));
    let base = process_base();
    let vise_present = if bridge {
        // (The loader in the mods folder starts it. Ours would be a second host.)
        true
    } else if compat && base != 0 {
        vise_handoff(base, root_dir.as_deref(), vise_proxy_loaded)
    } else {
        vise_proxy_loaded
    };
    let mut _pe_size_guard = None;
    if has_mod_files && base != 0 && should_patch_pe_compat(std::env::var("LARP_MOD_PE_COMPAT").ok().as_deref().or(bridge.then_some("1")), vise_present) {
        let mapped_size = mapped_image_size(base).and_then(|s| u32::try_from(s).ok());
        match patch_pe_header_compat(base, original_size_of_image, original_entry_rva) {
            Ok(()) => {
                if let Some(mapped_size) = mapped_size.filter(|&s| s > original_size_of_image) {
                    _pe_size_guard = Some(PeSizeRestore { base, mapped_size });
                }
                tracing::info!(
                    size_of_image = format_args!("{original_size_of_image:#x}"),
                    entry_rva = format_args!("{original_entry_rva:#x}"),
                    "mods: classic PE header compat active (SizeOfImage & AddressOfEntryPoint restored for mod scanners; LARP_MOD_PE_COMPAT=0 disables)"
                );
            }
            Err(why) => tracing::warn!(error = %why, "mods: classic PE header compat skipped"),
        }
    }

    let root_exe = root_dir.as_deref().map(root_exe);
    let mut start = homestead.map(|_| homestead::Start::before(&dirs[0]));
    let load_one = |path: &Path| -> Result<(), u32> {
        let outside_native = match (program.as_deref(), path.parent()) {
            (Some(prog), Some(parent)) => !parent.starts_with(prog),
            _ => false,
        };
        let _path_guard = if compat_path && outside_native {
            root_exe.as_deref().map(host_name::apply_path)
        } else {
            None
        };
        let result = load_library_ex(path, compat);
        if homestead::is(path)
            && let Some(start) = start.take()
        {
            // (As it was before: what it does on its own thread it does without this.)
            drop(_path_guard);
            if result.is_ok() {
                start.wait();
            }
            if bridge {
                // (The header is for Homestead only: VISE and what builds on it want the program as it is mapped.)
                drop(_pe_size_guard.take());
            }
        }
        result
    };
    load_from(&dirs, homestead.is_some(), load_one, |event| {
        if let ModEvent::Loaded(path) | ModEvent::LeftToHost { asi: path, .. } = &event {
            if let Some(name) = path.file_name() {
                let name = name.to_string_lossy();
                if is_external_input_mod_name(&name) && !truekeys::is_its_name(&name) {
                    tequila_input::note_external_input_mod(&name);
                }
                loaded.mods.push(name.into_owned());
            }
        }
        if let ModEvent::Loaded(path) = &event
            && path.file_name().is_some_and(|name| tequila_input::DUALSENSE_MOD.iter().any(|known| name.eq_ignore_ascii_case(known)))
        {
            tequila_input::defer_haptics_to_mod();
        }
        report(event);
    });
    drop(_pe_size_guard);
    let all: Vec<&String> = loaded.proxies.iter().chain(&loaded.mods).collect();
    // Mods known not to touch the engine's job/futex code leave JOB_HOOKS enabled.
    const JOB_SAFE_MODS: &[&str] = &["native_input.dll", BUILTIN_CONTROLS];
    let clashing: Vec<&String> = all
        .iter()
        .copied()
        .filter(|n| !JOB_SAFE_MODS.iter().any(|s| n.eq_ignore_ascii_case(s)))
        .collect();
    if !clashing.is_empty() {
        let said = |name: &str| std::env::var(name).ok();
        let keep = said("LARP_MODS_KEEP_JOB_HOOKS");
        let off = quiet_job_hooks(said, keep.as_deref(), said("LARP_MODS_DISABLE_JOB_HOOKS").as_deref());
        if !off.is_empty() {
            tracing::info!(mods = ?clashing, disabled = ?off,
                "mods: CPU job hooks disabled for compatibility. Set LARP_MODS_KEEP_JOB_HOOKS=1 to keep them");
        } else if keep.as_deref().is_some_and(|v| v.trim() == "1") {
            tracing::info!(mods = ?clashing, "mods: CPU job hooks kept (LARP_MODS_KEEP_JOB_HOOKS=1)");
        }
        for name in off {
            // SAFETY: Windows guards its environment block; the switches are read later, when our changes go in.
            unsafe { std::env::set_var(name, "0") };
        }
    } else if !all.is_empty() {
        tracing::info!(mods = ?all, "mods: job-safe input mod loaded; CPU job hooks kept enabled");
    }
    let _ = LOADED.set(loaded);
}

/// To an error while the game starts: what of others' was loaded before it, if anything. (It need not be behind it.)
pub fn blamed(why: String) -> String {
    match LOADED.get() {
        Some(loaded) => with_mods(why, loaded),
        None => why,
    }
}

fn with_mods(why: String, loaded: &Loaded) -> String {
    let kinds = [("root proxies", &loaded.proxies), ("mods", &loaded.mods)];
    let named: Vec<String> = kinds.iter().filter(|(_, names)| !names.is_empty()).map(|(kind, names)| format!("{kind}: {}", names.join(", "))).collect();
    if named.is_empty() { why } else { format!("{why}. Loaded before failure ({})", named.join("; ")) }
}

/// Our changes that clash with most `.asi` mods. (Of Tequila's list `LARP_PHASE_AWARE_SPIN` is missing: there is no such change here.)
const JOB_HOOKS: &[&str] = &["LARP_JOB_FUTEX", "LARP_PC_JOB_LOOK", "LARP_TTAS_SPINFIX", "LARP_JOIN_WAKE", "LARP_JOINWAKE_5DF640", "LARP_SYSDEP_LINKED_RECHECK"];

/// Those that act only through another: to ask for the first keeps the second.
const JOB_HOOK_PARENTS: &[(&str, &str)] = &[("LARP_JOINWAKE_5DF640", "LARP_JOIN_WAKE")];

/// Which [`JOB_HOOKS`] a list names, with or without their `LARP_`, in any case. `None`: all of them (no list, an empty one, or `all`).
fn named_job_hooks(list: Option<&str>) -> Option<Vec<&'static str>> {
    let list = list.map(str::trim).filter(|l| !l.is_empty() && !l.eq_ignore_ascii_case("all"))?;
    let mut named = Vec::new();
    for item in list.split(',').map(str::trim).filter(|i| !i.is_empty()) {
        let bare = item.get(..5).filter(|p| p.eq_ignore_ascii_case("LARP_")).map_or(item, |_| &item[5..]);
        match JOB_HOOKS.iter().copied().find(|key| key[5..].eq_ignore_ascii_case(bare)) {
            Some(key) if !named.contains(&key) => named.push(key),
            Some(_) => {}
            None => tracing::warn!("mods: LARP_MODS_DISABLE_JOB_HOOKS names {item}, which is none of {}", JOB_HOOKS.join(", ")),
        }
    }
    Some(named)
}

fn asks_off(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
}

/// Which of [`JOB_HOOKS`] are left out because a mod is loaded: those the player did not set, unless all are kept (`keep`) or only some are to go
/// (`only`). `value` reads a switch.
fn quiet_job_hooks(value: impl Fn(&str) -> Option<String>, keep: Option<&str>, only: Option<&str>) -> Vec<&'static str> {
    if keep.is_some_and(|v| v.trim() == "1") {
        return Vec::new();
    }
    let given = |key: &str| value(key).filter(|v| !v.trim().is_empty());
    let mut needed: Vec<&'static str> = Vec::new();
    for &(child, parent) in JOB_HOOK_PARENTS {
        if !given(child).is_some_and(|v| !asks_off(&v)) {
            continue;
        }
        match given(parent) {
            None => needed.push(parent),
            Some(v) if asks_off(&v) => tracing::warn!("mods: {child} does nothing without {parent}, which is off"),
            Some(_) => {}
        }
    }
    let named = named_job_hooks(only);
    let goes = |key: &&'static str| given(key).is_none() && !needed.contains(key) && named.as_ref().is_none_or(|n| n.contains(key));
    JOB_HOOKS.iter().copied().filter(goes).collect()
}

/// Logs one mod event.
fn report(event: ModEvent) {
    match event {
        ModEvent::Loaded(dll) => {
            let name = file_stem(&dll);
            tracing::info!(mod_name = %name, path = %dll.display(), "mod loaded");
        }
        ModEvent::Failed(dll, code) => {
            let name = file_stem(&dll);
            let meaning = error_meaning(code).unwrap_or("Windows says no more");
            tracing::warn!(mod_name = %name, path = %dll.display(), error = code, "mod failed to load: {meaning}");
        }
        ModEvent::LeftToHost { asi, host } => {
            let name = file_stem(&asi);
            tracing::info!(mod_name = %name, path = %asi.display(), host = %host.display(), "mod left to its plugin host");
        }
        ModEvent::Disabled(dll) => {
            let name = file_stem(&dll);
            tracing::info!(mod_name = %name, path = %dll.display(), "mod skipped (disabled)");
        }
        ModEvent::Off(marker) => {
            tracing::info!(marker = %marker.display(), "mods: off");
        }
        ModEvent::Summary { loaded, failed, disabled } => {
            tracing::info!(loaded, failed, disabled, "mods summary");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{JOB_HOOKS, Loaded, ModEvent, dirs_of, error_meaning, load_folders, load_from, quiet_job_hooks, with_mods};
    use std::path::{Path, PathBuf};

    #[test]
    fn the_folders_are_tequilas_wherever_this_program_lies() {
        let below = dirs_of(None, Some(Path::new("root/bin/native")));
        assert_eq!(below, ["root/bin/mods", "root/bin/native/mods"].map(PathBuf::from));
        // Where `tequila.exe` would be: beside it is its own, once.
        let beside = dirs_of(Some("mine".into()), Some(Path::new("root/bin")));
        assert_eq!(beside, ["mine", "root/bin/mods"].map(PathBuf::from));
        assert!(dirs_of(None, None).is_empty());
    }

    #[test]
    fn what_lies_beside_tequila_is_found_from_the_folder_below_it() {
        let of = |program: &str, there: &[&str]| {
            let there: Vec<PathBuf> = there.iter().map(PathBuf::from).collect();
            super::beside_of(Path::new(program), "ultrawide", |dir| there.contains(&dir.to_owned()))
        };
        assert_eq!(of("bin/native", &[]), Path::new("bin/ultrawide"));
        assert_eq!(of("bin/native", &["bin/native/ultrawide"]), Path::new("bin/native/ultrawide"));
        assert_eq!(of("bin/native", &["bin/native/ultrawide", "bin/ultrawide"]), Path::new("bin/ultrawide"));
        assert_eq!(of("bin", &[]), Path::new("bin/ultrawide"));
    }

    #[test]
    fn a_mod_leaves_out_what_clashes_with_mods_and_no_more() {
        let env = |set: &'static [(&str, &str)]| move |name: &str| set.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string());
        assert_eq!(quiet_job_hooks(env(&[]), None, None), JOB_HOOKS);
        assert!(quiet_job_hooks(env(&[]), Some(" 1 "), None).is_empty());
        assert!(quiet_job_hooks(env(&[]), Some("1"), Some("all")).is_empty());
        assert!(quiet_job_hooks(env(&[]), Some("1"), Some("TTAS_SPINFIX")).is_empty());
        // One that the player set stays as it is set, and empty is not set.
        let off = quiet_job_hooks(env(&[("LARP_JOB_FUTEX", "1"), ("LARP_TTAS_SPINFIX", " ")]), None, None);
        assert!(!off.contains(&"LARP_JOB_FUTEX") && off.contains(&"LARP_TTAS_SPINFIX"));
        assert!(!quiet_job_hooks(env(&[("LARP_JOB_FUTEX", "0")]), None, None).contains(&"LARP_JOB_FUTEX"));
        // One that needs another keeps that too, unless the player says no.
        let off = quiet_job_hooks(env(&[("LARP_JOINWAKE_5DF640", "on")]), None, None);
        assert!(!off.contains(&"LARP_JOIN_WAKE") && !off.contains(&"LARP_JOINWAKE_5DF640") && off.len() == JOB_HOOKS.len() - 2);
        assert!(!quiet_job_hooks(env(&[("LARP_JOINWAKE_5DF640", "1"), ("LARP_JOIN_WAKE", "0")]), None, None).contains(&"LARP_JOIN_WAKE"));
        assert!(quiet_job_hooks(env(&[("LARP_JOINWAKE_5DF640", "off")]), None, None).contains(&"LARP_JOIN_WAKE"));
        // Only some.
        assert_eq!(quiet_job_hooks(env(&[]), None, Some(" ttas_spinfix , LARP_JOB_FUTEX,bogus,TTAS_SPINFIX ")), ["LARP_JOB_FUTEX", "LARP_TTAS_SPINFIX"]);
        assert_eq!(quiet_job_hooks(env(&[]), None, Some(" ALL ")), JOB_HOOKS);
        assert!(quiet_job_hooks(env(&[]), None, Some("bogus")).is_empty());
    }

    /// Every name in the list is one that something here reads.
    #[test]
    fn what_a_mod_leaves_out_is_there() {
        let read = [include_str!("engine/futex.rs"), include_str!("engine/joinwake.rs"), include_str!("engine/spins.rs"), include_str!("engine/jobs.rs")].concat();
        assert!(JOB_HOOKS.iter().all(|name| read.contains(&format!("var(\"{name}\")"))));
    }

    #[test]
    fn the_builtin_controls_stand_down_only_when_asked() {
        assert!(super::controls_wanted(None) && super::controls_wanted(Some("1")) && super::controls_wanted(Some("")));
        assert!(!super::controls_wanted(Some("0")) && !super::controls_wanted(Some(" OFF ")));
    }

    #[test]
    fn a_stale_controls_mod_is_skipped_once_the_builtin_one_is_loaded() {
        for name in ["native_input.dll", "NATIVE_INPUT.DLL", "congac_controls.dll"] {
            let path = Path::new("mods").join(name);
            assert!(super::is_superseded(&path, true), "{name}");
            assert!(!super::is_superseded(&path, false), "{name}");
        }
        assert!(!super::is_superseded(Path::new(r"mods\ViceHook.dll"), true));
    }

    #[test]
    fn external_input_mod_names_match_case_insensitively() {
        for name in ["native_input.dll", "NATIVE_INPUT.DLL", "TrueKeys.dll", "truekey.dll", "TrueKeys.ASI", "truekey.asi", "Native-TrueKeys.dll", "native_truekeys.dll"] {
            assert!(super::is_external_input_mod_name(name), "expected {name} to match");
        }
        assert!(!super::is_external_input_mod_name("worldsmith.dll"));
    }

    #[test]
    fn gameinput_lookup_requires_the_exact_ordinal_and_an_aligned_in_image_slot() {
        use larp_pe::{ImportEntry, ImportModule, ImportSymbol};
        let lookup = |dll: &str, symbol, iat_slot_rva| {
            let entries = vec![ImportEntry { symbol, iat_slot_rva }];
            super::gameinput_rva(&[ImportModule { dll: dll.into(), entries }], 0x2000)
        };
        let ordinal = ImportSymbol::Ordinal(1);
        assert_eq!(lookup("GameInput.DLL", ordinal.clone(), 0x1ff8), Some(0x1ff8));
        assert_eq!(lookup("notgameinput.dll", ordinal.clone(), 0x1000), None);
        assert_eq!(lookup("gameinput.dll", ImportSymbol::Ordinal(2), 0x1000), None);
        assert_eq!(lookup("gameinput.dll", ImportSymbol::Name { hint: 1, name: "#1".into() }, 0x1000), None);
        for invalid in [0, 0x1001, 0x2000, 0xffff_fff8] {
            assert_eq!(lookup("gameinput.dll", ordinal.clone(), invalid), None);
        }
    }

    #[test]
    fn an_error_at_the_start_names_root_proxies_and_mods_apart() {
        let said = |proxies: &[&str], mods: &[&str]| {
            let [proxies, mods] = [proxies, mods].map(|names| names.iter().map(|name| name.to_string()).collect());
            with_mods("it is another at +1".into(), &Loaded { proxies, mods })
        };
        assert_eq!(said(&[], &[]), "it is another at +1");
        assert_eq!(said(&["xinput1_4.dll"], &["a.dll", "b.asi"]), "it is another at +1. Loaded before failure (root proxies: xinput1_4.dll; mods: a.dll, b.asi)");
        assert_eq!(said(&["xinput1_4.dll", "winmm.dll"], &[]), "it is another at +1. Loaded before failure (root proxies: xinput1_4.dll, winmm.dll)");
        assert_eq!(said(&[], &["a.dll"]), "it is another at +1. Loaded before failure (mods: a.dll)");
    }

    fn run(folders: Vec<Vec<&str>>, fail: &[&str]) -> Vec<ModEvent> {
        let folders = folders.into_iter().map(|f| (Vec::new(), f.into_iter().map(PathBuf::from).collect())).collect();
        let mut events = Vec::new();
        load_folders(
            folders,
            |p| if fail.iter().any(|f| p.ends_with(f)) { Err(126) } else { Ok(()) },
            |e| events.push(e),
        );
        events
    }

    #[test]
    fn loads_dlls_and_asis_and_skips_duplicate_names() {
        let events = run(vec![vec!["a/menu.dll", "a/trainer.asi"], vec!["b/MENU.dll", "b/other.dll"]], &[]);
        assert_eq!(
            events,
            vec![
                ModEvent::Loaded("a/menu.dll".into()),
                ModEvent::Loaded("a/trainer.asi".into()),
                ModEvent::Loaded("b/other.dll".into()),
            ]
        );
    }

    #[test]
    fn asis_beside_vicehook_are_left_to_it_unless_it_fails() {
        let events = run(vec![vec!["m/x.asi", "m/ViceHook.dll"]], &[]);
        assert_eq!(
            events,
            vec![
                ModEvent::Loaded("m/ViceHook.dll".into()),
                ModEvent::LeftToHost { asi: "m/x.asi".into(), host: "m/ViceHook.dll".into() },
            ]
        );
        let events = run(vec![vec!["m/x.asi", "m/ViceHook.dll"]], &["ViceHook.dll"]);
        assert_eq!(
            events,
            vec![ModEvent::Failed("m/ViceHook.dll".into(), 126), ModEvent::Loaded("m/x.asi".into())]
        );
    }

    /// A temporary folder, removed when dropped.
    pub(super) struct Temp(pub(super) PathBuf);

    impl Temp {
        pub(super) fn new(test: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("tequila-mods-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }

        pub(super) fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn from(dirs: &[&Path], fail: &[&str]) -> Vec<ModEvent> {
        let dirs: Vec<PathBuf> = dirs.iter().map(|d| d.to_path_buf()).collect();
        let mut events = Vec::new();
        load_from(&dirs, false, |p| if fail.iter().any(|f| p.ends_with(f)) { Err(193) } else { Ok(()) }, |e| events.push(e));
        events
    }

    #[test]
    fn a_missing_or_empty_mods_folder_reports_nothing() {
        let temp = Temp::new("empty");
        assert_eq!(from(&[&temp.0.join("mods")], &[]), vec![]);
        temp.write("mods/readme.txt", "");
        temp.write("mods/load-order.txt", "gone.dll\n");
        std::fs::create_dir_all(temp.0.join("mods/disabled")).unwrap();
        assert_eq!(from(&[&temp.0.join("mods")], &[]), vec![]);
    }

    #[test]
    fn follows_the_load_order_skips_disabled_and_counts() {
        let temp = Temp::new("order");
        // (Two of the same bytes are one mod.)
        let a = temp.write("mods/a.dll", "a");
        let b = temp.write("mods/b.asi", "b");
        let c = temp.write("mods/c.dll", "c");
        let off = temp.write("mods/disabled/d.dll", "");
        temp.write("mods/removed/e.dll", "");
        temp.write("mods/load-order.txt", "# first\r\n\r\nC.DLL\r\nunknown.dll\r\nd.dll\r\nc.dll\r\n");
        assert_eq!(
            from(&[&temp.0.join("mods")], &["a.dll"]),
            vec![
                ModEvent::Loaded(c),
                ModEvent::Failed(a, 193),
                ModEvent::Loaded(b),
                ModEvent::Disabled(off),
                ModEvent::Summary { loaded: 2, failed: 1, disabled: 1 },
            ]
        );
    }

    #[test]
    fn homestead_goes_before_the_saved_order_of_its_own_folder_only() {
        let temp = Temp::new("homestead-order");
        for name in ["one/a.dll", "one/b.dll", "one/Homestead.dll", "two/0.dll", "two/homestead.dll"] {
            temp.write(name, name);
        }
        let file = temp.write("one/load-order.txt", "b.dll\na.dll\nhomestead.dll\n");
        let dirs = ["one", "two"].map(|dir| temp.0.join(dir));
        let loaded = |homestead_first| {
            let mut names = Vec::new();
            load_from(&dirs, homestead_first, |_| Ok(()), |e| if let ModEvent::Loaded(p) = e { names.push(p.file_name().unwrap().to_str().unwrap().to_owned()) });
            names
        };
        assert_eq!(loaded(false), ["b.dll", "a.dll", "Homestead.dll", "0.dll"]);
        assert_eq!(loaded(true), ["Homestead.dll", "b.dll", "a.dll", "0.dll"]);
        assert_eq!(std::fs::read_to_string(file).unwrap(), "b.dll\na.dll\nhomestead.dll\n");
        // It failed: the others are loaded all the same.
        assert_eq!(from(&[&dirs[0]], &["Homestead.dll"]).iter().filter(|e| matches!(e, ModEvent::Loaded(_))).count(), 2);
    }

    #[test]
    fn nested_launcher_mods_load_with_their_host_and_skip_proxies_and_support_libraries() {
        let temp = Temp::new("nested");
        for name in [
            "native_input.dll",
            "kerosene/bin/xinput1_4.dll",
            "kerosene/mods/Kerosene.asi",
            "kerosene/mods/ViceHook.dll",
            "kerosene/mods/Kerosene/settings.ini",
            "kerosene/sdl3/SDL3.dll",
            "menyooStuff/menyooConfig.ini",
            "old.disabled/x.dll",
        ] {
            temp.write(name, name);
        }
        let root = temp.0.clone();
        let dirs = super::expand_mod_folders(std::slice::from_ref(&root));
        assert_eq!(dirs[0], root);
        for sub in ["kerosene", "kerosene/bin", "kerosene/mods", "kerosene/sdl3", "menyooStuff"] {
            assert!(dirs.contains(&root.join(sub)), "missing {sub}");
        }
        assert!(!dirs.contains(&root.join("old.disabled")));
        let mut events = Vec::new();
        load_from(&dirs, false, |_| Ok(()), |e| events.push(e));
        let mods = root.join("kerosene/mods");
        assert_eq!(
            events,
            [
                ModEvent::Loaded(root.join("native_input.dll")),
                ModEvent::Loaded(mods.join("ViceHook.dll")),
                ModEvent::LeftToHost { asi: mods.join("Kerosene.asi"), host: mods.join("ViceHook.dll") },
                ModEvent::Summary { loaded: 2, failed: 0, disabled: 0 },
            ]
        );
    }

    #[test]
    fn the_host_program_is_congac_when_it_is_there() {
        let temp = Temp::new("root-exe");
        assert_eq!(super::root_exe(&temp.0), temp.0.join("tequila.exe"));
        temp.write("congac.exe", "");
        assert_eq!(super::root_exe(&temp.0), temp.0.join("congac.exe"));
    }

    #[test]
    fn the_off_marker_of_any_folder_turns_every_folder_off() {
        let temp = Temp::new("off");
        temp.write("one/a.dll", "");
        temp.write("two/b.dll", "");
        let marker = temp.write("two/all-off.txt", "");
        assert_eq!(from(&[&temp.0.join("one"), &temp.0.join("two")], &[]), vec![ModEvent::Off(marker)]);
    }

    #[test]
    fn names_the_usual_load_errors() {
        for code in [126, 127, 193] {
            assert!(error_meaning(code).is_some());
        }
        assert_eq!(error_meaning(5), None);
    }

    #[test]
    fn root_proxies_include_vise_xinput_and_classic_loaders() {
        for expected in ["xinput1_4.dll", "winmm.dll", "dinput8.dll", "version.dll"] {
            assert!(super::ROOT_PROXIES.contains(&expected), "missing {expected}");
        }
    }

    #[test]
    fn pe_compat_policy_skips_when_vise_present_unless_forced() {
        assert!(super::should_patch_pe_compat(None, false));
        assert!(!super::should_patch_pe_compat(None, true));
        assert!(super::should_patch_pe_compat(Some("auto"), false));
        assert!(!super::should_patch_pe_compat(Some("auto"), true));
        assert!(super::should_patch_pe_compat(Some("1"), true));
        assert!(!super::should_patch_pe_compat(Some("0"), false));
    }

    #[test]
    fn patch_pe_header_bytes_updates_entry_and_size_of_image() {
        let mut head = vec![0u8; 0x400];
        let e_lfanew: u32 = 0x100;
        head[0x3c..0x40].copy_from_slice(&e_lfanew.to_le_bytes());
        head[0x100..0x104].copy_from_slice(b"PE\0\0");
        super::patch_pe_header_bytes(&mut head, 0x1234_5000, 0x00ab_cdef).unwrap();
        assert_eq!(u32::from_le_bytes(head[0x128..0x12c].try_into().unwrap()), 0x00ab_cdef);
        assert_eq!(u32::from_le_bytes(head[0x150..0x154].try_into().unwrap()), 0x1234_5000);
        head[0x100..0x104].copy_from_slice(b"NOPE");
        assert!(super::patch_pe_header_bytes(&mut head, 1, 2).is_err());
    }

    #[test]
    fn patch_pe_size_of_image_restores_size_without_touching_entry_point() {
        let mut head = vec![0u8; 0x400];
        let e_lfanew: u32 = 0x100;
        head[0x3c..0x40].copy_from_slice(&e_lfanew.to_le_bytes());
        head[0x100..0x104].copy_from_slice(b"PE\0\0");
        super::patch_pe_header_bytes(&mut head, 0x0b06_d000, 0x00ab_cdef).unwrap();
        super::patch_pe_size_of_image_bytes(&mut head, 0x0b07_3000).unwrap();
        assert_eq!(u32::from_le_bytes(head[0x128..0x12c].try_into().unwrap()), 0x00ab_cdef);
        assert_eq!(u32::from_le_bytes(head[0x150..0x154].try_into().unwrap()), 0x0b07_3000);
        head[0x100..0x104].copy_from_slice(b"NOPE");
        assert!(super::patch_pe_size_of_image_bytes(&mut head, 0x0b07_3000).is_err());
    }
}
