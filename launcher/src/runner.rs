use crate::config::{LauncherConfig, resolve_path};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RtxGen {
    None,
    Rtx20,
    Rtx30,
    Rtx40,
    Rtx50,
    OtherRtx,
}

#[derive(Debug, Clone)]
pub struct DetectedGpu {
    pub name: String,
    pub rtx_gen: RtxGen,
}

impl DetectedGpu {
    pub fn is_rtx(&self) -> bool {
        self.rtx_gen != RtxGen::None
    }

    pub fn is_nvidia(&self) -> bool {
        if self.is_rtx() {
            return true;
        }
        let lower = self.name.to_ascii_lowercase();
        lower.contains("nvidia")
            || lower.contains("geforce")
            || lower.contains("gtx")
            || lower.contains("quadro")
            || lower.contains("titan")
    }

    /// RTX 20-series (Turing) and GTX 10/16-series GPUs do not support hardware Resizable BAR,
    /// which the Native PC Renderer requires. Stay on Classic by default for these GPUs.
    pub fn supports_rebar(&self) -> bool {
        if self.rtx_gen == RtxGen::Rtx20 {
            return false;
        }
        let lower = self.name.to_ascii_lowercase();
        if lower.contains("gtx") || lower.contains("titan rtx") || lower.contains("titan v") || lower.contains("titan x") {
            return false;
        }
        true
    }

    fn is_intel(&self) -> bool {
        self.name.to_ascii_lowercase().contains("intel")
    }

    /// Which choices of frame generation `generator` has on this card. FSR FG 4.0.2 makes one picture between two frames, on any card, and has no more
    /// of them to give; XeSS makes up to three, but on Intel's own cards alone. (The renderer asks the libraries again and goes by what they say.)
    pub fn frame_generation_opts(&self, generator: &str) -> &'static [(&'static str, &'static str)] {
        const ALL: &[(&str, &str)] = &[("off", "Off"), ("2x", "2x"), ("3x", "3x"), ("4x", "4x")];
        match generator {
            "fsr" => &ALL[..2],
            "xess" if !self.is_intel() => &ALL[..2],
            _ => ALL,
        }
    }

    /// RTX 20 and 30 series need MFGUnlocker for NVIDIA Streamline DLSS Frame Generation.
    pub fn needs_mfg_unlocker(&self) -> bool {
        matches!(self.rtx_gen, RtxGen::Rtx20 | RtxGen::Rtx30)
    }
}

/// What is asked of frame generation that this card never gives becomes what it does give: a Radeon, an Arc and a GTX start with the settings' own
/// "dlss", for which there is neither library nor card, and the page showed FSR all the same. True: something changed.
pub fn fit_frame_generation(cfg: &mut LauncherConfig, gpu: &DetectedGpu) -> bool {
    if gpu.name.is_empty() || gpu.name == "Unknown GPU" {
        return false;
    }
    let before = (cfg.frame_generator.clone(), cfg.frame_generation.clone());
    if !gpu.is_rtx() && !matches!(cfg.frame_generator.as_str(), "fsr" | "xess") {
        cfg.frame_generator = if gpu.is_intel() { "xess" } else { "fsr" }.into();
    }
    if matches!(cfg.frame_generation.as_str(), "3x" | "4x")
        && !gpu.frame_generation_opts(&cfg.frame_generator).iter().any(|(id, _)| *id == cfg.frame_generation)
    {
        cfg.frame_generation = "2x".into();
    }
    before != (cfg.frame_generator.clone(), cfg.frame_generation.clone())
}

pub fn classify_gpu_name(name: &str) -> RtxGen {
    let lower = name.to_ascii_lowercase();
    if lower.contains("titan rtx") {
        return RtxGen::Rtx20;
    }
    let Some(pos) = lower.find("rtx") else {
        return RtxGen::None;
    };
    let after = &lower[pos + 3..];
    let has_ada = lower.contains("ada");

    for raw_tok in after.split(|c: char| !c.is_ascii_alphanumeric()) {
        if raw_tok.is_empty() {
            continue;
        }
        // Workstation Ampere cards: e.g. "RTX A2000", "RTX A4000", "RTX A6000"
        if let Some(rest) = raw_tok.strip_prefix('a') {
            if rest.len() == 4 && rest.chars().all(|c| c.is_ascii_digit()) {
                return if has_ada { RtxGen::Rtx40 } else { RtxGen::Rtx30 };
            }
        }
        if raw_tok.len() == 4 && raw_tok.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(num) = raw_tok.parse::<u32>() {
                return match num {
                    2000..=2999 => RtxGen::Rtx20,
                    3000..=3999 => RtxGen::Rtx30,
                    4000..=4999 => RtxGen::Rtx40,
                    5000..=5999 => RtxGen::Rtx50,
                    _ => RtxGen::OtherRtx,
                };
            }
        }
    }
    if has_ada {
        RtxGen::Rtx40
    } else {
        RtxGen::OtherRtx
    }
}

/// The card the renderer would take of all this PC has. (The first display of Windows may hang on the processor's own graphics, or belong to a
/// program for remote control.)
#[cfg(windows)]
pub fn detect_primary_gpu() -> DetectedGpu {
    match crate::gpu::first_name() {
        Some(name) => DetectedGpu { rtx_gen: classify_gpu_name(&name), name },
        None => detect_display_gpu(),
    }
}

/// The same by the displays of Windows, where DXGI says nothing.
#[cfg(windows)]
fn detect_display_gpu() -> DetectedGpu {
    #[repr(C)]
    struct DisplayDeviceW {
        cb: u32,
        device_name: [u16; 32],
        device_string: [u16; 128],
        state_flags: u32,
        device_id: [u16; 128],
        device_key: [u16; 128],
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumDisplayDevicesW(
            lp_device: *const u16,
            i_dev_num: u32,
            lp_display_device: *mut DisplayDeviceW,
            dw_flags: u32,
        ) -> i32;
    }

    let mut fallback_name: Option<String> = None;
    for idx in 0..16u32 {
        let mut dev = DisplayDeviceW {
            cb: std::mem::size_of::<DisplayDeviceW>() as u32,
            device_name: [0; 32],
            device_string: [0; 128],
            state_flags: 0,
            device_id: [0; 128],
            device_key: [0; 128],
        };
        let ok = unsafe { EnumDisplayDevicesW(std::ptr::null(), idx, &mut dev, 0) };
        if ok == 0 {
            break;
        }
        let end = dev
            .device_string
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(dev.device_string.len());
        let name = String::from_utf16_lossy(&dev.device_string[..end])
            .trim()
            .to_string();
        if name.is_empty() {
            continue;
        }
        let rtx_gen = classify_gpu_name(&name);
        if rtx_gen != RtxGen::None {
            return DetectedGpu { name, rtx_gen };
        }
        if fallback_name.is_none() {
            fallback_name = Some(name);
        }
    }

    DetectedGpu {
        name: fallback_name.unwrap_or_else(|| "Unknown GPU".to_string()),
        rtx_gen: RtxGen::None,
    }
}

#[cfg(not(windows))]
pub fn detect_primary_gpu() -> DetectedGpu {
    DetectedGpu {
        name: "Unknown GPU".to_string(),
        rtx_gen: RtxGen::None,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SystemCpuRam {
    pub logical_threads: usize,
    pub total_ram_gib: u64,
}

impl SystemCpuRam {
    /// Matches `congac.exe`'s RAM-safe worker ceiling to pick the recommended shader compile tier.
    pub fn recommended_tier(self) -> &'static str {
        let ram_cap: usize = match self.total_ram_gib {
            0 => 8,
            1..=16 => 4,
            17..=24 => 6,
            25..=32 => 12,
            33..=64 => 16,
            _ => 24,
        };
        let logical = self.logical_threads.max(1);
        if ram_cap >= (logical * 3 / 4).max(2) {
            "full"
        } else if ram_cap >= (logical / 2).max(2) {
            "half"
        } else {
            "quarter"
        }
    }

    pub fn threads_for_tier(self, tier: &str) -> usize {
        let logical = self.logical_threads.max(1);
        match tier {
            "quarter" => (logical / 4).max(1),
            "half" => (logical / 2).max(2).min(logical),
            "full" => logical.clamp(2, 32),
            _ => self.threads_for_tier(self.recommended_tier()),
        }
    }

    pub fn tier_rank(tier: &str) -> u8 {
        match tier {
            "quarter" => 1,
            "half" => 2,
            "full" => 3,
            _ => 2,
        }
    }

    pub fn tier_label(tier: &str) -> &'static str {
        match tier {
            "quarter" => "Quarter (25%)",
            "half" => "Half (50%)",
            "full" => "Full (100%)",
            _ => "Auto",
        }
    }
}

#[cfg(windows)]
pub fn detect_system_cpu_ram() -> SystemCpuRam {
    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }

    let logical_threads = std::thread::available_parallelism().map_or(8, |n| n.get());
    let mut mem = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut mem) };
    // Round to nearest GiB so 31.8 GiB reports cleanly as 32 GB
    let total_ram_gib = if ok != 0 && mem.ull_total_phys > 0 {
        (mem.ull_total_phys + (1 << 29)) >> 30
    } else {
        16
    };
    SystemCpuRam {
        logical_threads,
        total_ram_gib,
    }
}

#[cfg(not(windows))]
pub fn detect_system_cpu_ram() -> SystemCpuRam {
    SystemCpuRam {
        logical_threads: std::thread::available_parallelism().map_or(8, |n| n.get()),
        total_ram_gib: 16,
    }
}

pub struct RunningGame {
    pub child: Child,
    pub pid: u32,
    pub title: String,
}

impl RunningGame {
    pub fn is_alive(&mut self) -> bool {
        match self.child.try_wait() {
            Ok(Some(_)) => false,
            Ok(None) => true,
            Err(_) => false,
        }
    }

    pub fn stop(&mut self) {
        let _ = Command::new("taskkill")
            .args(["/F", "/T", "/PID", &self.pid.to_string()])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = self.child.wait();
    }
}

/// Returns a user-facing warning when Frame Generation is enabled but required SDK DLLs
/// are missing from the launcher directory (e.g. after updating from a pre-v1.4.0 zip).
pub fn missing_fg_runtime_warning(cfg: &LauncherConfig, gpu: &DetectedGpu) -> Option<String> {
    if cfg.frame_generation == "off" {
        return None;
    }
    let wants_dlss_fg = matches!(cfg.frame_generator.as_str(), "dlss" | "xefg_sm86")
        || (cfg.frame_generator == "default" && gpu.is_rtx());
    if wants_dlss_fg {
        let sl = resolve_path(&cfg.dlss_path).join("sl.interposer.dll");
        let dlssg = resolve_path(&cfg.dlss_path).join("sl.dlss_g.dll");
        if !sl.is_file() || !dlssg.is_file() {
            return Some(
                "Missing DLSS Frame Gen DLLs in sdk\\dlss. Install the matching optional SDK or turn off frame generation."
                    .to_string(),
            );
        }
        if (cfg.mfg_unlocker || gpu.needs_mfg_unlocker())
            && !resolve_path(r".\bin\mfg\MFGUnlocker.dll").is_file()
        {
            return Some(
                "Missing bin\\mfg\\MFGUnlocker.dll for RTX 20/30/40 Frame Gen. Install the matching optional component or turn off frame generation."
                    .to_string(),
            );
        }
    }
    if matches!(cfg.frame_generator.as_str(), "xess" | "xefg_sm86") {
        let xess_fg = resolve_path(&cfg.xess_path).join("libxess_fg.dll");
        if !xess_fg.is_file() {
            return Some(
                "Missing XeSS Frame Gen DLL (sdk\\xess\\libxess_fg.dll). Install the matching optional SDK or turn off frame generation."
                    .to_string(),
            );
        }
    }
    if cfg.frame_generator == "xefg_sm86" {
        let sm86 = resolve_path(r".\bin\sm86");
        if !sm86.join("dlssg_sm86.dll").is_file() && !sm86.join("version.dll").is_file() {
            return Some(
                "Missing XeFG SM86 hook (bin\\sm86\\dlssg_sm86.dll or bin\\sm86\\version.dll). Install the matching optional component or turn off frame generation."
                    .to_string(),
            );
        }
    }
    if cfg.frame_generator == "fsr" {
        let fsr_fg = resolve_path(&cfg.fsr_path).join("amd_fidelityfx_framegeneration_dx12.dll");
        if !fsr_fg.is_file() {
            return Some(
                "Missing FSR Frame Gen DLLs in sdk\\fsr. Install the matching optional SDK or turn off frame generation."
                    .to_string(),
            );
        }
    }
    None
}

/// Ultrawide patches are wanted when explicitly enabled, a non-16:9 aspect ratio is picked,
/// or one of the ultrawide resolutions is selected.
fn ultrawide_wanted(cfg: &LauncherConfig) -> bool {
    cfg.ultrawide
        || (cfg.aspect_ratio != "16:9" && cfg.aspect_ratio != "default")
        || matches!(
            cfg.resolution.as_str(),
            "5120x1440" | "3840x1600" | "3440x1440" | "2560x1080" | "1920x800"
        )
}

/// Which input stack drives the title for this launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputBackend {
    /// Congac Native PC Controls (`bin\congac_controls.dll`, built in) takes full native control.
    JfNative,
    /// Built-in KB+M is off, controller only.
    Controller,
    /// Built-in Congac KB+M.
    Builtin,
}

fn input_backend(cfg: &LauncherConfig) -> InputBackend {
    let c = &cfg.controls;
    if c.input_backend == "jf_native" && crate::config::jf_controls_dll().is_some() {
        InputBackend::JfNative
    } else if c.input_backend == "controller" || !c.kbm_support {
        InputBackend::Controller
    } else {
        InputBackend::Builtin
    }
}

/// What `dlss_int8_mode` comes to. Auto: whole numbers for Ray Reconstruction on the native renderer with an RTX 20 or 30, where the package is there
/// (`has`); from 1600x900 to 2560x1440 it then takes 10.6 ms of an RTX 3060 instead of 16.6 (model E) or 14.7 (F). Newer cards are as fast without it.
fn int8_mode(cfg: &LauncherConfig, card: impl FnOnce() -> RtxGen, has: bool) -> &str {
    let rebuilt = || cfg.native_renderer && cfg.ray_tracing && cfg.upscaler == "dlss" && matches!(cfg.ray_reconstruction.as_str(), "on" | "force on");
    match cfg.dlss_int8_mode.as_str() {
        "" => "off",
        "auto" if has && rebuilt() && matches!(card(), RtxGen::Rtx20 | RtxGen::Rtx30) => "rr-int8",
        "auto" => "off",
        chosen => chosen,
    }
}

/// Env vars shared by Classic (`CONGAC_*`) and Native (`LARP_*`): XeSS SDK, XeFG SM86, DLSS INT8,
/// ultrawide, and the pause menu NativeQuit entry.
fn apply_shared_env(cmd: &mut Command, cfg: &LauncherConfig, prefix: &str) {
    let var = |name: &str| format!("{prefix}_{name}");
    if !cfg.xess_path.trim().is_empty() {
        cmd.env(var("XESS_PATH"), resolve_path(&cfg.xess_path));
    } else {
        cmd.env_remove(var("XESS_PATH"));
    }
    let sm86_dir = resolve_path(r".\bin\sm86");
    let supports_sm86 = matches!(cfg.selected_rtx.unwrap_or_else(|| detect_primary_gpu().rtx_gen), RtxGen::Rtx20 | RtxGen::Rtx30);
    let xefg_sm86 = supports_sm86 && cfg.frame_generator == "xefg_sm86";
    if xefg_sm86 {
        cmd.env(var("SM86_FG_ENGINE"), "xess");
    } else {
        cmd.env_remove(var("SM86_FG_ENGINE"));
    }
    let int8 = if supports_sm86 {
        int8_mode(cfg, || cfg.selected_rtx.unwrap_or_else(|| detect_primary_gpu().rtx_gen),
            cfg.int8_auto_opt_in && sm86_dir.join(r"dlssg_sm86\backend\sm86_backend.dll").is_file())
    } else { "off" };
    if int8 != "off" {
        cmd.env(var("DLSS_INT8"), int8);
    } else {
        cmd.env_remove(var("DLSS_INT8"));
    }
    if xefg_sm86 || int8 != "off" {
        cmd.env(var("DLSS_INT8_DIR"), &sm86_dir);
    } else {
        cmd.env_remove(var("DLSS_INT8_DIR"));
    }
    if ultrawide_wanted(cfg) {
        cmd.env(var("ULTRAWIDE"), "1");
    } else {
        cmd.env_remove(var("ULTRAWIDE"));
    }
    // NativeQuit pause menu entry is read under the CONGAC_* names by both renderers
    cmd.env("CONGAC_NATIVE_QUIT", if cfg.native_quit { "1" } else { "0" });
    cmd.env(
        "CONGAC_NATIVE_QUIT_SKIP_CONFIRM",
        if cfg.native_quit_skip_confirm { "1" } else { "0" },
    );
}

/// Whether a game (Classic or Native) holds `playing` in `data_dir`: the lock both take for as long as they run.
/// The launcher's own child may be gone while one runs: a title that restarted itself is a new process.
/// (Native has it in the title's own folder there, `data\7952987A`.)
pub fn game_holds_data(data_dir: &Path) -> bool {
    let titles = fs::read_dir(data_dir).into_iter().flatten().flatten().filter(|e| {
        let name = e.file_name();
        name.len() == 8 && name.to_string_lossy().bytes().all(|c| c.is_ascii_hexdigit())
    });
    holds_lock(data_dir) || titles.into_iter().any(|title| holds_lock(&title.path()))
}

fn holds_lock(folder: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    let lock = folder.join("playing");
    if !lock.is_file() {
        return false;
    }
    // Sharing violation (32), or access denied (5) while its process ends and the file goes.
    match fs::File::options().read(true).share_mode(0).open(&lock) {
        Ok(_) => false,
        Err(e) => matches!(e.raw_os_error(), Some(32 | 5)),
    }
}

pub fn launch_game(cfg: &LauncherConfig) -> Result<RunningGame, String> {
    let game = cfg
        .selected_game()
        .ok_or_else(|| "No Xbox title selected. Click 'Add Another Title' first.".to_string())?;

    // A second start would load every mod a second time beside the first game's.
    if game_holds_data(&resolve_path(&cfg.data_dir)) {
        return Err("The title is still running (it may have restarted itself). Close it first.".to_string());
    }

    if cfg.native_renderer {
        return launch_native_game(cfg, game);
    }

    let congac_exe = resolve_path(&cfg.larp_exe);
    if !congac_exe.exists() {
        return Err(format!("Translator binary not found: {}", congac_exe.display()));
    }
    let game_exe = resolve_path(&game.exe_path);
    if !game_exe.exists() {
        return Err(format!("Game executable not found: {}", game_exe.display()));
    }

    cfg.save()?;

    let temp_dir = resolve_path(&cfg.temp_dir);
    let cache_dir = resolve_path(&cfg.cache_dir);
    let data_dir = resolve_path(&cfg.data_dir);
    let _ = fs::create_dir_all(&temp_dir);
    let _ = fs::create_dir_all(&cache_dir);
    let _ = fs::create_dir_all(&data_dir);

    let work_dir = game_exe.parent().unwrap_or_else(|| Path::new("."));

    let mut cmd = Command::new(&congac_exe);
    cmd.current_dir(work_dir).args([
        "run",
        &game_exe.to_string_lossy(),
        "--execute",
        "--console",
        cfg.console.cli_arg(),
    ]);

    if cfg.show_console {
        cmd.creation_flags(CREATE_NEW_CONSOLE);
    } else {
        cmd.creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
    }

    // Core portable directories
    cmd.env("TEMP", &temp_dir);
    cmd.env("TMP", &temp_dir);
    cmd.env("CONGAC_CACHE_DIR", &cache_dir);
    cmd.env("CONGAC_DATA_DIR", &data_dir);
    cmd.env("CONGAC_MODS_DIR", resolve_path(r".\mods"));
    if !cfg.ray_tracing {
        cmd.env("CONGAC_RT", "off");
    } else {
        cmd.env_remove("CONGAC_RT");
    }

    if !cfg.dlss_path.is_empty() {
        cmd.env("CONGAC_DLSS_PATH", resolve_path(&cfg.dlss_path));
    }
    if !cfg.fsr_path.is_empty() {
        cmd.env("CONGAC_FSR_PATH", resolve_path(&cfg.fsr_path));
    }
    if !cfg.shader_replace_dir.is_empty() {
        let sr = resolve_path(&cfg.shader_replace_dir);
        if sr.exists() {
            cmd.env("CONGAC_SHADER_REPLACE", sr);
        }
    }
    if !cfg.input_script.is_empty() {
        cmd.env("CONGAC_INPUT_SCRIPT", resolve_path(&cfg.input_script));
    }

    // Controls: Congac Native PC Controls (bin\congac_controls.dll), controller only, or built-in KB+M
    let c = &cfg.controls;
    let backend = input_backend(cfg);
    if backend == InputBackend::JfNative {
        // Silence built-in KB+M so Congac Native PC Controls takes full native control cleanly
        cmd.env_remove("NATIVE_INPUT");
        cmd.env("CONGAC_PC_CONTROLS_DIR", resolve_path(crate::config::JF_CONTROLS_DIR));
        cmd.env("CONGAC_KBM_SUPPORT", "0");
        cmd.env("CONGAC_MNK", "0");
        cmd.env("CONGAC_CONTROLS", "pad");
        cmd.env("CONGAC_PROMPTS", "xbox");
        cmd.env_remove("CONGAC_CONTROLS_INI");
        cmd.env_remove("CONGAC_MNK_BINDINGS");
        cmd.env("CONGAC_DS_TRIGGERS", if c.ds_triggers { "1" } else { "0" });
        cmd.env("CONGAC_DS_LIGHTBAR", if c.ds_lightbar { "1" } else { "0" });
    } else if backend == InputBackend::Controller {
        // Controller only: stand Congac Native PC Controls down and decouple keyboard & mouse in congac.exe
        cmd.env("NATIVE_INPUT", "0");
        cmd.env("CONGAC_KBM_SUPPORT", "0");
        cmd.env("CONGAC_MNK", "0");
        cmd.env("CONGAC_CONTROLS", "pad");
        cmd.env_remove("CONGAC_CONTROLS_INI");
        cmd.env_remove("CONGAC_MNK_BINDINGS");
        if c.prompts != "auto" && c.prompts != "keys" {
            cmd.env("CONGAC_PROMPTS", &c.prompts);
        } else {
            cmd.env("CONGAC_PROMPTS", "xbox");
        }
        cmd.env("CONGAC_DS_TRIGGERS", if c.ds_triggers { "1" } else { "0" });
        cmd.env("CONGAC_DS_LIGHTBAR", if c.ds_lightbar { "1" } else { "0" });
    } else {
        // Built-in KB+M: Congac Native PC Controls stands down
        cmd.env("NATIVE_INPUT", "0");
        cmd.env("CONGAC_KBM_SUPPORT", "1");
        cmd.env("CONGAC_MNK", if c.mode == "pad" { "0" } else { "1" });
        cmd.env("CONGAC_CONTROLS", &c.mode);
        if c.prompts != "auto" {
            cmd.env("CONGAC_PROMPTS", &c.prompts);
        } else {
            cmd.env_remove("CONGAC_PROMPTS");
        }
        cmd.env("CONGAC_MOUSE_SENS", format!("{:.2}", c.mouse_sensitivity.clamp(0.1, 4.0)));
        cmd.env("CONGAC_MAP_DRAG_SENS", format!("{:.2}", c.map_drag_sens.clamp(0.25, 3.0)));
        cmd.env("CONGAC_MOUSE_INVERT_Y", if c.invert_y { "1" } else { "0" });
        cmd.env("CONGAC_WHEEL_SCROLL_INVERT", if c.wheel_invert { "1" } else { "0" });
        cmd.env("CONGAC_VEHICLE_AUTO_CENTER", if c.vehicle_auto_center { "1" } else { "0" });
        cmd.env("CONGAC_KEYBOARD_DRIVING", if c.keyboard_driving { "1" } else { "0" });
        cmd.env("CONGAC_DS_TRIGGERS", if c.ds_triggers { "1" } else { "0" });
        cmd.env("CONGAC_DS_LIGHTBAR", if c.ds_lightbar { "1" } else { "0" });
        let controls_ini = cfg.controls_ini_path();
        if controls_ini.is_file() {
            cmd.env("CONGAC_CONTROLS_INI", &controls_ini);
            cmd.env("CONGAC_MNK_BINDINGS", &controls_ini);
        }
    }

    // Display & Upscaling
    // Note: Resolution is launch-only (`CONGAC_RESOLUTION`). All other picture/upscaler/FG/Reflex
    // settings are written into `settings.ini` by `cfg.save()` above and left unset in the
    // environment so the in-game F10 menu can edit them in real time and sync back to the launcher.
    if cfg.resolution != "default" {
        cmd.env("CONGAC_RESOLUTION", &cfg.resolution);
    } else {
        cmd.env_remove("CONGAC_RESOLUTION");
    }
    cmd.env_remove("CONGAC_DISPLAY_MODE");
    cmd.env_remove("CONGAC_HDR");
    cmd.env_remove("CONGAC_HDR_PAPER_WHITE");
    cmd.env_remove("CONGAC_FRAME_RATE");
    cmd.env_remove("CONGAC_UPSCALER");
    cmd.env_remove("CONGAC_SHARPENING");
    cmd.env_remove("CONGAC_SHARPENER");
    cmd.env_remove("CONGAC_RR");
    cmd.env_remove("CONGAC_FRAME_GENERATION");
    cmd.env_remove("CONGAC_FRAME_GENERATOR");
    cmd.env_remove("CONGAC_REFLEX");
    cmd.env_remove("CONGAC_TEXTURE_DETAIL");

    if cfg.dlss_preset != "default" {
        cmd.env("CONGAC_DLSS_PRESET", &cfg.dlss_preset);
    } else {
        cmd.env_remove("CONGAC_DLSS_PRESET");
    }
    // Only lock CONGAC_UPSCALER_SCALE in the env when the user picked a custom non-preset slider value;
    // standard presets (0.33 / 0.50 / 0.58 / 0.67 / 0.77 / 1.00) go through settings.ini `upscaler_mode`
    // so they remain live-editable in the in-game F10 menu.
    if LauncherConfig::upscaler_mode_preset(cfg.upscaler_scale).is_none() {
        cmd.env("CONGAC_UPSCALER_SCALE", format!("{:.2}", cfg.upscaler_scale.clamp(0.33, 1.0)));
    } else {
        cmd.env_remove("CONGAC_UPSCALER_SCALE");
    }
    // Always pass CONGAC_STREAMLINE_DIR when sdk\dlss has Streamline so DLSS Frame Generation works
    // on both RTX 40/50 (native) and RTX 20/30/40 (with MFGUnlocker).
    let dlss_dir = if !cfg.dlss_path.is_empty() {
        Some(resolve_path(&cfg.dlss_path))
    } else {
        None
    };
    if let Some(ref dir) = dlss_dir {
        if dir.join("sl.interposer.dll").is_file() {
            cmd.env("CONGAC_STREAMLINE_DIR", dir);
            if matches!(cfg.frame_generator.as_str(), "dlss" | "default" | "xefg_sm86") {
                cmd.env("CONGAC_FG_BACKEND", "streamline");
            } else {
                cmd.env_remove("CONGAC_FG_BACKEND");
            }
        } else {
            cmd.env_remove("CONGAC_STREAMLINE_DIR");
            cmd.env_remove("CONGAC_FG_BACKEND");
        }
    } else {
        cmd.env_remove("CONGAC_STREAMLINE_DIR");
        cmd.env_remove("CONGAC_FG_BACKEND");
    }

    if cfg.mfg_unlocker && cfg.selected_rtx != Some(RtxGen::None) {
        let mfg_dll = resolve_path(r".\bin\mfg\MFGUnlocker.dll");
        if mfg_dll.is_file() {
            cmd.env("CONGAC_MFG_UNLOCKER", &mfg_dll);
            cmd.env("CONGAC_MFG_UNLOCKER_DLL", &mfg_dll);
        } else {
            cmd.env_remove("CONGAC_MFG_UNLOCKER");
            cmd.env_remove("CONGAC_MFG_UNLOCKER_DLL");
        }
    } else {
        cmd.env_remove("CONGAC_MFG_UNLOCKER");
        cmd.env_remove("CONGAC_MFG_UNLOCKER_DLL");
    }
    cmd.env("CONGAC_PERF_OVERLAY", if cfg.perf_overlay { "1" } else { "0" });
    apply_shared_env(&mut cmd, cfg, "CONGAC");

    // NVIDIA Reflex 2 Frame Warp tunables (on/off itself goes through settings.ini `frame_warp` so F10 stays live)
    cmd.env_remove("CONGAC_FRAME_WARP");
    cmd.env("CONGAC_FRAME_WARP_WITH_FG", if cfg.frame_warp_with_fg { "1" } else { "0" });
    cmd.env(
        "CONGAC_FRAME_WARP_LOOKAHEAD",
        format!("{:.2}", cfg.frame_warp_lookahead.clamp(0.0, 1.0)),
    );
    cmd.env(
        "CONGAC_FRAME_WARP_MAX_DEG",
        format!("{:.1}", cfg.frame_warp_max_deg.clamp(0.5, 8.0)),
    );
    cmd.env(
        "CONGAC_FRAME_WARP_INPUT_DELAY_MS",
        format!("{:.1}", cfg.frame_warp_input_delay_ms.clamp(0.0, 25.0)),
    );

    // Internal CPU / GPU / Shaders
    if cfg.cpu_cores > 0 {
        cmd.env("CONGAC_CORES", cfg.cpu_cores.to_string());
    }
    if cfg.subrender_workers != "default" && !cfg.subrender_workers.is_empty() {
        cmd.env("CONGAC_SUBRENDER_WORKERS", &cfg.subrender_workers);
    }
    cmd.env("CONGAC_ASYNC_SUBMIT", if cfg.async_submit { "1" } else { "0" });
    cmd.env("CONGAC_HEAPFEED_COALESCE", if cfg.heapfeed_coalesce { "1" } else { "0" });
    if cfg.copy_on_graphics {
        cmd.env("CONGAC_COPY_ON_GRAPHICS", "1");
    }
    if cfg.one_queue {
        cmd.env("CONGAC_ONE_QUEUE", "1");
    }
    cmd.env("CONGAC_ALIAS_SHARE", if cfg.alias_share { "1" } else { "0" });
    if cfg.warp_renderer {
        cmd.env("CONGAC_WARP", "1");
    }

    cmd.env("CONGAC_PIPELINE_WAIT_MS", cfg.pipeline_wait_ms.to_string());
    if cfg.pipeline_wait_all {
        cmd.env("CONGAC_PIPELINE_WAIT_ALL", "1");
    }
    if cfg.pipeline_lasting_ms > 0 {
        cmd.env("CONGAC_PIPELINE_LASTING_MS", cfg.pipeline_lasting_ms.to_string());
    }
    if cfg.shader_opt != "default" {
        cmd.env("CONGAC_SHADER_OPT", &cfg.shader_opt);
    }
    match cfg.shader_compile_cpu.as_str() {
        "quarter" => {
            cmd.env("CONGAC_PIPELINE_WORKERS", "low");
        }
        "half" => {
            cmd.env("CONGAC_PIPELINE_WORKERS", "medium");
        }
        "full" => {
            cmd.env("CONGAC_PIPELINE_WORKERS", "max");
        }
        _ => {
            cmd.env_remove("CONGAC_PIPELINE_WORKERS");
        }
    }
    if cfg.shader_loop_limit != "default" && !cfg.shader_loop_limit.is_empty() {
        cmd.env("CONGAC_SHADER_LOOP_LIMIT", &cfg.shader_loop_limit);
    }
    if cfg.dxil_compiler {
        cmd.env("CONGAC_DXIL", "1");
    }
    if cfg.shader_save {
        cmd.env("CONGAC_SHADER_SAVE", "1");
    }
    if cfg.skip_pipelines {
        cmd.env("CONGAC_SKIP_PIPELINES", "1");
    }

    // Show Console Window OFF -> quiet mode: stop all tracing, stall watchdog, and debug ops to save CPU
    if !cfg.show_console {
        cmd.env("CONGAC_QUIET", "1");
        cmd.env("CONGAC_LOG", "off");
        cmd.env("CONGAC_STALL_S", "0");
    } else {
        cmd.env("CONGAC_QUIET", "0");
        cmd.env("CONGAC_LOG", &cfg.log_level);
        cmd.env("CONGAC_LOG_FILE", temp_dir.join("congac-last.log"));
        if cfg.stall_s != "off" {
            cmd.env("CONGAC_STALL_S", &cfg.stall_s);
        } else {
            cmd.env("CONGAC_STALL_S", "0");
        }
        if cfg.card_times {
            cmd.env("CONGAC_CARD_TIMES", "1");
        }
        if cfg.gpu_timing {
            cmd.env("CONGAC_GPU_TIMING", "1");
        }
        if cfg.d3d12_debug {
            cmd.env("CONGAC_D3D12_DEBUG", "1");
        }
        if cfg.d3d12_dred {
            cmd.env("CONGAC_D3D12_DRED", "1");
        }
        if cfg.d3d12_gbv {
            cmd.env("CONGAC_D3D12_GBV", "1");
        }
        if cfg.pix_capture {
            cmd.env("CONGAC_PIX", "1");
        }
        if cfg.aftermath {
            cmd.env("CONGAC_AFTERMATH", "1");
        }
        if cfg.tracy_fine {
            cmd.env("CONGAC_TRACY_FINE", "1");
        }
        if cfg.heap_check {
            cmd.env("CONGAC_HEAP_CHECK", "1");
        }
    }

    let child = cmd.spawn().map_err(|e| format!("Failed to start congac.exe: {e}"))?;
    let pid = child.id();
    Ok(RunningGame {
        child,
        pid,
        title: game.name.clone(),
    })
}

/// Builds the `--set ID=VAL` arguments for `congac.exe nv-profile` from human-readable `NvProfileConfig`.
/// `rebar_supported = false` (RTX 20, GTX 10/16, or ReBAR off) never forces the rBAR keys,
/// so Classic keeps working on GPUs without hardware Resizable BAR.
pub fn nv_profile_args(cfg: &LauncherConfig, rebar_supported: bool) -> Vec<String> {
    let nv = &cfg.nv_profile;
    let mut args = vec!["nv-profile".to_string()];

    // Attach Native renderer executable (congac-native.exe) plus every configured title executable
    // alongside congac.exe / larp.exe so the NVIDIA DRS profile applies to both Native and Classic.
    let mut extra_exes: Vec<String> = vec!["congac-native.exe".to_string()];
    for g in &cfg.games {
        if let Some(name) = Path::new(&g.exe_path)
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
        {
            let lower = name.to_ascii_lowercase();
            if lower != "congac.exe" && lower != "larp.exe" && !extra_exes.iter().any(|e| e.eq_ignore_ascii_case(name)) {
                extra_exes.push(name.to_string());
            }
        }
    }
    for exe in extra_exes {
        args.push("--exe".into());
        args.push(exe);
    }

    // Shader Heap Size: 500 MB (<=6 GB), 1 GB (8 GB card), 2 GB (12 GB+ card)
    let heap_mb = match nv.shader_heap_mb.as_str() {
        "500" | "512" => "500",
        "1024" => "1024",
        _ => "2048",
    };
    args.push("--mb".into());
    args.push(heap_mb.into());

    // Power Management Mode
    let pstate = match nv.power_mode.as_str() {
        "normal" => "0x00000000",
        _ => "0x00000001",
    };
    args.push("--set".into());
    args.push(format!("0x1057EB71={pstate}"));

    // Vertical Sync
    let vsync = match nv.vsync.as_str() {
        "app" => "0x47814940",
        _ => "0x08416747",
    };
    args.push("--set".into());
    args.push(format!("0x00A879CF={vsync}"));

    // Texture Filtering Quality
    let tfq = match nv.tex_filter_quality.as_str() {
        "quality" => "0x00000000",
        "perf" => "0x0000000A",
        _ => "0x00000014",
    };
    args.push("--set".into());
    args.push(format!("0x00CE2691={tfq}"));

    // Resizable BAR (rBAR): force-enable & Optimized scheduling for non-whitelisted DX12 translator.
    // Skipped entirely (rBAR Disabled) on GPUs without hardware ReBAR so Classic never breaks.
    if nv.rbar_enabled && rebar_supported {
        args.push("--set".into());
        args.push("0x000F00BA=0x00000001".into()); // rBAR - Enable: Enabled
        args.push("--set".into());
        args.push("0x000F00BB=0x00000001".into()); // rBAR - Options: standard DX12 mask
        args.push("--set".into());
        args.push("0x00C09D09=0x00000002".into()); // rBAR - Mode: Optimized scheduling
        args.push("--set".into());
        args.push("0x000F00FF=0x40000000".into()); // rBAR - Size Limit: 1 GB
    } else {
        args.push("--set".into());
        args.push("0x000F00BA=0x00000000".into()); // rBAR - Enable: Disabled
    }

    // Shader Disk Cache: Enabled + Unlimited size (prevents 4 GB cap evicting ~240k PSOs)
    args.push("--set".into());
    args.push("0x00198FFF=0x00000001".into()); // Shader Cache - Enabled: On
    args.push("--set".into());
    args.push(if nv.shader_cache_unlimited {
        "0x00AC8497=0xFFFFFFFF".into() // Unlimited
    } else {
        "0x00AC8497=0x00002800".into() // 10 GB
    });

    // Anisotropic & Trilinear Texture Filtering Optimizations
    if nv.tex_filter_opts {
        args.push("--set".into());
        args.push("0x0084CD70=0x00000001".into()); // Anisotropic Filter - Optimization: On
        args.push("--set".into());
        args.push("0x00E73211=0x00000001".into()); // Anisotropic Filter - Sample Optimization: On
        args.push("--set".into());
        args.push("0x002ECAF2=0x00000000".into()); // Trilinear Optimization: On (0 = On)
    } else {
        args.push("--set".into());
        args.push("0x0084CD70=0x00000000".into());
        args.push("--set".into());
        args.push("0x00E73211=0x00000000".into());
        args.push("--set".into());
        args.push("0x002ECAF2=0x00000001".into());
    }

    // Experimental: DX12 Pipelined Copy Engine
    args.push("--set".into());
    args.push(format!(
        "0x00FCACB0={}",
        if nv.pipelined_copy { "0x00000001" } else { "0x00000000" }
    ));

    // Experimental (Ampere GA10x+): Subchannel Cache Flush Override
    let subch = match nv.subchannel_cache.as_str() {
        "3d_compute" => "0x0000000A",
        "all" => "0x0000001F",
        _ => "0x00000000",
    };
    args.push("--set".into());
    args.push(format!("0x00524621={subch}"));

    // Experimental: Sysmem Cached Texture Copies
    let sysmem = match nv.sysmem_tex_copy.as_str() {
        "off" => "0x00000000",
        "all_mips" => "0x00000002",
        _ => "0x00000001",
    };
    args.push("--set".into());
    args.push(format!("0x00DB3853={sysmem}"));

    // Experimental: Heap Compression Mode
    let comp = match nv.heap_compression.as_str() {
        "on_map" => "0x00000001",
        _ => "0x00000000",
    };
    args.push("--set".into());
    args.push(format!("0x00ACFCC0={comp}"));

    args
}

fn run_nv_profile_elevated(congac_exe: &Path, args: &[String]) -> Result<(), String> {
    if !congac_exe.exists() {
        return Err(format!("Translator binary not found: {}", congac_exe.display()));
    }
    // First try directly (succeeds immediately if launcher is already elevated)
    if let Ok(status) = Command::new(congac_exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
    {
        if status.success() {
            return Ok(());
        }
    }
    // Otherwise trigger a single clean UAC elevation prompt via PowerShell Start-Process -Verb RunAs
    let arg_list = args
        .iter()
        .map(|a| format!("'{}'", a.replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(", ");
    let exe_esc = congac_exe.to_string_lossy().replace('\'', "''");
    let ps = format!(
        "$p = Start-Process -FilePath '{exe_esc}' -ArgumentList @({arg_list}) -Verb RunAs -WindowStyle Hidden -Wait -PassThru; exit $p.ExitCode"
    );
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("Failed to elevate nv-profile: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("NVIDIA profile update was cancelled or failed (Admin permission required)".into())
    }
}

pub fn apply_nv_profile(cfg: &LauncherConfig, rebar_supported: bool) -> Result<(), String> {
    let congac_exe = resolve_path(&cfg.larp_exe);
    let args = nv_profile_args(cfg, rebar_supported);
    run_nv_profile_elevated(&congac_exe, &args)
}

pub fn remove_nv_profile(cfg: &LauncherConfig) -> Result<(), String> {
    let congac_exe = resolve_path(&cfg.larp_exe);
    run_nv_profile_elevated(&congac_exe, &["nv-profile".into(), "--remove".into()])
}

/// Read-only check (no UAC prompt) whether the Congac NVIDIA DRS profile is already applied
/// to `congac.exe` (and `congac-native.exe` when Native mode is active).
pub fn is_nv_profile_applied(cfg: &LauncherConfig) -> bool {
    let congac_exe = resolve_path(&cfg.larp_exe);
    if !congac_exe.is_file() {
        return false;
    }
    let Ok(out) = Command::new(&congac_exe)
        .args(["nv-profile", "--exe", "congac-native.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut congac_ok = false;
    let mut native_ok = false;
    for line in stdout.lines() {
        let lower = line.to_ascii_lowercase();
        let in_profile = lower.contains("congac (translator)") && !lower.contains("not set");
        if lower.starts_with("congac.exe:") && in_profile {
            congac_ok = true;
        }
        if lower.starts_with("congac-native.exe:") && in_profile {
            native_ok = true;
        }
    }
    if cfg.native_renderer {
        congac_ok && native_ok
    } else {
        congac_ok
    }
}

/// Keeps `native\D3D12\D3D12Core.dll` synced with the newest `D3D12\D3D12Core.dll`
/// (copying whenever missing or when size/timestamp differs so stale Agility SDK DLLs
/// never break Native shader compilation).
fn sync_native_d3d12(native_dir: &Path) {
    let src_d3d12 = resolve_path(".\\D3D12\\D3D12Core.dll");
    let dst_d3d12 = native_dir.join("D3D12").join("D3D12Core.dll");
    if native_dir.parent().is_some_and(|root| root.join(".components/d3d/.snapshot").exists()) || !src_d3d12.is_file() {
        return;
    }
    let needs_copy = match (fs::metadata(&src_d3d12), fs::metadata(&dst_d3d12)) {
        (Ok(sm), Ok(dm)) => {
            sm.len() != dm.len()
                || sm.modified().ok().zip(dm.modified().ok()).is_some_and(|(s, d)| s > d)
        }
        (Ok(_), Err(_)) => true,
        _ => false,
    };
    if needs_copy {
        let _ = fs::create_dir_all(native_dir.join("D3D12"));
        let _ = fs::copy(&src_d3d12, &dst_d3d12);
    }
}

pub fn open_in_explorer(path: &str) {
    let resolved = resolve_path(path);
    let target = if resolved.is_file() {
        resolved.parent().unwrap_or(&resolved).to_path_buf()
    } else {
        resolved
    };
    let _ = fs::create_dir_all(&target);
    let _ = Command::new("explorer.exe").arg(target).spawn();
}

fn dir_size_seq(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        if let Ok(ft) = entry.file_type() {
            if ft.is_dir() {
                total += dir_size_seq(&entry.path());
            } else if let Ok(meta) = entry.metadata() {
                total += meta.len();
            }
        }
    }
    total
}

/// Fast parallel directory size calculation (splits subdirectories across up to 8 worker threads).
pub fn dir_size_bytes(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    let mut dirs = Vec::new();
    let mut top_bytes = 0u64;
    for entry in entries.flatten() {
        if let Ok(ft) = entry.file_type() {
            if ft.is_dir() {
                // Expand one level deeper (e.g. pipelines/blobs/00..ff) for high parallelism
                let sub = entry.path();
                if let Ok(sub_entries) = fs::read_dir(&sub) {
                    for se in sub_entries.flatten() {
                        if let Ok(sft) = se.file_type() {
                            if sft.is_dir() {
                                dirs.push(se.path());
                            } else if let Ok(m) = se.metadata() {
                                top_bytes += m.len();
                            }
                        }
                    }
                }
            } else if let Ok(meta) = entry.metadata() {
                top_bytes += meta.len();
            }
        }
    }
    if dirs.is_empty() {
        return top_bytes;
    }
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    let total = AtomicU64::new(top_bytes);
    let next = AtomicUsize::new(0);
    let workers = dirs.len().min(8);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                let mut local = 0u64;
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(d) = dirs.get(i) else { break };
                    local += dir_size_seq(d);
                }
                total.fetch_add(local, Ordering::Relaxed);
            });
        }
    });
    total.into_inner()
}

/// Spawns a background thread to compute directory size without freezing the UI.
pub fn dir_size_async(path: std::path::PathBuf) -> std::sync::mpsc::Receiver<u64> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let bytes = dir_size_bytes(&path);
        let _ = tx.send(bytes);
    });
    rx
}

/// Instantly clears a directory by renaming it to a temp sibling and deleting in parallel on a background thread.
pub fn clear_directory_async(path: std::path::PathBuf) -> std::sync::mpsc::Receiver<Result<(), String>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if !path.exists() {
            let _ = tx.send(Ok(()));
            return;
        }
        // Try instant rename of the whole folder so a fresh empty cache dir is immediately ready
        let trash = path.with_file_name(format!(
            ".{}_clearing_{}",
            path.file_name().and_then(|s| s.to_str()).unwrap_or("cache"),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis())
        ));
        let target_to_delete = if fs::rename(&path, &trash).is_ok() {
            let _ = fs::create_dir_all(&path);
            trash
        } else {
            path
        };

        // Collect all sub-buckets (up to 2 levels deep) and delete in parallel across 8 threads
        let mut work = Vec::new();
        if let Ok(entries) = fs::read_dir(&target_to_delete) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    if let Ok(subs) = fs::read_dir(&p) {
                        for se in subs.flatten() {
                            work.push(se.path());
                        }
                    }
                    work.push(p);
                } else {
                    let _ = fs::remove_file(&p);
                }
            }
        }
        use std::sync::atomic::{AtomicUsize, Ordering};
        let idx = AtomicUsize::new(0);
        let workers = work.len().min(8).max(1);
        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| loop {
                    let i = idx.fetch_add(1, Ordering::Relaxed);
                    let Some(p) = work.get(i) else { break };
                    if p.is_dir() {
                        let _ = fs::remove_dir_all(p);
                    } else {
                        let _ = fs::remove_file(p);
                    }
                });
            }
        });
        let _ = fs::remove_dir_all(&target_to_delete);
        let _ = tx.send(Ok(()));
    });
    rx
}

fn native_compile_threads(cfg: &LauncherConfig) -> usize {
    let hw = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(8);
    match cfg.shader_compile_cpu.as_str() {
        "quarter" => (hw / 4).max(2),
        "half" => (hw / 2).max(2),
        "full" => hw.saturating_sub(1).max(2),
        _ => (hw * 3 / 4).max(2).min(hw.saturating_sub(2).max(2)),
    }
}

#[derive(Debug, Clone, Default)]
pub struct ShaderPrebuildProgress {
    pub stage: String,
    pub label: String,
    pub done: u64,
    pub total: u64,
    pub work_done: u64,
    pub work_total: u64,
    pub cached: u64,
    pub failed: u64,
    pub skipped: u64,
    #[allow(dead_code)]
    pub threads: u64,
    pub rate: f64,
    pub eta_s: i64,
    pub elapsed_s: f64,
}

impl ShaderPrebuildProgress {
    pub fn fraction(&self) -> Option<f32> {
        match self.stage.as_str() {
            "compile" => {
                if self.work_total > 0 {
                    Some((self.work_done as f64 / self.work_total as f64).clamp(0.0, 1.0) as f32)
                } else if self.total > 0 {
                    Some((self.done as f64 / self.total as f64).clamp(0.0, 1.0) as f32)
                } else {
                    None
                }
            }
            "scan" => {
                if self.total > 0 {
                    Some((self.done as f64 / self.total as f64).clamp(0.0, 1.0) as f32)
                } else {
                    None
                }
            }
            "settle" | "done" => Some(1.0),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ShaderPrebuildEvent {
    Progress(ShaderPrebuildProgress),
    Log(String),
    Finished { ok: bool, summary: String },
}

pub struct ShaderPrebuildJob {
    pub rx: std::sync::mpsc::Receiver<ShaderPrebuildEvent>,
    pub mode_label: String,
    cancel_flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
    active_pid: std::sync::Arc<std::sync::atomic::AtomicU32>,
}

impl ShaderPrebuildJob {
    pub fn cancel(&self) {
        use std::sync::atomic::Ordering;
        self.cancel_flag.store(true, Ordering::SeqCst);
        let pid = self.active_pid.load(Ordering::SeqCst);
        if pid != 0 {
            let _ = Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .creation_flags(CREATE_NO_WINDOW)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

/// With no shader finished for so long the progress says what it waits for.
const WAITS_FOR_DRIVER: u64 = 30;

/// Said where nothing better is known ([`why_prebuild_failed`]).
pub const PREBUILD_FAILED: &str = "Shader compiler exited with an error (open Console for details).";

/// Why a preparation failed, as far as its output says, and what to do about it.
pub fn why_prebuild_failed<'a>(lines: impl DoubleEndedIterator<Item = &'a str>) -> Option<&'static str> {
    lines.rev().find_map(|line| {
        let has = |some: &[&str]| some.iter().any(|one| line.contains(one));
        if has(&["(os error 32)", "ERROR_SHARING_VIOLATION"]) {
            Some("The shader cache is in use by another congac-native.exe. Close the game (or end congac-native.exe in Task Manager) and try again.")
        } else if has(&["(os error 112)", "is the disk full?", "too little room"]) {
            Some("There is not enough free disk space for the shader cache.")
        } else if has(&["(os error 5)"]) {
            Some("Windows refused access to the shader cache. Move Congac out of a protected folder, or allow it in your antivirus.")
        } else if has(&["GPU upload heaps", "Resizable BAR"]) && has(&["lacks", "needs it"]) {
            Some("This PC has no Resizable BAR active, which Native needs. Turn it on in the BIOS (Above 4G Decoding and Resizable BAR), or play in Classic.")
        } else if has(&["lacks programs of shader model", "lacks mesh shaders", "no Direct3D 12 device"]) {
            Some("This graphics card or its driver cannot run Native. Update the driver, or play in Classic.")
        } else {
            None
        }
    })
}

fn parse_pso_progress(line: &str) -> Option<ShaderPrebuildProgress> {
    let json_str = line.strip_prefix("@@PSO ")?;
    let v: serde_json::Value = serde_json::from_str(json_str).ok()?;
    let stage = v.get("stage")?.as_str()?.to_string();
    let still_s = v.get("still_s").and_then(|x| x.as_u64()).unwrap_or(0);
    let label = match stage.as_str() {
        "load" => "Loading pipeline list",
        "scan" => "Scanning existing shader cache",
        "compile" if still_s >= WAITS_FOR_DRIVER => "The graphics driver is busy with one shader (it is restarted if it hangs)",
        "compile" => "Compiling shaders & D3D12 pipelines",
        "settle" => "Finalizing the graphics driver's cache",
        "done" => "Pre-build complete",
        _ => "Preparing shaders",
    }
    .to_string();
    Some(ShaderPrebuildProgress {
        stage,
        label,
        done: v.get("done").and_then(|x| x.as_u64()).unwrap_or(0),
        total: v.get("total").and_then(|x| x.as_u64()).unwrap_or(0),
        work_done: v.get("work_done").and_then(|x| x.as_u64()).unwrap_or(0),
        work_total: v.get("work_total").and_then(|x| x.as_u64()).unwrap_or(0),
        cached: v.get("cached").and_then(|x| x.as_u64()).unwrap_or(0),
        failed: v.get("failed").and_then(|x| x.as_u64()).unwrap_or(0),
        skipped: v.get("skipped").and_then(|x| x.as_u64()).unwrap_or(0),
        threads: v.get("threads").and_then(|x| x.as_u64()).unwrap_or(0),
        rate: v.get("rate").and_then(|x| x.as_f64()).unwrap_or(0.0),
        eta_s: v.get("eta_s").and_then(|x| x.as_i64()).unwrap_or(-1),
        elapsed_s: v.get("elapsed_s").and_then(|x| x.as_f64()).unwrap_or(0.0),
    })
}

/// What the maker of the shader pack notes of each program that traces rays. People took the long list of them for errors: it is only counted.
fn is_a_note(line: &str) -> bool {
    line.starts_with("RT-HOST ")
}

fn read_pipe_lines<R: std::io::Read>(
    mut reader: R,
    tx: &std::sync::mpsc::Sender<ShaderPrebuildEvent>,
    parse_pso: bool,
) {
    let mut buf = [0u8; 4096];
    let mut pending = Vec::<u8>::new();
    let mut noted = 0;
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                for &b in &buf[..n] {
                    if b == b'\n' || b == b'\r' {
                        if !pending.is_empty() {
                            let line = String::from_utf8_lossy(&pending).trim_end().to_string();
                            pending.clear();
                            if is_a_note(&line) {
                                noted += 1;
                            } else if !line.is_empty() {
                                if parse_pso {
                                    if let Some(p) = parse_pso_progress(&line) {
                                        let _ = tx.send(ShaderPrebuildEvent::Progress(p));
                                        continue;
                                    }
                                }
                                let _ = tx.send(ShaderPrebuildEvent::Log(line));
                            }
                        }
                    } else if pending.len() < 8192 {
                        pending.push(b);
                    }
                }
            }
            Err(_) => break,
        }
    }
    if !pending.is_empty() {
        let line = String::from_utf8_lossy(&pending).trim_end().to_string();
        if is_a_note(&line) {
            noted += 1;
        } else if !line.is_empty() {
            if parse_pso {
                if let Some(p) = parse_pso_progress(&line) {
                    let _ = tx.send(ShaderPrebuildEvent::Progress(p));
                    return;
                }
            }
            let _ = tx.send(ShaderPrebuildEvent::Log(line));
        }
    }
    if noted > 0 {
        let _ = tx.send(ShaderPrebuildEvent::Log(format!("{noted} notes on ray tracing programs left out here: they are no errors.")));
    }
}

fn run_piped_step(
    mut cmd: Command,
    tx: &std::sync::mpsc::Sender<ShaderPrebuildEvent>,
    cancel_flag: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    active_pid: &std::sync::Arc<std::sync::atomic::AtomicU32>,
    parse_pso: bool,
) -> Result<bool, String> {
    use std::sync::atomic::Ordering;
    if cancel_flag.load(Ordering::SeqCst) {
        return Ok(false);
    }
    let mut child = cmd
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to spawn process: {e}"))?;
    active_pid.store(child.id(), Ordering::SeqCst);
    // (It ends with this launcher, however that ends, and so does all it has started.)
    let job = crate::procs::Job::with(&child);

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let tx_out = tx.clone();
    let tx_err = tx.clone();
    let h_out = stdout.map(|r| std::thread::spawn(move || read_pipe_lines(r, &tx_out, parse_pso)));
    let h_err = stderr.map(|r| std::thread::spawn(move || read_pipe_lines(r, &tx_err, false)));

    let status = child.wait().map_err(|e| format!("Wait failed: {e}"));
    active_pid.store(0, Ordering::SeqCst);
    // (One it has started would keep the pipes open that are read to their end below.)
    drop(job);
    if let Some(h) = h_out {
        let _ = h.join();
    }
    if let Some(h) = h_err {
        let _ = h.join();
    }
    if cancel_flag.load(Ordering::SeqCst) {
        return Ok(false);
    }
    let status = status?;
    Ok(status.success())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativePrebuildStatus {
    MissingFiles,
    NotCompiled,
    ComputeOnly,
    Quick,
    Full,
}

fn file_mtime_secs(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

fn has_native_ready_marker(cache_dir: &Path) -> bool {
    let pc_dir = cache_dir.join("native").join("pipelines").join("pc");
    let Ok(entries) = fs::read_dir(&pc_dir) else {
        return false;
    };
    entries.flatten().any(|e| {
        let name = e.file_name();
        let s = name.to_string_lossy();
        s.starts_with("ready-") && s.ends_with(".bin") && e.metadata().is_ok_and(|m| m.len() >= 48)
    })
}

fn has_native_pipeline_list(native_dir: &Path, cache_dir: &Path) -> bool {
    let candidates = [
        native_dir.join("render.pipelines"),
        cache_dir.join("native").join("pipelines").join("pc").join("created.bin"),
        cache_dir.join("native").join("pipelines").join("created-pipelines.bin"),
        cache_dir.join("pipelines").join("created-pipelines.bin"),
    ];
    candidates
        .iter()
        .any(|p| fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() > 1024))
}

/// If Classic's `created-pipelines.bin` exists, mirror it into Native's expected pipeline folder
/// so a fresh Native install immediately knows all ~84k graphics pipelines on first pre-build.
fn sync_classic_pipeline_list_to_native(cache_dir: &Path) -> bool {
    let src = cache_dir.join("pipelines").join("created-pipelines.bin");
    if !fs::metadata(&src).is_ok_and(|m| m.is_file() && m.len() > 1024) {
        return false;
    }
    let dst = cache_dir.join("native").join("pipelines").join("created-pipelines.bin");
    let needs_copy = match (fs::metadata(&src), fs::metadata(&dst)) {
        (Ok(sm), Ok(dm)) => sm.len() != dm.len() || file_mtime_secs(&src) > file_mtime_secs(&dst),
        (Ok(_), Err(_)) => true,
        _ => false,
    };
    if needs_copy {
        if let Some(parent) = dst.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::copy(&src, &dst);
    }
    dst.is_file()
}

/// Beside the shader pack: for which kind of card it was made.
fn pack_kind_path(native_dir: &Path) -> std::path::PathBuf {
    native_dir.join("render.pack.card")
}

/// For which kind of card the shader pack is that is there. (Without a word of it: made by a launcher that made all of them for NVIDIA's.)
fn pack_kind(native_dir: &Path) -> String {
    let said = fs::read_to_string(pack_kind_path(native_dir)).unwrap_or_default();
    Some(said.trim()).filter(|said| !said.is_empty()).unwrap_or(crate::gpu::PACK_NVIDIA).to_owned()
}

/// For which kind of card it is to be: the one that is chosen, or what `CONGAC_PACK_CARD` says (`nvidia-32+half`: as it was for every card before).
/// Nothing: the card is not known yet.
fn wanted_pack(cfg: &LauncherConfig) -> Option<String> {
    asked_pack(std::env::var("CONGAC_PACK_CARD").ok().as_deref()).or_else(|| cfg.selected_pack.clone())
}

fn asked_pack(said: Option<&str>) -> Option<String> {
    let said = said?.trim();
    ["nvidia-", "amd-", "other-"].iter().any(|maker| said.starts_with(maker)).then(|| said.to_owned())
}

/// The pack was made for another kind of card: what it has for this one its driver may crash on or stand still at.
fn pack_is_for_another(cfg: &LauncherConfig, native_dir: &Path) -> Option<(String, String)> {
    another_pack(pack_kind(native_dir), wanted_pack(cfg))
}

fn another_pack(is: String, wanted: Option<String>) -> Option<(String, String)> {
    let wanted = wanted?;
    (is != wanted).then_some((is, wanted))
}

/// The same before the game starts: the card is asked here if the launcher has not got round to it yet. (Started too early, a Radeon got the programs
/// for NVIDIA's: some of them its compiler falls over, and shadows and light they make are missing.)
fn pack_is_for_another_now(cfg: &LauncherConfig, native_dir: &Path) -> Option<(String, String)> {
    let wanted = wanted_pack(cfg).or_else(|| crate::gpu::detect().first().and_then(crate::gpu::Card::pack));
    another_pack(pack_kind(native_dir), wanted)
}

fn prebuilt_marker_path(cache_dir: &Path) -> std::path::PathBuf {
    cache_dir.join("native").join("prebuilt.json")
}

fn write_native_prebuilt_marker(native_dir: &Path, cache_dir: &Path, mode: &str) {
    let marker = prebuilt_marker_path(cache_dir);
    if let Some(parent) = marker.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let dll_mtime = file_mtime_secs(&native_dir.join("congac_native.dll"));
    let pack_mtime = file_mtime_secs(&native_dir.join("render.pack"));
    let finished = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let body = format!(
        "{{\n  \"mode\": \"{mode}\",\n  \"dll_mtime\": {dll_mtime},\n  \"pack_mtime\": {pack_mtime},\n  \"finished\": {finished}\n}}\n"
    );
    let _ = fs::write(&marker, body);
}

pub fn native_prebuild_status(cfg: &LauncherConfig) -> NativePrebuildStatus {
    let native_dir = resolve_path(r".\native");
    let dll = native_dir.join("congac_native.dll");
    let maker = native_dir.join("congac-native-make.exe");
    let pack = native_dir.join("render.pack");
    if !dll.is_file() || !maker.is_file() {
        return NativePrebuildStatus::MissingFiles;
    }
    if !pack.is_file() || pack_is_for_another(cfg, &native_dir).is_some() {
        return NativePrebuildStatus::NotCompiled;
    }
    let cache_dir = resolve_path(&cfg.cache_dir);
    let has_list = has_native_pipeline_list(&native_dir, &cache_dir);
    if has_list && has_native_ready_marker(&cache_dir) {
        return NativePrebuildStatus::Full;
    }
    let marker = prebuilt_marker_path(&cache_dir);
    let Ok(text) = fs::read_to_string(&marker) else {
        return NativePrebuildStatus::NotCompiled;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return NativePrebuildStatus::NotCompiled;
    };
    let saved_pack = v.get("pack_mtime").and_then(|x| x.as_u64()).unwrap_or(0);
    let cur_pack = file_mtime_secs(&pack);
    if saved_pack != cur_pack || cur_pack == 0 {
        return NativePrebuildStatus::NotCompiled;
    }
    match v.get("mode").and_then(|x| x.as_str()) {
        Some("full") if has_list => NativePrebuildStatus::Full,
        Some("quick") if has_list => NativePrebuildStatus::Quick,
        Some("full" | "quick" | "compute_only") => NativePrebuildStatus::ComputeOnly,
        _ => NativePrebuildStatus::NotCompiled,
    }
}

/// Starts an in-launcher shader & D3D12 pipeline pre-build (zero external console popup)
/// streaming structured progress and live stdout/stderr output back to the UI.
pub fn start_prebuild_shaders(cfg: &LauncherConfig, fast_mode: bool) -> Result<ShaderPrebuildJob, String> {
    let game = cfg
        .selected_game()
        .ok_or_else(|| "No Xbox title selected. Click 'Add Another Title' first.".to_string())?;
    let game_exe = resolve_path(&game.exe_path);
    if !game_exe.exists() {
        return Err(format!("Game executable not found: {}", game_exe.display()));
    }
    let work_dir = game_exe.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();

    cfg.save()?;

    let temp_dir = resolve_path(&cfg.temp_dir);
    let cache_dir = resolve_path(&cfg.cache_dir);
    let data_dir = resolve_path(&cfg.data_dir);
    let _ = fs::create_dir_all(&temp_dir);
    let _ = fs::create_dir_all(&cache_dir);
    let _ = fs::create_dir_all(&data_dir);

    let threads = native_compile_threads(cfg);
    let native_mode = cfg.native_renderer;
    let adapter_luid = cfg.adapter_luid;
    let native_shared_fallback = cfg.native_shared_fallback;
    let beer_rr = cfg.beer_rr;
    let mip_bias = cfg.mip_bias.clone();
    let console_arg = cfg.console.cli_arg().to_string();
    let larp_exe = resolve_path(&cfg.larp_exe);

    let native_dir = resolve_path(".\\native");
    let native_dll = native_dir.join("congac_native.dll");
    let native_maker = native_dir.join("congac-native-make.exe");
    let pack_maker = native_dir.join("congac-pack.exe");
    if native_mode && (!native_dll.is_file() || !native_maker.is_file() || !pack_maker.is_file()) {
        return Err(format!(
            "Native PC Renderer files missing in {} (expected congac_native.dll, congac-native-make.exe, congac-pack.exe).",
            native_dir.display()
        ));
    }
    if !native_mode && !larp_exe.exists() {
        return Err(format!("Translator binary not found: {}", larp_exe.display()));
    }
    // One that an earlier launcher left behind holds the files this one is to write.
    let ended = if native_mode { crate::procs::end_leftovers(&native_dir.join("congac-native.exe"), &data_dir)? } else { 0 };
    let wanted_pack = wanted_pack(cfg);
    let amd_compat = cfg.selected_vendor == Some(0x1002) && cfg.rdna_compat;

    let (tx, rx) = std::sync::mpsc::channel::<ShaderPrebuildEvent>();
    let cancel_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let active_pid = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let cancel_bg = cancel_flag.clone();
    let pid_bg = active_pid.clone();

    let mode_label = if native_mode {
        if fast_mode {
            format!("Native Quick ({threads}T)")
        } else {
            format!("Native Full ({threads}T)")
        }
    } else {
        format!("Classic ({threads}T)")
    };

    std::thread::spawn(move || {
        use std::sync::atomic::Ordering;
        let send_stage = |stage: &str, label: &str| {
            let _ = tx.send(ShaderPrebuildEvent::Progress(ShaderPrebuildProgress {
                stage: stage.to_string(),
                label: label.to_string(),
                threads: threads as u64,
                eta_s: -1,
                ..Default::default()
            }));
        };
        let send_log = |msg: String| {
            let _ = tx.send(ShaderPrebuildEvent::Log(msg));
        };

        if native_mode {
            let native_cache_dir = cache_dir.join("native");
            let _ = fs::create_dir_all(&native_cache_dir);
            sync_native_d3d12(&native_dir);
            if ended > 0 {
                send_log(format!("Ended {ended} shader preparation(s) that an earlier launcher had left running."));
            }

            let native_exe = native_dir.join("congac-native.exe");
            let render_pack = native_dir.join("render.pack");
            let render_pipelines = native_dir.join("render.pipelines");
            let native_list = native_cache_dir.join("pipelines").join("pc").join("created.bin");
            let log_file = temp_dir.join("congac-prebuild.log");

            // (The card is asked here if the launcher has not got round to it yet.)
            let is = pack_kind(&native_dir);
            let kind = wanted_pack.or_else(|| crate::gpu::detect().first().and_then(crate::gpu::Card::pack)).unwrap_or_else(|| is.clone());
            // Rebuild when missing, when it is for another kind of card, or when congac-pack.exe is newer (updated shader overrides must be packed)
            if !render_pack.is_file() || is != kind || file_mtime_secs(&pack_maker) > file_mtime_secs(&render_pack) {
                send_stage("pack", "Building shader pack (render.pack)...");
                if render_pack.is_file() && is != kind {
                    send_log(format!("The shader pack was made for {is}, this graphics card needs {kind}: it is made again."));
                }
                send_log(format!("[1/4] Building render.pack for {kind} ({threads} threads)..."));
                // (Said again once it is whole.)
                let _ = fs::remove_file(pack_kind_path(&native_dir));
                let mut cmd = Command::new(&pack_maker);
                cmd.args([
                    work_dir.to_string_lossy().as_ref(),
                    render_pack.to_string_lossy().as_ref(),
                    "--card",
                    &kind,
                    "--threads",
                    &threads.to_string(),
                ])
                .current_dir(&native_dir);
                match run_piped_step(cmd, &tx, &cancel_bg, &pid_bg, false) {
                    Ok(true) => {
                        if let Err(e) = fs::write(pack_kind_path(&native_dir), &kind) {
                            send_log(format!("render.pack.card: {e}"));
                        }
                    }
                    Ok(false) if cancel_bg.load(Ordering::SeqCst) => {
                        let _ = tx.send(ShaderPrebuildEvent::Finished {
                            ok: false,
                            summary: "Cancelled by user.".into(),
                        });
                        return;
                    }
                    Ok(false) => {
                        let _ = tx.send(ShaderPrebuildEvent::Finished {
                            ok: false,
                            summary: "render.pack build failed (check console output).".into(),
                        });
                        return;
                    }
                    Err(e) => {
                        let _ = tx.send(ShaderPrebuildEvent::Finished { ok: false, summary: e });
                        return;
                    }
                }
            } else {
                send_log(format!("[1/4] render.pack for {kind} already present and up to date."));
            }

            send_stage("setup", "Verifying congac-native.exe...");
            send_log("[2/4] Verifying congac-native.exe...".into());
            let mut mk = Command::new(&native_maker);
            mk.args([
                "pc-program",
                game_exe.to_string_lossy().as_ref(),
                native_exe.to_string_lossy().as_ref(),
                "Congac Native",
            ])
            .current_dir(&native_dir);
            match run_piped_step(mk, &tx, &cancel_bg, &pid_bg, false) {
                Ok(true) => {}
                Ok(false) if cancel_bg.load(Ordering::SeqCst) => {
                    let _ = tx.send(ShaderPrebuildEvent::Finished {
                        ok: false,
                        summary: "Cancelled by user.".into(),
                    });
                    return;
                }
                Ok(false) => {
                    let _ = tx.send(ShaderPrebuildEvent::Finished {
                        ok: false,
                        summary: "Failed to build congac-native.exe.".into(),
                    });
                    return;
                }
                Err(e) => {
                    let _ = tx.send(ShaderPrebuildEvent::Finished { ok: false, summary: e });
                    return;
                }
            }

            send_stage("setup", "Checking pipeline lists...");
            if sync_classic_pipeline_list_to_native(&cache_dir) {
                send_log("[3/4] Imported Classic created-pipelines.bin into Native cache.".into());
            } else if render_pipelines.is_file() || native_list.is_file() {
                send_log("[3/4] Existing Native pipeline list found.".into());
            } else {
                send_log("[3/4] Fresh install: no graphics pipeline list yet (compute shaders will compile now; full graphics list is recorded on first boot).".into());
            }

            let had_list = has_native_pipeline_list(&native_dir, &cache_dir);
            send_stage("load", "Starting D3D12 shader compiler...");
            send_log(format!(
                "[4/4] Pre-compiling {} shaders & D3D12 pipelines ({threads} threads, pair-locality scheduler)...",
                if !had_list {
                    "compute"
                } else if fast_mode {
                    "gameplay-critical (Quick)"
                } else {
                    "all unique"
                }
            ));
            // (Pipelines are prepared without OptiScaler beside the program. The next start of the game puts it back.)
            if let Err(why) = crate::f5::clear(&native_dir) {
                send_log(why);
            }
            let mut comp = Command::new(&native_exe);
            if let Some(id) = adapter_luid { comp.env("LARP_PC_ADAPTER_LUID", format!("{id:016x}")); }
            comp.env("LARP_PC_DRIVER_PROFILE", "0");
            static_bias(&mut comp, &mip_bias);
            comp.current_dir(&native_dir)
                .env("TEMP", &temp_dir)
                .env("TMP", &temp_dir)
                .env("LARP_GAME_DIR", &work_dir)
                .env("LARP_DATA_DIR", &data_dir)
                .env("LARP_CACHE_DIR", &native_cache_dir)
                .env("LARP_CONSOLE", &console_arg)
                .env("LARP_PC_RENDER_COMPILE", threads.to_string())
                .env("LARP_PC_RENDER_PREPARE", "1")
                .env("LARP_PC_RENDER_PROGRESS", "json")
                .env("LARP_LOG_FILE", &log_file);
            if beer_rr {
                comp.env("LARP_RR_RAW_TITLE", "beer");
            }
            if fast_mode && had_list {
                comp.env("LARP_PC_RENDER_FAST", "1");
                comp.env("LARP_PC_PREPARE_FAST", "1");
            }
            // Longest Processing Time first scheduling for prepare batches
            comp.env("LARP_PC_PREPARE_LPT", "1");
            if native_shared_fallback {
                comp.env("LARP_PC_RENDER_SHARED", "1");
            }
            // (What the game leaves out with this is not to be compiled for it: AMD's compiler may stand still over it.)
            if amd_compat {
                comp.env("LARP_AMD_GLASS_PREPASS", "0");
            }
            match run_piped_step(comp, &tx, &cancel_bg, &pid_bg, true) {
                Ok(true) => {
                    let mode = if !had_list {
                        "compute_only"
                    } else if fast_mode {
                        "quick"
                    } else {
                        "full"
                    };
                    write_native_prebuilt_marker(&native_dir, &cache_dir, mode);
                    let _ = tx.send(ShaderPrebuildEvent::Finished {
                        ok: true,
                        summary: if !had_list {
                            "Compute shaders cached. Launch once to catalog graphics pipelines; they will compile automatically before your next start.".into()
                        } else if fast_mode {
                            "Quick pre-build complete (gameplay shaders cached).".into()
                        } else {
                            "Full pre-build complete (all unique shaders cached).".into()
                        },
                    });
                }
                Ok(false) if cancel_bg.load(Ordering::SeqCst) => {
                    let _ = tx.send(ShaderPrebuildEvent::Finished {
                        ok: false,
                        summary: "Cancelled (progress compiled so far is saved and will resume next time).".into(),
                    });
                }
                Ok(false) => {
                    let _ = tx.send(ShaderPrebuildEvent::Finished { ok: false, summary: PREBUILD_FAILED.into() });
                }
                Err(e) => {
                    let _ = tx.send(ShaderPrebuildEvent::Finished { ok: false, summary: e });
                }
            }
        } else {
            send_stage("compile", "Compiling Classic VSH5 shaders & pipelines...");
            send_log(format!("[Congac Classic] Pre-compiling shaders ({threads} threads)..."));
            let mut cmd = Command::new(&larp_exe);
            cmd.args([
                "prepare-shaders",
                work_dir.to_string_lossy().as_ref(),
                "--pipelines",
                "--jobs",
                &threads.to_string(),
            ])
            .current_dir(&work_dir)
            .env("TEMP", &temp_dir)
            .env("TMP", &temp_dir)
            .env("CONGAC_CACHE_DIR", &cache_dir)
            .env("CONGAC_DATA_DIR", &data_dir);
            match run_piped_step(cmd, &tx, &cancel_bg, &pid_bg, false) {
                Ok(true) => {
                    let _ = tx.send(ShaderPrebuildEvent::Finished {
                        ok: true,
                        summary: "Classic shaders & pipelines pre-built!".into(),
                    });
                }
                Ok(false) if cancel_bg.load(Ordering::SeqCst) => {
                    let _ = tx.send(ShaderPrebuildEvent::Finished {
                        ok: false,
                        summary: "Cancelled (compiled shaders so far remain cached).".into(),
                    });
                }
                Ok(false) => {
                    let _ = tx.send(ShaderPrebuildEvent::Finished {
                        ok: false,
                        summary: "Classic shader pre-build failed (open Console for details).".into(),
                    });
                }
                Err(e) => {
                    let _ = tx.send(ShaderPrebuildEvent::Finished { ok: false, summary: e });
                }
            }
        }
    });

    Ok(ShaderPrebuildJob {
        rx,
        mode_label,
        cancel_flag,
        active_pid,
    })
}

fn launch_native_game(
    cfg: &LauncherConfig,
    game: &crate::config::GameEntry,
) -> Result<RunningGame, String> {
    let game_exe = resolve_path(&game.exe_path);
    if !game_exe.exists() {
        return Err(format!("Game executable not found: {}", game_exe.display()));
    }
    let work_dir = game_exe.parent().unwrap_or_else(|| Path::new("."));

    let native_dir = resolve_path(".\\native");
    let native_dll = native_dir.join("congac_native.dll");
    let native_maker = native_dir.join("congac-native-make.exe");
    let pack_maker = native_dir.join("congac-pack.exe");
    if !native_dll.is_file() || !native_maker.is_file() || !pack_maker.is_file() {
        return Err(format!(
            "Native PC Renderer files missing in {} (expected congac_native.dll, congac-native-make.exe, congac-pack.exe). Disable Native PC Renderer to play Classic.",
            native_dir.display()
        ));
    }

    cfg.save()?;

    let temp_dir = resolve_path(&cfg.temp_dir);
    let cache_dir = resolve_path(&cfg.cache_dir);
    let native_cache_dir = cache_dir.join("native");
    let data_dir = resolve_path(&cfg.data_dir);
    let _ = fs::create_dir_all(&temp_dir);
    let _ = fs::create_dir_all(&native_cache_dir);
    let _ = fs::create_dir_all(&data_dir);

    let native_exe = native_dir.join("congac-native.exe");
    // (A preparation that hangs in the background would keep the game from its own shader cache. If the game itself runs, it comes to the front.)
    let _ = crate::procs::end_leftovers(&native_exe, &data_dir);

    // Ensure D3D12 Agility SDK beside the native executable is present and up to date.
    sync_native_d3d12(&native_dir);

    let render_pack = native_dir.join("render.pack");
    let render_pipelines = native_dir.join("render.pipelines");
    let classic_list = cache_dir.join("pipelines").join("created-pipelines.bin");
    let native_list = native_cache_dir.join("pipelines").join("pc").join("created.bin");

    // Build or refresh congac-native.exe when missing or when congac-native-make.exe was updated.
    if !native_exe.is_file() || file_mtime_secs(&native_maker) > file_mtime_secs(&native_exe) {
        let status = Command::new(&native_maker)
            .args([
                "pc-program",
                &game_exe.to_string_lossy(),
                &native_exe.to_string_lossy(),
                "Congac Native",
            ])
            .current_dir(&native_dir)
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| format!("Failed to build congac-native.exe: {e}"))?;
        if !status.success() || !native_exe.is_file() {
            return Err("Failed to generate congac-native.exe. Run Quick or Full Pre-build first.".into());
        }
    }
    if !render_pack.is_file() {
        return Err("Native shader pack (render.pack) is not built yet. Run Quick or Full Pre-build first.".into());
    }
    if let Some((is, wanted)) = pack_is_for_another_now(cfg, &native_dir) {
        return Err(format!("The shader pack was made for another kind of graphics card ({is}), yours needs {wanted}. Run Quick or Full Pre-build once: it makes the right one."));
    }

    // If Classic's pipeline list exists on disk, mirror it into Native's cache so Native can
    // pre-compile all ~84k graphics pipelines before entering the game even on the first run.
    let _ = (&render_pipelines, &classic_list, &native_list);
    sync_classic_pipeline_list_to_native(&cache_dir);
    let f5 = crate::f5::sync(cfg, &native_dir)?;

    let mut cmd = Command::new(&native_exe);
    cmd.current_dir(&native_dir);
    if cfg.show_console {
        cmd.creation_flags(CREATE_NEW_CONSOLE);
    } else {
        cmd.creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
    }

    // Bridge Congac portable directories, mods, RT, CPU, controls, and logging to Native (`LARP_*`).
    cmd.env("TEMP", &temp_dir);
    cmd.env("TMP", &temp_dir);
    cmd.env("LARP_GAME_DIR", work_dir);
    cmd.env("LARP_DATA_DIR", &data_dir);
    if let Some(id) = cfg.adapter_luid { cmd.env("LARP_PC_ADAPTER_LUID", format!("{id:016x}")); }
    let sdl = native_dir.join("sdl");
    if sdl.join("SDL3.dll").is_file() { cmd.env("LARP_SDL_PATH", sdl); }
    if let Some(p) = &cfg.frame_table { cmd.env("LARP_FRAME_TABLE", p); }
    if let Some(p) = &cfg.ngx_report { cmd.env("LARP_NR_RESULT", p); }
    cmd.env("LARP_PC_DRIVER_PROFILE", "0");
    static_bias(&mut cmd, &cfg.mip_bias);
    // Streamline probes DLSS-G on startup even on cards where the driver rejects it.
    // Keep DLSS SR, RR, Reflex and Frame Warp on their normal NGX/NVAPI paths.
    // (The 25 FPS profile goes without the unlocker whether or not it is chosen for the others, see `one_to_one` below.)
    let steady = crate::config::is_steady(&cfg.active_profile);
    if matches!(cfg.selected_rtx, Some(RtxGen::None | RtxGen::Rtx20 | RtxGen::Rtx30))
        && (!cfg.mfg_unlocker || steady) && cfg.frame_generator != "xefg_sm86" && cfg.frame_generation == "off"
    {
        cmd.env("LARP_NATIVE_STREAMLINE", "0");
    }
    let amd = cfg.selected_vendor == Some(0x1002);
    let rtx = cfg.selected_rtx.is_some_and(|generation| generation != RtxGen::None);
    cmd.env_remove("LARP_OPENNR_RESULT");
    if let Some(path) = &cfg.open_nr_result {
        cmd.env("LARP_OPENNR_RESULT", path);
    }
    // (One Neural Rendering at a time: with OptiScaler-F5 the engine's own stays off for this start, whatever its setting says.)
    cmd.env_remove("LARP_NEURAL_RENDERING");
    if f5 {
        cmd.env("LARP_NEURAL_RENDERING", "off");
    }
    let direct = rtx && cfg.direct_nr && !f5;
    cmd.env("LARP_DLSS5_DIRECT", if direct { "1" } else { "0" });
    if direct {
        cmd.env("LARP_NR_GUARDRAILS", "1");
        cmd.env("LARP_PC_NR_PRESSURE", "1");
    }
    cmd.env("LARP_AMD_ANTILAG2", if amd && cfg.amd_antilag { "1" } else { "0" });
    let int8_path = cfg.settings_ini_path().with_file_name("fsr4-int8").join("amd_fidelityfx_upscaler_dx12.dll");
    if amd && cfg.ini_values.get("fsr4_int8").is_some_and(|v| v == "on") && int8_path.is_file() {
        cmd.env("LARP_FSR4_INT8", "1");
    }
    if rtx && cfg.frame_warp && resolve_path(&cfg.dlss_path).join("nvngx_latewarp.dll").is_file() {
        cmd.env("LARP_FRAME_WARP_BACKEND", "ngx");
    }
    if amd && cfg.rdna_compat {
        cmd.env("LARP_COMPILER_GUARD", "1").env("LARP_AMD_GLASS_PREPASS", "0");
    }
    cmd.env("LARP_CACHE_DIR", &native_cache_dir);
    cmd.env("LARP_MODS_DIR", resolve_path(r".\mods"));
    cmd.env("LARP_CONSOLE", cfg.console.cli_arg());
    native_profile_environment(&mut cmd, cfg);
    // (The console's own start keeps the title's checkerboard for the sun's shadows on coast roads and motorways. Every other profile draws each pixel.)
    if crate::config::is_console_original(&cfg.active_profile) && std::env::var_os("LARP_SUN_SHADOW_CHEQUERED").is_none() {
        cmd.env("LARP_SUN_SHADOW_CHEQUERED", "1");
    }
    // Skip the blocking full-compile popup only when the user intentionally chose Quick Pre-build
    // AND a real graphics pipeline list existed when Quick ran. On a fresh PC (ComputeOnly / NotCompiled)
    // or Full Pre-build (ready-*.bin present -> <1 ms), keep LARP_PC_RENDER_PREPARE=1.
    let skip_prepare = native_prebuild_status(cfg) == NativePrebuildStatus::Quick
        && has_native_pipeline_list(&native_dir, &cache_dir);
    cmd.env("LARP_PC_RENDER_PREPARE", if skip_prepare { "0" } else { "1" });

    if !cfg.ray_tracing {
        cmd.env("LARP_RAY_TRACING", "off");
    } else {
        cmd.env_remove("LARP_RAY_TRACING");
    }
    if cfg.cpu_cores > 0 {
        cmd.env("LARP_CORES", cfg.cpu_cores.to_string());
    }

    if !cfg.dlss_path.is_empty() {
        let dlss_dir = resolve_path(&cfg.dlss_path);
        cmd.env("LARP_DLSS_PATH", &dlss_dir);
        if dlss_dir.join("sl.interposer.dll").is_file() {
            cmd.env("LARP_STREAMLINE_DIR", &dlss_dir);
            if cfg.frame_generator == "xefg_sm86" {
                cmd.env("LARP_FG_BACKEND", "streamline");
            }
        }
    }
    if !cfg.fsr_path.is_empty() {
        cmd.env("LARP_FSR_PATH", resolve_path(&cfg.fsr_path));
    }
    // (The player brings ANR: Apex Compute does not let others pass it on.)
    cmd.env("LARP_ANR_PATH", resolve_path(&crate::components::get("anr").folder));
    // The 1:1 presets make no frames in between. With the unlocker there every picture went through Streamline all the same,
    // and a frame needed about 10 ms longer until the card was through with it.
    let one_to_one = crate::config::native_profile_size(&cfg.active_profile).is_some() && cfg.frame_generation == "off";
    cmd.env_remove("LARP_MFG_UNLOCKER").env_remove("LARP_MFG_UNLOCKER_DLL");
    if cfg.mfg_unlocker && !one_to_one && cfg.selected_rtx != Some(RtxGen::None) {
        let mfg_dll = resolve_path(r".\bin\mfg\MFGUnlocker.dll");
        if mfg_dll.is_file() {
            cmd.env("LARP_MFG_UNLOCKER", &mfg_dll);
            cmd.env("LARP_MFG_UNLOCKER_DLL", &mfg_dll);
        }
    }
    if cfg.resolution != "default" {
        cmd.env("LARP_RESOLUTION", &cfg.resolution);
    }
    if cfg.dlss_preset != "default" {
        cmd.env("LARP_DLSS_PRESET", &cfg.dlss_preset);
    }
    let overlay = match (cfg.perf_overlay, cfg.compact_perf_overlay) {
        (false, _) => "0",
        (true, true) => "mini",
        (true, false) => "1",
    };
    cmd.env("LARP_PERF_OVERLAY", overlay);
    cmd.env("LARP_STEADY_INDIRECT_LIGHT", if cfg.steady_indirect_light { "1" } else { "0" });
    apply_shadow_settings(&mut cmd, cfg.extended_shadows);
    apply_shared_env(&mut cmd, cfg, "LARP");
    if cfg.subrender_workers != "default" && !cfg.subrender_workers.is_empty() {
        cmd.env("LARP_SUBRENDER_WORKERS", &cfg.subrender_workers);
    }
    if cfg.native_shared_fallback {
        cmd.env("LARP_PC_RENDER_SHARED", "1");
    } else {
        cmd.env_remove("LARP_PC_RENDER_SHARED");
    }
    // (The 25 FPS profile is made for 1600x900. A picture for a 1440p screen would take DLSS and the model two and a half times as many pixels.)
    let for_screen = cfg.native_output_for_screen && !steady;
    cmd.env("LARP_PC_OUTPUT_FOR_SCREEN", if for_screen { "1" } else { "0" });
    cmd.env("LARP_FRAME_WARP_WITH_FG", if cfg.frame_warp_with_fg { "1" } else { "0" });
    cmd.env("LARP_FRAME_WARP_LOOKAHEAD", format!("{:.2}", cfg.frame_warp_lookahead.clamp(0.0, 1.0)));
    cmd.env("LARP_FRAME_WARP_MAX_DEG", format!("{:.1}", cfg.frame_warp_max_deg.clamp(0.5, 8.0)));
    cmd.env("LARP_FRAME_WARP_INPUT_DELAY_MS", format!("{:.1}", cfg.frame_warp_input_delay_ms.clamp(0.0, 25.0)));

    // Share keybinds, mouse sensitivity & DualSense settings
    let c = &cfg.controls;
    let backend = input_backend(cfg);
    if backend == InputBackend::JfNative {
        // Silence built-in KB+M so Congac Native PC Controls (bin\congac_controls.dll) takes full native control cleanly
        cmd.env_remove("NATIVE_INPUT");
        cmd.env("CONGAC_PC_CONTROLS_DIR", resolve_path(crate::config::JF_CONTROLS_DIR));
        cmd.env("LARP_MNK", "0");
        cmd.env("LARP_CONTROLS", "pad");
        cmd.env_remove("LARP_MNK_BINDINGS");
        cmd.env("LARP_DS_TRIGGERS", if c.ds_triggers { "1" } else { "0" });
        cmd.env("LARP_DS_LIGHTBAR", if c.ds_lightbar { "1" } else { "0" });
    } else if backend == InputBackend::Controller {
        cmd.env("NATIVE_INPUT", "0");
        cmd.env("LARP_MNK", "0");
        cmd.env("LARP_CONTROLS", "pad");
        cmd.env_remove("LARP_MNK_BINDINGS");
        cmd.env("LARP_DS_TRIGGERS", if c.ds_triggers { "1" } else { "0" });
        cmd.env("LARP_DS_LIGHTBAR", if c.ds_lightbar { "1" } else { "0" });
    } else {
        // Built-in KB+M: Congac Native PC Controls stands down
        cmd.env("NATIVE_INPUT", "0");
        cmd.env("LARP_MNK", if c.mode == "pad" { "0" } else { "1" });
        cmd.env("LARP_CONTROLS", &c.mode);
        cmd.env("LARP_MOUSE_SENS", format!("{:.2}", c.mouse_sensitivity.clamp(0.1, 4.0)));
        cmd.env("LARP_MOUSE_INVERT_Y", if c.invert_y { "1" } else { "0" });
        cmd.env("LARP_DS_TRIGGERS", if c.ds_triggers { "1" } else { "0" });
        cmd.env("LARP_DS_LIGHTBAR", if c.ds_lightbar { "1" } else { "0" });
        let controls_ini = cfg.controls_ini_path();
        if controls_ini.is_file() {
            cmd.env("LARP_MNK_BINDINGS", &controls_ini);
        }
    }

    if !cfg.show_console {
        cmd.env("LARP_QUIET", "1");
        cmd.env("LARP_LOG", "info");
        cmd.env("LARP_STALL_S", "0");
    } else {
        cmd.env("LARP_QUIET", "0");
        cmd.env("LARP_LOG", &cfg.log_level);
    }
    // Always kept, with the run before it: without it nobody can say afterwards why a frame took long.
    let log = temp_dir.join("congac-native-last.log");
    let _ = fs::rename(&log, temp_dir.join("congac-native-previous.log"));
    cmd.env("LARP_LOG_FILE", log);

    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch Native PC Renderer: {e}"))?;
    let pid = child.id();
    crate::procs::game_began(pid);

    Ok(RunningGame {
        child,
        pid,
        title: format!("{} (Native)", game.name),
    })
}

/// The samplers inside the programs of roads, ground and walls follow a sharp mip bias too. It is part of the compiled pipelines, so the step that
/// prepares them and the game have to be told the same. A value given by hand counts.
fn static_bias(cmd: &mut Command, mip_bias: &str) {
    if std::env::var_os("LARP_PC_STATIC_BIAS").is_none() {
        cmd.env("LARP_PC_STATIC_BIAS", if wants_static_bias(mip_bias) { "1" } else { "0" });
    }
}

fn wants_static_bias(mip_bias: &str) -> bool {
    mip_bias.trim().parse::<f32>().is_ok_and(|n| n <= -0.5)
}

fn native_profile_environment(cmd: &mut Command, cfg: &LauncherConfig) {
    if crate::config::native_profile_size(&cfg.active_profile).is_none() {
        return;
    }
    // These variables can pin an old scale or a reconstruction mode over
    // settings.ini. Clear them only for the selected native profile, leaving
    // the in-game controls editable and the parent environment untouched.
    for key in [
        "LARP_UPSCALER", "LARP_UPSCALER_SCALE", "LARP_RR", "LARP_RR_FORCE",
        "LARP_RR_RAW_TITLE", "LARP_FRAME_GENERATION", "LARP_MIP_BIAS",
        "LARP_SHARPENER", "LARP_SHARPENING",
    ] {
        cmd.env_remove(key);
    }
    // What the cache of textures nobody shows may take. A number given by hand counts (0: no aim, as with every other profile).
    if cfg.active_profile == crate::config::STEADY_3060 && std::env::var_os("LARP_PC_VRAM_AIM_MB").is_none() {
        cmd.env("LARP_PC_VRAM_AIM_MB", crate::config::STEADY_VRAM_AIM_MB.to_string());
    }
}

// Cascade coverage and the distance for detailed local-light shadows.
fn apply_shadow_settings(cmd: &mut Command, enabled: bool) {
    if enabled {
        cmd.env("LARP_CSM_LAMBDA", "0.78")
            .env("LARP_LOCAL_TIER_BOOST", "1.25")
            .env("LARP_LOCAL_BUBBLE_SCALE", "1.25");
    }
}

#[cfg(test)]
mod pack_tests {
    #[test]
    fn only_a_sharp_mip_bias_reaches_the_samplers_in_programs() {
        assert_eq!(["-0.5", " -1 ", "-0.25", "stable", "auto", "default", "0"].map(super::wants_static_bias), [true, true, false, false, false, false, false]);
    }

    use super::{ShaderPrebuildEvent, another_pack, read_pipe_lines};

    #[test]
    fn a_radeon_is_not_given_the_programs_for_nvidia() {
        let (nvidia, amd) = ("nvidia-32+half".to_owned(), "amd-64+half+rx9000".to_owned());
        assert_eq!(another_pack(nvidia.clone(), Some(amd.clone())), Some((nvidia.clone(), amd.clone())));
        assert_eq!(another_pack(amd.clone(), Some(amd)), None);
        assert_eq!(another_pack(nvidia, None), None);
    }

    #[test]
    fn notes_of_ray_programs_are_only_counted() {
        let (tx, rx) = std::sync::mpsc::channel();
        let said = "RT-HOST 22f3f0f74693bff9: 6 sites as host ray queries, in place of the walks\n2 of 15, 1 s\nRT-HOST 1: no room\nRT-HOST 2: 1 sites as host ray queries, x";
        read_pipe_lines(said.as_bytes(), &tx, false);
        drop(tx);
        let lines: Vec<String> = rx.iter().filter_map(|e| if let ShaderPrebuildEvent::Log(line) = e { Some(line) } else { None }).collect();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines[0], "2 of 15, 1 s");
        assert!(lines[1].starts_with("3 notes on ray tracing programs"));
    }
}

#[cfg(test)]
mod gpu_detect_tests {
    #[test]
    fn native_resolution_uses_editable_ini_values() {
        let mut cfg = super::LauncherConfig::of_old_files();
        cfg.native_renderer = true;
        let mut cmd = std::process::Command::new("congac-native.exe");
        cmd.env("LARP_UPSCALER_SCALE", "0.58").env("LARP_RR", "1");
        super::native_profile_environment(&mut cmd, &cfg);
        assert_eq!(cmd.get_envs().filter(|(_, value)| value.is_some()).count(), 2);
        assert!(cfg.apply_graphics_preset("900p 1:1"));
        super::native_profile_environment(&mut cmd, &cfg);
        assert!(cmd.get_envs().all(|(_, value)| value.is_none()));
        // Only the profile for 25 frames a second has an aim for the card's memory.
        if std::env::var_os("LARP_PC_VRAM_AIM_MB").is_none() {
            assert!(cfg.apply_graphics_preset(crate::config::STEADY_3060));
            super::native_profile_environment(&mut cmd, &cfg);
            let given: Vec<_> = cmd.get_envs().filter_map(|(key, value)| Some((key.to_str()?, value?.to_str()?))).collect();
            assert_eq!(given, [("LARP_PC_VRAM_AIM_MB", "6144")]);
        }
    }

    #[test]
    fn shadows_keep_draw_distance_and_generation_independent() {
        let mut cmd = std::process::Command::new("congac-native.exe");
        super::apply_shadow_settings(&mut cmd, false);
        assert_eq!(cmd.get_envs().count(), 0);
        super::apply_shadow_settings(&mut cmd, true);
        let settings: std::collections::BTreeMap<_, _> = cmd.get_envs().map(|(k, v)| {
            (k.to_str().unwrap(), v.unwrap().to_str().unwrap())
        }).collect();
        assert_eq!(settings.len(), 3);
        assert_eq!(settings["LARP_CSM_LAMBDA"], "0.78");
        assert_eq!(settings["LARP_LOCAL_BUBBLE_SCALE"], "1.25");
        assert_eq!(settings["LARP_LOCAL_TIER_BOOST"], "1.25");
    }

    use super::{RtxGen, classify_gpu_name};

    #[test]
    fn whole_numbers_come_by_themselves_only_where_they_save_something() {
        let mut cfg = super::LauncherConfig::default();
        let mode = |cfg: &super::LauncherConfig, card, has| super::int8_mode(cfg, || card, has).to_owned();
        (cfg.native_renderer, cfg.ray_tracing, cfg.upscaler, cfg.ray_reconstruction) = (true, true, "dlss".into(), "force on".into());
        assert_eq!(cfg.dlss_int8_mode, "auto");
        assert_eq!([RtxGen::Rtx20, RtxGen::Rtx30, RtxGen::Rtx40, RtxGen::None].map(|card| mode(&cfg, card, true)), ["rr-int8", "rr-int8", "off", "off"]);
        assert_eq!(mode(&cfg, RtxGen::Rtx30, false), "off");
        cfg.ray_reconstruction = "off".into();
        assert_eq!(mode(&cfg, RtxGen::Rtx30, true), "off");
        // (What is chosen stays that.)
        cfg.dlss_int8_mode = "m-perf".into();
        assert_eq!(mode(&cfg, RtxGen::Rtx40, false), "m-perf");
        (cfg.dlss_int8_mode, cfg.ray_reconstruction) = ("off".into(), "on".into());
        assert_eq!(mode(&cfg, RtxGen::Rtx30, true), "off");
    }

    #[test]
    fn a_card_is_only_asked_for_the_frames_it_can_make() {
        let card = |name: &str| super::DetectedGpu { name: name.into(), rtx_gen: classify_gpu_name(name) };
        let fits = |name: &str, generator: &str, frames: &str| {
            let mut cfg = super::LauncherConfig { frame_generator: generator.into(), frame_generation: frames.into(), ..Default::default() };
            let changed = super::fit_frame_generation(&mut cfg, &card(name));
            (changed, cfg.frame_generator, cfg.frame_generation)
        };
        let is = |changed, generator: &str, frames: &str| (changed, generator.to_owned(), frames.to_owned());
        assert_eq!(fits("AMD Radeon RX 9060 XT", "dlss", "off"), is(true, "fsr", "off"));
        assert_eq!(fits("AMD Radeon RX 9060 XT", "fsr", "4x"), is(true, "fsr", "2x"));
        assert_eq!(fits("AMD Radeon RX 9060 XT", "xess", "3x"), is(true, "xess", "2x"));
        assert_eq!(fits("Intel(R) Arc(TM) B580 Graphics", "default", "4x"), is(true, "xess", "4x"));
        assert_eq!(fits("Intel(R) Arc(TM) B580 Graphics", "fsr", "3x"), is(true, "fsr", "2x"));
        assert_eq!(fits("NVIDIA GeForce GTX 1660", "xefg_sm86", "2x"), is(true, "fsr", "2x"));
        assert_eq!(fits("NVIDIA GeForce RTX 5080", "dlss", "4x"), is(false, "dlss", "4x"));
        assert_eq!(fits("NVIDIA GeForce RTX 3060", "fsr", "2x"), is(false, "fsr", "2x"));
        assert_eq!(fits("Unknown GPU", "dlss", "4x"), is(false, "dlss", "4x"));
    }

    #[test]
    fn classifies_rtx_generations() {
        assert_eq!(classify_gpu_name("NVIDIA GeForce RTX 2060 SUPER"), RtxGen::Rtx20);
        assert_eq!(classify_gpu_name("NVIDIA GeForce RTX 2080 Ti"), RtxGen::Rtx20);
        assert_eq!(classify_gpu_name("NVIDIA GeForce RTX 3060"), RtxGen::Rtx30);
        assert_eq!(classify_gpu_name("NVIDIA GeForce RTX 3080 Ti Laptop GPU"), RtxGen::Rtx30);
        assert_eq!(classify_gpu_name("NVIDIA RTX A4000"), RtxGen::Rtx30);
        assert_eq!(classify_gpu_name("NVIDIA GeForce RTX 4070 Ti SUPER"), RtxGen::Rtx40);
        assert_eq!(classify_gpu_name("NVIDIA RTX 4000 Ada Generation"), RtxGen::Rtx40);
        assert_eq!(classify_gpu_name("NVIDIA GeForce RTX 5080"), RtxGen::Rtx50);
        assert_eq!(classify_gpu_name("NVIDIA GeForce GTX 1080 Ti"), RtxGen::None);
        assert_eq!(classify_gpu_name("AMD Radeon RX 7900 XTX"), RtxGen::None);
    }
}
