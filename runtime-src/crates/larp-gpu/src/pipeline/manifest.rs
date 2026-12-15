//! The warm manifest: for each title pipeline made in an earlier run of the
//! same build, the name of its blob on disk (`super::blobs::name`), so that a
//! start after the first passes over a pipeline made only for its blob
//! (`super::make`, `Pending::make`) without translating its shaders or
//! describing its host pipeline (`HostPipeline::new`) to learn that name.
//!
//! A blob's name is a hash of the host description, which follows from the
//! title pipeline's key only for one build of everything between them: the
//! executable (translator, root signatures, the host's description of the
//! state), the translation's settings ([`translation_settings`]), the
//! shader replacements, the driver, the static samplers' places
//! (`super::samplers`), the host's D3D12 runtime and the environment's
//! switches. A hash of all of them ([`Parts`]) names the file and stands in
//! it; a file of another identity is not read. A name
//! with this run's own sampler places is never kept ([`note`]). A pipeline
//! passed over by the manifest still has its blob checked on disk
//! (`super::blobs::on_disk`), so a missing or deleted blob is made as before.
//!
//! Each identity has a file of its own, `warm-manifest-v2-<identity>.bin`
//! beside the blobs, and the [`KEEP_MANIFESTS`] used last are kept
//! ([`trim_manifests`]). With one file for all, two builds or two output
//! sizes run in turn (any A/B) each replaced the other's: 42 of 48 starts
//! recorded on one PC found another's and described all 80,000 again.
//!
//! The file: [`MAGIC`], the identity (32 bytes), records of 32 bytes in the
//! order of their keys, each once (the title pipeline's key and its blob's
//! name, 16 bytes each, both 32 hex digits), then the BLAKE3 hash of all
//! before it. One that is torn or damaged anywhere is not used at all. It is
//! written whole, to a temporary name renamed over it, by whoever saves the
//! list of creations (`super::blobs::save_created`), when something changed;
//! the temporary file of a process killed meanwhile is removed by a later
//! start ([`sweep_temporaries`]).
//!
//! `warm-manifest-v1.bin`, the one file of the builds before, is read for an
//! identity that has no whole file of its own, if it is that identity's (the
//! executable's hash is in it, so never for a new build), and is neither
//! written nor removed: an earlier build started again finds it as it was.
//!
//! The files by identity, their form and their number are adapted from VODKA
//! v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later),
//! crates/larp-gpu/src/pipeline/manifest.rs, which credits LarpCity
//! (gamingwithhomie69/larpcity) for the manifest and wh0am-i
//! (skuza-oss/vodka#1314) for its storage by identity.
//!
//! `COGNAC_WARM_MANIFEST` (read as `larp_core::switch::word_in` reads a word):
//! unset, empty, `1`, `on`, `true` or `yes` on; `0`, `off`, `false` or `no`
//! off; `verify` makes each pipeline the manifest would pass over anyway and
//! warns of an entry whose name differs. Any other value warns and is on. Off
//! with the blobs off (`COGNAC_PIPELINE_BLOBS=0`) or kept in process.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Once, OnceLock};
use std::time::{Duration, SystemTime};

/// A manifest's name: this, its identity in hex digits and [`FILE_SUFFIX`].
const FILE_PREFIX: &str = "warm-manifest-v2-";
const FILE_SUFFIX: &str = ".bin";
const MAGIC: &[u8; 8] = b"VICMAN02";
/// How many identities' files are kept, this run's among them: some 3 MB
/// each, and every build and setting tried leaves one.
const KEEP_MANIFESTS: usize = 8;
/// The one file of the builds before [`FILE_PREFIX`], and its magic.
const OLD_FILE: &str = "warm-manifest-v1.bin";
const OLD_MAGIC: &[u8; 8] = b"VICMAN01";
/// The first of the identity's parts: a change of what a name follows from
/// changes it. (Not the file's form: [`MAGIC`] says that, and an identity's
/// [`OLD_FILE`] stays its own.)
const VERSION: &[u8] = b"warm-manifest-v1";
const IDENTITY: usize = 32;
const HEADER: usize = MAGIC.len() + IDENTITY;
const RECORD: usize = 32;
/// How long after its last write a temporary file is a killed process's
/// ([`sweep_temporaries`]): one is written in well under a second.
const TEMPORARY_AGE: Duration = Duration::from_secs(3600);

/// Variables of these names change nothing a blob's name follows from:
/// runtime knobs, logging, stall and crash diagnostics, and this switch
/// itself.
const RUNTIME_ONLY: &[&str] = &[
    "COGNAC_PRELOAD",
    "COGNAC_KEEP_GRAPHICS_PIPELINES",
    "COGNAC_KEEP_DRAWN_PIPELINES",
    "COGNAC_KEEP_DRAWN_SIBLINGS",
    "COGNAC_KEEP_WORLD_LOAD",
    "COGNAC_QUAD_PREWARM",
    "COGNAC_QUAD_VARIANT_WAIT",
    "COGNAC_PIPELINE_WAIT_MS",
    "COGNAC_PIPELINE_CAP",
    "COGNAC_PIPELINE_HOLD_PRIORITY",
    "COGNAC_PIPELINE_BLOBS_MEMORY_MB",
    "COGNAC_WORKER_STACK_MB",
    "COGNAC_LOG",
    "COGNAC_CARD_TIMES",
    "COGNAC_FAULT_SITES",
    // Measuring switches and draw-time choices of this branch: none changes
    // a host description (`COGNAC_ANISOTROPY` reaches heap samplers only).
    "COGNAC_FRAME_TIMES",
    "COGNAC_OPT_CONSTANTS_16",
    "COGNAC_OPT_COPY_EARLY",
    "COGNAC_OPT_MIPS_EARLY",
    "COGNAC_OPT_DRAIN_PARALLEL",
    "COGNAC_SUBMIT_STAGES",
    "COGNAC_CAPTURE_FULL",
    "COGNAC_ANISOTROPY",
    // Where the alias pool's host copies lie (`crate::cardmem::share_pool`):
    // resources' memory, never a pipeline's description.
    "COGNAC_ALIAS_SHARE",
    "COGNAC_TRACY_FINE",
    "COGNAC_TRACY_WAIT",
    "COGNAC_WARM_MANIFEST",
    "COGNAC_TITLE_TEXTURES_IN_HEAPS",
    "COGNAC_STALL_S",
    "COGNAC_HITCH_MS",
    "COGNAC_STACKS",
    "COGNAC_STACKS_AT_KILL",
    "COGNAC_TITLE_WATCHDOG",
    // How long the title memory's views grow (`larp_hle` xmem): memory, never a pipeline.
    "COGNAC_TITLE_VIEW_PAGES",
    // How much free streamed memory stays committed (`crate::pager`): memory, never a pipeline.
    "COGNAC_STREAM_WARM_MB",
    // The PC's memory again: loaded textures' pages kept or given up
    // (`crate::streamed`), the write-combined heap's warm pages
    // (`crate::wcdemand`), the kept mips' cap (`crate::mips`) and the PC
    // heaps kept as spares (`crate::heaps`).
    "COGNAC_STREAM_GIVE_UP",
    "COGNAC_WC_WARM_MB",
    "COGNAC_KEPT_MIPS_MB",
    "COGNAC_PC_HEAP_SPARES",
    "COGNAC_OPT_IDLE_HEAPS",
    // The upscaler and the picture's way out: the render size (the title's
    // targets, whose sizes no description holds), the DLSS preset, the
    // sharpening after it, frame generation's swap chain, the window mode.
    "COGNAC_UPSCALER_SCALE",
    "COGNAC_DLSS_PRESET",
    "COGNAC_SHARPENING",
    "COGNAC_CITY_DETAIL", // Separate post-DLSS pipeline, outside the title PSO cache.
    "COGNAC_FRAME_GENERATION",
    "COGNAC_DISPLAY_MODE",
    // Pacing, latency and the mouse camera: when a frame begins and how
    // input is read (`larp_hle` settings and `mousehook`, `crate::frame`,
    // `crate::reflex`), never a pipeline. An A/B of one of them kept no
    // manifest before, and described every pipeline again at its start.
    "COGNAC_FRAME_RATE",
    "COGNAC_EVEN_PACING",
    "COGNAC_VSYNC",
    "COGNAC_NO_TEARING",
    "COGNAC_REFLEX",
    "COGNAC_REFLEX_SLEEP",
    "COGNAC_CONTROLS",
    "COGNAC_PROMPTS",
    "COGNAC_DS_TRIGGERS",
    "COGNAC_MOUSE_CAMERA",
    "COGNAC_MOUSE_CAMERA_SENS",
    "COGNAC_MOUSE_RAW_THREAD",
    // Whether the title's limit on the camera's turn between two frames, and
    // with it the short motion vectors of quick turns, stays (`larp` hooks
    // `turn_limit`): title code, never a pipeline.
    "COGNAC_TURN_LIMIT",
    // Whether the mods beside Cognac.exe are loaded (`larp` mods): they hook
    // the title's scripts, never a pipeline. The A/B of a run without them
    // (`series-s-quality-1080p.cmd clean`) keeps the warm manifest.
    "COGNAC_NO_MODS",
    // The present's scaling to a full-screen window (`crate::host`
    // `window_fit`): the swap chain's size, never a pipeline.
    "COGNAC_WINDOW_UPSCALE",
    // The menu's start options: `larp`'s `menu_choices` sets a variable for
    // each before anything here runs, so a panel moved to another corner in
    // F10 was another identity at the next start. The pads' motors and
    // lights, the performance panel, the advisor, the picture's stretch, and
    // frame generation's way out with the library that lets it through. (The
    // rows of `larp_game::settings` are no variables: the layer reads the
    // ones that win over a row and never sets one.)
    "COGNAC_DS_TRIGGER_STRENGTH",
    "COGNAC_DS_LIGHTBAR",
    "COGNAC_DS_HAPTICS",
    "COGNAC_HAPTICS_GAIN_DB",
    "COGNAC_PERF_OVERLAY",
    "COGNAC_PANEL_CORNER",
    "COGNAC_PANEL_OPACITY",
    "COGNAC_PANEL_SMALL_DETAIL",
    "COGNAC_PANEL_SCALE",
    "COGNAC_PANEL_COLOR",
    "COGNAC_NO_ADVISOR",
    "COGNAC_STRETCH",
    "COGNAC_FG_BACKEND",
    // Where it has the card report another name, the blobs' folder is
    // another one, and that is in the identity.
    "COGNAC_MFG_UNLOCKER",
    // Which library makes the generated frames, behind the title's own.
    "COGNAC_FRAME_GENERATOR",
    // The title's world and its threads: the weather, the time of day (`larp_hle`
    // weather), how many threads record its lists and whether its dispatches
    // go to a compute queue (`larp` subrender). The same pipelines, set on
    // another list or under another sky.
    "COGNAC_WEATHER_FIX",
    "COGNAC_WEATHER",
    "COGNAC_TIME_OF_DAY",
    "COGNAC_SUBRENDER_WORKERS",
    "COGNAC_ASYNC_COMPUTE",
    // What the launch script says of a start without the experimental
    // features (what it turns off with it counts by itself).
    "COGNAC_SAFE_MODE",
    // Captures for looking at, the read buffers' cap and who lets go of the
    // submissions' memory: never a pipeline.
    "COGNAC_CAPTURE_WORLD",
    "COGNAC_CAPTURE_WORLD_EVERY",
    "COGNAC_MIP_POOL_MB",
    "COGNAC_OPT_RELEASE_HELD",
];
/// Nor do those with these prefixes.
const RUNTIME_ONLY_PREFIXES: [&str; 2] = ["COGNAC_PRELOAD_", "COGNAC_LOG_"];
/// Nor do these folders and files, which say where larp keeps or finds
/// things outside the title's pipelines: its data, the blobs' folder (which
/// is in the identity as the folder itself), captures, the input script,
/// controls, and the upscaler, frame generation and pad libraries. Moving
/// one, or only quoting it differently, changed the hash and kept no
/// manifest before (the paths themselves are still read by their own code,
/// with its own rules). Not
/// `COGNAC_SHADER_REPLACE`, whose replacements a description is made from, nor
/// `COGNAC_GAME_DIR`, the title itself.
const PLACES: [&str; 12] = [
    "COGNAC_INPUT_LIVE",
    "COGNAC_DATA_DIR",
    "COGNAC_CACHE_DIR",
    "COGNAC_CAPTURE",
    "COGNAC_INPUT_SCRIPT",
    "COGNAC_CONTROLS_INI",
    "COGNAC_DLSS_PATH",
    "COGNAC_FSR_PATH",
    "COGNAC_DITTOSR_PATH",
    "COGNAC_STREAMLINE_DIR",
    "COGNAC_SDL_PATH",
    "COGNAC_MFG_UNLOCKER_DLL",
];

/// `COGNAC_WARM_MANIFEST`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    On,
    Verify,
}

/// The words `COGNAC_WARM_MANIFEST` takes.
const WORDS: [&str; 9] = ["0", "off", "false", "no", "1", "on", "true", "yes", "verify"];

/// `COGNAC_WARM_MANIFEST`'s mode: on unless an off word or `verify`; a value
/// that is none of [`WORDS`] warns (`larp_core::switch::word_in`) and is on.
fn parse_mode(value: Option<&OsStr>) -> Mode {
    match larp_core::switch::word_in("COGNAC_WARM_MANIFEST", value, &WORDS) {
        Some("0" | "off" | "false" | "no") => Mode::Off,
        Some("verify") => Mode::Verify,
        _ => Mode::On,
    }
}

/// What `Pending::make` does with a pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Warm {
    /// Describes and makes it as without a manifest (`blobs::unless_on_disk`).
    Normal,
    /// Passes it over: its blob is on disk under the name the manifest has.
    Skip,
    /// Describes it as without a manifest and checks the name against it.
    Verify,
}

/// What `Pending::make` does with a pipeline made only for its blob
/// (`warming`), given whether the manifest has a name for it (`listed`) and
/// whether a blob of that name is on disk.
pub(crate) fn warm_decision(mode: Mode, warming: bool, listed: bool, on_disk: bool) -> Warm {
    if !warming || !listed || !on_disk {
        return Warm::Normal;
    }
    match mode {
        Mode::Off => Warm::Normal,
        Mode::On => Warm::Skip,
        Mode::Verify => Warm::Verify,
    }
}

/// Pipelines passed over by the manifest, and entries `verify` found wrong.
pub(crate) static SKIPPED: AtomicU64 = AtomicU64::new(0);
pub(crate) static MISMATCHED: AtomicU64 = AtomicU64::new(0);

type Entries = HashMap<[u8; 16], [u8; 16]>;

struct Loaded {
    mode: Mode,
    path: PathBuf,
    identity: [u8; IDENTITY],
    state: Mutex<State>,
    /// The files past [`KEEP_MANIFESTS`] are looked for once a run, after
    /// the first write.
    trimmed: Once,
}

#[derive(Default)]
struct State {
    entries: Entries,
    /// Changed since the file was read or written.
    dirty: bool,
    /// The last write failed and nothing changed since ([`waits`]).
    failed: bool,
}

impl State {
    fn changed(&mut self) {
        (self.dirty, self.failed) = (true, false);
    }

    /// Whether it is worth a save of its own ([`waiting`]). Not again for a
    /// write that failed: a full disk would be tried, and said in the log,
    /// every 20 s; the next change or the next save for another reason tries
    /// it once more.
    fn waits(&self) -> bool {
        self.dirty && !self.failed
    }
}

static MANIFEST: OnceLock<Loaded> = OnceLock::new();
/// One save at a time, in the order their contents were taken.
static FLUSHING: Mutex<()> = Mutex::new(());

fn state(loaded: &Loaded) -> std::sync::MutexGuard<'_, State> {
    loaded.state.lock().unwrap_or_else(|e| e.into_inner())
}

/// Reads the manifest of this build, if it is on (`make::listed`, before
/// the listed pipelines are queued; until then every pipeline is made as
/// without one). Hashes the executable, on the calling thread.
pub(crate) fn load() {
    if MANIFEST.get().is_some() {
        return;
    }
    let mode = parse_mode(std::env::var_os("COGNAC_WARM_MANIFEST").as_deref());
    if mode == Mode::Off {
        tracing::info!("pipeline warm manifest: off (COGNAC_WARM_MANIFEST)");
        return;
    }
    let Some(dir) = super::blobs::entries_dir() else {
        tracing::debug!("pipeline warm manifest: off, the pipelines' blobs are not kept on disk");
        return;
    };
    let began = std::time::Instant::now();
    let Some(identity) = identity_now(dir) else { return };
    let (loaded, found) = load_from(dir, identity, mode);
    let count = state(&loaded).entries.len();
    if MANIFEST.set(loaded).is_err() {
        return;
    }
    sweep_temporaries(dir, SystemTime::now());
    let ms = began.elapsed().as_millis() as u64;
    if count > 0 {
        tracing::info!(entries = count, ?mode, ms, file = found, "pipeline warm manifest: loaded, pipelines with a blob on disk are passed over undescribed");
    } else {
        // Every pipeline is then described again: say so where a release
        // build's log shows it.
        tracing::info!(
            ?mode,
            ms,
            file = found,
            others_kept = manifests(dir).len(),
            "pipeline warm manifest: none for this build, driver and the settings a pipeline depends on; every listed \
             pipeline is described at this start, and passed over from the next one like it"
        );
    }
}

/// The file of the manifest of `identity` in `dir`.
fn manifest_path(dir: &Path, identity: &[u8; IDENTITY]) -> PathBuf {
    dir.join(format!("{FILE_PREFIX}{}{FILE_SUFFIX}", blake3::Hash::from_bytes(*identity).to_hex()))
}

/// The manifest of `identity` in `dir`, with what was found of it: its own
/// file, else what [`OLD_FILE`] holds of the same identity (written under
/// its own name at the next save), else none.
fn load_from(dir: &Path, identity: [u8; IDENTITY], mode: Mode) -> (Loaded, &'static str) {
    let path = manifest_path(dir, &identity);
    let own = match std::fs::read(&path) {
        Ok(bytes) => decode(&bytes, &identity).ok_or("damaged"),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err("none"),
        Err(e) => {
            tracing::warn!(error = %e, path = %path.display(), "pipeline warm manifest: not read, written anew");
            Err("unreadable")
        }
    };
    let mut kept = State::default();
    let found = match own {
        Ok(entries) => {
            // Used now: a start that changes nothing writes nothing, and
            // the files used last are the ones kept ([`trim_manifests`]).
            // One that cannot be written is used all the same.
            if let Ok(file) = File::options().write(true).open(&path) {
                let _ = file.set_modified(SystemTime::now());
            }
            kept.entries = entries;
            "its own"
        }
        Err(why) => match std::fs::read(dir.join(OLD_FILE)).ok().and_then(|bytes| decode_old(&bytes, &identity)) {
            Some(entries) => {
                kept.entries = entries;
                kept.changed();
                "the one file of earlier builds"
            }
            None => why,
        },
    };
    (Loaded { mode, path, identity, state: Mutex::new(kept), trimmed: Once::new() }, found)
}

/// The manifests in `dir`, whatever they hold: when each was written or last
/// used, its file and the identity it is named for. Not [`OLD_FILE`], and
/// nothing not named as [`manifest_path`] names one.
fn manifests(dir: &Path) -> Vec<(SystemTime, PathBuf, [u8; IDENTITY])> {
    let Ok(files) = std::fs::read_dir(dir) else { return Vec::new() };
    files
        .flatten()
        .filter_map(|file| {
            let name = file.file_name();
            let hex = name.to_str()?.strip_prefix(FILE_PREFIX)?.strip_suffix(FILE_SUFFIX)?;
            let identity = *blake3::Hash::from_hex(hex).ok()?.as_bytes();
            let path = file.path();
            let meta = file.metadata().ok()?;
            if !meta.is_file() || path != manifest_path(dir, &identity) {
                return None;
            }
            Some((meta.modified().ok()?, path, identity))
        })
        .collect()
}

/// Removes the manifests past the [`KEEP_MANIFESTS`] used last, `current`
/// the first of them whatever its time. Only files whose header is the one
/// their name says: anything else under such a name is not ours to remove.
fn trim_manifests(current: &Path) {
    let Some(dir) = current.parent() else { return };
    let mut others = manifests(dir);
    others.retain(|(_, path, _)| path != current);
    if others.len() < KEEP_MANIFESTS {
        return;
    }
    others.sort_unstable();
    let mut kept = 1;
    for (used, path, identity) in others.into_iter().rev() {
        let mut header = [0; HEADER];
        let read = File::open(&path).and_then(|mut file| file.read_exact(&mut header));
        if read.is_err() || !header.starts_with(MAGIC) || header[MAGIC.len()..] != identity {
            continue;
        }
        if kept < KEEP_MANIFESTS {
            kept += 1;
            continue;
        }
        // One another process has used since the folder was read stays.
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.modified().ok() == Some(used)) {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Whether `name` is a temporary file of [`write_whole`], of this form or of
/// [`OLD_FILE`]'s: the manifest's name with the writing process's id and
/// `.tmp` in place of its end.
fn is_temporary(name: &str) -> bool {
    let Some((manifest, process)) = name.strip_suffix(".tmp").and_then(|name| name.rsplit_once('.')) else {
        return false;
    };
    let ours = match manifest.strip_prefix(FILE_PREFIX) {
        Some(hex) => blake3::Hash::from_hex(hex).is_ok(),
        None => OLD_FILE.strip_suffix(FILE_SUFFIX) == Some(manifest),
    };
    ours && !process.is_empty() && process.bytes().all(|b| b.is_ascii_digit())
}

/// Removes the temporary files processes that were killed while they wrote a
/// manifest left in `dir`: those last written [`TEMPORARY_AGE`] before `now`
/// or earlier. A younger one may be another process's, being written.
fn sweep_temporaries(dir: &Path, now: SystemTime) {
    let Ok(files) = std::fs::read_dir(dir) else { return };
    for file in files.flatten() {
        if !file.file_name().to_str().is_some_and(is_temporary) {
            continue;
        }
        let left = file.metadata().is_ok_and(|meta| {
            let age = meta.modified().ok().and_then(|at| now.duration_since(at).ok());
            meta.is_file() && age.is_some_and(|age| age >= TEMPORARY_AGE)
        });
        if left {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

/// The mode of a loaded manifest; [`Mode::Off`] without one.
pub(crate) fn mode() -> Mode {
    MANIFEST.get().map_or(Mode::Off, |loaded| loaded.mode)
}

/// Indexed PSO blobs for the current cache identity. The panel never waits
/// behind manifest loading or updates to read this count.
pub(super) fn overlay_entries() -> Option<usize> {
    MANIFEST.get()?.state.try_lock().ok().map(|state| state.entries.len())
}

/// The blob's name the manifest has for the title pipeline with `key`.
pub(crate) fn expected(key: &str) -> Option<String> {
    let loaded = MANIFEST.get()?;
    let key = hex16(key)?;
    let name = *state(loaded).entries.get(&key)?;
    Some(to_hex(&name))
}

/// The title pipeline with `key` was made, loaded or passed over under the
/// blob's name `name` (`blobs::take_last_name`). A key or name that is not
/// 32 lower-case hex digits is not kept. A name that holds this run's own
/// static sampler places (`run_own`, `super::samplers::take_run_own`) is not
/// kept either, and drops the key's entry: a later run never reads that blob,
/// and would pass the pipeline over for an older one of another name.
pub(crate) fn note(key: &str, name: Option<String>, run_own: bool) {
    let Some(loaded) = MANIFEST.get() else { return };
    let mut state = state(loaded);
    if described_into(&mut state.entries, key, name.as_deref(), run_own) {
        state.changed();
    }
}

/// [`note`] in `entries`; whether that changed them.
fn described_into(entries: &mut Entries, key: &str, name: Option<&str>, run_own: bool) -> bool {
    if run_own {
        return hex16(key).is_some_and(|key| entries.remove(&key).is_some());
    }
    name.is_some_and(|name| note_into(entries, key, name))
}

/// Puts `key`'s `name` in `entries`; whether that changed them.
fn note_into(entries: &mut Entries, key: &str, name: &str) -> bool {
    let (Some(key), Some(name)) = (hex16(key), hex16(name)) else { return false };
    entries.insert(key, name) != Some(name)
}

/// Drops the entry of the title pipeline with `key`.
pub(crate) fn forget(key: &str) {
    let (Some(loaded), Some(key)) = (MANIFEST.get(), hex16(key)) else { return };
    let mut state = state(loaded);
    if state.entries.remove(&key).is_some() {
        state.changed();
    }
}

/// `verify`: whether the name the pipeline with `key` was described under
/// (`actual`) is the one the manifest has; a mismatch is counted and said.
pub(crate) fn verified(key: &str, expected: &str, actual: Option<&str>) -> bool {
    if actual == Some(expected) {
        return true;
    }
    let n = MISMATCHED.fetch_add(1, Ordering::Relaxed);
    if n < 16 {
        tracing::warn!(
            pipeline = key,
            expected,
            actual = actual.unwrap_or("none"),
            "pipeline warm manifest: an entry names another blob than the pipeline's (COGNAC_WARM_MANIFEST=verify), it is replaced"
        );
    }
    false
}

/// Whether the manifest changed and a save is to be made for it alone
/// (`super::created::waiting`). At a first start under an identity every
/// pipeline can be described and found on disk with no creation and no blob
/// that is new: nothing else asks for a save then, and a run ended before its
/// first draws kept only a part.
pub(super) fn waiting() -> bool {
    MANIFEST.get().is_some_and(|loaded| state(loaded).waits())
}

/// Writes the manifest if it changed (`blobs::save_created`): the number of
/// entries written, `None` without a manifest or a change. A failed write
/// is tried again at the next save.
pub(crate) fn flush() -> Option<io::Result<usize>> {
    flush_loaded(MANIFEST.get()?)
}

fn flush_loaded(loaded: &Loaded) -> Option<io::Result<usize>> {
    let _one = FLUSHING.lock().unwrap_or_else(|e| e.into_inner());
    let entries: Vec<([u8; 16], [u8; 16])> = {
        let mut state = state(loaded);
        if !state.dirty {
            return None;
        }
        state.dirty = false;
        state.entries.iter().map(|(k, v)| (*k, *v)).collect()
    };
    let count = entries.len();
    let bytes = encode(&loaded.identity, entries);
    match write_whole(&loaded.path, &bytes) {
        Ok(()) => {
            loaded.trimmed.call_once(|| trim_manifests(&loaded.path));
            tracing::debug!(
                entries = count,
                skipped = SKIPPED.load(Ordering::Relaxed),
                mismatched = MISMATCHED.load(Ordering::Relaxed),
                "pipeline warm manifest: written"
            );
            Some(Ok(count))
        }
        Err(e) => {
            let mut state = state(loaded);
            // Changed meanwhile, it waits for the next save as any change does.
            state.failed = !state.dirty;
            state.dirty = true;
            Some(Err(e))
        }
    }
}

/// The file's entries, if it is a whole manifest of `identity`: its hash
/// holds, and its records are in the order of their keys, each once. Nothing
/// of one that is damaged: a wrong name can be another pipeline's blob.
fn decode(bytes: &[u8], identity: &[u8; IDENTITY]) -> Option<Entries> {
    let (body, hash) = bytes.split_last_chunk::<{ blake3::OUT_LEN }>()?;
    let (header, records) = body.split_first_chunk::<HEADER>()?;
    if !header.starts_with(MAGIC)
        || header[MAGIC.len()..] != identity[..]
        || !records.len().is_multiple_of(RECORD)
        || blake3::hash(body).as_bytes() != hash
    {
        return None;
    }
    let mut entries = Entries::with_capacity(records.len() / RECORD);
    let mut last: Option<[u8; 16]> = None;
    for record in records.chunks_exact(RECORD) {
        let (key, name) = record.split_at(16);
        let key: [u8; 16] = key.try_into().ok()?;
        if last.is_some_and(|last| last >= key) {
            return None;
        }
        last = Some(key);
        entries.insert(key, name.try_into().ok()?);
    }
    Some(entries)
}

/// The entries of [`OLD_FILE`], if it is a manifest of `identity`: its
/// header, then records in any order, with no hash of them. A torn last one
/// is left out; of two of one key the later wins.
fn decode_old(bytes: &[u8], identity: &[u8; IDENTITY]) -> Option<Entries> {
    if bytes.len() < HEADER || &bytes[..OLD_MAGIC.len()] != OLD_MAGIC || bytes[OLD_MAGIC.len()..HEADER] != identity[..] {
        return None;
    }
    let mut entries = Entries::new();
    // `chunks_exact` leaves a torn last record out.
    for record in bytes[HEADER..].chunks_exact(RECORD) {
        let (key, name) = record.split_at(16);
        if let (Ok(key), Ok(name)) = (key.try_into(), name.try_into()) {
            entries.insert(key, name);
        }
    }
    Some(entries)
}

/// The file of `entries`, whose keys are all different (in sorted order, so
/// that one content is one file).
fn encode(identity: &[u8; IDENTITY], mut entries: Vec<([u8; 16], [u8; 16])>) -> Vec<u8> {
    entries.sort_unstable();
    let mut bytes = Vec::with_capacity(HEADER + entries.len() * RECORD + blake3::OUT_LEN);
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(identity);
    for (key, name) in entries {
        bytes.extend_from_slice(&key);
        bytes.extend_from_slice(&name);
    }
    let hash = blake3::hash(&bytes);
    bytes.extend_from_slice(hash.as_bytes());
    bytes
}

/// Writes `bytes` to a temporary name beside `path`, renamed over it when
/// whole: the file under `path` is always a whole one.
fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let written = File::create(&tmp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_data()
        })
        .and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// 32 lower-case hex digits as 16 bytes; `None` for anything else.
fn hex16(text: &str) -> Option<[u8; 16]> {
    let digits = text.as_bytes();
    if digits.len() != 32 {
        return None;
    }
    let nibble = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut bytes = [0u8; 16];
    for (byte, pair) in bytes.iter_mut().zip(digits.chunks_exact(2)) {
        *byte = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(bytes)
}

fn to_hex(bytes: &[u8; 16]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(32), |mut text, b| {
        let _ = write!(text, "{b:02x}");
        text
    })
}

/// What a blob's name follows from, beyond the title pipeline's key.
#[derive(Clone)]
struct Parts {
    /// The blobs' folder (adapter, driver and PIX mode, or vkd3d-proton's host).
    dir: Vec<u8>,
    /// The executable's hash: the translator, the host's description of a
    /// pipeline and every other compiled part.
    exe: [u8; 32],
    /// The translation's settings ([`translation_settings`]); its sources
    /// are in [`Parts::exe`].
    translation: [u8; 32],
    diagnostics: bool,
    /// The shader replacements (`crate::shader_replace::identity`).
    replacements: [u8; 32],
    /// The NVIDIA driver's version and whether the GPU is a Blackwell
    /// (they choose a replacement's variant).
    driver: Option<u32>,
    blackwell: bool,
    /// What the static samplers' places in a name are this run
    /// (`super::samplers::identity`): the list's, none, or this run's own.
    samplers: &'static [u8],
    /// The loaded D3D12 runtime's modules: path, size and time.
    modules: [Vec<u8>; 2],
    /// The `COGNAC_` and `VKD3D_` variables that may change a description.
    env: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Parts {
    fn identity(&self) -> [u8; IDENTITY] {
        let mut hash = blake3::Hasher::new();
        let mut part = |bytes: &[u8]| {
            hash.update(&(bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        };
        part(VERSION);
        part(&self.dir);
        part(&self.exe);
        part(&self.translation);
        part(&[u8::from(self.diagnostics)]);
        part(&self.replacements);
        let mut driver = vec![u8::from(self.driver.is_some())];
        driver.extend_from_slice(&self.driver.unwrap_or(0).to_le_bytes());
        driver.push(u8::from(self.blackwell));
        part(&driver);
        part(self.samplers);
        for module in &self.modules {
            part(module);
        }
        part(&(self.env.len() as u64).to_le_bytes());
        for (key, value) in &self.env {
            part(key);
            part(value);
        }
        *hash.finalize().as_bytes()
    }
}

/// This run's identity, `None` (no manifest) if the executable cannot be read.
fn identity_now(dir: &Path) -> Option<[u8; IDENTITY]> {
    let exe = match exe_hash() {
        Ok(exe) => exe,
        Err(e) => {
            tracing::warn!(error = %e, "pipeline warm manifest: off, the executable cannot be read");
            return None;
        }
    };
    let host = crate::host::host();
    let parts = Parts {
        dir: dir.as_os_str().as_encoded_bytes().to_vec(),
        exe,
        translation: translation_settings(),
        diagnostics: cfg!(feature = "diagnostics"),
        replacements: crate::shader_replace::identity(),
        driver: host.and_then(|h| h.nvidia_driver_version()),
        blackwell: host.is_some_and(|h| h.is_nvidia_blackwell()),
        // After the host is made: its device primes the samplers.
        samplers: super::samplers::identity(),
        modules: [module("d3d12.dll"), module("D3D12Core.dll")],
        env: blob_env(std::env::vars_os()),
    };
    Some(parts.identity())
}

/// The settings a translation runs with, as the shader cache's identity
/// takes them in: `build` in `crate::shader_cache` hashes the translator's
/// sources (`larp_shader::sources`), its own source,
/// the loop limit (`larp_shader::emit::loop_limit`), the view heap's null
/// slot (`view_heap_limit`) and the end of the title's slots there
/// (`view_title_limit`), whether the host runs waves of 32
/// (`host_uses_wave32`), the host's float lowering mode
/// (`host_float_bits`), whether the host is NVIDIA's (`host_nvidia`),
/// every switch a translation reads
/// (`larp_shader::SWITCHES`) and the clean-up passes (`shader_opt`). This
/// hashes the same settings, by the same accessors, the switches by name
/// whatever their prefix, so none is left to [`blob_env`]; the sources, that
/// file are in the executable's hash
/// ([`Parts::exe`]). Not `build`'s hash itself: that file is left as it is.
/// An input added to `build` is to be added here.
fn translation_settings() -> [u8; 32] {
    translation_settings_for(larp_shader::emit::host_float_bits())
}

/// [`translation_settings`], with the host's float bits given so a test can
/// prove they change the identity.
fn translation_settings_for(float_bits: u32) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(&larp_shader::emit::loop_limit().to_le_bytes());
    // The view heap's limits follow from the host's regions, known once
    // they are probed (as the shader cache's identity probes them).
    crate::descriptor::host::probe_view_limit();
    hash.update(&larp_shader::emit::view_heap_limit().to_le_bytes());
    hash.update(&larp_shader::emit::view_title_limit().to_le_bytes());
    hash.update(&[u8::from(larp_shader::emit::host_uses_wave32())]);
    // `COGNAC_HOST_FLOAT`: the shader cache hashes it, so a warm entry made
    // under another mode must not be reused.
    hash.update(&float_bits.to_le_bytes());
    hash.update(&[u8::from(larp_shader::emit::host_nvidia())]);
    hash.update(&larp_shader::emit::shader_opt().to_le_bytes());
    hash.update(&(larp_shader::SWITCHES.len() as u64).to_le_bytes());
    for name in larp_shader::SWITCHES {
        hash.update(&(name.len() as u64).to_le_bytes());
        hash.update(name.as_bytes());
        match std::env::var_os(name) {
            Some(value) => {
                let value = value.as_encoded_bytes();
                hash.update(&[1]);
                hash.update(&(value.len() as u64).to_le_bytes());
                hash.update(value);
            }
            None => {
                hash.update(&[0]);
            }
        }
    }
    *hash.finalize().as_bytes()
}

fn exe_hash() -> io::Result<[u8; 32]> {
    let file = File::open(std::env::current_exe()?)?;
    let mut hash = blake3::Hasher::new();
    hash.update_reader(file)?;
    Ok(*hash.finalize().as_bytes())
}

/// The loaded module `name`: its path and the bytes of its file, or that it
/// is not loaded.
fn module(name: &str) -> Vec<u8> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
    const ROOM: usize = 32_768;
    let mut out = name.as_bytes().to_vec();
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: a terminated name; no reference is taken.
    let handle = unsafe { GetModuleHandleW(wide.as_ptr()) };
    if handle.is_null() {
        out.extend_from_slice(b": not loaded");
        return out;
    }
    let mut path = vec![0u16; ROOM];
    // SAFETY: a module's handle and a buffer of the length given.
    let length = unsafe { GetModuleFileNameW(handle, path.as_mut_ptr(), ROOM as u32) } as usize;
    // The whole buffer: a path cut short.
    let Some(path) = path.get(..length).filter(|p| !p.is_empty() && p.len() < ROOM) else {
        out.extend_from_slice(b": no path");
        return out;
    };
    let path = PathBuf::from(OsString::from_wide(path));
    out.extend_from_slice(b": ");
    out.extend_from_slice(path.as_os_str().as_encoded_bytes());
    match module_bytes(&path) {
        Ok(identity) => {
            out.push(1);
            out.extend_from_slice(&identity);
        }
        Err(e) => {
            out.push(0);
            out.extend_from_slice(format!(" unreadable {:?}", e.kind()).as_bytes());
        }
    }
    out
}

/// The bytes of the file at `path`, hashed: a replaced module changes this
/// even when its size and modification time are put back.
fn module_bytes(path: &Path) -> std::io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hash = blake3::Hasher::new();
    hash.update_reader(&mut file)?;
    Ok(*hash.finalize().as_bytes())
}

/// Whether the variable `key` may change what a pipeline is described as.
fn affects_blobs(key: &OsStr) -> bool {
    let key = key.to_string_lossy().to_ascii_uppercase();
    (key.starts_with("COGNAC_") || key.starts_with("VKD3D_"))
        && !RUNTIME_ONLY.contains(&key.as_str())
        && !PLACES.contains(&key.as_str())
        && !RUNTIME_ONLY_PREFIXES.iter().any(|prefix| key.starts_with(prefix))
}

/// Those of `vars` that [`affects_blobs`], sorted by name and value.
fn blob_env(vars: impl Iterator<Item = (OsString, OsString)>) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut env: Vec<_> = vars
        .filter(|(key, _)| affects_blobs(key))
        .map(|(key, value)| (key.as_encoded_bytes().to_vec(), value.as_encoded_bytes().to_vec()))
        .collect();
    env.sort();
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts() -> Parts {
        Parts {
            dir: b"C:/cache/pipelines/blobs-windows-v1-x".to_vec(),
            exe: [1; 32],
            translation: [2; 32],
            diagnostics: false,
            replacements: [3; 32],
            driver: Some(61664),
            blackwell: false,
            samplers: b"title places",
            modules: [b"d3d12.dll: C:/w/d3d12.dll".to_vec(), b"D3D12Core.dll: not loaded".to_vec()],
            env: vec![(b"COGNAC_X".to_vec(), b"1".to_vec())],
        }
    }

    #[test]
    fn a_host_float_mode_changes_the_translation_identity() {
        // `shader_cache::build` hashes the same bits; a warm entry made under
        // one mode must not be reused under another.
        assert_ne!(translation_settings_for(0), translation_settings_for(1));
        assert_ne!(translation_settings_for(1), translation_settings_for(0b111));
        assert_eq!(translation_settings_for(0b101), translation_settings_for(0b101));
    }

    #[test]
    fn a_module_is_identified_by_its_bytes() {
        // A replaced module with the same size and time must change this.
        let dir = std::env::temp_dir().join(format!("larp-module-bytes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("module.dll");
        std::fs::write(&path, b"abcd").unwrap();
        let first = module_bytes(&path).unwrap();
        let before = std::fs::metadata(&path).unwrap();
        std::fs::write(&path, b"abce").unwrap();
        // The point of the test: the bytes change, the size and the time do
        // not, so the old path/size/mtime identity would not see it.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(before.modified().unwrap())
            .unwrap();
        let after = std::fs::metadata(&path).unwrap();
        assert_eq!(after.len(), before.len());
        assert_eq!(after.modified().unwrap(), before.modified().unwrap());
        let second = module_bytes(&path).unwrap();
        assert_ne!(first, second);
        std::fs::write(&path, b"abcd").unwrap();
        assert_eq!(first, module_bytes(&path).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn every_part_changes_the_identity() {
        type Flip = fn(&mut Parts);
        let flips: [(&str, Flip); 15] = [
            ("dir", |p| p.dir.push(b'2')),
            ("exe", |p| p.exe[31] ^= 1),
            ("translation settings", |p| p.translation[0] ^= 1),
            ("diagnostics", |p| p.diagnostics = true),
            ("replacements", |p| p.replacements[5] ^= 1),
            ("driver version", |p| p.driver = Some(61665)),
            ("driver unknown", |p| p.driver = None),
            ("blackwell", |p| p.blackwell = true),
            // The static samplers' places: a refused list, or no order kept.
            ("samplers refused", |p| p.samplers = b"this run's places"),
            ("samplers unordered", |p| p.samplers = b"unordered"),
            ("d3d12", |p| p.modules[0].push(b'!')),
            ("d3d12core", |p| p.modules[1] = b"D3D12Core.dll: C:/w/D3D12Core.dll".to_vec()),
            ("env value", |p| p.env[0].1 = b"2".to_vec()),
            ("env added", |p| p.env.push((b"VKD3D_CONFIG".to_vec(), b"fault".to_vec()))),
            // Length prefixes: moving a byte between parts is a change.
            ("env split", |p| p.env[0] = (b"COGNAC_X1".to_vec(), Vec::new())),
        ];
        let base = parts().identity();
        assert_eq!(base, parts().identity(), "deterministic");
        let mut seen = std::collections::HashSet::from([base]);
        for (name, flip) in flips {
            let mut p = parts();
            flip(&mut p);
            assert!(seen.insert(p.identity()), "{name} did not change the identity");
        }
    }

    #[test]
    fn the_environment_leaves_out_runtime_knobs() {
        let vars = [
            "COGNAC_PRELOAD", "COGNAC_PRELOAD_FLUSH_S", "COGNAC_KEEP_GRAPHICS_PIPELINES", "COGNAC_KEEP_DRAWN_PIPELINES",
            "COGNAC_KEEP_WORLD_LOAD", "COGNAC_QUAD_PREWARM", "COGNAC_QUAD_VARIANT_WAIT", "COGNAC_PIPELINE_BLOBS_MEMORY_MB",
            "COGNAC_PIPELINE_WAIT_MS", "COGNAC_PIPELINE_HOLD_PRIORITY", "COGNAC_WORKER_STACK_MB", "COGNAC_LOG",
            "COGNAC_LOG_FILE", "COGNAC_CARD_TIMES", "COGNAC_FAULT_SITES", "COGNAC_WARM_MANIFEST", "cognac_log", "PATH", "COGNACX",
            "COGNAC_SHADER_REPLACE", "VKD3D_CONFIG", "COGNAC_PRELOADX", "Cognac_Pipeline_Blobs",
        ];
        let env = blob_env(vars.iter().rev().map(|k| (OsString::from(k), OsString::from("v"))));
        let names: Vec<&[u8]> = env.iter().map(|(k, _)| k.as_slice()).collect();
        assert_eq!(names, [&b"COGNAC_PRELOADX"[..], b"COGNAC_SHADER_REPLACE", b"Cognac_Pipeline_Blobs", b"VKD3D_CONFIG"]);
    }

    #[test]
    fn changing_tracy_settings_reuses_the_warm_manifest() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for (key, value) in [("COGNAC_TRACY_FINE", "1"), ("COGNAC_TRACY_WAIT", "10")] {
            let mut recording = base.clone();
            recording.env.extend(blob_env([(OsString::from(key), OsString::from(value))].into_iter()));
            let entries = decode(&bytes, &recording.identity())
                .unwrap_or_else(|| panic!("{key} invalidated the manifest"));
            assert_eq!(entries.get(&name(1)), Some(&name(2)));
        }
    }

    /// The stall, stack-dump and watchdog switches only change what a run
    /// reports or whether the title's watchdog may end it, so turning one on
    /// for a diagnostic run keeps the normal run's manifest, and the other
    /// way round. A description input still changes the identity.
    #[test]
    fn diagnostic_switches_keep_the_warm_manifest() {
        let with = |extra: Option<(&str, &str)>| {
            let mut p = parts();
            let vars = [("COGNAC_SHADER_REPLACE", "1")].into_iter().chain(extra);
            p.env = blob_env(vars.map(|(k, v)| (OsString::from(k), OsString::from(v))));
            p.identity()
        };
        let base = with(None);
        for (key, value) in [
            ("COGNAC_STALL_S", "20"),
            ("COGNAC_STALL_S", "0"),
            ("COGNAC_STACKS", "10,60"),
            ("COGNAC_STACKS_AT_KILL", "1"),
            ("COGNAC_TITLE_WATCHDOG", "0"),
            // Memory, pacing and input switches an A/B run turns.
            ("COGNAC_PC_HEAP_SPARES", "1"),
            ("COGNAC_STREAM_GIVE_UP", "on"),
            ("COGNAC_KEPT_MIPS_MB", "1024"),
            ("COGNAC_FRAME_RATE", "30"),
            ("COGNAC_REFLEX_SLEEP", "0"),
            ("COGNAC_MOUSE_CAMERA", "stick"),
            ("COGNAC_MOUSE_RAW_THREAD", "0"),
            ("COGNAC_TURN_LIMIT", "1"),
            ("COGNAC_UPSCALER_SCALE", "0.42"),
            ("COGNAC_SHARPENING", "0.3"),
            ("COGNAC_CITY_DETAIL", "1"),
            ("COGNAC_NO_MODS", "1"),
            ("COGNAC_WINDOW_UPSCALE", "0"),
            ("COGNAC_SAFE_MODE", "1"),
            ("COGNAC_WEATHER", "rain"),
            ("COGNAC_TIME_OF_DAY", "night"),
            ("COGNAC_ASYNC_COMPUTE", "1"),
            ("COGNAC_SUBRENDER_WORKERS", "5"),
            ("COGNAC_CAPTURE_WORLD", "1"),
        ] {
            assert_eq!(with(Some((key, value))), base, "{key}={value} changed the identity");
        }
        assert_ne!(with(Some(("COGNAC_RESOLUTION", "3840x2160"))), base);
    }

    /// The menu's start options are variables by the time the identity is
    /// taken: none is in it. One added to that table is to be sorted into
    /// [`RUNTIME_ONLY`], or left out of this test with the reason.
    #[test]
    fn the_menus_start_options_keep_the_warm_manifest() {
        let larp = include_str!("../../../../apps/larp/src/run.rs");
        let table = larp.split_once("let vars: [").and_then(|(_, rest)| rest.split_once("\n    ];"));
        let (table, _) = table.expect("the table of `menu_choices`");
        let names: Vec<&str> = table.split('"').filter(|text| text.starts_with("COGNAC_")).collect();
        assert!(names.len() >= 18 && names.contains(&"COGNAC_PANEL_CORNER"), "{names:?}");
        for name in names {
            assert!(!affects_blobs(OsStr::new(name)), "{name}, set by the menu, changes the identity");
        }
    }

    /// No runtime knob, by name or prefix, leaves out of the identity a
    /// variable a blob's name follows from: the translator's switches, the
    /// shader replacements, or the blobs' own switch.
    #[test]
    fn runtime_knobs_never_name_a_description_input() {
        let inputs = larp_shader::SWITCHES.iter().copied().chain(["COGNAC_SHADER_REPLACE", "COGNAC_PIPELINE_BLOBS"]);
        for input in inputs {
            assert!(affects_blobs(OsStr::new(input)), "{input} is left out of the identity");
            assert!(!RUNTIME_ONLY.contains(&input), "{input} is listed as runtime-only");
        }
        for knob in RUNTIME_ONLY {
            assert!(!affects_blobs(OsStr::new(knob)), "{knob}");
        }
        for place in PLACES {
            assert!(!affects_blobs(OsStr::new(place)), "{place}");
        }
        // Whole names only: a longer name that starts with one still counts.
        assert!(affects_blobs(OsStr::new("COGNAC_INPUT_SCRIPT_2")));
        assert!(affects_blobs(OsStr::new("COGNAC_CAPTURE_2")));
    }

    /// A run with its data, captures and input script somewhere else (as a
    /// test harness or a second install does) keeps the manifest.
    #[test]
    fn moving_larps_own_folders_reuses_the_warm_manifest() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        let mut moved = base.clone();
        moved.env.extend(blob_env(
            [
                ("COGNAC_DATA_DIR", "D:\\runs\\a\\data"),
                ("COGNAC_CAPTURE", "\"D:\\runs\\a\\cap\""),
                ("COGNAC_INPUT_SCRIPT", "0:A;3:A"),
                ("COGNAC_DLSS_PATH", "D:\\dlss"),
            ]
            .into_iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v))),
        ));
        let entries = decode(&bytes, &moved.identity()).expect("a folder invalidated the manifest");
        assert_eq!(entries.get(&name(1)), Some(&name(2)));
        // A shader replacement folder still does.
        let mut replaced = base.clone();
        replaced.env.extend(blob_env([(OsString::from("COGNAC_SHADER_REPLACE"), OsString::from("D:\\r"))].into_iter()));
        assert!(decode(&bytes, &replaced.identity()).is_none());
    }

    fn name(n: u8) -> [u8; 16] {
        [n; 16]
    }

    /// A folder of this test's own, as the blobs' folder is.
    fn folder(label: &str) -> PathBuf {
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-manifest-{label}-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The manifest of `identity` in `dir` as a start finds it.
    fn start(dir: &Path, identity: [u8; IDENTITY]) -> (Loaded, &'static str) {
        load_from(dir, identity, Mode::On)
    }

    /// Describes the pipeline `key` under `blob`'s name, as [`note`] does.
    fn describe(loaded: &Loaded, key: u8, blob: u8) {
        let mut state = state(loaded);
        assert!(described_into(&mut state.entries, &to_hex(&name(key)), Some(&to_hex(&name(blob))), false));
        state.changed();
    }

    fn entries(loaded: &Loaded) -> Entries {
        state(loaded).entries.clone()
    }

    /// When the file at `path` was last used, set to `minutes` past a time
    /// long ago.
    fn used(path: &Path, minutes: u64) {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + minutes * 60);
        File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
    }

    /// The one file of the builds before: a header, then records.
    fn old_file(identity: &[u8; IDENTITY], records: &[([u8; 16], [u8; 16])]) -> Vec<u8> {
        let mut bytes = OLD_MAGIC.to_vec();
        bytes.extend_from_slice(identity);
        for (key, name) in records {
            bytes.extend_from_slice(key);
            bytes.extend_from_slice(name);
        }
        bytes
    }

    #[test]
    fn the_file_round_trips_and_one_damaged_anywhere_is_not_used() {
        let identity = [7u8; IDENTITY];
        let records = vec![(name(1), name(2)), (name(3), name(4)), (name(5), name(6))];
        let bytes = encode(&identity, records.clone());
        assert_eq!(bytes.len(), HEADER + 3 * RECORD + blake3::OUT_LEN);
        assert_eq!(decode(&bytes, &identity), Some(records.iter().copied().collect()));
        assert_eq!(decode(&encode(&identity, Vec::new()), &identity), Some(Entries::new()));
        // Sorted: one content is one file.
        assert_eq!(bytes, encode(&identity, records.iter().rev().copied().collect()));
        // Another identity's.
        assert_eq!(decode(&bytes, &[8u8; IDENTITY]), None);

        // Cut short anywhere, with a byte changed anywhere, or longer: none
        // of it, not only not the record hit.
        for at in 0..bytes.len() {
            assert_eq!(decode(&bytes[..at], &identity), None, "cut at {at}");
            let mut damaged = bytes.clone();
            damaged[at] ^= 1;
            assert_eq!(decode(&damaged, &identity), None, "byte {at}");
        }
        let mut longer = bytes.clone();
        longer.extend_from_slice(&[9; RECORD]);
        assert_eq!(decode(&longer, &identity), None);

        // Whole by its hash, and still not what [`encode`] writes: a key
        // twice, keys out of order, a part of a record, the earlier magic.
        let hashed = |mut body: Vec<u8>| {
            let hash = blake3::hash(&body);
            body.extend_from_slice(hash.as_bytes());
            decode(&body, &identity)
        };
        let body = &bytes[..bytes.len() - blake3::OUT_LEN];
        assert!(hashed(body.to_vec()).is_some());
        for key in [5, 4] {
            assert_eq!(hashed([body, &name(key), &name(9)].concat()), None, "key {key} after 5");
        }
        assert_eq!(hashed([body, &[9; RECORD - 1]].concat()), None);
        assert_eq!(hashed(old_file(&identity, &records)), None);
    }

    #[test]
    fn the_one_file_of_earlier_builds_reads_as_it_did() {
        let identity = [7u8; IDENTITY];
        let records = [(name(3), name(4)), (name(1), name(2))];
        let expected: Entries = records.into_iter().collect();
        let bytes = old_file(&identity, &records);
        assert_eq!(decode_old(&bytes, &identity), Some(expected.clone()));
        // A torn last record is left out; of two of one key the later wins.
        assert_eq!(decode_old(&[&bytes[..], &[9; RECORD - 1]].concat(), &identity), Some(expected));
        let twice = [&bytes[..], &name(3), &name(9)].concat();
        assert_eq!(decode_old(&twice, &identity).unwrap().get(&name(3)), Some(&name(9)));
        // Another build's, this form's, or no manifest at all.
        assert_eq!(decode_old(&bytes, &[8u8; IDENTITY]), None);
        assert_eq!(decode_old(&encode(&identity, records.to_vec()), &identity), None);
        assert_eq!(decode_old(&bytes[..HEADER - 1], &identity), None);
        assert_eq!(decode_old(&bytes[..HEADER], &identity), Some(Entries::new()));
    }

    /// An A/B of two output sizes: each start finds what the last one like it
    /// left, whatever ran between them.
    #[test]
    fn two_identities_in_one_folder_each_keep_their_own_file() {
        let dir = folder("two");
        let at = |size: &str| {
            let mut p = parts();
            p.env = blob_env([(OsString::from("COGNAC_RESOLUTION"), OsString::from(size))].into_iter());
            p.identity()
        };
        let [a, b] = [at("2560x1440"), at("3840x2160")];
        assert_ne!(a, b);
        for (identity, blob) in [(a, 2), (b, 3)] {
            let (loaded, found) = start(&dir, identity);
            assert_eq!((found, entries(&loaded)), ("none", Entries::new()));
            assert!(flush_loaded(&loaded).is_none(), "nothing to write");
            describe(&loaded, 1, blob);
            assert_eq!(flush_loaded(&loaded).unwrap().unwrap(), 1);
        }
        for (identity, blob) in [(a, 2), (b, 3), (a, 2), (b, 3)] {
            let (loaded, found) = start(&dir, identity);
            assert_eq!((found, entries(&loaded)), ("its own", Entries::from([(name(1), name(blob))])));
            assert!(flush_loaded(&loaded).is_none(), "a start that changes nothing writes nothing");
        }
        // The file of one under the other's name: the identity in it decides.
        std::fs::copy(manifest_path(&dir, &a), manifest_path(&dir, &b)).unwrap();
        let (loaded, found) = start(&dir, b);
        assert_eq!((found, entries(&loaded)), ("damaged", Entries::new()));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "two files, nothing else");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_one_file_of_earlier_builds_serves_its_identity_and_is_left_as_it_was() {
        let dir = folder("old");
        let [a, b] = [[1u8; IDENTITY], [2u8; IDENTITY]];
        let old = old_file(&a, &[(name(1), name(2))]);
        std::fs::write(dir.join(OLD_FILE), &old).unwrap();
        // Another identity never reads it.
        let (other, found) = start(&dir, b);
        assert_eq!((found, entries(&other)), ("none", Entries::new()));
        assert!(!state(&other).waits());
        // Its own does, and writes it under its own name at the next save.
        let (loaded, found) = start(&dir, a);
        assert_eq!((found, entries(&loaded)), ("the one file of earlier builds", Entries::from([(name(1), name(2))])));
        assert!(state(&loaded).waits());
        assert_eq!(flush_loaded(&loaded).unwrap().unwrap(), 1);
        // From then on its own file counts, also where they differ.
        describe(&loaded, 1, 3);
        assert_eq!(flush_loaded(&loaded).unwrap().unwrap(), 1);
        let (again, found) = start(&dir, a);
        assert_eq!((found, entries(&again)), ("its own", Entries::from([(name(1), name(3))])));
        assert_eq!(std::fs::read(dir.join(OLD_FILE)).unwrap(), old);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A process killed while it wrote leaves a part under the temporary
    /// name and the file as it was; a disk that lost a part of the file
    /// itself leaves one that is not used, and the next save writes it anew.
    #[test]
    fn a_torn_write_costs_one_start_at_most() {
        let dir = folder("torn");
        let identity = [7u8; IDENTITY];
        let (loaded, _) = start(&dir, identity);
        describe(&loaded, 1, 2);
        describe(&loaded, 3, 4);
        flush_loaded(&loaded).unwrap().unwrap();
        let path = manifest_path(&dir, &identity);
        let whole = std::fs::read(&path).unwrap();

        std::fs::write(path.with_extension("4242.tmp"), &whole[..whole.len() / 2]).unwrap();
        let (loaded, found) = start(&dir, identity);
        assert_eq!((found, entries(&loaded).len()), ("its own", 2));

        for torn in [&whole[..0], &whole[..HEADER + RECORD], &whole[..whole.len() - 1]] {
            std::fs::write(&path, torn).unwrap();
            let (loaded, found) = start(&dir, identity);
            assert_eq!((found, entries(&loaded)), ("damaged", Entries::new()), "{} bytes", torn.len());
            // The pipelines are described as without a manifest, and noted.
            assert_eq!(warm_decision(loaded.mode, true, false, true), Warm::Normal);
            describe(&loaded, 1, 2);
            describe(&loaded, 3, 4);
            assert_eq!(flush_loaded(&loaded).unwrap().unwrap(), 2);
            assert_eq!(std::fs::read(&path).unwrap(), whole);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_write_that_fails_is_tried_again_but_asks_for_no_save_of_its_own() {
        let dir = folder("failed");
        let (loaded, _) = start(&dir, [7; IDENTITY]);
        assert!(!state(&loaded).waits());
        describe(&loaded, 1, 2);
        assert!(state(&loaded).waits());
        // A folder in the file's place makes the rename fail.
        std::fs::create_dir(&loaded.path).unwrap();
        assert!(flush_loaded(&loaded).unwrap().is_err());
        assert!(!state(&loaded).waits(), "not again every 20 s");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temporary file left");
        // The next save for another reason tries it, and so does a change.
        assert!(flush_loaded(&loaded).unwrap().is_err());
        describe(&loaded, 3, 4);
        assert!(state(&loaded).waits());
        std::fs::remove_dir(&loaded.path).unwrap();
        assert_eq!(flush_loaded(&loaded).unwrap().unwrap(), 2);
        assert!(!state(&loaded).waits());
        assert!(flush_loaded(&loaded).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_manifests_used_last_are_kept_and_nothing_else_is_removed() {
        let dir = folder("kept");
        let of = |n: usize| manifest_path(&dir, &[n as u8; IDENTITY]);
        for n in 1..=KEEP_MANIFESTS + 1 {
            std::fs::write(of(n), encode(&[n as u8; IDENTITY], Vec::new())).unwrap();
            used(&of(n), n as u64);
        }
        // Not ours to remove, however old: the earlier builds' file, one
        // whose header is not what its name says, a folder, another name.
        let others = [dir.join(OLD_FILE), of(90), dir.join("warm-manifest-v2-notes.bin")];
        for path in &others {
            std::fs::write(path, encode(&[92; IDENTITY], Vec::new())).unwrap();
            used(path, 0);
        }
        std::fs::create_dir(of(91)).unwrap();
        // The oldest is used again, by a start that writes nothing.
        let (warm, found) = start(&dir, [1; IDENTITY]);
        assert_eq!(found, "its own");
        assert!(flush_loaded(&warm).is_none());
        assert_eq!(manifests(&dir).len(), KEEP_MANIFESTS + 2, "none removed without a write");
        // A new identity's first write keeps itself and the seven used last.
        let (new, _) = start(&dir, [99; IDENTITY]);
        describe(&new, 1, 2);
        flush_loaded(&new).unwrap().unwrap();
        assert!(new.path.is_file());
        for n in 1..=KEEP_MANIFESTS + 1 {
            assert_eq!(of(n).is_file(), n == 1 || n > 3, "file {n}");
        }
        assert!(others.iter().all(|path| path.is_file()) && of(91).is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn temporary_files_of_killed_processes_are_removed_once_they_are_old() {
        let dir = folder("temporary");
        let hex = blake3::Hash::from_bytes([7; IDENTITY]).to_hex();
        let left = [format!("warm-manifest-v2-{hex}.4242.tmp"), "warm-manifest-v1.4242.tmp".to_owned()];
        let not_ours = [
            format!("warm-manifest-v2-{hex}.bin"),
            format!("warm-manifest-v2-{hex}.tmp"),
            "warm-manifest-v2-ab.4242.tmp".to_owned(),
            "warm-manifest-v1.x.tmp".to_owned(),
            "warm-manifest-v1.bin".to_owned(),
            "another.4242.tmp".to_owned(),
        ];
        for name in left.iter().chain(&not_ours) {
            std::fs::write(dir.join(name), b"part").unwrap();
            used(&dir.join(name), 0);
            assert_eq!(is_temporary(name), left.contains(name), "{name}");
        }
        std::fs::create_dir(dir.join("warm-manifest-v1.77.tmp")).unwrap();
        let written = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        // Younger than an hour, or from a clock set back since: kept.
        sweep_temporaries(&dir, written + TEMPORARY_AGE - Duration::from_secs(1));
        sweep_temporaries(&dir, written - Duration::from_secs(1));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 9);
        sweep_temporaries(&dir, written + TEMPORARY_AGE);
        assert!(left.iter().all(|name| !dir.join(name).exists()));
        assert!(not_ours.iter().all(|name| dir.join(name).is_file()));
        assert!(dir.join("warm-manifest-v1.77.tmp").is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_32_hex_digit_keys_and_names_are_kept() {
        let key = "0123456789abcdef0123456789abcdef";
        let name = "fedcba9876543210fedcba9876543210";
        assert_eq!(hex16(key).map(|b| to_hex(&b)).as_deref(), Some(key));
        let mut entries = Entries::new();
        assert!(note_into(&mut entries, key, name));
        assert!(!note_into(&mut entries, key, name), "the same entry is no change");
        for bad in [
            "",
            "abc",
            "0123456789abcdef0123456789abcde",
            "0123456789abcdef0123456789abcdef0",
            "0123456789ABCDEF0123456789abcdef",
            "0123456789abcdef0123456789abcdeg",
            "0123456789abcdef0123456789abcdé",
        ] {
            assert_eq!(hex16(bad), None, "{bad:?}");
            assert!(!note_into(&mut entries, bad, name));
            assert!(!note_into(&mut entries, key, bad));
        }
        assert_eq!(entries.len(), 1);
        assert_eq!(entries.get(&hex16(key).unwrap()).map(to_hex).as_deref(), Some(name));
    }

    /// A name with this run's own static sampler places (`super::samplers`)
    /// is never kept: the next run would find this run's blob on disk under
    /// it and pass over a pipeline whose name by then is another.
    #[test]
    fn a_name_of_this_runs_own_is_never_kept_and_drops_the_entry() {
        let key = "0123456789abcdef0123456789abcdef";
        let name = "fedcba9876543210fedcba9876543210";
        let later = "00112233445566778899aabbccddeeff";
        let mut entries = Entries::new();
        assert!(!described_into(&mut entries, key, Some(name), true), "nothing to drop");
        assert!(entries.is_empty());
        assert!(described_into(&mut entries, key, Some(name), false));
        assert!(!described_into(&mut entries, key, None, false), "no name leaves the entry");
        assert_eq!(entries.get(&hex16(key).unwrap()).map(to_hex).as_deref(), Some(name));
        // Described again under this run's own name: the older entry goes.
        assert!(described_into(&mut entries, key, Some(later), true));
        assert!(entries.is_empty());
        assert!(!described_into(&mut entries, key, None, true));
        assert!(!described_into(&mut entries, "not a key", Some(name), true));
    }

    #[test]
    fn the_decision_passes_over_only_a_listed_blob_only_pipeline_on_disk() {
        for mode in [Mode::Off, Mode::On, Mode::Verify] {
            for warming in [false, true] {
                for listed in [false, true] {
                    for on_disk in [false, true] {
                        let expected = match (mode, warming && listed && on_disk) {
                            (Mode::On, true) => Warm::Skip,
                            (Mode::Verify, true) => Warm::Verify,
                            _ => Warm::Normal,
                        };
                        assert_eq!(
                            warm_decision(mode, warming, listed, on_disk),
                            expected,
                            "{mode:?} warming={warming} listed={listed} on_disk={on_disk}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_switch_reads_off_verify_and_on() {
        let mode = |value: Option<&str>| parse_mode(value.map(OsStr::new));
        for off in ["0", "off", "OFF", " false ", "no", "No", "0\r"] {
            assert_eq!(mode(Some(off)), Mode::Off, "{off:?}");
        }
        assert_eq!(mode(Some("verify")), Mode::Verify);
        assert_eq!(mode(Some(" Verify")), Mode::Verify);
        for on in [None, Some("1"), Some(""), Some(" "), Some("on"), Some("TRUE"), Some("yes")] {
            assert_eq!(mode(on), Mode::On, "{on:?}");
        }
        // Not one of the words: warned of, and on.
        for bogus in ["2", "disabled", "verify-all", "\"0\""] {
            assert_eq!(mode(Some(bogus)), Mode::On, "{bogus:?}");
        }
    }
}
