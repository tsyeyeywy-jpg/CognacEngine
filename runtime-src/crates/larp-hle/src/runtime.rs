//! Process-wide state the implementations need.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

static MAIN_IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);

/// Records where the title's main image is mapped. The title expects
/// `GetModuleHandle(NULL)` and friends to return this, not our own exe.
pub fn set_main_image(base: usize) {
    MAIN_IMAGE_BASE.store(base, Ordering::Release);
}

pub fn main_image() -> Option<usize> {
    match MAIN_IMAGE_BASE.load(Ordering::Acquire) {
        0 => None,
        base => Some(base),
    }
}

/// The `SizeOfImage` of the image mapped at `base`.
pub(crate) fn image_size(base: usize) -> usize {
    // SAFETY: a mapped image keeps its headers: `e_lfanew` at 0x3c, and the
    // 64-bit optional header's `SizeOfImage` at NT headers + 0x50.
    unsafe {
        let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        ((nt + 0x50) as *const u32).read_unaligned() as usize
    }
}

/// Original file of each title image we mapped, by base address.
static IMAGE_PATHS: Mutex<Vec<(usize, PathBuf)>> = Mutex::new(Vec::new());

/// Records the file a title image was mapped from: the title asks for its
/// own path (`GetModuleFileName`) to find its data, and must not get our
/// cache copy.
pub fn set_image_path(base: usize, path: &Path) {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let mut paths = IMAGE_PATHS.lock().unwrap_or_else(|e| e.into_inner());
    paths.retain(|(b, _)| *b != base);
    paths.push((base, path));
}

/// Forgets a title image that was unmapped again.
pub fn forget_image(base: usize) {
    let mut paths = IMAGE_PATHS.lock().unwrap_or_else(|e| e.into_inner());
    paths.retain(|(b, _)| *b != base);
}

pub fn image_path(base: usize) -> Option<PathBuf> {
    let paths = IMAGE_PATHS.lock().unwrap_or_else(|e| e.into_inner());
    paths
        .iter()
        .find(|(b, _)| *b == base)
        .map(|(_, p)| p.clone())
}

/// The title image whose original file is called `file` (any case).
pub fn image_named(file: &str) -> Option<usize> {
    let paths = IMAGE_PATHS.lock().unwrap_or_else(|e| e.into_inner());
    paths
        .iter()
        .find(|(_, p)| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(file)))
        .map(|(b, _)| *b)
}

/// Maps a title DLL the title loads itself (`LoadLibrary`) and returns its
/// base; `Ok(None)` if `file` is not one of the title's DLLs.
pub type TitleDllLoader = Box<dyn Fn(&str) -> Result<Option<usize>, String> + Send + Sync>;

static TITLE_DLL_LOADER: std::sync::OnceLock<TitleDllLoader> = std::sync::OnceLock::new();

/// Set once, by whoever mapped the title (it knows the folders and the
/// resolver); later calls are ignored.
pub fn set_title_dll_loader(loader: TitleDllLoader) {
    let _ = TITLE_DLL_LOADER.set(loader);
}

pub fn load_title_dll(file: &str) -> Result<Option<usize>, String> {
    TITLE_DLL_LOADER.get().map_or(Ok(None), |load| load(file))
}

/// What the title's manifest (`MicrosoftGame.config` beside its executable)
/// says about it, and where its persistent local storage lives.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Title {
    pub id: u32,
    /// The store's product id (empty if the manifest has none).
    pub store_id: String,
    /// Persistent local storage: our folder for it and the title's quota.
    /// Game saves live beside it ([`Title::saves`]).
    pub storage: PathBuf,
    pub storage_bytes: u64,
}

impl Title {
    /// Id, store id and storage quota from the manifest (zero or empty
    /// where it has none); the storage folder is left for the caller.
    pub fn from_manifest(text: &str) -> Title {
        let elements = elements(text);
        let get = |path: &str| {
            elements
                .iter()
                .find(|(p, _)| p == path)
                .map(|(_, text)| text.as_str())
        };
        let id = get("Game/TitleId").and_then(|v| u32::from_str_radix(v, 16).ok());
        let storage_mb = get("Game/PersistentLocalStorage/SizeMB").and_then(|v| v.parse().ok());
        Title {
            id: id.unwrap_or(0),
            store_id: get("Game/StoreId").unwrap_or_default().to_owned(),
            storage: PathBuf::new(),
            storage_bytes: storage_mb.unwrap_or(0) << 20,
        }
    }

    /// Where game saves live: next to persistent local storage, under the
    /// data directory, never the cache.
    pub fn saves(&self) -> PathBuf {
        self.storage.with_file_name("saves")
    }

    /// The layer's settings file for the title (`crate::settings`): beside
    /// the saves.
    pub fn settings_file(&self) -> PathBuf {
        profile_path(&self.storage, std::env::var("COGNAC_CITY_FPS").ok().as_deref())
    }
}

// Select a sibling, never rewrite the ordinary settings to switch profile.
// Saves, caches and control mappings keep the same parent directory.
// `COGNAC_CITY_FPS=1` is the reduced city profile (settings-fps.ini);
// `COGNAC_CITY_FPS=quality` the city profile with the ordinary look
// (settings-quality.ini: in the 12 and 13 December runs the reduced one's
// frames took as long as the ordinary one's at the same draw counts, and it
// moved texture and detail switches closer to the camera);
// `COGNAC_CITY_FPS=ab` a copy the launcher of a measuring run makes of the
// quality one (settings-ab.ini), which that run's script of `set` steps
// writes as it changes options, so neither profile is written by it;
// `COGNAC_CITY_FPS=25` the quality one with two of the title's own costs
// lowered (settings-25.ini: ray-traced shadows of moving objects off, about
// 2 to 2.5 ms a frame in the 13 December measuring run, and the water
// reflection at the title's own 512x256 where the quality one has 1024x512).
// Anything else is the ordinary settings.ini.
fn profile_path(storage: &Path, profile: Option<&str>) -> PathBuf {
    let name = match profile.map(str::trim) {
        Some("1") => "settings-fps.ini",
        Some(p) if p.eq_ignore_ascii_case("quality") => "settings-quality.ini",
        Some(p) if p.eq_ignore_ascii_case("ab") => "settings-ab.ini",
        Some("25") => "settings-25.ini",
        _ => "settings.ini",
    };
    storage.with_file_name(name)
}

#[test]
fn fps_profile_has_an_isolated_settings_file() {
    let storage = Path::new("data/title/local");
    assert_eq!(profile_path(storage, None), Path::new("data/title/settings.ini"));
    assert_eq!(profile_path(storage, Some("0")), Path::new("data/title/settings.ini"));
    assert_eq!(profile_path(storage, Some("")), Path::new("data/title/settings.ini"));
    assert_eq!(profile_path(storage, Some("1")), Path::new("data/title/settings-fps.ini"));
    assert_eq!(profile_path(storage, Some(" 1 ")), Path::new("data/title/settings-fps.ini"));
}

#[test]
fn quality_profile_has_its_own_settings_file() {
    let storage = Path::new("data/title/local");
    assert_eq!(profile_path(storage, Some("quality")), Path::new("data/title/settings-quality.ini"));
    assert_eq!(profile_path(storage, Some("Quality")), Path::new("data/title/settings-quality.ini"));
    // Never the ordinary file nor the reduced one.
    assert_ne!(profile_path(storage, Some("quality")), profile_path(storage, None));
    assert_ne!(profile_path(storage, Some("quality")), profile_path(storage, Some("1")));
    // A value not known falls back to the ordinary settings, as before.
    assert_eq!(profile_path(storage, Some("fast")), Path::new("data/title/settings.ini"));
}

#[test]
fn a_measuring_run_writes_a_copy_of_its_own() {
    let storage = Path::new("data/title/local");
    assert_eq!(profile_path(storage, Some("ab")), Path::new("data/title/settings-ab.ini"));
    assert_eq!(profile_path(storage, Some("AB")), Path::new("data/title/settings-ab.ini"));
    for other in [None, Some("1"), Some("quality")] {
        assert_ne!(profile_path(storage, Some("ab")), profile_path(storage, other));
    }
}

#[test]
fn the_25_profile_has_its_own_settings_file() {
    let storage = Path::new("data/title/local");
    assert_eq!(profile_path(storage, Some("25")), Path::new("data/title/settings-25.ini"));
    assert_eq!(profile_path(storage, Some(" 25 ")), Path::new("data/title/settings-25.ini"));
    for other in [None, Some("1"), Some("quality"), Some("ab")] {
        assert_ne!(profile_path(storage, Some("25")), profile_path(storage, other));
    }
}

/// Each element of an XML text as its path from the root (`Game/TitleId`)
/// and its trimmed text up to the first child, the predefined entities
/// decoded; comments, CDATA sections, declarations and attributes are
/// skipped.
fn elements(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut path: Vec<&str> = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        rest = &rest[open..];
        let end = if rest.starts_with("<!--") {
            rest.find("-->").map(|e| e + 3)
        } else if rest.starts_with("<![CDATA[") {
            rest.find("]]>").map(|e| e + 3)
        } else {
            rest.find('>').map(|e| e + 1)
        };
        let Some(end) = end else { break };
        let tag = &rest[1..end - 1];
        rest = &rest[end..];
        if tag.starts_with(['!', '?']) {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            if let Some(at) = path.iter().rposition(|n| *n == name.trim()) {
                path.truncate(at);
            }
            continue;
        }
        let closed = tag.ends_with('/');
        let name = tag
            .trim_end_matches('/')
            .split_whitespace()
            .next()
            .unwrap_or("");
        path.push(name);
        let body = rest[..rest.find('<').unwrap_or(rest.len())].trim();
        let body = [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&apos;", "'"), ("&amp;", "&")]
            .iter()
            .fold(body.to_owned(), |b, (entity, c)| b.replace(entity, c));
        out.push((path.join("/"), body));
        if closed {
            path.pop();
        }
    }
    out
}

static TITLE: Mutex<Option<Title>> = Mutex::new(None);

pub fn set_title(title: Title) {
    *TITLE.lock().unwrap_or_else(|e| e.into_inner()) = Some(title);
}

/// The running title; the default (id 0, no storage) until set.
pub fn title() -> Title {
    TITLE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_default()
}

/// Gives the process the console's millisecond timers. Titles pace
/// themselves with short waits (the title's audio mixer sleeps
/// about 4 ms per 5.3 ms block) and cannot tune the timer on the console;
/// a desktop process waits in 15.6 ms ticks unless it asks for finer ones,
/// and Windows 11 drops that request while the window is hidden unless the
/// process opts out. A process in the background may also be run slower to save
/// power, as while the title gets ready behind another window; it opts out of
/// that as well. Process-wide, for the whole run.
pub fn use_console_timers() {
    opt_out_of_throttling(opt_out_of);
    // SAFETY: a plain process setting.
    unsafe { windows_sys::Win32::Media::timeBeginPeriod(1) };
}

/// Has `ask` opt out of both ways to slow the process down at once, or, where
/// Windows refuses that, of each alone: one older than 11 does not know the
/// timers' and refuses a call that names it. The timers come last: the title's
/// sound needs them.
///
/// Adapted from VODKA v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later),
/// crates/larp-hle/src/runtime.rs.
fn opt_out_of_throttling(mut ask: impl FnMut(u32) -> bool) {
    use windows_sys::Win32::System::Threading::{
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED as SPEED,
        PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION as TIMERS,
    };
    if !ask(SPEED | TIMERS) {
        ask(SPEED);
        ask(TIMERS);
    }
}

/// Opts the process out of the kinds of throttling in `kinds`; whether Windows
/// took it.
fn opt_out_of(kinds: u32) -> bool {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_STATE,
        ProcessPowerThrottling, SetProcessInformation,
    };
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: kinds,
        StateMask: 0,
    };
    // SAFETY: a plain process setting; `state` outlives the call.
    let taken = unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&raw const state).cast(),
            size_of_val(&state) as u32,
        )
    } != 0;
    if !taken {
        let e = std::io::Error::last_os_error();
        tracing::debug!("power saving: Windows did not take the process out of {kinds:#x}: {e}");
    }
    taken
}

#[cfg(test)]
#[test]
fn throttling_is_refused_as_a_whole_or_each_kind_alone() {
    use windows_sys::Win32::System::Threading::{
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED as SPEED,
        PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION as TIMERS,
    };
    let asked = |known: u32| {
        let mut calls = Vec::new();
        opt_out_of_throttling(|kinds| {
            calls.push(kinds);
            kinds & !known == 0
        });
        calls
    };
    assert_eq!(asked(SPEED | TIMERS), [SPEED | TIMERS]);
    // Windows 10 knows the speed alone.
    assert_eq!(asked(SPEED), [SPEED | TIMERS, SPEED, TIMERS]);
    assert_eq!(asked(0), [SPEED | TIMERS, SPEED, TIMERS]);
}

/// What the Windows this runs on has of it afterwards.
#[cfg(test)]
#[test]
fn the_process_is_out_of_throttling_for_good() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessInformation, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED as SPEED, PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling,
    };
    use_console_timers();
    let mut state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: 0,
        StateMask: 0,
    };
    // SAFETY: `state` is as large as said and outlives the call.
    let told = unsafe {
        GetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&raw mut state).cast(),
            size_of_val(&state) as u32,
        )
    } != 0;
    if told {
        assert_eq!((state.ControlMask & SPEED, state.StateMask), (SPEED, 0), "kinds {:#x}", state.ControlMask);
        println!("out of {:#x}", state.ControlMask);
    }
}
