//! Native mods: every `.dll` and `.asi` in the `mods` folder beside
//! `congac.exe` (and in each enabled `mods\<mod_id>\` subfolder, plus `CONGAC_MODS_DIR`
//! when set) is loaded before the title starts. `CONGAC_NO_MODS=1` turns it off.
//!
//! Congac PC Controls (`bin\congac_controls.dll` beside `congac.exe`) is part of Congac, not a mod: it is loaded first whenever
//! `NATIVE_INPUT` is not `0`, also with `CONGAC_NO_MODS=1` ([`load_builtin_controls`]), and a stale `mods\native_input.dll`
//! (the user-mod copy it replaces) is then skipped, so it never loads twice.
//!
//! `CONGAC_ULTRAWIDE=1` (the launcher's Ultrawide toggle) starts the built-in
//! VI-Ultrawide by outcome (github.com/outcome/VI-Ultrawide, crate
//! `larp-ultrawide`), its options in `ultrawide\uw-options.ini`. A 16:10
//! Resolution (`CONGAC_RESOLUTION=2560x1600`, ...), which the title's own
//! mode list lacks, starts its resolution, aspect and UI patches alone, at
//! that size.
//!
//! The `.asi` files beside a plugin host ([`ASI_HOSTS`], ViceHook) are left
//! to that host, which loads them itself once it has loaded; if it fails to
//! load, they are loaded here as without it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Plugin hosts that load the `.asi` files beside them themselves.
const ASI_HOSTS: &[&str] = &["vicehook.dll"];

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
}

/// Congac PC Controls, built in: `bin\congac_controls.dll` beside the executable.
const BUILTIN_CONTROLS: &str = "congac_controls.dll";

/// What a mods folder may still hold of Congac PC Controls (the old user-mod copy), skipped once [`BUILTIN_CONTROLS`] is loaded.
const SUPERSEDED_BY_BUILTIN: &[&str] = &["native_input.dll", BUILTIN_CONTROLS];

/// Whether `NATIVE_INPUT` (its value, if set) leaves Congac PC Controls on: anything but `0` / `off`.
fn controls_wanted(value: Option<&str>) -> bool {
    !value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off"))
}

/// Whether the lower-case file name `name`, in a mods folder, is a copy of Congac PC Controls that the built-in one stands for.
fn is_superseded(name: &str, builtin_loaded: bool) -> bool {
    builtin_loaded && SUPERSEDED_BY_BUILTIN.contains(&name)
}

/// Loads Congac PC Controls from `bin\` beside the executable, before any mod and whether mods are on or not, unless
/// `NATIVE_INPUT=0`. Whether it was loaded.
fn load_builtin_controls() -> bool {
    if !controls_wanted(std::env::var("NATIVE_INPUT").ok().as_deref()) {
        tracing::info!("Congac PC Controls: off (NATIVE_INPUT=0)");
        return false;
    }
    let Some(path) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("bin").join(BUILTIN_CONTROLS)))
        .filter(|path| path.is_file())
    else {
        return false;
    };
    match load_library(&path) {
        Ok(()) => {
            tracing::info!(path = %path.display(), "Congac PC Controls: built-in component loaded");
            true
        }
        Err(code) => {
            tracing::warn!(path = %path.display(), error = code, "Congac PC Controls: built-in component failed to load");
            eprintln!("Congac PC Controls did not load (Windows error {code}).");
            false
        }
    }
}

/// Proxy shims and support libraries skipped from direct mod loading inside `mods\`.
const SKIP_SUBDIR_DLLS: &[&str] = &["xinput1_4.dll", "winmm.dll", "dinput8.dll", "version.dll", "sdl3.dll"];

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
    unsafe {
        let _ = AddDllDirectory(wide.as_ptr());
    }
}

#[cfg(not(windows))]
fn add_dll_dir(_dir: &Path) {}

#[cfg(windows)]
fn load_library(path: &Path) -> Result<(), u32> {
    use std::os::windows::ffi::OsStrExt;
    const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x0000_0100;
    const LOAD_LIBRARY_SEARCH_USER_DIRS: u32 = 0x0000_0400;
    const LOAD_LIBRARY_SEARCH_DEFAULT_DIRS: u32 = 0x0000_1000;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut std::ffi::c_void, flags: u32) -> *mut std::ffi::c_void;
        fn LoadLibraryW(name: *const u16) -> *mut std::ffi::c_void;
        fn GetLastError() -> u32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // Search the mod's own directory and registered mod subdirectories first so companion DLLs
    // (e.g. `mods\<mod_id>\sdl3\SDL3.dll`) resolve cleanly without colliding with other mods.
    let mut handle = unsafe {
        LoadLibraryExW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_USER_DIRS | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
        )
    };
    if handle.is_null() {
        handle = unsafe { LoadLibraryW(wide.as_ptr()) };
    }
    if handle.is_null() {
        Err(unsafe { GetLastError() })
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn load_library(_path: &Path) -> Result<(), u32> {
    Err(0)
}

fn has_ext(path: &Path, ext: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn file_stem(path: &Path) -> String {
    path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Loads the mods of `folders` (each one's `.dll` and `.asi` files, the
/// folders in search order) with `load`, by file name within a folder, a file
/// name already seen in an earlier folder skipped, and tells `event` what
/// happened to each. In a folder with a plugin host, the `.asi` files wait
/// for the host's result: left to the host once it has loaded, else loaded
/// after it, as without a host.
fn load_folders(folders: Vec<Vec<PathBuf>>, mut load: impl FnMut(&Path) -> Result<(), u32>, mut event: impl FnMut(ModEvent)) {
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
    for mut files in folders {
        files.sort();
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

/// The folders mods are read from, in order: `CONGAC_MODS_DIR` when set, then
/// `mods` beside the executable; one folder named two ways (`.\mods`, another
/// case, a junction) is read once.
fn mod_dirs() -> Vec<PathBuf> {
    let named = std::env::var_os("CONGAC_MODS_DIR").filter(|v| !v.is_empty()).map(PathBuf::from);
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|d| d.join("mods")));
    let mut dirs = Vec::new();
    push_once(&mut dirs, named.into_iter().chain(beside));
    dirs
}

/// The identity of a folder: its canonical path, compared without case, or the
/// path as given when it does not exist.
fn folder_key(dir: &Path) -> String {
    std::fs::canonicalize(dir).unwrap_or_else(|_| dir.components().collect::<PathBuf>()).to_string_lossy().to_ascii_lowercase()
}

/// Appends each of `dirs` to `out` unless the same folder ([`folder_key`]) is there already.
fn push_once(out: &mut Vec<PathBuf>, dirs: impl IntoIterator<Item = PathBuf>) {
    let mut keys: HashSet<String> = out.iter().map(|d| folder_key(d)).collect();
    for dir in dirs {
        if keys.insert(folder_key(&dir)) {
            out.push(dir);
        }
    }
}

/// Drops, from `folders` in load order (each folder by file name, as
/// [`load_folders`] goes), every file whose bytes are those of an earlier one
/// under another name (`Menu.asi` and `Menu (1).asi`, a renamed second copy):
/// loaded twice, the same mod would run twice. `read` gives a file's bytes.
fn drop_identical(
    folders: &mut [Vec<PathBuf>],
    size: impl Fn(&Path) -> Option<u64>,
    read: impl Fn(&Path) -> Option<Vec<u8>>,
) -> Vec<PathBuf> {
    // Kept files by size: lower-case name, path, bytes once read (only files of a size met twice are read).
    let mut kept: std::collections::HashMap<u64, Vec<(String, PathBuf, Option<Vec<u8>>)>> = std::collections::HashMap::new();
    let mut dropped = Vec::new();
    for files in folders.iter_mut() {
        files.sort();
        files.retain(|path| {
            let Some(len) = size(path) else { return true };
            let name = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            let group = kept.entry(len).or_default();
            // A name met before is left to the name check in `load_folders`.
            if group.iter().any(|(n, ..)| *n == name) {
                return true;
            }
            let bytes = if group.is_empty() { None } else { read(path) };
            if let Some(bytes) = &bytes {
                for (_, earlier, cached) in group.iter_mut() {
                    if cached.is_none() {
                        *cached = read(earlier);
                    }
                    if cached.as_deref() == Some(bytes.as_slice()) {
                        dropped.push(path.clone());
                        return false;
                    }
                }
            }
            group.push((name, path.clone(), bytes));
            true
        });
    }
    dropped
}

/// Holds `playing` in the data folder (`CONGAC_DATA_DIR`) for as long as this
/// process lives, the lock Congac Native takes too: one game per data folder, so
/// no mod is ever loaded by two game processes at once. Waits a few seconds for
/// one that is ending; `false` when another game keeps it.
pub fn hold_instance() -> bool {
    use std::sync::OnceLock;
    static HELD: OnceLock<std::fs::File> = OnceLock::new();
    let Ok(cfg) = larp_core::Config::load() else { return true };
    let _ = std::fs::create_dir_all(&cfg.data_dir);
    let path = cfg.data_dir.join("playing");
    let began = std::time::Instant::now();
    loop {
        match take_lock(&path) {
            Ok(file) => {
                let _ = HELD.set(file);
                return true;
            }
            // Sharing violation (32) or access denied (5, one being deleted as its process ends).
            Err(e) if matches!(e.raw_os_error(), Some(32 | 5)) => {
                if began.elapsed() >= std::time::Duration::from_secs(8) {
                    tracing::warn!(path = %path.display(), "the title runs already with this data folder");
                    eprintln!("The title is running already with {} (close it first).", cfg.data_dir.display());
                    return false;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => {
                // (Nothing to do with another game, and no reason not to play.)
                tracing::warn!(path = %path.display(), error = %e, "could not tell whether the title runs already");
                return true;
            }
        }
    }
}

#[cfg(windows)]
fn take_lock(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(path)
}

#[cfg(not(windows))]
fn take_lock(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::File::create(path)
}

/// Starts the built-in VI-Ultrawide ([`larp_ultrawide`]) when
/// `CONGAC_ULTRAWIDE=1`, its options in `ultrawide\uw-options.ini` beside the
/// executable; or, for a Resolution the title does not list
/// ([`unlisted_resolution`], 16:10), only its resolution, aspect and UI
/// patches at that size, whatever the toggle says: the ini is not used
/// then, and the back-buffer block, heaps and page pool stay this layer's
/// (`hooks` capacities and `backbuffer_budget`, sized from that output).
/// `game_dir` is the title's folder (its version check).
pub fn start_ultrawide(game_dir: Option<&Path>) {
    let toggled = std::env::var("CONGAC_ULTRAWIDE").is_ok_and(|v| v.trim() == "1");
    let custom = unlisted_resolution();
    if !toggled && custom.is_none() {
        return;
    }
    let Some(dir) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|d| d.join("ultrawide"))) else {
        return;
    };
    let started = larp_ultrawide::start_at(dir, game_dir.map(Path::to_path_buf), custom);
    if started.patching && started.res.is_some() {
        // Asked at the title's first settings apply: whether the patches went
        // in, which the output size and the back-buffer budget follow.
        larp_hle::settings::any_size_patches(larp_ultrawide::settle);
    }
    let res = started.res.map_or("the title's own".to_string(), |(w, h)| format!("{w}x{h}"));
    tracing::info!(res = %res, patching = started.patching, toggled, hosted = custom.is_some(), "ultrawide on");
    match custom {
        Some(_) if toggled => eprintln!(
            "Resolution {res} is not one the title lists: its any-resolution patches (VI-Ultrawide by outcome) are on at that size; uw-options.ini is not used with a 16:10 Resolution."
        ),
        Some(_) => eprintln!(
            "Resolution {res} is not one the title lists: its any-resolution patches (VI-Ultrawide by outcome) are on at that size."
        ),
        None => eprintln!(
            "Ultrawide on (VI-Ultrawide by outcome): {res} resolution; options in {}.",
            started.ini.display()
        ),
    }
}

/// The Resolution option's size (`CONGAC_RESOLUTION`) when the title's own
/// mode list does not have it (the 16:10 sizes): those need
/// [`larp_ultrawide`]'s any-resolution patches, which this then starts
/// with that size whatever the Ultrawide toggle says.
fn unlisted_resolution() -> Option<(u32, u32)> {
    let text = std::env::var("CONGAC_RESOLUTION").ok()?;
    let (w, h) = larp_game::settings::output_choice(&text)?;
    (!larp_game::settings::title_lists(w, h)).then_some((w, h))
}

/// Loads the `.dll` and `.asi` mods from top-level `mods\` and enabled nested
/// subdirectories (up to depth 4, e.g. `mods\<mod_id>\mods\`), unless `CONGAC_NO_MODS=1`.
pub fn load_mods() {
    // Part of Congac, not a mod: before them, and whatever turns them off.
    let builtin_controls = load_builtin_controls();
    if std::env::var("CONGAC_NO_MODS").is_ok_and(|v| v.trim() == "1") {
        tracing::info!("mods: off (CONGAC_NO_MODS=1)");
        return;
    }
    fn collect_subdirs(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        if depth == 0 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut subdirs: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                if !p.is_dir() {
                    return false;
                }
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default();
                !name.is_empty()
                    && !name.starts_with('.')
                    && !name.ends_with(".disabled")
                    && !name.contains("backup")
                    && name != "disabled"
                    && name != "removed"
            })
            .collect();
        subdirs.sort();
        for sub in subdirs {
            out.push(sub.clone());
            collect_subdirs(&sub, depth - 1, out);
        }
    }

    // Each folder once, also where one mods root lies inside another.
    let mut scan_dirs = Vec::new();
    for root in mod_dirs() {
        let mut found = vec![root.clone()];
        collect_subdirs(&root, 4, &mut found);
        push_once(&mut scan_dirs, found);
    }
    for dir in &scan_dirs {
        add_dll_dir(dir);
    }
    let mut folders: Vec<Vec<PathBuf>> = scan_dirs
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    if !p.is_file() || !(has_ext(p, "dll") || has_ext(p, "asi")) {
                        return false;
                    }
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_ascii_lowercase())
                        .unwrap_or_default();
                    if is_superseded(&name, builtin_controls) {
                        tracing::info!(path = %p.display(), "mods: skipped, Congac PC Controls is built in (bin\\congac_controls.dll)");
                        return false;
                    }
                    !SKIP_SUBDIR_DLLS.contains(&name.as_str())
                })
                .collect()
        })
        .filter(|files: &Vec<PathBuf>| !files.is_empty())
        .collect();
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
    for path in drop_identical(&mut folders, size, |p| std::fs::read(p).ok()) {
        tracing::info!(path = %path.display(), "mods: skipped, the same file is loaded already under another name");
        eprintln!("Mod {} skipped: the same file is loaded already under another name.", file_stem(&path));
    }
    load_folders(folders, load_library, |event| match event {
        ModEvent::Loaded(dll) => {
            let name = file_stem(&dll);
            tracing::info!(mod_name = %name, path = %dll.display(), "mod loaded");
            eprintln!("Mod {name} loaded ({}).", dll.display());
        }
        ModEvent::Failed(dll, code) => {
            let name = file_stem(&dll);
            tracing::warn!(mod_name = %name, path = %dll.display(), error = code, "mod failed to load");
            eprintln!("Mod {name} did not load (Windows error {code}): running without it.");
        }
        ModEvent::LeftToHost { asi, host } => {
            let name = file_stem(&asi);
            let host_file = host.file_name().unwrap_or_default().to_string_lossy();
            tracing::info!(mod_name = %name, path = %asi.display(), host = %host.display(), "mod left to its plugin host");
            eprintln!("Mod {name}: left to {host_file}, which loads the .asi files beside it.");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{ModEvent, controls_wanted, drop_identical, is_superseded, load_folders, push_once};
    use std::path::PathBuf;

    #[test]
    fn the_builtin_controls_stand_down_only_when_asked() {
        assert!(controls_wanted(None) && controls_wanted(Some("1")) && controls_wanted(Some("")));
        assert!(!controls_wanted(Some("0")) && !controls_wanted(Some(" OFF ")));
    }

    #[test]
    fn a_stale_controls_mod_is_skipped_once_the_builtin_one_is_loaded() {
        assert!(is_superseded("native_input.dll", true) && is_superseded("congac_controls.dll", true));
        assert!(!is_superseded("native_input.dll", false) && !is_superseded("vicehook.dll", true));
    }

    fn run(folders: Vec<Vec<&str>>, fail: &[&str]) -> Vec<ModEvent> {
        let folders = folders.into_iter().map(|f| f.into_iter().map(PathBuf::from).collect()).collect();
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

    #[test]
    fn a_renamed_second_copy_is_dropped_and_a_same_named_one_left_to_the_name_check() {
        let bytes = |p: &std::path::Path| -> Option<Vec<u8>> {
            let name = p.file_name()?.to_string_lossy().to_ascii_lowercase();
            Some(match name.as_str() {
                "menu.asi" | "menu (1).asi" | "copy.dll" => b"MENU".to_vec(),
                "other.dll" => b"OTHR".to_vec(),
                _ => b"XXXX".to_vec(),
            })
        };
        let size = |p: &std::path::Path| bytes(p).map(|b| b.len() as u64);
        let mut folders: Vec<Vec<PathBuf>> = vec![
            vec!["a/menu.asi".into(), "a/other.dll".into()],
            vec!["b/Menu (1).asi".into(), "b/MENU.asi".into(), "b/copy.dll".into(), "b/z.dll".into()],
        ];
        let dropped = drop_identical(&mut folders, size, bytes);
        assert_eq!(dropped, vec![PathBuf::from("b/Menu (1).asi"), PathBuf::from("b/copy.dll")]);
        assert_eq!(folders[0], vec![PathBuf::from("a/menu.asi"), PathBuf::from("a/other.dll")]);
        assert_eq!(folders[1], vec![PathBuf::from("b/MENU.asi"), PathBuf::from("b/z.dll")]);
    }

    #[test]
    fn one_folder_named_two_ways_is_read_once() {
        let here = std::env::temp_dir().join(format!("congac-mods-once-{}", std::process::id()));
        std::fs::create_dir_all(here.join("mods")).unwrap();
        let mut dirs = Vec::new();
        push_once(&mut dirs, [here.join("mods"), here.join(".").join("MODS"), here.join("mods").join("..").join("mods")]);
        let _ = std::fs::remove_dir_all(&here);
        assert_eq!(dirs, vec![here.join("mods")]);
    }
}
