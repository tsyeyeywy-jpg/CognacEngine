//! Optional DLSS 5 neural rendering of the title's finished picture.
//! The opt-in, the adapter choice and the pinned models are of LarpMoreBetter
//! 0.8.0 and Cognac Next. The pass at the present, its colour work and the
//! caller name openNR asks for are adapted from VODKA (skuza-oss/vodka,
//! crates/larp-gpu/src/dlss/nr.rs, #479, #272, larpcity/larp#3157), GPL-3.0.
//! An experimental community ABI: feature 18 is reserved in the NGX headers.
//!
//! [`present`] runs from `Host::present`, ahead of Frame Warp and the
//! present's copy, on a list of ours: the picture is brought to 8-bit
//! display-encoded colour at the model's working size ([`scale`]), the model
//! is evaluated on it with the frame's depth and motion vectors
//! (`crate::dlssfg::peek_for_nr`), and its change is laid on the picture at
//! full size into a texture of ours. The title's picture is only read. A
//! present without guides (a menu, a film) is shown as it is. It steps aside
//! while frames are generated. Started with the session ([`prepare`]) or, by
//! the menu's pick, while the title runs ([`live`]).
mod caller;
mod compat;
pub(crate) mod digest;
mod live;
use std::any::Any;
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::core::Interface;

use crate::dlss::{Map, Ngx, Params, result_text, succeeded};
use crate::host::{Host, transition};
use crate::resource::HostTexture;
use live::Refusal;
pub use live::pick;

const FEATURE: i32 = 18;
const DLL_NAME: &str = "nvngx_dlssnr.dll";

const MODEL: &str = "2BC19BC09A7B89DD44F73E2AC0108FCC586E2154BDD0830F242F4F040E28789F";
const COMPAT_MODEL: &str = "CDFA6C1EC784867182164C7836F324F087B5C9F374D0C9FE46F54999FEABF3ED";
struct Pinned {
    _files: Vec<File>,
    compat: Option<std::path::PathBuf>,
}
static PIN: OnceLock<Pinned> = OnceLock::new();
/// Why it was given up, until the player asks for it again.
static GIVEN_UP: Mutex<Option<Refusal>> = Mutex::new(None);
/// Whether it was, for the many who ask at every frame.
static REFUSED: AtomicBool = AtomicBool::new(false);

fn give_up(refusal: Refusal) {
    let mut kept = held(&GIVEN_UP);
    if kept.as_ref() != Some(&refusal) {
        use std::io::Write;
        let why = if refusal.why.is_empty() { refusal.key } else { &refusal.why };
        let _ = writeln!(std::io::stdout(), "neural  not there: refused ({why})");
        tracing::warn!("neural  not there: refused ({why})");
    }
    *kept = Some(refusal);
    REFUSED.store(true, Relaxed);
}

/// A session is there again: nothing stands in its way.
fn take_back() {
    *held(&GIVEN_UP) = None;
    REFUSED.store(false, Relaxed);
}

fn requested(mode: Option<&str>, safe: Option<&str>) -> bool {
    matches!(mode, Some("1" | "on" | "auto")) && !matches!(safe, Some("1" | "on" | "true"))
}

fn safe_mode() -> bool {
    !requested(Some("1"), std::env::var("COGNAC_SAFE_MODE").ok().as_deref())
}

/// Whether the launcher started this session with it.
fn launched() -> bool {
    requested(std::env::var("COGNAC_NEURAL_RENDERING").ok().as_deref(), None) && !safe_mode()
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

/// Whether this card and driver run the model, and which of the two: `true`
/// for the compatibility build of RTX 30 and 40.
fn allowed(host: &Host) -> Result<bool, Refusal> {
    let compat = host
        .nr_adapter()
        .filter(|d| d.VendorId == 0x10de)
        .and_then(|d| route(&String::from_utf16_lossy(&d.Description)))
        .ok_or_else(|| Refusal::new("status.neural_card", "requires GeForce RTX 30, 40 or 50"))?;
    if crate::host::on_wine() || !matches!(host.nvidia_driver_version(), Some(61088..)) {
        return Err(Refusal::new("status.neural_driver", "requires native Windows and driver 610.88 or newer"));
    }
    Ok(compat)
}

pub(crate) fn prepare(model: Option<&str>, host: &Host) {
    if !launched() {
        return;
    }
    let pinned = allowed(host)
        .and_then(|compat| pin(model, compat).map_err(|why| Refusal::new("status.neural_library", why)));
    match pinned {
        Ok(file) => {
            let _ = PIN.set(file);
        }
        Err(refusal) => give_up(refusal),
    }
}

pub(crate) fn on() -> bool {
    PIN.get().is_some() && !REFUSED.load(Relaxed)
}

/// What the player asks of it while the title runs (the menu's
/// `neural_rendering`, or `COGNAC_NEURAL_RENDERING`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    /// On, and stepping aside while the title runs too slowly for it.
    Auto,
    On,
}

static MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(Mode::On as u8);

/// Asks for a mode, from any thread at any time. It runs in a session
/// started with it ([`prepare`]), or once the menu's [`pick`] has started it.
pub fn ask(mode: Mode) {
    // Select the cold state before the first upscaler dispatch. Otherwise
    // that dispatch allocates full-resolution guides before present has
    // had a chance to pause Auto. Warp and FG request their own inputs.
    let performance = crate::cardmem::performance_profile();
    if governed(mode, performance) == Mode::Auto && MODE.load(Relaxed) != mode as u8 && performance {
        let mut governor = held(&GOVERNOR);
        if governor.strength == 0.0 {
            governor.paused = true;
            governor.held_for = 0.0;
            AUTO_IDLE.store(true, Relaxed);
        }
    }
    MODE.store(mode as u8, Relaxed);
}

// Once the automatic fade ends the model has no reader for the two
// full-sized guide copies. The presentation clock continues to run.
static AUTO_IDLE: AtomicBool = AtomicBool::new(false);

/// Whether it reads the coming frames' depth and motion vectors.
pub(crate) fn wanted() -> bool {
    on() && match running() {
        Mode::On => true,
        Mode::Auto => !AUTO_IDLE.load(Relaxed),
        Mode::Off => held(&GOVERNOR).strength > 0.0,
    }
}

fn mode() -> Mode {
    match MODE.load(Relaxed) {
        0 => Mode::Off,
        1 => Mode::Auto,
        _ => Mode::On,
    }
}

/// What a mode asked for means on this profile. The model is an extra of
/// 9 to 19 ms of an RTX 3060 an evaluation, so on the performance profile
/// `on` steps aside for a slow stretch as `auto` does: picked in the menu
/// it ran every fourth frame of a whole session at 12 frames a second, a
/// steady stutter on top of its time.
fn governed(mode: Mode, performance: bool) -> Mode {
    if performance && mode == Mode::On { Mode::Auto } else { mode }
}

fn running() -> Mode {
    governed(mode(), crate::cardmem::performance_profile())
}

/// For the settings menu: why it does not run, empty while it does.
pub fn status() -> String {
    use larp_core::i18n::{format, text};
    if mode() == Mode::Off {
        return String::new();
    }
    if live::starting() {
        return text("status.neural_starting").to_owned();
    }
    if let Some(refusal) = &*held(&GIVEN_UP) {
        return refusal.text();
    }
    if !on() {
        return text("status.neural_not_there").to_owned();
    }
    if stands_for_generation() {
        return text("status.neural_frame_generation").to_owned();
    }
    if running() == Mode::Auto && held(&GOVERNOR).paused {
        let [slow, _] = bounds(crate::frame::cap());
        return format("status.neural_paused", &[&(1.0 / slow).round()]);
    }
    String::new()
}

/// Generated frames and the model do not go together: it lets go of its
/// memory while they are made.
fn stands_for_generation() -> bool {
    crate::slfg::live() || crate::dlssfg::wanted_or_running()
}

/// How much of the model's change is shown, and in [`Mode::Auto`] whether
/// any is: it comes and goes over [`FADE`] seconds, never from one frame to
/// the next, and once let go for a slow stretch it is only taken up again
/// after a fast one, longer each time it did not last.
struct Governor {
    last: Option<std::time::Instant>,
    strength: f32,
    paused: bool,
    /// Seconds of slow frames (running) or of fast ones (paused).
    held_for: f32,
    /// Seconds of fast frames it takes to come back.
    needs: f32,
    /// Since when nothing of it is shown.
    idle_since: Option<std::time::Instant>,
    /// [`bounds`].
    bounds: [f32; 2],
}

/// Seconds from none of the change to all of it.
const FADE: f32 = 0.75;
/// A frame this long or longer is slow, one this short or shorter fast.
const SLOW: f32 = 1.0 / 24.0;
const FAST: f32 = 1.0 / 29.0;
/// What is slow and what is fast in a title held to `cap` frames a second:
/// held to 20 or 25, as the city's profiles are, it never makes a frame of
/// [`FAST`] and only slow ones, and the model, picked as Auto, never came
/// back. There the pace that is asked for is fast, and a tenth under it slow.
fn bounds(cap: Option<u32>) -> [f32; 2] {
    let of = |part: f32| cap.map_or(0.0, |cap| 1.0 / (part * cap as f32));
    [SLOW.max(of(0.9)), FAST.max(of(0.95))]
}

/// Seconds of slow frames after which it steps aside.
const SLOW_FOR: f32 = 3.0;
const FAST_FOR: [f32; 2] = [6.0, 120.0];
/// A pause this long gives the memory back.
const LET_GO_AFTER: std::time::Duration = std::time::Duration::from_secs(20);

static GOVERNOR: Mutex<Governor> = Mutex::new(Governor::new());

impl Governor {
    const fn new() -> Governor {
        Governor {
            last: None,
            strength: 0.0,
            paused: false,
            held_for: 0.0,
            needs: FAST_FOR[0],
            idle_since: None,
            bounds: [SLOW, FAST],
        }
    }

    fn idle(&self) -> bool {
        self.paused && self.strength == 0.0
    }

    /// Paused for so long that its textures and the model's own memory are
    /// worth more to the title than the time to make them again.
    fn unused(&mut self, now: std::time::Instant) -> bool {
        if !self.idle() {
            self.idle_since = None;
            return false;
        }
        now.saturating_duration_since(*self.idle_since.get_or_insert(now)) >= LET_GO_AFTER
    }

    fn present(&mut self, mode: Mode, now: std::time::Instant) -> f32 {
        self.bounds = bounds(crate::frame::cap());
        self.scene(mode, now, crate::cardmem::performance_profile(), crate::frame::rendered_world())
    }

    fn scene(&mut self, mode: Mode, now: std::time::Instant, performance: bool, world: bool) -> f32 {
        // A fast boot or loading screen is not evidence that the first
        // world frame has room to instantiate and run the extra model.
        let automatic = performance && mode == Mode::Auto;
        if automatic && self.last.is_none() {
            self.paused = true;
        }
        let frame = self
            .last
            .replace(now)
            .map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f32());
        if automatic && self.paused && (!world || frame >= 0.5) {
            self.held_for = 0.0;
            // Keep fading an already running model while it has readers.
            return self.step(mode, 0.5);
        }
        self.step(mode, frame)
    }

    /// The strength for a frame that took `frame` seconds.
    fn step(&mut self, mode: Mode, frame: f32) -> f32 {
        if mode != Mode::Auto {
            (self.paused, self.held_for, self.needs) = (false, 0.0, FAST_FOR[0]);
        } else if frame < 0.5 {
            // A longer one is a load, which says nothing of the pace.
            let [slow, fast] = self.bounds;
            let counts = if self.paused { frame <= fast } else { frame >= slow };
            self.held_for = if counts {
                self.held_for + frame
            } else {
                (self.held_for - 2.0 * frame).max(0.0)
            };
            if !self.paused && self.held_for >= SLOW_FOR {
                (self.paused, self.held_for) = (true, 0.0);
                tracing::info!("neural: stepped aside, the title runs under {:.0} frames a second", 1.0 / slow);
            } else if self.paused && self.held_for >= self.needs {
                (self.paused, self.held_for) = (false, 0.0);
                self.needs = (self.needs * 2.0).min(FAST_FOR[1]);
                tracing::info!("neural: back");
            }
        }
        let shown = mode != Mode::Off && !self.paused;
        // At least a step a frame at the slowest pace it fades over.
        let step = frame.min(0.1) / FADE;
        self.strength = if shown {
            (self.strength + step).min(1.0)
        } else {
            (self.strength - step).max(0.0)
        };
        self.strength
    }
}

/// The state the proxy is in between lists: read by the model.
const PROXY_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
/// The model's output rests in UAV state, the resolved picture in COMMON.
const OUTPUT_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
/// The proxy's and the model's format: the one the model was seen to take.
const PROXY_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
/// HDR10: the most a pixel's light is raised by the model's change.
const MAX_RATIO: f32 = 2.0;
/// Refused evaluations in a row before neural rendering is given up.
const GIVE_UP_AFTER: u32 = 8;
/// After the first and a warm sample, time one evaluation per 16 on
/// each queue. Counting presents instead can alias a four-frame cadence.
const TIMED: u64 = 16;

/// Successful evaluations on either queue.
static RUNS: AtomicU64 = AtomicU64::new(0);
/// The model's last measured time on the card, in microseconds (0: none yet).
static MODEL_US: AtomicU64 = AtomicU64::new(0);

/// For the performance monitor: how neural rendering stands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Standing {
    /// The player asks for it, and it is there to run.
    pub(crate) asked: bool,
    pub(crate) there: bool,
    /// Let go for a slow stretch ([`Mode::Auto`]).
    pub(crate) paused: bool,
    /// A session is being made ready ([`live`]).
    pub(crate) starting: bool,
    /// Aside while frames are generated.
    pub(crate) for_generation: bool,
    /// Frames evaluated since the start.
    pub(crate) runs: u64,
    pub(crate) model_ms: Option<f32>,
}

pub(crate) fn standing() -> Standing {
    let us = MODEL_US.load(Relaxed);
    Standing {
        asked: mode() != Mode::Off && live::asked(),
        starting: live::starting(),
        for_generation: on() && stands_for_generation(),
        there: on(),
        paused: running() == Mode::Auto && held(&GOVERNOR).paused,
        runs: RUNS.load(Relaxed),
        model_ms: (us != 0).then_some(us as f32 / 1000.0),
    }
}
/// The upscaler's context went: everything of ours goes at the next present.
static CLEAR: AtomicBool = AtomicBool::new(false);

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// `COGNAC_NEURAL_SCALE` (25, 50, 75 or 100: percent of each side the model
/// works at). Otherwise 25 for the openNR model of RTX 30 and 40
/// (on an RTX 3060 at 2560x1440: 6 ms of GPU time a frame, 16 at 50, 30 at 75
/// and 52 at 100), 100 for RTX 50.
fn parse_scale(value: Option<&str>, compat: bool) -> f32 {
    match value.map(str::trim) {
        Some("25") => 0.25,
        Some("50") => 0.5,
        Some("75") => 0.75,
        Some("100") => 1.0,
        _ if compat => 0.25,
        _ => 1.0,
    }
}

fn scale() -> f32 {
    static SCALE: OnceLock<f32> = OnceLock::new();
    *SCALE.get_or_init(|| {
        parse_scale(
            std::env::var("COGNAC_NEURAL_SCALE").ok().as_deref(),
            PIN.get().is_some_and(|p| p.compat.is_some()),
        )
    })
}

/// What a motion vector's texel is multiplied by to be a part of the
/// picture: the title's scale brings it to pixels of the `used` part of its
/// texture.
fn motion_step(scale: [f32; 2], used: [u32; 2]) -> [f32; 2] {
    [0, 1].map(|i| {
        let step = scale_or_one(scale[i]) / used[i].max(1) as f32;
        if step.is_finite() { step } else { 0.0 }
    })
}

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


/// The model's working size for a picture of `size` at `scale`: even, and
/// at least 64 pixels a side (the picture's own size at a scale of 1).
fn work_size(size: [u32; 2], scale: f32) -> [u32; 2] {
    if scale >= 1.0 {
        return size;
    }
    let side = |v: u32| (((v as f32 * scale).round() as u32) & !1).clamp(64.min(v), v);
    [side(size[0]), side(size[1])]
}

/// Model defaults shared by creation and evaluation.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tuning {
    preset: u32,
    style: u32,
    intensity: f32,
    local_structure: f32,
    local_tone: f32,
    skin_structure: f32,
    auto_mask: bool,
}

impl Tuning {
    const DEFAULT: Tuning = Tuning {
        preset: 0,
        style: 0,
        intensity: 1.0,
        local_structure: 1.0,
        local_tone: 0.0,
        skin_structure: -1.0,
        auto_mask: true,
    };

    /// Read by the model when the feature is made, and given again at
    /// every evaluation.
    fn set(&self, map: &Map) {
        map.set_f32(c"DLSSNR.Intensity", self.intensity);
        map.set_u32(c"DLSSNR.Style", self.style);
        map.set_f32(c"DLSSNR.LocalStructureStrength", self.local_structure);
        map.set_f32(c"DLSSNR.LocalToneStrength", self.local_tone);
        map.set_f32(c"DLSSNR.SkinStructureStrength", self.skin_structure);
        map.set_u32(c"DLSSNR.UseAutoMask", u32::from(self.auto_mask));
    }
}

/// How our passes read and write the title's picture.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Picture {
    /// HDR10: PQ over BT.2020.
    hdr: bool,
    /// The format our passes view the picture in.
    view: DXGI_FORMAT,
    /// That view decodes sRGB itself.
    srgb_view: bool,
    /// The resolved picture's format: the view's without sRGB (an
    /// unordered access view cannot be sRGB), and one a copy takes to the
    /// picture.
    store: DXGI_FORMAT,
}

/// The picture's resource format as our passes take it, where they can:
/// 8 or 10 bits a channel, and HDR10 (`hdr`, the swap chain's colour
/// space) only in 10 bits.
fn picture(resource: DXGI_FORMAT, hdr: bool) -> Option<Picture> {
    let (view, srgb_view) = match resource.0 {
        27 | 28 => (28, false),
        29 => (29, true),
        87 | 90 => (87, false),
        91 => (91, true),
        23 | 24 => (24, false),
        _ => return None,
    };
    if hdr && view != 24 {
        return None;
    }
    let store = match view {
        29 => 28,
        91 => 87,
        v => v,
    };
    Some(Picture {
        hdr,
        view: DXGI_FORMAT(view),
        srgb_view,
        store: DXGI_FORMAT(store),
    })
}

fn valid_surface(
    desc: &D3D12_RESOURCE_DESC,
    size: [u32; 2],
    format: DXGI_FORMAT,
    kind: Picture,
) -> bool {
    desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && desc.Width == u64::from(size[0])
        && desc.Height == size[1]
        && size.into_iter().all(|side| side >= 64)
        && desc.MipLevels == 1
        && desc.DepthOrArraySize == 1
        && desc.SampleDesc.Count == 1
        && desc.SampleDesc.Quality == 0
        && desc.Flags.0 & D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE.0 == 0
        && format == kind.store
}

fn usable(device: &ID3D12Device, format: DXGI_FORMAT, store: bool, sample: bool) -> bool {
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
        Format: format,
        ..Default::default()
    };
    // SAFETY: a plain query into a struct of its size.
    let asked = unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_FORMAT_SUPPORT,
            (&raw mut support).cast(),
            size_of_val(&support) as u32,
        )
    };
    asked.is_ok()
        && support.Support1.0 & D3D12_FORMAT_SUPPORT1_SHADER_LOAD.0 != 0
        && (!sample || support.Support1.0 & D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE.0 != 0)
        && (!store
            || (support.Support1.0 & D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW.0 != 0
                && support.Support2.0 & D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE.0 != 0))
}

fn slot_available(next: u64, finished: u64) -> bool {
    next.saturating_sub(u64::from(VIEW_RING)) <= finished
}

/// A motion vector scale as the upscalers take it: 0 says none, which is 1.
fn scale_or_one(v: f32) -> f32 {
    if v == 0.0 { 1.0 } else { v }
}

/// The part of a guide texture the frame uses, within the texture: the
/// whole texture where the frame did not say (a size of 0).
fn guide_region(used: [u32; 2], texture: [u32; 2]) -> [u32; 2] {
    [
        if used[0] == 0 {
            texture[0]
        } else {
            used[0].min(texture[0])
        },
        if used[1] == 0 {
            texture[1]
        } else {
            used[1].min(texture[1])
        },
    ]
}

/// Our textures: the proxies the model is shown (this frame's and the
/// last's, taking turns) and what it gives, at its working size; the steadied ratio (log, with the proxy's luma in alpha)
/// there, this frame's and the last's, taking turns; and the resolved
/// picture at the picture's.
#[derive(Clone)]
struct Textures {
    proxies: [ID3D12Resource; 2],
    model: ID3D12Resource,
    gains: [ID3D12Resource; 2],
    resolved: Arc<HostTexture>,
}

/// The steadied ratio's format.
const GAIN_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;

/// Our compute passes (`nr/shader.hlsl`): the root signature, the
/// pipeline and a ring of descriptors.
#[derive(Clone)]
struct Pass {
    device: ID3D12Device,
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
}

const SHADER: &str = include_str!("nr/shader.hlsl");

/// The shader's constants, as its `Params`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Constants {
    mode: u32,
    hdr: u32,
    src_srgb: u32,
    same_size: u32,
    src: [u32; 2],
    work: [u32; 2],
    white: f32,
    max_ratio: f32,
    reset: f32,
    /// How much of the change is laid on the picture ([`Governor`]).
    strength: f32,
    /// A motion vector times this is a part of the picture.
    motion: [f32; 2],
    /// The part of the motion vector texture in use; zero: none.
    vectors: [f32; 2],
    /// The frame the model's answer is to: none (0), the last (1), this (2).
    fresh: u32,
    unused: [u32; 3],
}

const CONSTANT_WORDS: u32 = (size_of::<Constants>() / 4) as u32;
const _: () = assert!(CONSTANT_WORDS == 20);

/// Views a pass reads; the one it writes stands behind them.
const READS: u32 = 5;
/// Descriptors a frame takes: a pass's views, for each of the three passes.
const VIEWS_PER_FRAME: u32 = 3 * (READS + 1);
/// Frames whose descriptors are kept before they are written again: more
/// than lists of ours are ever in flight.
const VIEW_RING: u32 = 16;

impl Pass {
    fn new(device: &ID3D12Device) -> Result<Pass, String> {
        let ranges = [
            D3D12_DESCRIPTOR_RANGE {
                RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
                NumDescriptors: READS,
                BaseShaderRegister: 0,
                RegisterSpace: 0,
                OffsetInDescriptorsFromTableStart: 0,
            },
            D3D12_DESCRIPTOR_RANGE {
                RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
                NumDescriptors: 1,
                BaseShaderRegister: 0,
                RegisterSpace: 0,
                OffsetInDescriptorsFromTableStart: READS,
            },
        ];
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        ShaderRegister: 0,
                        RegisterSpace: 0,
                        Num32BitValues: CONSTANT_WORDS,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: ranges.len() as u32,
                        pDescriptorRanges: ranges.as_ptr(),
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            ..Default::default()
        };
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        let code = crate::host::compile(
            SHADER,
            windows::core::s!("main"),
            windows::core::s!("cs_5_1"),
        )
        .map_err(|e| format!("its shader did not compile ({e})"))?;
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        // SAFETY: the descriptions point at live parameters, ranges, sampler
        // and code; the blob's bytes are used before it is dropped.
        unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)
                .map_err(|e| format!("its root signature was refused ({e})"))?;
            let blob = blob.ok_or("no root signature blob")?;
            let bytes = std::slice::from_raw_parts(
                blob.GetBufferPointer().cast::<u8>(),
                blob.GetBufferSize(),
            );
            let root: ID3D12RootSignature = device
                .CreateRootSignature(0, bytes)
                .map_err(|e| format!("its root signature was not made ({e})"))?;
            let pipeline: ID3D12PipelineState = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE {
                        pShaderBytecode: code.as_ptr().cast(),
                        BytecodeLength: code.len(),
                    },
                    ..Default::default()
                })
                .map_err(|e| format!("its pipeline was not made ({e})"))?;
            let views: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: VIEWS_PER_FRAME * VIEW_RING,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .map_err(|e| format!("its descriptor heap was not made ({e})"))?;
            Ok(Pass {
                device: device.clone(),
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                root,
                pipeline,
                views,
            })
        }
    }

    /// Records one dispatch over `groups_of` pixels into `list`: `read` as
    /// t0 to t4 (none: a null view), `target` as u0, with `constants`.
    /// Descriptors from `slot` on are written: no list still to run may
    /// use them.
    ///
    /// # Safety
    /// An open list of ours; the resources live and in the states the
    /// views ask for until the list has run.
    unsafe fn dispatch(
        &self,
        list: &ID3D12GraphicsCommandList,
        slot: u32,
        read: [Option<(&ID3D12Resource, DXGI_FORMAT)>; READS as usize],
        target: (&ID3D12Resource, DXGI_FORMAT),
        constants: &Constants,
        groups_of: [u32; 2],
    ) {
        let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: self.cpu + ((slot + at) * self.step) as usize,
        };
        let srv = |format: DXGI_FORMAT| D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV {
                    MostDetailedMip: 0,
                    MipLevels: 1,
                    ..Default::default()
                },
            },
        };
        // SAFETY: the caller's.
        unsafe {
            for (at, view) in read.iter().enumerate() {
                let at = cpu(at as u32);
                match view {
                    Some((resource, format)) => {
                        self.device
                            .CreateShaderResourceView(*resource, Some(&srv(*format)), at)
                    }
                    None => self.device.CreateShaderResourceView(
                        None::<&ID3D12Resource>,
                        Some(&srv(PROXY_FORMAT)),
                        at,
                    ),
                }
            }
            let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: target.1,
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_UAV {
                        MipSlice: 0,
                        PlaneSlice: 0,
                    },
                },
            };
            self.device.CreateUnorderedAccessView(
                target.0,
                None::<&ID3D12Resource>,
                Some(&uav),
                cpu(READS),
            );
            // Resolve always follows gain on this list with no NGX work
            // in between. Only constants and descriptor table change.
            if constants.mode != 1 {
                list.SetDescriptorHeaps(&[Some(self.views.clone())]);
                list.SetComputeRootSignature(&self.root);
                list.SetPipelineState(&self.pipeline);
            }
            list.SetComputeRoot32BitConstants(0, CONSTANT_WORDS, (&raw const *constants).cast(), 0);
            list.SetComputeRootDescriptorTable(
                1,
                D3D12_GPU_DESCRIPTOR_HANDLE {
                    ptr: self.gpu + u64::from(slot * self.step),
                },
            );
            list.Dispatch(groups_of[0].div_ceil(8), groups_of[1].div_ceil(8), 1);
        }
    }
}

/// A texture of ours for a picture of `width` by `height` in `format`.
fn texture(
    host: &Host,
    [width, height]: [u32; 2],
    format: DXGI_FORMAT,
    flags: D3D12_RESOURCE_FLAGS,
    state: D3D12_RESOURCE_STATES,
) -> Result<ID3D12Resource, String> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(width),
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Flags: flags,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a texture.
    unsafe {
        host.device.CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_NONE,
            &desc,
            state,
            None,
            &mut made,
        )
    }
    .map_err(|e| {
        format!(
            "a {width}x{height} texture of format {} could not be made ({e})",
            format.0
        )
    })?;
    made.inspect(|t| {
        crate::hostmem::committed(crate::hostmem::Pool::FrameGen, &heap, t);
        crate::residency::set_resource(&host.device, t, crate::residency::Priority::Critical);
    })
        .ok_or_else(|| "a texture was not made".to_owned())
}

/// A map of the core's for the feature, with what the model reads when the
/// feature is made: its size, its tuning, and no interface or mask inputs.
fn configure_creation(map: &Map, [width, height]: [u32; 2], tuning: &Tuning) {
    map.set_u32(c"DLSSNR.Enabled", 1);
    map.set_u32(c"DLSSNR.Width", width);
    map.set_u32(c"DLSSNR.Height", height);
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"DLSSNR.Hint.Render.Preset", tuning.preset);
    tuning.set(map);
    map.set_u32(c"DLSSNR.UICorrection", 1);
    for name in [
        c"DLSSNR.ControlMask",
        c"DLSSNR.UI",
        c"DLSSNR.UIAlpha",
        c"DLSSNR.Backbuffer",
    ] {
        map.set_resource(name, std::ptr::null_mut());
    }
    for name in [
        c"DLSSNR.UISubrectBaseX",
        c"DLSSNR.UISubrectBaseY",
        c"DLSSNR.UISubrectWidth",
        c"DLSSNR.UISubrectHeight",
        c"DLSSNR.UIAlphaSubrectBaseX",
        c"DLSSNR.UIAlphaSubrectBaseY",
        c"DLSSNR.UIAlphaSubrectWidth",
        c"DLSSNR.UIAlphaSubrectHeight",
        c"DLSSNR.BackbufferSubrectBaseX",
        c"DLSSNR.BackbufferSubrectBaseY",
        c"DLSSNR.BackbufferSubrectWidth",
        c"DLSSNR.BackbufferSubrectHeight",
    ] {
        map.set_u32(name, 0);
    }
}

/// What one evaluation is given.
struct Frame<'a> {
    proxy: &'a ID3D12Resource,
    model: &'a ID3D12Resource,
    inputs: &'a crate::dlssfg::NrInputs,
    size: [u32; 2],
    reset: bool,
    /// Frames since the one the model was last shown: the motion vectors go
    /// back one, and its history is that many.
    steps: u32,
}

/// What the model reads at an evaluation: the frame's resources, the part
/// of each it uses, and how its guides are encoded.
fn set_evaluation(map: &Map, frame: &Frame, tuning: &Tuning) {
    let Frame {
        proxy,
        model,
        inputs,
        size,
        reset,
        steps,
    } = frame;
    map.set_resource(c"DLSSNR.Color", proxy.as_raw());
    map.set_resource(c"DLSSNR.Depth", inputs.depth.as_raw());
    map.set_resource(c"DLSSNR.MVec", inputs.vectors.as_raw());
    map.set_resource(c"DLSSNR.Output", model.as_raw());
    map.set_u32(c"DLSSNR.Enabled", 1);
    map.set_u32(c"DLSSNR.Width", size[0]);
    map.set_u32(c"DLSSNR.Height", size[1]);
    map.set_u32(c"DLSSNR.DepthInverted", u32::from(inputs.depth_inverted));
    map.set_u32(c"DLSSNR.Reset", u32::from(*reset));
    let extent = |texture: &ID3D12Resource| {
        // SAFETY: a live resource.
        let desc = unsafe { texture.GetDesc() };
        [desc.Width as u32, desc.Height]
    };
    let depth = guide_region(inputs.render, extent(&inputs.depth));
    let vectors = guide_region(inputs.vectors_size, extent(&inputs.vectors));
    for (base_x, base_y, width, height, region) in [
        (
            c"DLSSNR.ColorSubrectBaseX",
            c"DLSSNR.ColorSubrectBaseY",
            c"DLSSNR.ColorSubrectWidth",
            c"DLSSNR.ColorSubrectHeight",
            *size,
        ),
        (
            c"DLSSNR.OutputSubrectBaseX",
            c"DLSSNR.OutputSubrectBaseY",
            c"DLSSNR.OutputSubrectWidth",
            c"DLSSNR.OutputSubrectHeight",
            *size,
        ),
        (
            c"DLSSNR.DepthSubrectBaseX",
            c"DLSSNR.DepthSubrectBaseY",
            c"DLSSNR.DepthSubrectWidth",
            c"DLSSNR.DepthSubrectHeight",
            depth,
        ),
        (
            c"DLSSNR.MVecSubrectBaseX",
            c"DLSSNR.MVecSubrectBaseY",
            c"DLSSNR.MVecSubrectWidth",
            c"DLSSNR.MVecSubrectHeight",
            vectors,
        ),
    ] {
        map.set_u32(base_x, 0);
        map.set_u32(base_y, 0);
        map.set_u32(width, region[0]);
        map.set_u32(height, region[1]);
    }
    // The title's own encoding, as its upscaler is told it, over the frames
    // the model did not see.
    let back = (*steps).max(1) as f32;
    map.set_f32(c"DLSSNR.MVecScaleX", scale_or_one(inputs.vectors_scale[0]) * back);
    map.set_f32(c"DLSSNR.MVecScaleY", scale_or_one(inputs.vectors_scale[1]) * back);
    tuning.set(map);
}

/// The NGX feature and the map it is made and evaluated with.
struct Feature {
    session: Option<Arc<compat::Session>>,
    ngx: &'static Ngx,
    handle: usize,
    params: usize,
}

impl Feature {
    fn map(&self) -> Map {
        Map {
            params: self.params as *mut Params,
            layout: self.ngx.layout,
        }
    }

    fn create(&mut self, list: &ID3D12GraphicsCommandList) -> u32 {
        let _held = crate::dlss::lock();
        let mut handle = std::ptr::null_mut();
        let create = self.session.as_ref().map_or(self.ngx.create, |s| s.create);
        // SAFETY: an open list of ours, a live map and a writable out pointer.
        let result = caller::scoped(|| unsafe {
            create(
                list.as_raw(),
                FEATURE,
                self.params as *mut Params,
                &mut handle,
            )
        });
        self.handle = handle as usize;
        result
    }

    fn evaluate(&self, list: &ID3D12GraphicsCommandList, set: impl FnOnce(&Map)) -> u32 {
        let _held = crate::dlss::lock();
        let map = self.map();
        set(&map);
        let evaluate = self
            .session
            .as_ref()
            .map_or(self.ngx.evaluate, |s| s.evaluate);
        // SAFETY: a live feature and map, and an open list whose resources
        // are kept until our fence passes it.
        caller::scoped(|| unsafe {
            evaluate(
                list.as_raw(),
                self.handle as *const c_void,
                map.params,
                std::ptr::null(),
            )
        })
    }
}

impl Drop for Feature {
    fn drop(&mut self) {
        let _held = crate::dlss::lock();
        let release = self
            .session
            .as_ref()
            .map_or(self.ngx.release, |s| s.release);
        // SAFETY: both came from NGX, and our fence passed the last list naming them.
        unsafe {
            if self.handle != 0 {
                caller::scoped(|| release(self.handle as *mut c_void));
            }
            (self.ngx.destroy)(self.params as *mut Params);
        }
    }
}

// Move model loading off the first present. The actual feature still needs
// the first valid surface. If preparation fails, keep the lazy path intact.
pub(crate) fn warm_session(host: &Host, ngx: &Ngx) {
    if !crate::cardmem::governed_profile()
        || !on()
        || mode() == Mode::Off
        || PIN.get().is_none_or(|p| p.compat.is_none())
        || std::env::var("COGNAC_FRAME_GENERATION").as_deref() != Ok("off")
    {
        return;
    }
    let mut state = held(&STATE);
    if state.is_some() {
        return;
    }
    let Ok(mut ready) = State::new(host) else { return };
    if let Ok((Some(session), _)) = session(host, ngx) {
        ready.session = Some(session);
        *state = Some(ready);
    }
}

/// A session of the compatibility build's (RTX 50: none, NGX itself has the
/// model), and for how long NGX's lock was held for it.
fn session(host: &Host, ngx: &Ngx) -> Result<(Option<Arc<compat::Session>>, std::time::Duration), String> {
    let Some(path) = PIN.get().and_then(|p| p.compat.as_deref()) else {
        let _held = crate::dlss::lock();
        let began = std::time::Instant::now();
        let caps = query_capabilities(ngx);
        return if supported(caps) {
            Ok((None, began.elapsed()))
        } else {
            Err(format!("DLSSNR not supported by NGX {caps:?}"))
        };
    };
    compat::Session::open(path, &host.device, ngx).map(|(s, held_for)| (Some(Arc::new(s)), held_for))
}

fn prepared(
    session: Option<Arc<compat::Session>>,
    ngx: &'static Ngx,
    work: [u32; 2],
) -> Result<Feature, String> {
    let _held = crate::dlss::lock();
    let mut params = std::ptr::null_mut();
    // SAFETY: the core writes a private capability map, which the feature destroys.
    let result = unsafe { (ngx.capability)(&mut params) };
    if !succeeded(result) || params.is_null() {
        return Err(format!("no NGX parameter map ({})", result_text(result)));
    }
    let feature = Feature {
        session,
        ngx,
        handle: 0,
        params: params as usize,
    };
    configure_creation(&feature.map(), work, &Tuning::DEFAULT);
    Ok(feature)
}

/// GPU time of a pass now and then, for the log.
fn time_evaluation(n: u64) -> bool {
    n == 4 || n % TIMED == 0
}

struct Timer {
    what: &'static str,
    heap: ID3D12QueryHeap,
    readback: ID3D12Resource,
    hz: u64,
    pending: Option<u64>,
    evaluations: u64,
    /// Milliseconds: the model, and the whole pass.
    last: Option<[f64; 2]>,
}

impl Timer {
    fn new(host: &Host, hz: Option<u64>, what: &'static str) -> Option<Timer> {
        let hz = hz.filter(|&hz| hz > 0)?;
        let desc = D3D12_QUERY_HEAP_DESC {
            Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
            Count: 4,
            NodeMask: 0,
        };
        let mut heap = None;
        // SAFETY: plain creation of a query heap.
        unsafe { host.device.CreateQueryHeap(&desc, &mut heap) }.ok()?;
        Some(Timer {
            what,
            heap: heap?,
            readback: host.read_back_buffer(crate::hostmem::Pool::FrameGen, 32)?,
            hz,
            pending: None,
            evaluations: 0,
            last: None,
        })
    }

    fn sample(&mut self, evaluating: bool) -> bool {
        if !evaluating {
            return false;
        }
        let n = self.evaluations;
        self.evaluations += 1;
        self.pending.is_none() && time_evaluation(n)
    }

    fn mark(&self, list: &ID3D12GraphicsCommandList, index: u32) {
        // SAFETY: an open list; no other list uses the heap until it has run.
        unsafe {
            list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, index);
            if index == 3 {
                list.ResolveQueryData(
                    &self.heap,
                    D3D12_QUERY_TYPE_TIMESTAMP,
                    0,
                    4,
                    &self.readback,
                    0,
                );
            }
        }
    }

    fn reap(&mut self, finished: u64) {
        if self.pending.is_none_or(|fence| finished < fence) {
            return;
        }
        self.pending = None;
        let mut data = std::ptr::null_mut();
        // SAFETY: the resolve has run and the buffer holds four u64s.
        let ticks = unsafe {
            let range = D3D12_RANGE { Begin: 0, End: 32 };
            if self.readback.Map(0, Some(&range), Some(&mut data)).is_err() || data.is_null() {
                return;
            }
            let ticks = data.cast::<[u64; 4]>().read_unaligned();
            self.readback.Unmap(0, Some(&D3D12_RANGE::default()));
            ticks
        };
        if ticks.is_sorted() && ticks[2] > ticks[1] {
            let ms = |ticks: u64| ticks as f64 * 1000.0 / self.hz as f64;
            let [model, whole] = [ms(ticks[2] - ticks[1]), ms(ticks[3] - ticks[0])];
            if model <= 0.05 {
                return;
            }
            self.last = Some([model, whole]);
            MODEL_US.store((model * 1000.0).round() as u64, Relaxed);
            tracing::info!(
                "neural: GPU time {whole:.2} ms {} ({model:.2} ms the model), {} frames evaluated",
                self.what,
                RUNS.load(Relaxed)
            );
        }
    }
}

/// A title texture a list of ours reads, let go of as the host does.
struct Held(Option<ID3D12Resource>);
impl Drop for Held {
    fn drop(&mut self) {
        if let Some(texture) = self.0.take() {
            crate::host::retire(texture);
        }
    }
}

/// A list of ours and its allocator, and our fence's value behind its last run.
struct OwnList {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    sent: u64,
}

/// A queue our lists run on, and our fence behind them.
struct Lane {
    kind: D3D12_COMMAND_LIST_TYPE,
    /// A queue of ours; none: the graphics queue, behind the title's lists.
    queue: Option<ID3D12CommandQueue>,
    fence: ID3D12Fence,
    sent: u64,
    lists: Vec<OwnList>,
    timer: Option<Timer>,
}

impl Lane {
    /// The graphics queue's, or (`beside`) one of ours for compute, which the
    /// card runs beside it.
    fn new(host: &Host, beside: bool) -> Result<Lane, String> {
        // SAFETY: plain object creation.
        let fence = unsafe {
            host.device
                .CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE)
        }
        .map_err(|e| format!("no fence ({e})"))?;
        if !beside {
            return Ok(Lane {
                kind: D3D12_COMMAND_LIST_TYPE_DIRECT,
                queue: None,
                fence,
                sent: 0,
                lists: Vec::new(),
                timer: Timer::new(host, host.graphics_timestamp_frequency(), "an inline evaluation including composition"),
            });
        }
        let desc = D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_COMPUTE,
            ..Default::default()
        };
        // SAFETY: as above.
        let queue: ID3D12CommandQueue = unsafe { host.device.CreateCommandQueue(&desc) }
            .map_err(|e| format!("no compute queue ({e})"))?;
        // SAFETY: a plain query of a live queue.
        let hz = unsafe { queue.GetTimestampFrequency() }.ok();
        Ok(Lane {
            kind: D3D12_COMMAND_LIST_TYPE_COMPUTE,
            queue: Some(queue),
            fence,
            sent: 0,
            lists: Vec::new(),
            timer: Timer::new(host, hz, "an evaluation beside the title's frame"),
        })
    }

    /// The value our fence has passed, with the times read back. None: the
    /// device is gone, and nothing can be said to have finished.
    fn reap(&mut self) -> Option<u64> {
        // SAFETY: our fence.
        let finished = unsafe { self.fence.GetCompletedValue() };
        if finished == u64::MAX {
            return None;
        }
        if let Some(timer) = &mut self.timer {
            timer.reap(finished);
        }
        Some(finished)
    }

    /// Records with `record` into a list of ours whose last run has finished
    /// (a new one if none has) and runs it on the lane's queue, behind
    /// `behind` where another lane's work is read.
    fn run(
        &mut self,
        host: &Host,
        finished: u64,
        behind: Option<(&ID3D12Fence, u64)>,
        record: impl FnOnce(&ID3D12GraphicsCommandList),
    ) -> Result<(), String> {
        let index = match self.lists.iter().position(|l| l.sent <= finished) {
            Some(i) => i,
            None => {
                let kind = self.kind;
                // SAFETY: plain object creation.
                let made = unsafe {
                    (|| -> windows::core::Result<OwnList> {
                        let allocator: ID3D12CommandAllocator =
                            host.device.CreateCommandAllocator(kind)?;
                        let list: ID3D12GraphicsCommandList =
                            host.device.CreateCommandList(0, kind, &allocator, None)?;
                        list.Close()?;
                        Ok(OwnList {
                            allocator,
                            list,
                            sent: 0,
                        })
                    })()
                };
                self.lists
                    .push(made.map_err(|e| format!("no command list ({e})"))?);
                self.lists.len() - 1
            }
        };
        let own = &mut self.lists[index];
        // SAFETY: the list's last run has finished.
        unsafe {
            (|| -> windows::core::Result<()> {
                own.allocator.Reset()?;
                own.list.Reset(&own.allocator, None)?;
                record(&own.list);
                own.list.Close()
            })()
        }
        .map_err(|e| format!("a list of ours did not record ({e})"))?;
        let value = self.sent + 1;
        let ran = match &self.queue {
            None => host.run_own_over_picture(&own.list, behind, &self.fence, value),
            // SAFETY: a closed list, a queue and fences of ours.
            Some(queue) => unsafe {
                (|| {
                    if let Some((fence, value)) = behind {
                        queue.Wait(fence, value)?;
                    }
                    queue.ExecuteCommandLists(&[Some(own.list.cast()?)]);
                    queue.Signal(&self.fence, value)
                })()
            },
        };
        // Counted even where the signal failed: what it names stays held then.
        self.sent = value;
        own.sent = value;
        ran.map_err(|e| format!("a list of ours was not followed ({e})"))
    }
}

/// How many frames the model is shown one of ([`Pace::every`]).
struct Pace {
    last: Option<std::time::Instant>,
    /// Seconds a frame, evened out.
    frame: f32,
    every: u32,
}

impl Pace {
    const fn new() -> Pace {
        Pace { last: None, frame: 0.0, every: 1 }
    }

    fn present(&mut self, now: std::time::Instant) -> u32 {
        let frame = self
            .last
            .replace(now)
            .map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f32());
        self.step(frame)
    }

    /// Every frame at a good pace; every second one while the title runs
    /// under 28 frames a second, until it runs over 34 again: the model's
    /// time is the title's then, and what it changes follows the surfaces
    /// over the frame between. Every third one under 21, until over 24: an
    /// evaluation beside a full graphics queue takes 11 to 13 ms of an RTX
    /// 3060, an eighth of the card's time at 18 frames with one of two.
    fn step(&mut self, frame: f32) -> u32 {
        if frame > 0.0 && frame < 0.5 {
            self.frame = if self.frame == 0.0 { frame } else { self.frame + (frame - self.frame) * 0.1 };
        }
        let slow = |fps: f32| self.frame > 1.0 / fps;
        self.every = match self.every {
            _ if slow(21.0) => 3,
            3 if slow(24.0) => 3,
            _ if slow(28.0) => 2,
            1 => 1,
            _ if slow(34.0) => 2,
            _ => 1,
        };
        self.every
    }
}

// Reprojection between evaluations needs motion vectors. The first frame
// of every camera cut still gets its own answer, regardless of cadence.
fn interval(base: u32, motion: bool, level: u8, cinematic: bool) -> u32 {
    if !motion || base == 1 {
        base
    } else if level >= 2 || (cinematic && base >= 3) {
        4
    } else if level > 0 || cinematic {
        base.max(3)
    } else {
        base
    }
}

/// [`interval`] on the city's profiles and on the ray-traced one, which is held to 40 ms a frame:
/// one frame of four at every pace under 28 to 34 frames a second. An
/// evaluation is 11 to 13 ms of an RTX 3060 that fall on one frame: in the
/// run of 24 December, with one frame of three, a frame differed from the
/// next by 5 ms in the median and mostly 45 to 60 at the 95th percentile,
/// against 1 and 3 to 9 once the model was switched off.
fn steady_interval(base: u32, motion: bool) -> u32 {
    if motion && base > 1 { 4 } else { base }
}

/// Select dimensions when creating the NGX feature. Recreating it while
/// driving would repeat the cold start and briefly double its VRAM. The
/// profiles held to 50 and to 40 ms reserve only a quarter-size model. In the
/// drive of 25 December, at 50 percent, the card went from 41 to some 52 ms a
/// frame in the same kitchen when the model came on: 44 ms for each frame it
/// was shown, against the 16 it takes by itself. At 25 percent the comparison of
/// 22 December gave 2.6 ms a frame. What it works at is no part of how
/// sharp the picture is: its answer is a change of light laid on the picture of
/// full size (`nr/shader.hlsl`). No config is written.
fn working_scale(requested: f32, stable: bool) -> f32 {
    if stable { requested.min(0.25) } else { requested }
}

/// The real present interval is smoothed by Pace. Change cadence only
/// under sustained load at the last quality step, and recover with margin.
/// Never extend a history that has no way to follow a moving surface.
/// `held`: the profile's frame time.
fn city_interval(every: u32, motion: bool, last_step: bool, ms: f32, held: f32, reduced: &mut bool) -> u32 {
    if !motion || !last_step || ms <= held * 1.01 {
        *reduced = false;
    } else if ms >= held * 1.06 {
        *reduced = true;
    }
    if *reduced { every.max(6) } else { every }
}

/// Everything neural rendering has on the host, under one lock.
///
/// The model takes 9 to 11 ms of an RTX 3060 at 2560x1440, in which the
/// graphics queue did nothing else while it stood between the title's
/// frames. It is given this frame on a compute queue of our own instead
/// (`side`), beside the title's next frame, and its answer is laid on that
/// one along the motion vectors (`nr/shader.hlsl`, `g_fresh` 1). Only a
/// frame with nothing before it (a cut, the first) waits for its own answer,
/// so that the change never blinks.
struct State {
    main: Lane,
    side: Option<Lane>,
    pass: Pass,
    made_for: Option<([u32; 2], Picture, [u32; 2])>,
    textures: Option<Textures>,
    // Per-device query. A changed motion-vector format needs a new check.
    motion_support: Option<(DXGI_FORMAT, bool)>,
    // Lists on both lanes are submitted in order. Only inputs and the
    // presented surface vary per frame. retire_made owns the shared set.
    frames: std::collections::VecDeque<([u64; 2], crate::dlssfg::NrInputs, Held)>,
    session: Option<Arc<compat::Session>>,
    /// The feature and the main fence's value behind the list that made it.
    feature: Option<(Arc<Feature>, u64)>,
    /// Things lists of ours name, each until both our fences pass its values.
    retiring: Vec<([u64; 2], Box<dyn Any + Send>)>,
    last_serial: u64,
    /// The last present was not of ours: nothing there is of the frame before.
    gap: bool,
    /// Which of the two proxies and ratio textures this frame writes.
    flip: usize,
    /// The model was shown the last frame, on the side lane.
    asked: bool,
    /// Frames since the one the model was last shown.
    steps: u32,
    pace: Pace,
    reduced: bool,
    failures: u32,
}

// SAFETY: free-threaded host objects, used by whoever holds the lock.
unsafe impl Send for State {}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// The model refused a compute list: it stays on the graphics queue.
static NO_SIDE: AtomicBool = AtomicBool::new(false);

impl State {
    fn new(host: &Host) -> Result<State, String> {
        let side = if NO_SIDE.load(Relaxed) {
            None
        } else {
            Lane::new(host, true)
                .inspect_err(|why| tracing::warn!("neural: runs between the title's frames: {why}"))
                .ok()
        };
        Ok(State {
            main: Lane::new(host, false)?,
            side,
            pass: Pass::new(&host.device)?,
            made_for: None,
            textures: None,
            motion_support: None,
            frames: std::collections::VecDeque::new(),
            session: None,
            feature: None,
            retiring: Vec::new(),
            last_serial: 0,
            gap: true,
            flip: 0,
            asked: false,
            steps: 0,
            pace: Pace::new(),
            reduced: false,
            failures: 0,
        })
    }

    fn sent(&self) -> [u64; 2] {
        [self.main.sent, self.side.as_ref().map_or(0, |s| s.sent)]
    }

    /// Lets go of what lists that have finished named; our fences' values.
    /// None: the device is gone, and nothing can be said to have finished.
    fn reap(&mut self) -> Option<[u64; 2]> {
        let finished = [
            self.main.reap()?,
            match &mut self.side {
                Some(side) => side.reap()?,
                None => 0,
            },
        ];
        while self.frames.front().is_some_and(|(v, _, _)| v[0] <= finished[0] && v[1] <= finished[1]) {
            self.frames.pop_front();
        }
        self.retiring
            .retain(|(value, _)| value[0] > finished[0] || value[1] > finished[1]);
        Some(finished)
    }

    fn retire(&mut self, thing: Box<dyn Any + Send>) {
        self.retiring.push((self.sent(), thing));
    }

    fn retire_made(&mut self) {
        if let Some(feature) = self.feature.take() {
            self.retire(Box::new(feature));
        }
        if let Some(textures) = self.textures.take() {
            self.retire(Box::new(textures));
        }
        self.made_for = None;
        self.gap = true;
    }
}

/// Lets go of everything once no list of ours is still to run; kept, and
/// asked again at the next present, until then.
fn release(state: &mut Option<State>) -> bool {
    let Some(s) = state.as_mut() else { return true };
    s.retire_made();
    let sent = s.sent();
    if s.reap().is_some_and(|finished| finished[0] >= sent[0] && finished[1] >= sent[1]) {
        *state = None;
        return true;
    }
    false
}

/// The picture the present shows in `shown`'s place, or None for `shown` itself.
pub(crate) fn present(
    host: &Host,
    shown: &HostTexture,
    size: [u32; 2],
) -> Option<Arc<HostTexture>> {
    PIN.get()?;
    let mut state = held(&STATE);
    if !on() || CLEAR.load(Relaxed) {
        if release(&mut state) {
            CLEAR.store(false, Relaxed);
        }
        return None;
    }
    if stands_for_generation() {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!("neural: paused while frame generation is on");
        }
        release(&mut state);
        return None;
    }
    let requested = running();
    let (strength, idle, unused) = {
        let now = std::time::Instant::now();
        let mut governor = held(&GOVERNOR);
        let strength = governor.present(requested, now);
        (strength, governor.idle(), governor.unused(now))
    };
    let was_idle = AUTO_IDLE.load(Relaxed);
    if idle != was_idle {
        AUTO_IDLE.store(idle, Relaxed);
        // At wake the dispatch may have already skipped its copies. Never
        // reproject the picture with a pair left over from before the pause.
        // Frame Warp, if active, still owns the inputs until its own present.
        crate::dlssfg::discard_nr_guides();
    }
    if strength == 0.0 || was_idle {
        if (requested == Mode::Off && strength == 0.0) || unused {
            // Its memory goes back to the title.
            release(&mut state);
        } else if let Some(s) = state.as_mut() {
            s.reap();
            s.gap = true;
        }
        return None;
    }
    if state.is_none() {
        // The first time, after frames were generated, after a long pause:
        // reading and starting the library is not this frame's to wait for.
        live::start();
        return None;
    }
    let inputs = crate::dlssfg::peek_for_nr();
    match evaluate(host, shown, size, inputs, strength, &mut state) {
        Ok(picture) => picture,
        Err(why) => {
            give_up(Refusal::failed(why));
            release(&mut state);
            None
        }
    }
}

/// Which frame the model's answer a frame reads is to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    None,
    Last,
    This,
}

/// What is done with a frame ([`plan`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Plan {
    /// Nothing there is of the frame before.
    reset: bool,
    answer: Answer,
    /// The model is shown this frame on the side lane, for the next.
    ask: bool,
}

/// `cut`: nothing there is of the frame before. `asked`: the model was shown
/// the last frame on the side lane. `side`: there is one. `steps`: frames
/// shown since the last the model was shown, which is one of `every`.
fn plan(cut: bool, asked: bool, side: bool, steps: u32, every: u32) -> Plan {
    let due = steps + 1 >= every;
    let side = side && !NO_SIDE.load(Relaxed);
    Plan {
        reset: cut,
        answer: match () {
            () if cut => Answer::This,
            () if asked => Answer::Last,
            () if due && !side => Answer::This,
            () => Answer::None,
        },
        ask: side && !cut && due,
    }
}

fn evaluate(
    host: &Host,
    shown: &HostTexture,
    size: [u32; 2],
    inputs: Option<crate::dlssfg::NrInputs>,
    strength: f32,
    state: &mut Option<State>,
) -> Result<Option<Arc<HostTexture>>, String> {
    let Some(inputs) = inputs else {
        if let Some(s) = state.as_mut() {
            s.gap = true;
        }
        return Ok(None);
    };
    if state.is_none() {
        *state = Some(State::new(host)?);
    }
    let Some(s) = state.as_mut() else {
        return Ok(None);
    };
    let Some(finished) = s.reap() else {
        return Ok(None);
    };
    if inputs.serial == s.last_serial {
        s.gap = true;
        return Ok(None);
    }
    s.last_serial = inputs.serial;
    // SAFETY: a live resource.
    let desc = unsafe { shown.texture.GetDesc() };
    let hdr = crate::hdr::hdr_active();
    let format = crate::host::swap_format(desc.Format).unwrap_or_default();
    let Some(kind) = picture(desc.Format, hdr)
        .filter(|p| valid_surface(&desc, size, format, *p))
        .filter(|p| {
            s.made_for.is_some_and(|(_, made, _)| made == *p)
                || (usable(&host.device, p.view, false, true)
                    && usable(&host.device, p.store, true, false)
                    && usable(&host.device, PROXY_FORMAT, true, true))
        })
    else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                format = desc.Format.0,
                hdr,
                "neural: a picture of this kind is shown as it is (said once)"
            );
        }
        s.gap = true;
        return Ok(None);
    };
    let stable = crate::cardmem::city().filter(|c| c.stable());
    let effective = working_scale(scale(), stable.is_some());
    let work = work_size(size, effective);
    if s.made_for != Some((size, kind, work)) {
        s.retire_made();
        s.steps = 0;
        s.asked = false;
        s.reduced = false;
        MODEL_US.store(0, Relaxed);
        tracing::info!(requested = scale(), effective, "neural: model scale for this session");
        let uav = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        s.textures = Some(Textures {
            proxies: [
                texture(host, work, PROXY_FORMAT, uav, PROXY_REST)?,
                texture(host, work, PROXY_FORMAT, uav, PROXY_REST)?,
            ],
            model: texture(host, work, PROXY_FORMAT, uav, OUTPUT_REST)?,
            gains: [
                texture(host, work, GAIN_FORMAT, uav, PROXY_REST)?,
                texture(host, work, GAIN_FORMAT, uav, PROXY_REST)?,
            ],
            resolved: Arc::new(HostTexture::own(
                texture(host, size, kind.store, uav, D3D12_RESOURCE_STATE_COMMON)?,
                D3D12_RESOURCE_STATE_COMMON.0 as u32,
            )),
        });
        s.made_for = Some((size, kind, work));
    }
    if s.feature.is_none() {
        // Made on a list of its own, and evaluated once that one has run.
        let ngx = crate::dlss::ngx().ok_or("the NGX core is not there")?;
        if s.session.is_none() {
            s.session = session(host, ngx)?.0;
        }
        let before = host.video_memory();
        let mut feature = prepared(s.session.clone(), ngx, work)?;
        let mut result = 0;
        let ran = s.main.run(host, finished[0], None, |list| result = feature.create(list));
        let made = feature.handle != 0;
        let feature = Arc::new(feature);
        if ran.is_err() || !succeeded(result) || !made {
            s.retire(Box::new(feature));
            ran?;
            return Err(format!("feature creation failed ({})", result_text(result)));
        }
        let memory = before
            .zip(host.video_memory())
            .map_or(0, |(was, now)| now[1].saturating_sub(was[1]) >> 20);
        tracing::info!(
            picture = format_args!("{}x{} format {}", size[0], size[1], desc.Format.0),
            model = format_args!("{}x{}", work[0], work[1]),
            "neural: feature made, {memory} MB of the card's memory"
        );
        s.feature = Some((feature, s.main.sent));
        s.gap = true;
        return Ok(None);
    }
    let next = s.main.sent + 1;
    let Some((feature, _)) = s
        .feature
        .as_ref()
        .filter(|(_, made)| *made <= finished[0] && slot_available(next, finished[0]))
    else {
        s.gap = true;
        return Ok(None);
    };
    let Some(textures) = s.textures.as_ref() else {
        return Ok(None);
    };
    // SAFETY: a live resource.
    let vectors_desc = unsafe { inputs.vectors.GetDesc() };
    let vectors_used = guide_region(
        inputs.vectors_size,
        [vectors_desc.Width as u32, vectors_desc.Height],
    );
    let vectors_format = crate::mvfg::read_format(vectors_desc.Format);
    let supported = match s.motion_support {
        Some((format, supported)) if format == vectors_format => supported,
        _ => {
            let supported = usable(&host.device, vectors_format, false, false);
            s.motion_support = Some((vectors_format, supported));
            supported
        }
    };
    let motion = supported.then_some((&inputs.vectors, vectors_format));
    let every = s.pace.present(std::time::Instant::now());
    let every = if crate::cardmem::ray_traced_profile() || crate::cardmem::city().is_some() {
        steady_interval(every, motion.is_some())
    } else {
        interval(
            every,
            motion.is_some(),
            crate::frame::quality_step(),
            crate::cardmem::performance_profile() && crate::frame::cinematic(),
        )
    };
    let previous = s.reduced;
    let every = city_interval(
        every, motion.is_some(), stable.is_some_and(|c| crate::frame::quality_step() >= c.steps),
        s.pace.frame * 1000.0, stable.map_or(50.0, |c| c.frame_ms as f32), &mut s.reduced,
    );
    if previous != s.reduced {
        tracing::info!(every, "neural: the stable profile's evaluation interval in real frames");
    }
    let plan = plan(inputs.reset || s.gap, s.asked, s.side.is_some(), s.steps, every);
    s.asked = false;
    s.flip ^= 1;
    let (gain, last_gain) = (&textures.gains[s.flip], &textures.gains[s.flip ^ 1]);
    let (proxy, last_proxy) = (&textures.proxies[s.flip], &textures.proxies[s.flip ^ 1]);
    let frame = Frame {
        proxy,
        model: &textures.model,
        inputs: &inputs,
        size: work,
        reset: plan.reset,
        steps: s.steps + 1,
    };
    let constants = Constants {
        mode: 0,
        hdr: u32::from(kind.hdr),
        src_srgb: u32::from(kind.srgb_view),
        same_size: u32::from(work == size),
        src: size,
        work,
        white: crate::hdr::paper_white(),
        max_ratio: MAX_RATIO,
        reset: if plan.reset { 1.0 } else { 0.0 },
        strength,
        motion: motion_step(inputs.vectors_scale, vectors_used),
        vectors: if motion.is_some() {
            vectors_used.map(|v| v as f32)
        } else {
            [0.0; 2]
        },
        fresh: match plan.answer {
            Answer::None => 0,
            Answer::Last => 1,
            Answer::This => 2,
        },
        unused: [0; 3],
    };
    let slot = (next % u64::from(VIEW_RING)) as u32 * VIEWS_PER_FRAME;
    let (model, resolved) = (&textures.model, &textures.resolved.texture);
    let source = Some((&shown.texture, kind.view));
    let pass = &s.pass;
    let here = plan.answer == Answer::This;
    let reads_model = plan.answer != Answer::None;
    let mut timer = s.main.timer.take();
    let timed = timer.as_mut().and_then(|t| t.sample(here).then_some(&*t));
    let mark = |list: &ID3D12GraphicsCommandList, index| {
        if let Some(t) = timed {
            t.mark(list, index);
        }
    };
    let mut result = 1;
    // Behind the model's answer to the last frame, which this one reads.
    let side = s.side.as_ref().filter(|l| l.sent > finished[1]).map(|l| (&l.fence, l.sent));
    let ran = s.main.run(host, finished[0], side, |list| {
        mark(list, 0);
        let (read, unread) =
            crate::barriers::bracket(shown, crate::barriers::ACCESS_SHADER_RESOURCE);
        // SAFETY: an open list of ours; the title's picture is bracketed to
        // where a shader reads it, and our textures are at rest before and after.
        unsafe {
            crate::barriers::record_textures(list, &read);
            // Every frame, also one the model is not shown: the proxy evens
            // the picture's grain out over frames, and what the last ratio is
            // compared with is this one's.
            list.ResourceBarrier(&[transition(proxy, PROXY_REST, OUTPUT_REST)]);
            pass.dispatch(
                list,
                slot,
                [source, Some((last_proxy, PROXY_FORMAT)), None, motion, None],
                (proxy, PROXY_FORMAT),
                &constants,
                work,
            );
            list.ResourceBarrier(&[transition(proxy, OUTPUT_REST, PROXY_REST)]);
        }
        mark(list, 1);
        if here {
            result = feature.evaluate(list, |map| set_evaluation(map, &frame, &Tuning::DEFAULT));
        }
        mark(list, 2);
        // SAFETY: as above. The dispatch sets everything NGX left changed.
        unsafe {
            if succeeded(result) {
                let skip = usize::from(!reads_model);
                let begin = [
                    transition(model, OUTPUT_REST, PROXY_REST),
                    transition(gain, PROXY_REST, OUTPUT_REST),
                ];
                list.ResourceBarrier(&begin[skip..]);
                pass.dispatch(
                    list,
                    slot + READS + 1,
                    [
                        Some((last_gain, GAIN_FORMAT)),
                        reads_model.then_some((if here { proxy } else { last_proxy }, PROXY_FORMAT)),
                        reads_model.then_some((model, PROXY_FORMAT)),
                        motion,
                        Some((proxy, PROXY_FORMAT)),
                    ],
                    (gain, GAIN_FORMAT),
                    &Constants {
                        mode: 2,
                        ..constants
                    },
                    work,
                );
                list.ResourceBarrier(&[
                    transition(gain, OUTPUT_REST, PROXY_REST),
                    transition(resolved, D3D12_RESOURCE_STATE_COMMON, OUTPUT_REST),
                ]);
                pass.dispatch(
                    list,
                    slot + 2 * (READS + 1),
                    [source, Some((gain, GAIN_FORMAT)), None, None, None],
                    (resolved, kind.store),
                    &Constants {
                        mode: 1,
                        ..constants
                    },
                    size,
                );
                let end = [
                    transition(model, PROXY_REST, OUTPUT_REST),
                    transition(resolved, OUTPUT_REST, D3D12_RESOURCE_STATE_COMMON),
                ];
                list.ResourceBarrier(&end[skip..]);
            }
            crate::barriers::record_textures(list, &unread);
        }
        mark(list, 3);
    });
    let was_timed = timed.is_some();
    s.main.timer = timer;
    if was_timed && ran.is_ok() && succeeded(result) && let Some(t) = &mut s.main.timer {
        t.pending = Some(s.main.sent);
    }
    let mut answered = here && succeeded(result);
    let mut side_ran = Ok(());
    if ran.is_ok() && succeeded(result) && plan.ask && let Some(mut side) = s.side.take() {
        let mut timer = side.timer.take();
        let timed = timer.as_mut().and_then(|t| t.sample(true).then_some(&*t));
        let mut asked = 0;
        side_ran = side.run(host, finished[1], Some((&s.main.fence, s.main.sent)), |list| {
            for index in [0, 1] {
                if let Some(t) = timed {
                    t.mark(list, index);
                }
            }
            asked = feature.evaluate(list, |map| set_evaluation(map, &frame, &Tuning::DEFAULT));
            for index in [2, 3] {
                if let Some(t) = timed {
                    t.mark(list, index);
                }
            }
        });
        let was_timed = timed.is_some();
        side.timer = timer;
        if was_timed && side_ran.is_ok() && succeeded(asked) && let Some(t) = &mut side.timer {
            t.pending = Some(side.sent);
        }
        s.side = Some(side);
        s.asked = succeeded(asked);
        answered |= s.asked;
        if !s.asked {
            // Its lane is kept until its fence has passed ([`release`]).
            NO_SIDE.store(true, Relaxed);
            tracing::warn!(
                "neural: the model refused a compute list ({}), it runs between the title's frames",
                result_text(asked)
            );
        }
    }
    let picture = textures.resolved.clone();
    s.frames.push_back((s.sent(), inputs, Held(Some(shown.texture.clone()))));
    ran?;
    side_ran?;
    if !succeeded(result) {
        s.gap = true;
        s.failures += 1;
        return if s.failures >= GIVE_UP_AFTER {
            Err(format!("evaluation failed ({})", result_text(result)))
        } else {
            Ok(None)
        };
    }
    s.steps = if answered { 0 } else { s.steps + 1 };
    s.failures = 0;
    s.gap = false;
    if answered && RUNS.fetch_add(1, Relaxed) == 0 {
        use std::io::Write;
        let _ = writeln!(
            std::io::stdout(),
            "neural  available: working (first frame evaluated)"
        );
        tracing::info!(
            picture = format_args!("{}x{}", size[0], size[1]),
            model = format_args!("{}x{}", work[0], work[1]),
            "neural  available: working (first frame evaluated)"
        );
    }
    Ok(Some(picture))
}

/// The last upscaler context was destroyed: the feature and its textures go
/// at the next present, once our lists have run.
pub(crate) fn clear() {
    if PIN.get().is_some() {
        CLEAR.store(true, Relaxed);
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
        assert!(requested(Some("auto"), None));
    }
    #[test]
    fn a_motion_vector_is_a_part_of_the_picture_whatever_its_scale() {
        // In pixels of its texture, or already a part of the picture.
        assert_eq!(motion_step([1.0, 1.0], [1920, 1080]), [1.0 / 1920.0, 1.0 / 1080.0]);
        assert_eq!(motion_step([1920.0, 1080.0], [1920, 1080]), [1.0, 1.0]);
        // No scale is a scale of one, and nothing that is no number goes on.
        assert_eq!(motion_step([0.0, f32::NAN], [100, 0]), [0.01, 0.0]);
    }

    #[test]
    fn a_frame_reads_the_answer_to_the_last_and_only_a_cut_waits_for_its_own() {
        let p = |cut, asked, steps, every| plan(cut, asked, true, steps, every);
        // A cut answers at once and asks for nothing; the frame after it asks.
        assert_eq!(p(true, true, 0, 1), Plan { reset: true, answer: Answer::This, ask: false });
        assert_eq!(p(false, false, 0, 1), Plan { reset: false, answer: Answer::None, ask: true });
        assert_eq!(p(false, true, 0, 1), Plan { reset: false, answer: Answer::Last, ask: true });
        // One frame of two: asked, laid on the next, which is not asked about.
        assert_eq!(p(false, true, 0, 2), Plan { reset: false, answer: Answer::Last, ask: false });
        assert_eq!(p(false, false, 1, 2), Plan { reset: false, answer: Answer::None, ask: true });
        // With no lane beside the frame the model runs in it, as often.
        let q = |steps, every| plan(false, false, false, steps, every);
        assert_eq!(q(0, 1), Plan { reset: false, answer: Answer::This, ask: false });
        assert_eq!(q(0, 2), Plan { reset: false, answer: Answer::None, ask: false });
        assert_eq!(q(1, 2), Plan { reset: false, answer: Answer::This, ask: false });
    }

    #[test]
    fn stable_budget_keeps_motion_and_cuts_and_recovers_without_resizing() {
        assert_eq!(working_scale(0.5, true), 0.25);
        assert_eq!(working_scale(0.25, true), 0.25);
        assert_eq!(working_scale(0.5, false), 0.5);
        let mut reduced = false;
        for (ms, expected) in [(50., 4), (54., 6), (52., 6), (50., 4)] {
            assert_eq!(city_interval(4, true, true, ms, 50., &mut reduced), expected);
        }
        for (ms, expected) in [(40., 4), (42., 4), (42.5, 6), (41., 6), (40.2, 4)] {
            assert_eq!(city_interval(4, true, true, ms, 40., &mut reduced), expected);
        }
        assert_eq!(city_interval(3, false, true, 78., 50., &mut reduced), 3);
        assert_eq!(city_interval(4, true, false, 78., 50., &mut reduced), 4);
        assert_eq!(plan(true, true, true, 2, 6).answer, Answer::This);
    }

    #[test]
    fn timers_sample_evaluations_even_when_only_every_fourth_frame_runs_the_model() {
        for cadence in [4, 6] {
            let mut evals = 0;
            let mut samples = Vec::new();
            for frame in 1..=120 {
                if frame % cadence == 0 {
                    if time_evaluation(evals) { samples.push(frame); }
                    evals += 1;
                }
            }
            assert_eq!(samples, [cadence, 5 * cadence, 17 * cadence]);
        }
    }

    #[test]
    fn cinematic_cadence_respects_motion_and_refreshes_cuts() {
        assert_eq!(interval(1, true, 3, true), 1);
        assert_eq!(interval(2, false, 3, true), 2);
        assert_eq!(interval(2, true, 0, false), 2);
        assert_eq!(interval(2, true, 0, true), 3);
        assert_eq!(interval(3, true, 0, true), 4);
        assert_eq!(interval(2, true, 2, false), 4);
        let cut = plan(true, true, true, 0, interval(2, true, 3, true));
        assert!(cut.reset && !cut.ask && cut.answer == Answer::This);
    }

    #[test]
    fn the_ray_traced_profile_shows_the_model_one_frame_of_four_at_any_slow_pace() {
        assert_eq!([1, 2, 3].map(|base| steady_interval(base, true)), [1, 4, 4]);
        // Without motion vectors its answer cannot follow the surfaces so long.
        assert_eq!([1, 2, 3].map(|base| steady_interval(base, false)), [1, 2, 3]);
    }

    #[test]
    fn the_model_is_shown_every_third_frame_while_the_title_is_slower_still() {
        let mut pace = Pace::new();
        let mut run = |fps: f32| (0..60).map(|_| pace.step(1.0 / fps)).last().unwrap();
        assert_eq!([run(18.0), run(22.5), run(25.0), run(22.5), run(31.0), run(40.0), run(31.0)], [3, 3, 2, 2, 2, 1, 1]);
        let q = |steps| plan(false, false, true, steps, 3).ask;
        assert_eq!([q(0), q(1), q(2)], [false, false, true]);
    }

    #[test]
    fn the_model_is_shown_every_second_frame_while_the_title_is_slow() {
        let mut pace = Pace::new();
        let mut run = |frame: f32, frames| (0..frames).map(|_| pace.step(frame)).last().unwrap();
        assert_eq!(run(0.025, 30), 1);
        assert_eq!(run(0.040, 30), 2);
        // Between the bounds it stays as it was, and a load says nothing.
        assert_eq!(run(0.032, 60), 2);
        assert_eq!(run(0.025, 60), 1);
        assert_eq!(run(2.5, 3), 1);
        assert_eq!(run(0.032, 60), 1);
    }

    #[test]
    fn auto_waits_for_sustained_world_headroom() {
        let mut g = Governor::new();
        let mut now = std::time::Instant::now();
        for (frames, ms, world) in [(400, 20, false), (120, 74, true), (150, 30, true),
                                    (1, 700, true), (100, 30, true)] {
            for _ in 0..frames {
                now += std::time::Duration::from_millis(ms);
                assert_eq!(g.scene(Mode::Auto, now, true, world), 0.0);
                assert!(g.idle());
            }
        }
        for _ in 0..110 {
            now += std::time::Duration::from_millis(30);
            g.scene(Mode::Auto, now, true, true);
        }
        assert!(g.strength > 0.0);
        let mut g = Governor::new();
        g.scene(Mode::Auto, now, true, false);
        now += std::time::Duration::from_millis(75);
        assert!(g.scene(Mode::On, now, true, false) > 0.0);
        let mut g = Governor::new();
        g.scene(Mode::Auto, now, false, false);
        assert!(!g.paused);
    }

    #[test]
    fn on_steps_aside_on_the_performance_profile_alone() {
        assert_eq!(governed(Mode::On, true), Mode::Auto);
        assert_eq!(governed(Mode::Auto, true), Mode::Auto);
        assert_eq!(governed(Mode::Off, true), Mode::Off);
        assert_eq!(governed(Mode::On, false), Mode::On);
        // Picked at 12 frames a second it never starts, a menu included.
        let mut g = Governor::new();
        let mut now = std::time::Instant::now();
        for i in 0..2000 {
            now += std::time::Duration::from_millis(if i % 400 < 60 { 17 } else { 80 });
            assert_eq!(g.scene(governed(Mode::On, true), now, true, i % 400 >= 60), 0.0);
        }
        assert!(g.idle());
    }

    /// Held to 20 or 25 frames a second no frame is ever as short as 1/29 s.
    #[test]
    fn auto_runs_in_a_title_held_to_twenty_frames() {
        for cap in [20, 25, 30] {
            let mut g = Governor::new();
            g.bounds = bounds(Some(cap));
            let mut run = |fps: f32, seconds: f32| {
                for _ in 0..(seconds * fps) as u32 { g.step(Mode::Auto, 1.0 / fps); }
                g.paused
            };
            let held = cap as f32;
            assert!(!run(held, 10.0), "{cap}");
            assert!(run(held * 0.8, 10.0), "{cap}");
            assert!(!run(held, 13.0), "{cap}");
        }
        // Not held, or to more: as it was.
        for cap in [None, Some(31), Some(60)] {
            assert_eq!(bounds(cap), [SLOW, FAST], "{cap:?}");
        }
        for cap in 15..60 {
            let [slow, fast] = bounds(Some(cap));
            assert!(slow > fast && fast > 1.0 / cap as f32, "{cap}");
        }
    }

    #[test]
    fn a_refusal_says_why_in_words() {
        let refusal = Refusal::failed("openNR init failed (0xbad00002)");
        assert!(refusal.text().contains("0xbad00002"), "{}", refusal.text());
        for key in [
            "status.neural_safe_mode",
            "status.neural_needs_dlss",
            "status.neural_card",
            "status.neural_driver",
            "status.neural_library",
            "status.neural_starting",
            "status.neural_frame_generation",
        ] {
            assert_ne!(Refusal::new(key, "x").text(), key);
        }
    }

    #[test]
    fn a_long_pause_gives_the_memory_back_and_a_short_one_does_not() {
        let mut g = Governor::new();
        let start = std::time::Instant::now();
        let at = |s: u64| start + std::time::Duration::from_secs(s);
        assert!(!g.unused(start));
        g.paused = true;
        assert!(!g.unused(at(1)));
        assert!(!g.unused(at(20)));
        assert!(g.unused(at(21)));
        g.paused = false;
        assert!(!g.unused(at(22)));
        g.paused = true;
        assert!(!g.unused(at(23)));
    }

    #[test]
    fn automatic_pause_keeps_guides_through_fade_only() {
        let mut g = Governor::new();
        for _ in 0..40 { g.step(Mode::Auto, 0.03); }
        while !g.paused { g.step(Mode::Auto, 0.06); }
        assert!(g.strength > 0.0 && !g.idle());
        for _ in 0..20 { g.step(Mode::Auto, 0.06); }
        assert!(g.idle());
        for _ in 0..240 { g.step(Mode::Auto, 0.03); }
        assert!(!g.idle() && g.strength > 0.0);
    }

    #[test]
    fn the_change_fades_and_steps_aside_only_after_a_slow_stretch() {
        let mut g = Governor::new();
        let mut run = |mode, frame: f32, seconds: f32| {
            let mut most = 0.0f32;
            let mut was = g.strength;
            for _ in 0..(seconds / frame) as u32 {
                let now = g.step(mode, frame);
                most = most.max((now - was).abs());
                was = now;
            }
            (was, g.paused, most)
        };
        // In over the fade, never at once.
        let (shown, _, most) = run(Mode::On, 0.033, 2.0);
        assert_eq!(shown, 1.0);
        assert!(most < 0.05);
        // On stays on however slow; off goes out softly too.
        assert_eq!(run(Mode::On, 0.08, 20.0).0, 1.0);
        let (shown, _, most) = run(Mode::Off, 0.033, 2.0);
        assert_eq!(shown, 0.0);
        assert!(most < 0.05);
        run(Mode::Auto, 0.033, 2.0);
        // A short dip does not count, a stretch does.
        assert!(!run(Mode::Auto, 0.06, 2.0).1);
        run(Mode::Auto, 0.033, 5.0);
        assert!(run(Mode::Auto, 0.06, 5.0).1);
        // A pace between the two bounds changes nothing.
        assert!(run(Mode::Auto, 0.038, 60.0).1);
        // Back after the fast stretch; the next time it takes longer.
        assert!(!run(Mode::Auto, 0.030, 7.0).1);
        assert!(run(Mode::Auto, 0.06, 5.0).1);
        assert!(run(Mode::Auto, 0.030, 7.0).1);
        assert!(!run(Mode::Auto, 0.030, 7.0).1);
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

    #[test]
    fn the_scale_defaults_by_model_and_takes_four_values() {
        for (value, compat, want) in [
            (None, true, 0.25),
            (None, false, 1.0),
            (Some("25"), true, 0.25),
            (Some(" 75 "), true, 0.75),
            (Some("100"), true, 1.0),
            (Some("60"), true, 0.25),
        ] {
            assert_eq!(parse_scale(value, compat), want, "{value:?}");
        }
        assert_eq!(work_size([2560, 1440], 0.5), [1280, 720]);
        assert_eq!(work_size([2560, 1440], 1.0), [2560, 1440]);
        crate::host::compile(SHADER, windows::core::s!("main"), windows::core::s!("cs_5_1")).unwrap();
    }

    /// Off-screen motion must not bring an edge gain onto fresh ground.
    /// Run with the same checked model as the other hardware tests.
    #[test]
    #[ignore = "requires an NVIDIA RTX card and the DLSS 5 model beside the test"]
    fn fresh_ground_uses_neutral_gain_and_compute_timer_samples_real_work() {
        let mut bench = Bench::new([1536, 864]);
        let source: Vec<u8> = (0..BYTES).map(|i| if i % 4 == 3 { 255 } else { 64 + ((i / 4 / 20) % 120) as u8 }).collect();
        bench.paint(&source);
        for serial in 1..=32 {
            bench.frame(serial);
        }
        // The last evaluation may still be reading the motion guide on
        // the compute queue even though the graphics list has finished.
        let state = bench.state.as_mut().unwrap();
        for _ in 0..200 {
            if state.reap() == Some(state.sent()) { break; }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(state.reap(), Some(state.sent()));
        let side = state.side.as_ref().expect("compute lane").timer.as_ref().expect("timestamps");
        let [model, whole] = side.last.expect("compute measurement");
        println!("steady evaluation {model:.3} ms, queue span {whole:.3} ms, {} evaluations", side.evaluations);
        assert!(side.evaluations >= 5 && model > 0.05 && whole >= model);
        assert!(standing().model_ms.is_some_and(|ms| ms > 0.05));
        // SAFETY: the guide was made as an RTV. Both queues are idle.
        let host = crate::host::host().unwrap();
        let vectors = bench.vectors.clone();
        unsafe {
            let views: ID3D12DescriptorHeap = host.device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                NumDescriptors: 1,
                ..Default::default()
            }).unwrap();
            let view = views.GetCPUDescriptorHandleForHeapStart();
            host.device.CreateRenderTargetView(&vectors, None, view);
            bench.go(&|list| {
                let clear = D3D12_RESOURCE_STATE_RENDER_TARGET;
                list.ResourceBarrier(&[transition(&vectors, PROXY_REST, clear)]);
                list.ClearRenderTargetView(view, &[2048., 0., 0., 0.], None);
                list.ResourceBarrier(&[transition(&vectors, clear, PROXY_REST)]);
            });
        }
        let picture = bench.frame(33).expect("reprojection");
        let actual = bench.read(&picture.texture);
        let worst = actual.iter().zip(&source).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        println!("out-of-view maximum deviation {worst}/255");
        assert!(worst <= 1);
        for _ in 0..200 {
            if release(&mut bench.state) { return; }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("queues did not finish");
    }

    /// The same frames with the model between them and beside them: what it
    /// adds to a graphics queue that is never idle. As the test below.
    #[test]
    #[ignore = "requires an NVIDIA RTX card and the DLSS 5 model beside the test"]
    fn the_model_beside_the_frames_costs_the_title_less() {
        const SIZE: [u32; 2] = [2560, 1440];
        const RENDER: [u32; 2] = [1920, 1080];
        const LOAD: &str = "
            RWTexture2D<float4> o : register(u0); Texture2D<float4> t : register(t0); SamplerState s : register(s0);
            cbuffer P : register(b0) { uint mode; uint n; }
            [numthreads(8, 8, 1)] void main(uint3 id : SV_DispatchThreadID) {
                float2 uv = (id.xy + 0.5) / float2(2560, 1440); float4 c = 0;
                [loop] for (uint i = 0; i < n; ++i) { uv = frac(uv * 1.37 + c.xy * 0.01 + 0.11); c += t.SampleLevel(s, uv, 0) * sin(i + c.w); }
                o[id.xy] = c; }";
        println!("{:?}", crate::dlss::prepare());
        assert!(on(), "{:?}", held(&GIVEN_UP));
        let host = crate::host::host().unwrap();
        // SAFETY: plain objects of the test's own, waited for before they go.
        unsafe {
            let common = D3D12_RESOURCE_STATE_COMMON;
            let uav = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
            let picture = texture(host, SIZE, PROXY_FORMAT, D3D12_RESOURCE_FLAG_NONE, common).unwrap();
            let shown = HostTexture::own(picture, common.0 as u32);
            let guide = |format| texture(host, RENDER, DXGI_FORMAT(format), uav, PROXY_REST).unwrap();
            let (depth, vectors) = (guide(41), guide(34));
            let read = texture(host, SIZE, GAIN_FORMAT, uav, PROXY_REST).unwrap();
            let write = texture(host, SIZE, GAIN_FORMAT, uav, OUTPUT_REST).unwrap();
            let mut pass = Pass::new(&host.device).unwrap();
            let code = crate::host::compile(LOAD, windows::core::s!("main"), windows::core::s!("cs_5_1")).unwrap();
            pass.pipeline = host
                .device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&pass.root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
                .unwrap();
            let mut serial = 0;
            // Milliseconds a frame over `frames`: `model` 0 none, 1 between, 2 beside; one frame in `every`.
            let mut run = |model: u32, every: u32, frames: u32| {
                NO_SIDE.store(model == 1, Relaxed);
                let mut load = Lane::new(host, false).unwrap();
                let mut state = None;
                let mut began = std::time::Instant::now();
                for at in 0..frames + 8 {
                    if at == 8 {
                        began = std::time::Instant::now();
                    }
                    let mut done = load.reap().unwrap();
                    while load.sent > done + 1 {
                        std::thread::sleep(std::time::Duration::from_micros(200));
                        done = load.reap().unwrap();
                    }
                    load.run(host, done, None, |list| {
                        // A few passes over the picture and many small ones, each
                        // behind the last, as the title's lighting is.
                        for part in 0..160 {
                            let slot = (load_slot(at) * 8 + part % 8) * (READS + 1);
                            let constants = Constants { hdr: 4, ..Default::default() };
                            let area = if part % 20 == 0 { SIZE } else { [480, 270] };
                            let from = Some((&read, GAIN_FORMAT));
                            pass.dispatch(list, slot, [from, None, None, None, None], (&write, GAIN_FORMAT), &constants, area);
                            list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                                Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                                ..Default::default()
                            }]);
                        }
                    })
                    .unwrap();
                    if model != 0 {
                        serial += 1;
                        let inputs = crate::dlssfg::NrInputs {
                            depth: depth.clone(),
                            vectors: vectors.clone(),
                            render: RENDER,
                            vectors_size: RENDER,
                            vectors_scale: [1.0, 1.0],
                            reset: at == 0,
                            depth_inverted: true,
                            serial,
                        };
                        if let Some(s) = state.as_mut() {
                            let s: &mut State = s;
                            (s.pace.frame, s.pace.every) = (if every == 2 { 0.06 } else { 0.02 }, every);
                            s.pace.last = None;
                        }
                        evaluate(host, &shown, SIZE, Some(inputs), 1.0, &mut state).unwrap();
                    }
                }
                while load.reap().unwrap() < load.sent {
                    std::thread::yield_now();
                }
                let ms = began.elapsed().as_secs_f64() * 1000.0 / f64::from(frames);
                while !release(&mut state) {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                ms
            };
            fn load_slot(at: u32) -> u32 {
                at % 2
            }
            // In turns, so that a card that warms up slows each alike.
            let mut sums = [0.0; 4];
            for _ in 0..3 {
                for (sum, (model, every)) in sums.iter_mut().zip([(0, 1), (1, 1), (2, 1), (2, 2)]) {
                    *sum += run(model, every, 60) / 3.0;
                }
            }
            NO_SIDE.store(false, Relaxed);
            let [alone, between, beside, half] = sums;
            println!(
                "ms a frame: no model {alone:.2}, between {between:.2} (+{:.2}), beside {beside:.2} (+{:.2}), beside one of two {half:.2} (+{:.2})",
                between - alone,
                beside - alone,
                half - alone
            );
            assert!(beside < between, "nothing gained");
        }
    }

    /// Runs the real pass on this PC. Needs Cognac's DLSS folders beside the
    /// test program, `COGNAC_DLSS_PATH` and `COGNAC_NEURAL_RENDERING=1`.
    #[test]
    #[ignore = "requires an NVIDIA RTX card and the DLSS 5 model beside the test"]
    fn the_model_changes_a_picture_on_this_card() {
        const SIZE: [u32; 2] = [2560, 1440];
        const RENDER: [u32; 2] = [1280, 720];
        println!("{:?}", crate::dlss::prepare());
        assert!(on(), "{:?}", held(&GIVEN_UP));
        let host = crate::host::host().unwrap();
        let used = || host.video_memory().unwrap()[1] >> 20;
        // SAFETY: plain objects of the test's own, waited for at every step.
        unsafe {
            let allocator: ID3D12CommandAllocator =
                host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list: ID3D12GraphicsCommandList = host
                .device
                .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)
                .unwrap();
            list.Close().unwrap();
            let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let mut at = 0;
            let mut go = |record: &dyn Fn(&ID3D12GraphicsCommandList)| {
                allocator.Reset().unwrap();
                list.Reset(&allocator, None).unwrap();
                record(&list);
                list.Close().unwrap();
                at += 1;
                host.run_own_over_picture(&list, None, &fence, at).unwrap();
                while fence.GetCompletedValue() < at {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            };
            let pitch = SIZE[0] as usize * 4;
            let bytes = pitch * SIZE[1] as usize;
            let buffer = |kind, state| {
                let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: bytes as u64,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    ..Default::default()
                };
                let mut made: Option<ID3D12Resource> = None;
                host.device
                    .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made)
                    .unwrap();
                made.unwrap()
            };
            let up = buffer(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
            let down = buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            let mut mapped = std::ptr::null_mut();
            up.Map(0, None, Some(&mut mapped)).unwrap();
            let source = std::slice::from_raw_parts_mut(mapped.cast::<u8>(), bytes);
            match std::env::var("NR_TEST_IN") {
                Ok(path) => source.copy_from_slice(&std::fs::read(path).unwrap()),
                Err(_) => {
                    for (i, px) in source.chunks_exact_mut(4).enumerate() {
                        let (x, y) = (i % SIZE[0] as usize, i / SIZE[0] as usize);
                        let c = if (x / 40 + y / 40) % 2 == 0 { 150 } else { 70 };
                        px.copy_from_slice(&[c, (x / 11) as u8, (y / 6) as u8, 255]);
                    }
                }
            }
            let source = source.to_vec();
            let common = D3D12_RESOURCE_STATE_COMMON;
            let picture = texture(host, SIZE, PROXY_FORMAT, D3D12_RESOURCE_FLAG_NONE, common).unwrap();
            let target = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
            let depth = texture(host, RENDER, DXGI_FORMAT(41), target, common).unwrap();
            let vectors = texture(host, RENDER, DXGI_FORMAT(34), target, common).unwrap();
            let image = |t: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(t),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let memory = |b: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(b),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: PROXY_FORMAT,
                            Width: SIZE[0],
                            Height: SIZE[1],
                            Depth: 1,
                            RowPitch: pitch as u32,
                        },
                    },
                },
            };
            let heap: ID3D12DescriptorHeap = host
                .device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                    NumDescriptors: 2,
                    ..Default::default()
                })
                .unwrap();
            let first = heap.GetCPUDescriptorHandleForHeapStart();
            let step = host.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV);
            let second = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: first.ptr + step as usize };
            host.device.CreateRenderTargetView(&depth, None, first);
            host.device.CreateRenderTargetView(&vectors, None, second);
            go(&|l| {
                let clear = D3D12_RESOURCE_STATE_RENDER_TARGET;
                l.CopyTextureRegion(&image(&picture), 0, 0, 0, &memory(&up), None);
                l.ResourceBarrier(&[transition(&depth, common, clear), transition(&vectors, common, clear)]);
                l.ClearRenderTargetView(first, &[0.02; 4], None);
                l.ClearRenderTargetView(second, &[0.0; 4], None);
                l.ResourceBarrier(&[transition(&depth, clear, PROXY_REST), transition(&vectors, clear, PROXY_REST)]);
            });
            let shown = HostTexture::own(picture.clone(), common.0 as u32);
            let before = used();
            let mut state = None;
            let mut last = None;
            let mut shows = 0;
            for serial in 1..=120 {
                let inputs = crate::dlssfg::NrInputs {
                    depth: depth.clone(),
                    vectors: vectors.clone(),
                    render: RENDER,
                    vectors_size: RENDER,
                    vectors_scale: [1.0, 1.0],
                    reset: serial == 1,
                    depth_inverted: true,
                    serial,
                };
                let made = evaluate(host, &shown, SIZE, Some(inputs), 1.0, &mut state).unwrap();
                shows += u32::from(made.is_some());
                last = made.or(last);
                go(&|_| {});
            }
            let s = state.as_mut().unwrap();
            s.reap();
            println!(
                "scale {} model {:?} shown {shows}/120, GPU ms [model, whole] {:?}, memory {} -> {} MB",
                scale(),
                work_size(SIZE, scale()),
                [Some(&s.main), s.side.as_ref()].map(|l| l.and_then(|l| l.timer.as_ref()?.last)),
                before,
                used()
            );
            let last = last.expect("a picture");
            go(&|l| l.CopyTextureRegion(&memory(&down), 0, 0, 0, &image(&last.texture), None));
            let mut mapped = std::ptr::null_mut();
            down.Map(0, None, Some(&mut mapped)).unwrap();
            let got = std::slice::from_raw_parts(mapped.cast::<u8>(), bytes);
            if let Ok(path) = std::env::var("NR_TEST_OUT") {
                std::fs::write(path, got).unwrap();
            }
            let mean = |b: &[u8]| b.iter().map(|&v| u64::from(v)).sum::<u64>() as f64 / b.len() as f64;
            let moved = got.iter().zip(&source).filter(|(a, b)| a != b).count();
            println!("mean {:.1} -> {:.1}, {moved} of {bytes} bytes changed", mean(&source), mean(got));
            assert!(moved > bytes / 100, "the model changed nothing");
            assert!((mean(got) - mean(&source)).abs() < 40.0, "the picture came out wrong");
            assert!(shows > 100);
            drop(last);
            for _ in 0..200 {
                if release(&mut state) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(state.is_none());
            println!("released, memory {} MB", used());
        }
    }

    /// The real pass on this PC over pictures of the test's own.
    struct Bench {
        allocator: ID3D12CommandAllocator,
        list: ID3D12GraphicsCommandList,
        fence: ID3D12Fence,
        at: u64,
        up: ID3D12Resource,
        down: ID3D12Resource,
        picture: ID3D12Resource,
        depth: ID3D12Resource,
        vectors: ID3D12Resource,
        render: [u32; 2],
        state: Option<State>,
    }

    const SIZE: [u32; 2] = [2560, 1440];
    const PITCH: usize = SIZE[0] as usize * 4;
    const BYTES: usize = PITCH * SIZE[1] as usize;

    impl Bench {
        fn new(render: [u32; 2]) -> Bench {
            println!("{:?}", crate::dlss::prepare());
            assert!(on(), "{:?}", held(&GIVEN_UP));
            Bench::bare(render)
        }

        fn bare(render: [u32; 2]) -> Bench {
            let host = crate::host::host().unwrap();
            // SAFETY: plain objects of the test's own.
            unsafe {
                let allocator: ID3D12CommandAllocator =
                    host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let list: ID3D12GraphicsCommandList =
                    host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                list.Close().unwrap();
                let buffer = |kind, state| {
                    let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
                    let desc = D3D12_RESOURCE_DESC {
                        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                        Width: BYTES as u64,
                        Height: 1,
                        DepthOrArraySize: 1,
                        MipLevels: 1,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                        ..Default::default()
                    };
                    let mut made: Option<ID3D12Resource> = None;
                    host.device
                        .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made)
                        .unwrap();
                    made.unwrap()
                };
                let common = D3D12_RESOURCE_STATE_COMMON;
                let target = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
                let mut bench = Bench {
                    allocator,
                    list,
                    fence: host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap(),
                    at: 0,
                    up: buffer(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ),
                    down: buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST),
                    picture: texture(host, SIZE, PROXY_FORMAT, D3D12_RESOURCE_FLAG_NONE, common).unwrap(),
                    depth: texture(host, render, DXGI_FORMAT(41), target, common).unwrap(),
                    vectors: texture(host, render, DXGI_FORMAT(34), target, common).unwrap(),
                    render,
                    state: None,
                };
                let heap: ID3D12DescriptorHeap = host
                    .device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                        NumDescriptors: 2,
                        ..Default::default()
                    })
                    .unwrap();
                let first = heap.GetCPUDescriptorHandleForHeapStart();
                let step = host.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV);
                let second = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: first.ptr + step as usize };
                host.device.CreateRenderTargetView(&bench.depth, None, first);
                host.device.CreateRenderTargetView(&bench.vectors, None, second);
                let (depth, vectors) = (bench.depth.clone(), bench.vectors.clone());
                bench.go(&|l| {
                    let clear = D3D12_RESOURCE_STATE_RENDER_TARGET;
                    l.ResourceBarrier(&[transition(&depth, common, clear), transition(&vectors, common, clear)]);
                    l.ClearRenderTargetView(first, &[0.02; 4], None);
                    l.ClearRenderTargetView(second, &[0.0; 4], None);
                    l.ResourceBarrier(&[transition(&depth, clear, PROXY_REST), transition(&vectors, clear, PROXY_REST)]);
                });
                bench
            }
        }

        /// Records, submits and waits.
        fn go(&mut self, record: &dyn Fn(&ID3D12GraphicsCommandList)) {
            let host = crate::host::host().unwrap();
            // SAFETY: the list's last submission is waited for below, each time.
            unsafe {
                self.allocator.Reset().unwrap();
                self.list.Reset(&self.allocator, None).unwrap();
                record(&self.list);
                self.list.Close().unwrap();
                self.at += 1;
                host.run_own_over_picture(&self.list, None, &self.fence, self.at).unwrap();
                while self.fence.GetCompletedValue() < self.at {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
        }

        fn image(t: &ID3D12Resource) -> D3D12_TEXTURE_COPY_LOCATION {
            D3D12_TEXTURE_COPY_LOCATION {
                // SAFETY: a borrowed pointer the location is not used past.
                pResource: unsafe { std::mem::transmute_copy(t) },
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            }
        }

        fn memory(b: &ID3D12Resource) -> D3D12_TEXTURE_COPY_LOCATION {
            D3D12_TEXTURE_COPY_LOCATION {
                // SAFETY: as in `image`.
                pResource: unsafe { std::mem::transmute_copy(b) },
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: PROXY_FORMAT,
                            Width: SIZE[0],
                            Height: SIZE[1],
                            Depth: 1,
                            RowPitch: PITCH as u32,
                        },
                    },
                },
            }
        }

        /// `source` is the picture from the next frame on.
        fn paint(&mut self, source: &[u8]) {
            let mut mapped = std::ptr::null_mut();
            // SAFETY: an upload buffer of `BYTES`, which no submission reads now.
            unsafe {
                self.up.Map(0, None, Some(&mut mapped)).unwrap();
                std::slice::from_raw_parts_mut(mapped.cast::<u8>(), BYTES).copy_from_slice(source);
                self.up.Unmap(0, None);
            }
            let (picture, up) = (self.picture.clone(), self.up.clone());
            // SAFETY: a whole copy into a texture at rest in the common state.
            self.go(&|l| unsafe { l.CopyTextureRegion(&Self::image(&picture), 0, 0, 0, &Self::memory(&up), None) });
        }

        fn frame(&mut self, serial: u32) -> Option<Arc<HostTexture>> {
            let host = crate::host::host().unwrap();
            let shown = HostTexture::own(self.picture.clone(), D3D12_RESOURCE_STATE_COMMON.0 as u32);
            let inputs = crate::dlssfg::NrInputs {
                depth: self.depth.clone(),
                vectors: self.vectors.clone(),
                render: self.render,
                vectors_size: self.render,
                vectors_scale: [1.0, 1.0],
                reset: serial == 1,
                depth_inverted: true,
                serial: serial.into(),
            };
            let made = evaluate(host, &shown, SIZE, Some(inputs), 1.0, &mut self.state).unwrap();
            self.go(&|_| {});
            made
        }

        fn read(&mut self, texture: &ID3D12Resource) -> Vec<u8> {
            let down = self.down.clone();
            // SAFETY: a whole copy out of a texture at rest; the buffer is read once the copy has landed.
            unsafe {
                self.go(&|l| l.CopyTextureRegion(&Self::memory(&down), 0, 0, 0, &Self::image(texture), None));
                let mut mapped = std::ptr::null_mut();
                self.down.Map(0, None, Some(&mut mapped)).unwrap();
                let got = std::slice::from_raw_parts(mapped.cast::<u8>(), BYTES).to_vec();
                self.down.Unmap(0, None);
                got
            }
        }
    }

    /// The menu's pick in a session started without the model: it is there
    /// afterwards, and what upscales the title's frames meanwhile waits for
    /// NGX's lock a moment and not for the reading of the library. Then given
    /// up and picked again. Without `COGNAC_NEURAL_RENDERING`; else as above.
    #[test]
    #[ignore = "requires an NVIDIA RTX card and the DLSS 5 model beside the test"]
    fn a_running_session_gets_the_model_on_this_card() {
        use std::time::{Duration, Instant};
        static SLOT: Mutex<Option<State>> = Mutex::new(None);
        println!("{:?}", crate::dlss::prepare());
        assert!(!on() && PIN.get().is_none(), "run it without COGNAC_NEURAL_RENDERING");
        let host = crate::host::host().unwrap();
        let mut bench = Bench::bare([1536, 864]);
        let source: Vec<u8> = (0..BYTES).map(|i| if i % 4 == 3 { 255 } else { (i / 4 % 2560 / 11) as u8 }).collect();
        bench.paint(&source);
        let mut serial = 0;
        for round in 0..3 {
            let stop = AtomicBool::new(false);
            let (longest, answer) = std::thread::scope(|scope| {
                let upscaling = scope.spawn(|| {
                    let mut longest = Duration::ZERO;
                    while !stop.load(Relaxed) {
                        let began = Instant::now();
                        drop(crate::dlss::lock());
                        longest = longest.max(began.elapsed());
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    longest
                });
                let began = Instant::now();
                let answer = live::ready(host, &SLOT);
                let took = began.elapsed();
                stop.store(true, Relaxed);
                (upscaling.join().unwrap(), answer.map(|a| format!("{a}; all of it {} ms", took.as_millis())))
            });
            println!("round {round}: {answer:?}; the longest wait for NGX's lock {:.1} ms", longest.as_secs_f64() * 1000.0);
            answer.unwrap();
            assert!(on());
            bench.state = held(&SLOT).take();
            let (mut slowest, mut shows) = ([0.0f64; 3], 0);
            for at in 0..40 {
                serial += 1;
                let began = Instant::now();
                let shown = HostTexture::own(bench.picture.clone(), D3D12_RESOURCE_STATE_COMMON.0 as u32);
                let inputs = crate::dlssfg::NrInputs {
                    depth: bench.depth.clone(),
                    vectors: bench.vectors.clone(),
                    render: bench.render,
                    vectors_size: bench.render,
                    vectors_scale: [1.0, 1.0],
                    reset: at == 0,
                    depth_inverted: true,
                    serial,
                };
                shows += u32::from(evaluate(host, &shown, SIZE, Some(inputs), 1.0, &mut bench.state).unwrap().is_some());
                let ms = began.elapsed().as_secs_f64() * 1000.0;
                let part = &mut slowest[at.min(2)];
                *part = part.max(ms);
                bench.go(&|_| {});
            }
            println!("  frames shown {shows}/40; ms of the first call, the second, the slowest after: {slowest:.1?}");
            assert!(shows > 30);
            give_up(Refusal::failed("of the test's own"));
            assert!(!on());
            let began = Instant::now();
            while !release(&mut bench.state) {
                assert!(began.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// The picture of a surface that is lit by a few rays a pixel: a soft
    /// ramp with steps in it, and on its left half a grain of the render's
    /// pixels that is another one each frame. The model works at a quarter
    /// of each side, 4x4 pixels a texel, and its change must not turn that
    /// grain into squares of 4x4 that come and go. Measured as how much the
    /// means of the 4x4 cells move from frame to frame, before and after.
    ///
    /// ```text
    /// COGNAC_DLSS_PATH=<runtime>\bin\dlss COGNAC_NEURAL_RENDERING=1 COGNAC_NEURAL_SCALE=25
    /// cargo test --release -p larp-gpu -- --ignored --nocapture --test-threads=1 grain_of_rays
    /// ```
    #[test]
    #[ignore = "requires an NVIDIA RTX card and the DLSS 5 model beside the test"]
    fn the_grain_of_rays_is_not_made_squares_on_this_card() {
        const RENDER: [u32; 2] = [1536, 864];
        const PATTERNS: usize = 12;
        let (w, h) = (SIZE[0] as usize, SIZE[1] as usize);
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 40) as f32 / (1u64 << 24) as f32
        };
        let pictures: Vec<Vec<u8>> = (0..PATTERNS)
            .map(|_| {
                let grain: Vec<f32> = (0..RENDER[0] * RENDER[1]).map(|_| random() - 0.5).collect();
                let mut out = vec![255u8; BYTES];
                for y in 0..h {
                    let gy = y * RENDER[1] as usize / h * RENDER[0] as usize;
                    for x in 0..w {
                        let base = 60.0 + 80.0 * y as f32 / h as f32 + if (x / 160 + y / 160) % 2 == 0 { 25.0 } else { 0.0 };
                        let grain = if x < w / 2 { grain[gy + x * RENDER[0] as usize / w] * 0.35 } else { 0.0 };
                        let v = (base * (1.0 + grain)).clamp(0.0, 255.0) as u8;
                        out[(y * w + x) * 4..(y * w + x) * 4 + 3].copy_from_slice(&[v, (f32::from(v) * 0.95) as u8, (f32::from(v) * 0.85) as u8]);
                    }
                }
                out
            })
            .collect();
        // The means of the 4x4 cells, of the left half and of the right.
        let cells = |b: &[u8]| -> Vec<f32> {
            let mut out = vec![0.0; (w / 4) * (h / 4)];
            for y in 0..h {
                for x in 0..w {
                    out[y / 4 * (w / 4) + x / 4] += f32::from(b[(y * w + x) * 4 + 1]) / 16.0;
                }
            }
            out
        };
        let moves = |frames: &[Vec<f32>], left: bool| -> f32 {
            let mut sum = 0.0f64;
            let mut n = 0u32;
            for pair in frames.windows(2) {
                for (i, (a, b)) in pair[0].iter().zip(&pair[1]).enumerate() {
                    if (i % (w / 4) < w / 8) == left {
                        sum += f64::from((a - b).abs());
                        n += 1;
                    }
                }
            }
            (sum / f64::from(n)) as f32
        };
        let mut bench = Bench::new(RENDER);
        let (mut before, mut after) = (Vec::new(), Vec::new());
        for serial in 1..=80u32 {
            let source = &pictures[serial as usize % PATTERNS];
            bench.paint(source);
            let made = bench.frame(serial);
            if serial > 56 {
                let made = made.expect("the model's frame");
                before.push(cells(source));
                let got = bench.read(&made.texture);
                after.push(cells(&got));
            }
        }
        for (side, left) in [("grain", true), ("no grain", false)] {
            println!("{side}: a 4x4 cell moves {:.3} of 255 a frame before, {:.3} after", moves(&before, left), moves(&after, left));
        }
        let (was, now) = (moves(&before, true), moves(&after, true));
        // What the pass adds to the grain's own.
        println!("model {:?}, scale {}", work_size(SIZE, scale()), scale());
        assert!(now < was * 1.25, "the pass made the grain's cells move {now:.3} from {was:.3}");
        assert!(moves(&after, false) < 0.6, "the pass flickers on a still picture");
        for _ in 0..200 {
            if release(&mut bench.state) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}
