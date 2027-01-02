#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod catalog;
mod components;
mod components_ui;
mod gpu;
#[allow(dead_code)]
#[path = "../../native/crates/tequila-pc/src/render/card_probe.rs"]
mod card_probe;
mod config;
mod controls_ui;
mod f5;
mod mods_ui;
mod procs;
mod rebar;
mod runner;
mod updater;

use catalog::{INI_SETTINGS, IniCategory, IniSettingDef};
use config::{ConsoleTarget, LauncherConfig, PRESET_ORDER, make_game_entry, preset_description, resolve_path};
use cpui::{App, Appearance, Bitmap, Color, FileDialog, Font, LineCap, LineJoin, Options, Path as VecPath, Rect, Sizing, StrokeStyle, Theme, Ui};
use runner::RunningGame;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant, SystemTime};

const ICON_PNG: &[u8] = include_bytes!("../assets/congac-icon-lowres.png");

// Congac · warm graphite and amber
const BG_APP: Color = Color::hex(0x141313);
const BG_SIDEBAR: Color = Color::hex(0x100E0D);
const BG_CARD: Color = Color::hex(0x1E1B19);
const BG_CARD_ALT: Color = Color::hex(0x171513);
const BG_INPUT: Color = Color::hex(0x171513);
const BG_PILL: Color = Color::hex(0x2D2723);
const BG_RAISED_HI: Color = Color::hex(0x37302B);
const BG_CHIP: Color = Color::hex(0x26211D);
const BG_ACTIVE_TINT: Color = Color::hex(0x372819);
const BORDER: Color = Color::hex(0x37302A);
const BORDER_SUB: Color = Color::hex(0x2D2823);
const BORDER_HI: Color = Color::hex(0x514238);
const BORDER_ACCENT: Color = Color::hex(0x87552A);
const TEXT_PRI: Color = Color::hex(0xFCF5EA);
const TEXT_SEC: Color = Color::hex(0xC3B7A9);
const TEXT_MUTED: Color = Color::hex(0x9C9084);
const ACCENT: Color = Color::hex(0xFFB454);
const ACCENT_HOVER: Color = Color::hex(0xFFCA7B);
const ACCENT_SOFT: Color = Color::hex(0xFFD49B);
const ACCENT_TEXT: Color = Color::hex(0x100E0D);
const PRIMARY_BTN: Color = ACCENT;
const PRIMARY_BTN_HOVER: Color = ACCENT_HOVER;
const PRIMARY_BTN_TEXT: Color = Color::hex(0x100E0D);
const WARN: Color = Color::hex(0xE2A336);
const DANGER: Color = Color::hex(0xE5484D);
const C_CLEAR: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Play,
    Graphics,
    Controls,
    Mods,
    Components,
    System,
    Updates,
}

struct CongacApp {
    cfg: LauncherConfig,
    tab: Tab,
    components: components_ui::State,
    icon: Option<Bitmap>,
    default_thumb: Option<Bitmap>,
    thumb_cache: HashMap<String, Bitmap>,
    splash_cache: HashMap<String, Bitmap>,
    search_settings: String,
    graphics_subtab: u8, // 0 = Display & Quality, 1 = Color & HDR
    show_all_ini: bool,
    show_title_manage: bool,
    running: Option<RunningGame>,
    cache_size_label: String,
    cache_size_rx: Option<Receiver<u64>>,
    cache_clear_rx: Option<Receiver<Result<(), String>>>,
    change_target_idx: Option<usize>,
    icon_target_idx: Option<usize>,
    rename_target_idx: Option<usize>,
    rename_draft: String,
    profile_draft: String,
    controls_ui: controls_ui::ControlsUiState,
    mods_ui: mods_ui::ModsUiState,
    updater: updater::UpdaterState,
    prebuild: PrebuildUiState,
    dirty: bool,
    settings_ini_stamp: Option<(PathBuf, SystemTime, u64)>,
    bindings_ini_stamp: Option<(PathBuf, SystemTime, u64)>,
    last_ini_poll: Instant,
    detected_gpu: runner::DetectedGpu,
    sys_cpu_ram: runner::SystemCpuRam,
    pending_shader_cpu: Option<String>,
    launch_after_prebuild: bool,
    prebuild_launch_on_finish: bool,
    nv_profile_verified: bool,
    rebar_probe: rebar::RebarProbe,
    graphics_backend_view: bool, // true = Native, false = Classic (Graphics tab preview)
    graphics_backend_synced: bool, // last seen `cfg.native_renderer`, used to auto-sync the view
}

#[derive(Default)]
struct PrebuildUiState {
    job: Option<runner::ShaderPrebuildJob>,
    running: bool,
    visible: bool,
    show_console: bool,
    ok: bool,
    mode_label: String,
    summary: String,
    progress: runner::ShaderPrebuildProgress,
    logs: std::collections::VecDeque<String>,
    pulse_phase: f32,
}

impl PrebuildUiState {
    fn start(&mut self, cfg: &LauncherConfig, fast_mode: bool, ui: &mut Ui<'_>) {
        if self.running {
            ui.toast("Shader pre-build is already running");
            return;
        }
        match runner::start_prebuild_shaders(cfg, fast_mode) {
            Ok(job) => {
                self.mode_label = job.mode_label.clone();
                self.job = Some(job);
                self.running = true;
                self.visible = true;
                self.ok = false;
                self.summary.clear();
                self.progress = runner::ShaderPrebuildProgress {
                    stage: "setup".into(),
                    label: "Starting shader pre-build...".into(),
                    eta_s: -1,
                    ..Default::default()
                };
                self.logs.clear();
                ui.toast(format!("Started shader pre-build ({})", self.mode_label));
            }
            Err(e) => {
                ui.toast(e);
            }
        }
    }

    fn poll(&mut self, ui: &mut Ui<'_>) -> (bool, bool) {
        let mut finished = false;
        let mut finished_ok = false;
        if let Some(ref job) = self.job {
            while let Ok(ev) = job.rx.try_recv() {
                match ev {
                    runner::ShaderPrebuildEvent::Progress(p) => {
                        self.progress = p;
                    }
                    runner::ShaderPrebuildEvent::Log(line) => {
                        if self.logs.len() >= 500 {
                            self.logs.pop_front();
                        }
                        self.logs.push_back(line);
                    }
                    runner::ShaderPrebuildEvent::Finished { ok, mut summary } => {
                        if !ok
                            && summary == runner::PREBUILD_FAILED
                            && let Some(why) = runner::why_prebuild_failed(self.logs.iter().map(String::as_str))
                        {
                            summary = why.into();
                        }
                        self.running = false;
                        self.ok = ok;
                        self.summary = summary.clone();
                        self.progress.stage = if ok { "done".into() } else { "failed".into() };
                        self.progress.label = summary.clone();
                        ui.toast(summary);
                        finished = true;
                        finished_ok = ok;
                    }
                }
            }
        }
        if finished {
            self.job = None;
        }
        if self.running {
            self.pulse_phase = (self.pulse_phase + 0.04) % 1.0;
        }
        (self.running, finished_ok)
    }

    fn cancel(&mut self) {
        if let Some(ref job) = self.job {
            job.cancel();
        }
    }
}

fn fmt_duration_secs(secs: i64) -> String {
    if secs < 0 {
        return "estimating...".into();
    }
    let s = secs as u64;
    let h = s / 3600;
    let m = (s % 3600) / 60;
    let r = s % 60;
    if h > 0 {
        format!("{h}h {m:02}m {r:02}s")
    } else if m > 0 {
        format!("{m}m {r:02}s")
    } else {
        format!("{r}s")
    }
}

fn read_file_stamp(path: &Path) -> Option<(PathBuf, SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta.modified().ok()?;
    Some((path.to_path_buf(), mtime, meta.len()))
}

impl CongacApp {
    fn new(icon: Option<Bitmap>) -> Self {
        let mut cfg = LauncherConfig::load();
        let sys_cpu_ram = runner::detect_system_cpu_ram();
        // A new player starts with the game as it is on the console (`LauncherConfig::default`), on every computer alike.
        let first = std::mem::take(&mut cfg.fresh);
        let detected_gpu = runner::detect_primary_gpu();
        // (Not written down for that alone: the card may be another one tomorrow.)
        runner::fit_frame_generation(&mut cfg, &detected_gpu);
        let mut initial_dirty = first;
        let nv_profile_verified = if detected_gpu.is_nvidia() {
            runner::is_nv_profile_applied(&cfg)
        } else {
            true
        };
        if detected_gpu.is_nvidia() && nv_profile_verified && !cfg.nv_profile_applied {
            cfg.nv_profile_applied = true;
            initial_dirty = true;
        }
        // Real hardware / BIOS / OS / NVIDIA DRS Resizable BAR probe
        let rebar_probe = rebar::probe_rebar(&detected_gpu, nv_profile_verified);
        let graphics_backend_view = cfg.native_renderer;
        let settings_ini_stamp = read_file_stamp(&cfg.settings_ini_path());
        let bindings_ini_stamp = read_file_stamp(&cfg.controls_ini_path());
        let default_thumb = icon.as_ref().map(|b| make_rounded_icon(b, 96, 22.0));
        let mut app = Self {
            cfg,
            tab: Tab::Play,
            components: components_ui::State::new(),
            icon,
            default_thumb,
            thumb_cache: HashMap::new(),
            splash_cache: HashMap::new(),
            search_settings: String::new(),
            graphics_subtab: 0,
            show_all_ini: false,
            show_title_manage: false,
            running: None,
            cache_size_label: "Ready".to_string(),
            cache_size_rx: None,
            cache_clear_rx: None,
            change_target_idx: None,
            icon_target_idx: None,
            rename_target_idx: None,
            rename_draft: String::new(),
            profile_draft: String::new(),
            controls_ui: controls_ui::ControlsUiState::default(),
            mods_ui: mods_ui::ModsUiState::default(),
            updater: updater::UpdaterState::default(),
            prebuild: PrebuildUiState::default(),
            dirty: initial_dirty,
            settings_ini_stamp,
            bindings_ini_stamp,
            last_ini_poll: Instant::now(),
            detected_gpu,
            sys_cpu_ram,
            pending_shader_cpu: None,
            launch_after_prebuild: false,
            prebuild_launch_on_finish: true,
            nv_profile_verified,
            rebar_probe,
            graphics_backend_view,
            graphics_backend_synced: graphics_backend_view,
        };
        app.reload_thumbs();
        app.updater.probe_binary(&app.cfg.larp_exe);
        app.updater.look_back();
        if app.cfg.check_updates_on_startup {
            app.updater.trigger_check();
        }
        app
    }

    /// Whether the GPU actually has hardware Resizable BAR available (drives the rBAR DRS keys).
    fn rebar_hw_supported(&self) -> bool {
        match self.rebar_probe.status {
            rebar::RebarStatus::GpuUnsupported | rebar::RebarStatus::BiosDisabled { .. } => false,
            rebar::RebarStatus::Unknown => self.detected_gpu.supports_rebar(),
            _ => true,
        }
    }

    /// Applies the Congac NVIDIA DRS profile and refreshes the ReBAR probe. Returns `true` on success.
    fn apply_nv_profile_now(&mut self, ui: &mut Ui<'_>) -> bool {
        match runner::apply_nv_profile(&self.cfg, self.rebar_hw_supported()) {
            Ok(()) => {
                self.nv_profile_verified = true;
                self.cfg.nv_profile_applied = true;
                self.rebar_probe.refresh_profile_state(true);
                self.dirty = true;
                ui.toast("NVIDIA profile applied");
                true
            }
            Err(e) => {
                ui.toast(e);
                false
            }
        }
    }

    /// Keeps the Graphics tab backend view synced whenever the active renderer changes.
    fn sync_graphics_backend_view(&mut self) {
        if self.graphics_backend_synced != self.cfg.native_renderer {
            self.graphics_backend_synced = self.cfg.native_renderer;
            self.graphics_backend_view = self.cfg.native_renderer;
        }
    }

    fn proceed_to_launch_or_precompile(&mut self, ui: &mut Ui<'_>) {
        if self.cfg.native_renderer
            && !self.cfg.suppress_precompile_prompt
            && !self.prebuild.running
            && matches!(
                runner::native_prebuild_status(&self.cfg),
                runner::NativePrebuildStatus::NotCompiled
            )
        {
            ui.open_dialog("precompile_launch_dialog");
        } else {
            self.launch_now(ui);
        }
    }

    fn launch_now(&mut self, ui: &mut Ui<'_>) {
        // Pull any last-second in-game F10 edits from disk before saving & launching
        self.force_sync_settings_ini(ui, false);
        // (What was just read from the game's file may name a generator of another card.)
        runner::fit_frame_generation(&mut self.cfg, &self.detected_gpu);
        if !self.component_preflight(ui) { return; }
        if let Some(warn) = runner::missing_fg_runtime_warning(&self.cfg, &self.detected_gpu) {
            ui.toast(warn);
        }
        match runner::launch_game(&self.cfg) {
            Ok(run) => {
                ui.toast(format!("Launched {} (PID {})", run.title, run.pid));
                self.running = Some(run);
                self.dirty = false;
                self.settings_ini_stamp = read_file_stamp(&self.cfg.settings_ini_path());
            }
            Err(e) => {
                ui.toast(e);
            }
        }
    }

    fn reload_thumbs(&mut self) {
        self.thumb_cache.clear();
        self.splash_cache.clear();
        for g in &self.cfg.games {
            if let Some(ref p) = g.thumb_path {
                if !self.thumb_cache.contains_key(p) {
                    if let Some(bmp) = load_bitmap_file(Path::new(p)) {
                        self.thumb_cache.insert(p.clone(), make_rounded_icon(&bmp, 96, 22.0));
                    }
                }
            }
            if let Some(ref p) = g.splash_path {
                if !self.splash_cache.contains_key(p) {
                    if let Some(bmp) = load_bitmap_file(Path::new(p)) {
                        self.splash_cache.insert(p.clone(), make_splash_card_bg(&bmp, 640, 360, 26.0));
                    }
                }
            }
        }
    }

    fn save_now(&mut self, ui: &mut Ui<'_>) {
        let result = if self.tab == Tab::Components {
            self.cfg.save_config_json_only().and_then(|()| self.cfg.write_settings_ini())
        } else {
            self.cfg.save()
        };
        if let Err(e) = result {
            ui.toast(format!("Save failed: {e}"));
        } else {
            self.settings_ini_stamp = read_file_stamp(&self.cfg.settings_ini_path());
            self.bindings_ini_stamp = read_file_stamp(&self.cfg.controls_ini_path());
        }
        self.dirty = false;
    }

    /// "Save named profile" dialog (opened from the Graphics tab preset card).
    fn draw_save_profile_dialog(&mut self, ui: &mut Ui<'_>) {
        ui.dialog("save_profile").title("Save Custom Profile").children(|ui| {
            ui.column().w(300).gap(10).children(|ui| {
                ui.text("Saves your current graphics & settings.ini overrides under a custom profile name.")
                    .muted()
                    .text_sm();
                ui.text_input(&mut self.profile_draft).w_fill().placeholder("Profile name...");
                ui.row().w_fill().justify_end().gap(8).children(|ui| {
                    if ui.button("Cancel").small().ghost().clicked() {
                        ui.close_dialog("save_profile");
                    }
                    if ui.button("Save").small().primary().clicked() {
                        let name = self.profile_draft.trim().to_string();
                        if config::native_profile_size(&name).is_some() {
                            ui.toast("This name is used by a native profile".to_owned());
                        } else if !name.is_empty() {
                            let snap = self.cfg.capture_profile();
                            self.cfg.custom_profiles.insert(name.clone(), snap);
                            self.cfg.active_profile = name.clone();
                            self.dirty = true;
                            ui.toast(format!("Saved profile '{name}'"));
                        }
                        ui.close_dialog("save_profile");
                    }
                });
            });
        });
    }

    /// Applies a `PRESET_ORDER` graphics preset, saves settings.ini right away and shows a toast.
    fn apply_graphics_preset_ui(&mut self, ui: &mut Ui<'_>, name: &str) {
        let had_custom = self.cfg.custom_preset.is_some();
        let upscaler = self.components.card().map_or("off", |c| c.own_upscaler());
        if !self.cfg.apply_preset_on(name, upscaler) {
            return;
        }
        self.dirty = true;
        let msg = match name {
            "Custom" if had_custom => "Restored your Custom preset".to_string(),
            "Custom" => "Saved current settings as your Custom preset".to_string(),
            "Low" => "Applied Low (Potato) preset".to_string(),
            other => format!("Applied {other} preset"),
        };
        ui.toast(msg);
    }

    /// Applies a user-named profile saved with "+ Save named".
    fn apply_named_profile_ui(&mut self, ui: &mut Ui<'_>, name: &str) {
        if let Some(p) = self.cfg.custom_profiles.get(name).cloned() {
            self.cfg.apply_profile(name, p);
            self.dirty = true;
            ui.toast(format!("Applied custom profile '{name}'"));
        }
    }

    /// Graphics tab: full-width preset card (title, active preset description, 7-segment bar).
    /// Returns `true` when a preset or named profile was applied this frame.
    fn draw_graphics_preset_card(&mut self, ui: &mut Ui<'_>) -> bool {
        let mut pick: Option<String> = None;
        let mut pick_named: Option<String> = None;
        let active = self.cfg.active_profile.clone();
        let old_start = self.cfg.is_old_start();
        let desc = match preset_description(&active) {
            _ if old_start => "What the launcher itself started with up to 2.4.4, not settings you have chosen. Nothing of it changes by itself.".to_string(),
            "" => format!("Saved profile '{active}'"),
            d => d.to_string(),
        };
        let now = self.cfg.what_is_on();
        // (Nothing is said of a card before it has been asked.)
        let card = self.components.card().cloned();
        let short = card.as_ref().map(|c| c.lacks_for_enhanced()).filter(|all| !all.is_empty());
        let mut new_start = false;
        ui.column().w_fill().p(14).gap(10).bg(BG_CARD).border(1, BORDER).rounded(12).children(|ui| {
            ui.row().w_fill().justify_between().items_center().gap(10).children(|ui| {
                ui.column().fill().gap(2).children(|ui| {
                    ui.text("Graphics Preset").font_bold().text_size(13.5).text_color(TEXT_PRI);
                    ui.text(desc).text_size(11.5).text_color(TEXT_SEC);
                    ui.text(format!("Now: {now}")).text_size(11.5).text_color(TEXT_PRI);
                });
                if util_chip(ui, "+ Save named") {
                    self.profile_draft.clear();
                    ui.open_dialog("save_profile");
                }
            });
            ui.row().w_fill().p(3).gap(2).bg(BG_INPUT).border(1, BORDER_SUB).rounded(8).children(|ui| {
                for &(name, _) in PRESET_ORDER {
                    if seg_item(ui, name, active == name) {
                        pick = Some(name.to_string());
                    }
                }
            });
            ui.row().w_fill().gap(6).items_center().flex_wrap().children(|ui| {
                ui.text("The console as it is").text_size(11.0).text_color(TEXT_MUTED);
                for (name, _, _) in config::CONSOLE_PROFILES {
                    if pill_chip(ui, name, active == name) {
                        pick = Some(name.to_owned());
                    }
                }
                ui.text("Its own size, upscaler, effects and rays · No frame generation").text_size(11.0).text_color(TEXT_MUTED);
            });
            if let Some(card) = card.as_ref().filter(|c| active != c.suits().0) {
                ui.row().w_fill().gap(6).items_center().flex_wrap().children(|ui| {
                    ui.text("Made for this card").text_size(11.0).text_color(TEXT_MUTED);
                    new_start = pill_chip(ui, card.suits().0, false);
                    ui.text("What you have now is kept under Saved").text_size(11.0).text_color(TEXT_MUTED);
                });
            }
            if let Some(short) = &short {
                ui.text(format!("Enhanced RT + RR is not for this card. It needs {}.", short.join(", "))).text_size(11.0).text_color(TEXT_MUTED);
            }
            if self.cfg.native_renderer {
                ui.row().w_fill().gap(6).items_center().flex_wrap().children(|ui| {
                    ui.text("Console look").text_size(11.0).text_color(TEXT_MUTED);
                    if pill_chip(ui, config::PS5_PRO, active == config::PS5_PRO) {
                        pick = Some(config::PS5_PRO.to_owned());
                    }
                    let note = match &card {
                        Some(c) if c.mb < 15 * 1024 => format!("1440p to 4K · RT · Made for 16 GB of video memory, this card has {}: expect a low frame rate", c.mb.div_ceil(1024)),
                        _ => "1440p to 4K · RT · Made for 16 GB of video memory".to_owned(),
                    };
                    ui.text(note).text_size(11.0).text_color(TEXT_MUTED);
                });
            }
            if self.cfg.native_renderer && self.detected_gpu.is_rtx() {
                ui.row().w_fill().gap(6).items_center().flex_wrap().children(|ui| {
                    ui.text("Native DLAA").text_size(11.0).text_color(TEXT_MUTED);
                    for &(name, _) in config::NATIVE_PROFILES.iter().filter(|p| !config::is_steady(p.0)) {
                        if pill_chip(ui, name, active == name) {
                            pick = Some(name.to_owned());
                        }
                    }
                    if self.detected_gpu.name.contains("RTX 3060") && pill_chip(ui, config::STEADY_NATIVE, active == config::STEADY_NATIVE) {
                        pick = Some(config::STEADY_NATIVE.to_owned());
                    }
                    ui.text("Full textures · No frame generation").text_size(11.0).text_color(TEXT_MUTED);
                });
                ui.row().w_fill().gap(6).items_center().flex_wrap().children(|ui| {
                    ui.text("Native DLSS Quality").text_size(11.0).text_color(TEXT_MUTED);
                    if pill_chip(ui, config::STEADY_3060, active == config::STEADY_3060) {
                        pick = Some(config::STEADY_3060.to_owned());
                    }
                    ui.text("Draws 1072×608, not 1:1 · RT + RR · Fixed quality · 25 FPS cap").text_size(11.0).text_color(TEXT_MUTED);
                });
            }
            if !self.cfg.custom_profiles.is_empty() {
                ui.row().w_fill().gap(6).items_center().flex_wrap().children(|ui| {
                    ui.text("Saved").text_size(11.0).text_color(TEXT_MUTED);
                    for cname in self.cfg.custom_profiles.keys() {
                        if pill_chip(ui, cname, active == *cname) {
                            pick_named = Some(cname.clone());
                        }
                    }
                });
            }
        });
        if new_start {
            self.cfg.take_profile_for(card.as_ref(), self.sys_cpu_ram.total_ram_gib as u32);
            runner::fit_frame_generation(&mut self.cfg, &self.detected_gpu);
            self.dirty = true;
            ui.toast(format!("Applied {}", self.cfg.active_profile));
            return true;
        }
        if let Some(n) = pick {
            self.apply_graphics_preset_ui(ui, &n);
            return true;
        }
        if let Some(n) = pick_named {
            self.apply_named_profile_ui(ui, &n);
            return true;
        }
        false
    }

    fn force_sync_settings_ini(&mut self, ui: &mut Ui<'_>, show_toast: bool) {
        self.last_ini_poll = Instant::now();
        let mut any_synced = false;
        let path = self.cfg.settings_ini_path();
        let stamp = read_file_stamp(&path);
        if stamp.is_some() && stamp != self.settings_ini_stamp {
            self.settings_ini_stamp = stamp;
            let before_gfx = self.cfg.graphics_snapshot();
            if self.cfg.load_settings_ini() {
                any_synced = true;
                // In-game F10 graphics tweaks are saved into the Custom preset
                if self.cfg.graphics_snapshot() != before_gfx {
                    self.cfg.mark_custom_graphics_edit();
                }
            }
        }
        let bpath = self.cfg.controls_ini_path();
        let bstamp = read_file_stamp(&bpath);
        if bstamp.is_some() && bstamp != self.bindings_ini_stamp {
            self.bindings_ini_stamp = bstamp;
            if self.cfg.load_bindings_ini() {
                any_synced = true;
            }
        }
        if any_synced {
            let _ = self.cfg.save_config_json_only();
            if show_toast {
                ui.toast("Synced settings & keybinds from in-game menu");
            }
        }
    }

    fn poll_live_settings_ini(&mut self, ui: &mut Ui<'_>) {
        let interval = if self.running.is_some() {
            Duration::from_millis(250)
        } else {
            Duration::from_millis(1200)
        };
        if self.last_ini_poll.elapsed() < interval {
            return;
        }
        self.force_sync_settings_ini(ui, true);
    }

    fn refresh_cache_size(&mut self) {
        if self.cache_size_rx.is_some() {
            return;
        }
        self.cache_size_label = "Scanning...".to_string();
        self.cache_size_rx = Some(runner::dir_size_async(resolve_path(&self.cfg.cache_dir)));
    }

    fn draw_sidebar(&mut self, ui: &mut Ui<'_>) {
        let is_running = self.running.is_some();

        ui.column()
            .w(220)
            .h_fill()
            .p(14)
            .gap(12)
            .bg(BG_SIDEBAR)
            .justify_between()
            .children(|ui| {
                // Top: Brand + 5 Compact Single-Line Nav Buttons with Corner-Clipped Top Shine
                ui.column().w_fill().gap(10).children(|ui| {
                    // App identity and local build
                    ui.row().w_fill().gap(10).items_center().px(4).py(4).children(|ui| {
                        if let Some(ref bmp) = self.icon {
                            ui.image(bmp).size(40, 40);
                        }
                        ui.column().gap(1).children(|ui| {
                            ui.text("Congac").font_bold().text_size(21.0).text_color(TEXT_PRI);
                            ui.text(format!("v{} · {}", updater::LAUNCHER_VERSION, updater::LAUNCHER_REV))
                                .text_size(10.5)
                                .text_color(TEXT_MUTED);
                        });
                    });

                    ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                    // 6 clean single-line nav items (36px tall, 4px gap, exact corner-clipped top shine!)
                    let update_avail = self.updater.update_available;
                    ui.column().w_fill().gap(4).children(|ui| {
                        for (tab, base_label) in [
                            (Tab::Play, "Play"),
                            (Tab::Graphics, "Graphics"),
                            (Tab::Controls, "Controls"),
                            (Tab::Mods, "Mods"),
                            (Tab::Components, if self.cfg.components_english {"Components"} else {"Компоненты"}),
                            (Tab::System, "System"),
                            (Tab::Updates, "Updates"),
                        ] {
                            let active = self.tab == tab;
                            let is_update_alert = tab == Tab::Updates && update_avail;
                            let label = if is_update_alert { "Update Available" } else { base_label };
                            let resp = ui.canvas(Sizing::FILL, 36).paint(move |p| {
                                let (w, h) = p.size();
                                if is_update_alert {
                                    // Vivid orange gradient highlight when an update is available
                                    p.rounded_gradient(
                                        Rect::new(0.0, 0.0, w, h),
                                        9.0,
                                        Color::hex(0xFDBA74),
                                        Color::hex(0xC2410C),
                                        90.0,
                                    );
                                    p.rounded_gradient(
                                        Rect::new(0.8, 1.5, w - 1.6, h - 2.3),
                                        8.2,
                                        Color::hex(0xF97316),
                                        Color::hex(0xEA580C),
                                        90.0,
                                    );
                                } else if active {
                                    // Corner-clipped specular top rim (clips seamlessly inside rounded top corners!)
                                    p.rounded_gradient(
                                        Rect::new(0.0, 0.0, w, h),
                                        9.0,
                                        Color::hex(0x805330),
                                        Color::hex(0x3E2F21),
                                        90.0,
                                    );
                                    // Inner graphite body inset 1.8px at top so specular shine follows corners cleanly
                                    p.rounded_gradient(
                                        Rect::new(0.8, 1.8, w - 1.6, h - 2.6),
                                        8.2,
                                        Color::hex(0x3C2B1B),
                                        Color::hex(0x281E17),
                                        90.0,
                                    );
                                    // Active section marker
                                    p.rounded(Rect::new(1.2, 7.0, 2.8, h - 14.0), 1.4, ACCENT);
                                }

                                // Crisp 16px Lucide-style line icon (1.5px stroke)
                                let ic = if is_update_alert {
                                    Color::hex(0xFFFFFF)
                                } else if active {
                                    TEXT_PRI
                                } else {
                                    TEXT_MUTED
                                };
                                let ix = 14.0;
                                let iy = (h - 16.0) * 0.5;
                                let mut path = VecPath::new();
                                match tab {
                                    Tab::Play => {
                                        path.move_to(ix + 4.5, iy + 3.0);
                                        path.line_to(ix + 13.0, iy + 8.0);
                                        path.line_to(ix + 4.5, iy + 13.0);
                                        path.close();
                                    }
                                    Tab::Graphics => {
                                        path.move_to(ix + 2.0, iy + 4.0);
                                        path.line_to(ix + 14.0, iy + 4.0);
                                        path.move_to(ix + 2.0, iy + 8.0);
                                        path.line_to(ix + 14.0, iy + 8.0);
                                        path.move_to(ix + 2.0, iy + 12.0);
                                        path.line_to(ix + 14.0, iy + 12.0);
                                        path.move_to(ix + 6.0, iy + 2.2);
                                        path.line_to(ix + 6.0, iy + 5.8);
                                        path.move_to(ix + 10.5, iy + 6.2);
                                        path.line_to(ix + 10.5, iy + 9.8);
                                        path.move_to(ix + 5.0, iy + 10.2);
                                        path.line_to(ix + 5.0, iy + 13.8);
                                    }
                                    Tab::Controls => {
                                        path.move_to(ix + 4.5, iy + 5.0);
                                        path.line_to(ix + 11.5, iy + 5.0);
                                        path.cubic_to(ix + 13.5, iy + 5.0, ix + 14.8, iy + 6.8, ix + 14.3, iy + 9.2);
                                        path.line_to(ix + 13.6, iy + 11.8);
                                        path.cubic_to(ix + 13.3, iy + 12.8, ix + 12.2, iy + 13.2, ix + 11.4, iy + 12.4);
                                        path.line_to(ix + 10.0, iy + 10.8);
                                        path.line_to(ix + 6.0, iy + 10.8);
                                        path.line_to(ix + 4.6, iy + 12.4);
                                        path.cubic_to(ix + 3.8, iy + 13.2, ix + 2.7, iy + 12.8, ix + 2.4, iy + 11.8);
                                        path.line_to(ix + 1.7, iy + 9.2);
                                        path.cubic_to(ix + 1.2, iy + 6.8, ix + 2.5, iy + 5.0, ix + 4.5, iy + 5.0);
                                        path.close();
                                        path.move_to(ix + 5.5, iy + 6.8);
                                        path.line_to(ix + 5.5, iy + 9.6);
                                        path.move_to(ix + 4.1, iy + 8.2);
                                        path.line_to(ix + 6.9, iy + 8.2);
                                    }
                                    Tab::Mods => {
                                        path.move_to(ix + 8.0, iy + 2.0);
                                        path.line_to(ix + 13.5, iy + 5.0);
                                        path.line_to(ix + 13.5, iy + 11.0);
                                        path.line_to(ix + 8.0, iy + 14.0);
                                        path.line_to(ix + 2.5, iy + 11.0);
                                        path.line_to(ix + 2.5, iy + 5.0);
                                        path.close();
                                        path.move_to(ix + 8.0, iy + 8.0);
                                        path.line_to(ix + 13.5, iy + 5.0);
                                        path.move_to(ix + 8.0, iy + 8.0);
                                        path.line_to(ix + 2.5, iy + 5.0);
                                        path.move_to(ix + 8.0, iy + 8.0);
                                        path.line_to(ix + 8.0, iy + 14.0);
                                    }
                                    Tab::Components => {
                                        for (dx, dy) in [(1., 1.), (9., 1.), (1., 9.), (9., 9.)] {
                                            path.move_to(ix+dx, iy+dy);
                                            path.line_to(ix+dx+5., iy+dy);
                                            path.line_to(ix+dx+5., iy+dy+5.);
                                            path.line_to(ix+dx, iy+dy+5.);
                                            path.line_to(ix+dx, iy+dy);
                                        }
                                    }
                                    Tab::System => {
                                        path.move_to(ix + 2.5, iy + 4.5);
                                        path.line_to(ix + 13.5, iy + 4.5);
                                        path.move_to(ix + 2.5, iy + 11.5);
                                        path.line_to(ix + 13.5, iy + 11.5);
                                        path.move_to(ix + 4.5, iy + 2.5);
                                        path.line_to(ix + 4.5, iy + 6.5);
                                        path.move_to(ix + 11.5, iy + 9.5);
                                        path.line_to(ix + 11.5, iy + 13.5);
                                        path.move_to(ix + 4.0, iy + 8.0);
                                        path.line_to(ix + 12.0, iy + 8.0);
                                    }
                                    Tab::Updates => {
                                        path.move_to(ix + 8.0, iy + 2.5);
                                        path.line_to(ix + 8.0, iy + 10.5);
                                        path.move_to(ix + 4.8, iy + 7.5);
                                        path.line_to(ix + 8.0, iy + 10.7);
                                        path.line_to(ix + 11.2, iy + 7.5);
                                        path.move_to(ix + 3.0, iy + 13.2);
                                        path.line_to(ix + 13.0, iy + 13.2);
                                    }
                                }
                                p.stroke_path(&path, StrokeStyle::new(1.45).cap(LineCap::Round).join(LineJoin::Round), ic);

                                p.text(
                                    Font::ui(13.0),
                                    (40.0, (h - 15.0) * 0.5),
                                    label,
                                    if is_update_alert {
                                        Color::hex(0xFFFFFF)
                                    } else if active {
                                        TEXT_PRI
                                    } else {
                                        TEXT_SEC
                                    },
                                );
                            });
                            if resp.clicked() {
                                self.tab = tab;
                                if tab == Tab::System && self.cache_size_label == "Ready" {
                                    self.refresh_cache_size();
                                }
                                if tab == Tab::Mods {
                                    self.mods_ui.ensure_loaded();
                                }
                                if tab == Tab::Updates {
                                    self.updater.probe_binary(&self.cfg.larp_exe);
                                }
                            }
                        }
                    });
                });

                // Bottom: Quiet Series S / X segmented switcher + Hairline live status footer
                ui.column().w_fill().gap(10).children(|ui| {
                    ui.row()
                        .w_fill()
                        .p(3)
                        .gap(3)
                        .bg(BG_INPUT)
                        .border(1, BORDER)
                        .rounded(8)
                        .children(|ui| {
                            let pro = self.cfg.active_profile == config::PS5_PRO;
                            for console in [ConsoleTarget::SeriesS, ConsoleTarget::SeriesX] {
                                if seg_item(ui, console.label(), !pro && self.cfg.console == console) {
                                    self.cfg.choose_console(console);
                                    self.dirty = true;
                                }
                            }
                            if seg_item(ui, config::PS5_PRO, pro) && !pro {
                                if self.cfg.native_renderer {
                                    self.apply_graphics_preset_ui(ui, config::PS5_PRO);
                                } else {
                                    ui.toast("PS5 Pro needs Native: turn it on for this title first");
                                }
                            }
                        });

                    ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                    ui.column().w_fill().px(2).gap(4).children(|ui| {
                        ui.row().gap(6).items_center().children(|ui| {
                            let dot = if is_running { ACCENT } else { TEXT_MUTED };
                            ui.row().size(6, 6).bg(dot).rounded(3).children(|_| {});
                            if let Some(ref run) = self.running {
                                ui.text(format!("Running · PID {} · F10 sync", run.pid))
                                    .text_size(11.0)
                                    .text_color(TEXT_PRI);
                            } else {
                                ui.text(if self.cfg.native_renderer { "Ready · Native" } else { "Ready · Classic (legacy)" })
                                    .text_size(11.0)
                                    .text_color(TEXT_SEC);
                            }
                        });
                        if let Some(g) = self.cfg.selected_game() {
                            ui.text(&g.name).font_bold().text_size(12.5).text_color(TEXT_PRI);
                        } else {
                            ui.text("No title selected").text_size(12.0).text_color(TEXT_MUTED);
                        }
                        ui.text(format!(
                            "{} · FG {} · {}",
                            if !self.detected_gpu.is_rtx() && self.cfg.upscaler == "dlss" { "DLSS !".into() } else {self.cfg.upscaler.to_uppercase()},
                            self.cfg.frame_generation,
                            self.cache_size_label
                        ))
                        .text_size(10.5)
                        .text_color(TEXT_MUTED);
                    });
                });
            });
    }

    fn draw_play(&mut self, ui: &mut Ui<'_>) {
        // Handle file dialog callbacks
        if let Some(paths) = ui.file_dialog_result("add_game") {
            if let Some(path) = paths.first() {
                let entry = make_game_entry(path, None);
                let name = entry.name.clone();
                self.cfg.games.push(entry);
                self.cfg.selected_game = self.cfg.games.len() - 1;
                self.reload_thumbs();
                self.dirty = true;
                ui.toast(format!("Added {name}"));
            }
        }
        if let Some(paths) = ui.file_dialog_result("change_game") {
            if let (Some(idx), Some(path)) = (self.change_target_idx.take(), paths.first()) {
                if idx < self.cfg.games.len() {
                    let entry = make_game_entry(path, None);
                    let cur = &mut self.cfg.games[idx];
                    cur.exe_path = entry.exe_path;
                    cur.title_id = entry.title_id;
                    if cur.name.trim().is_empty()
                        || cur.name.eq_ignore_ascii_case("Title")
                        || cur.name.eq_ignore_ascii_case("Game")
                    {
                        cur.name = entry.name;
                    }
                    if entry.thumb_path.is_some() {
                        cur.thumb_path = entry.thumb_path;
                    }
                    if entry.splash_path.is_some() {
                        cur.splash_path = entry.splash_path;
                    }
                    let updated_name = cur.name.clone();
                    self.reload_thumbs();
                    self.dirty = true;
                    ui.toast(format!("Updated executable for {updated_name}"));
                }
            }
        }
        if let Some(paths) = ui.file_dialog_result("change_icon") {
            if let (Some(idx), Some(path)) = (self.icon_target_idx.take(), paths.first()) {
                if idx < self.cfg.games.len() {
                    self.cfg.games[idx].thumb_path = Some(path.to_string_lossy().into_owned());
                    self.reload_thumbs();
                    self.dirty = true;
                    ui.toast("Updated title icon");
                }
            }
        }

        // Rename dialog
        ui.dialog("rename_game").title("Rename Title").children(|ui| {
            ui.column().w(300).gap(10).children(|ui| {
                ui.text_input(&mut self.rename_draft).w_fill().placeholder("Title name...");
                ui.row().w_fill().justify_end().gap(8).children(|ui| {
                    if ui.button("Cancel").small().ghost().clicked() {
                        self.rename_target_idx = None;
                        ui.close_dialog("rename_game");
                    }
                    if ui.button("Save").small().primary().clicked() {
                        if let Some(idx) = self.rename_target_idx.take() {
                            let n = self.rename_draft.trim().to_string();
                            if idx < self.cfg.games.len() && !n.is_empty() {
                                self.cfg.games[idx].name = n;
                                self.dirty = true;
                            }
                        }
                        ui.close_dialog("rename_game");
                    }
                });
            });
        });

        let is_running = self.running.is_some();

        ui.scroll().fill().h_fill().bg(BG_APP).children(|ui| {
        ui.column().w_fill().p(24).gap(16).children(|ui| {
            ui.column().w_fill().gap(16).children(|ui| {
                // Top Header: Library + "+ Add title" + quiet DRS heap status chip
                ui.row().w_fill().justify_between().items_center().gap(10).children(|ui| {
                    ui.column().gap(2).children(|ui| {
                        ui.text("Library").font_bold().text_size(22.0).text_color(TEXT_PRI);
                        ui.text("Select a title to configure profiles and launch")
                            .text_size(12.5)
                            .text_color(TEXT_MUTED);
                    });

                    ui.row().gap(8).items_center().children(|ui| {
                        if pill_chip(ui, "+ Add title", false) {
                            ui.show_file_dialog(
                                "add_game",
                                FileDialog::open_file()
                                    .title("Select Xbox Series Title (.exe)")
                                    .filter("Executable", &["exe"]),
                            );
                        }
                        let heap_lbl = match self.cfg.nv_profile.shader_heap_mb.as_str() {
                            "500" | "512" => "DRS · 500 MB",
                            "1024" => "DRS · 1 GB",
                            _ => "DRS · 2 GB",
                        };
                        let (_, nv_resp) = ui
                            .row()
                            .h(32)
                            .px(12)
                            .gap(7)
                            .bg(BG_CARD)
                            .border(1, BORDER)
                            .rounded(8)
                            .hover(|s| s.bg(BG_PILL))
                            .items_center()
                            .children_with_response(|ui| {
                                ui.row().size(6, 6).bg(ACCENT).rounded(3).children(|_| {});
                                ui.text(heap_lbl)
                                    .text_size(11.5)
                                    .text_color(TEXT_PRI);
                            });
                        if nv_resp.clicked() {
                            self.tab = Tab::System;
                            if self.cache_size_label == "Ready" {
                                self.refresh_cache_size();
                            }
                        }
                    });
                });

                // Multi-Title Shelf (16:9 splash-art cards matching xbs_splash.png with right-click context menu!)
                let mut select_idx: Option<usize> = None;
                let mut add_clicked = false;
                let mut ctx_rename: Option<(usize, String)> = None;
                let mut ctx_change_icon: Option<usize> = None;
                let mut ctx_change_exe: Option<usize> = None;
                let mut ctx_open_dir: Option<String> = None;
                let mut ctx_remove: Option<usize> = None;

                ui.row().w_fill().gap(14).flex_wrap().children(|ui| {
                    for (i, g) in self.cfg.games.iter().enumerate() {
                        let selected = i == self.cfg.selected_game;
                        let thumb = g
                            .thumb_path
                            .as_ref()
                            .and_then(|p| self.thumb_cache.get(p))
                            .or(self.default_thumb.as_ref());
                        let splash = g
                            .splash_path
                            .as_ref()
                            .and_then(|p| self.splash_cache.get(p));
                        let short_path = shorten_path(&g.exe_path, 38);

                        let (_, card_resp) = ui
                            .stack()
                            .w(340)
                            .h(188)
                            .bg(BG_CARD)
                            .border(1, if selected { BORDER_HI } else { BORDER })
                            .rounded(12)
                            .items_center()
                            .justify_center()
                            .hover(|s| s.border(1, Color::hex(0x4E4E56)))
                            .children_with_response(|ui| {
                                // Layer 1: Rounded 16:9 xbs_splash.png flush inside card border
                                if let Some(sp) = splash {
                                    ui.image(sp).size(336, 184);
                                }

                                // Layer 2: Foreground title icon, DisplayName, ACTIVE badge, and footer info
                                ui.column()
                                    .w_fill()
                                    .h_fill()
                                    .p(12)
                                    .justify_between()
                                    .children(|ui| {
                                        // Top row: Rounded icon + DisplayName + ACTIVE badge
                                        ui.row().w_fill().gap(11).items_start().justify_between().children(|ui| {
                                            ui.row().fill().gap(11).items_center().children(|ui| {
                                                if let Some(bmp) = thumb {
                                                    ui.row()
                                                        .size(50, 50)
                                                        .bg(Color { r: 0.05, g: 0.07, b: 0.11, a: 0.65 })
                                                        .border(
                                                            1,
                                                            if selected {
                                                                Color { r: 0.19, g: 0.85, b: 0.56, a: 0.70 }
                                                            } else {
                                                                Color { r: 1.0, g: 1.0, b: 1.0, a: 0.18 }
                                                            },
                                                        )
                                                        .rounded(12)
                                                        .items_center()
                                                        .justify_center()
                                                        .children(|ui| {
                                                            ui.image(bmp).size(48, 48);
                                                        });
                                                }
                                                ui.column().fill().gap(3).children(|ui| {
                                                    ui.text(&g.name)
                                                        .font_bold()
                                                        .text_size(15.0)
                                                        .text_color(Color::hex(0xF8FAFC));
                                                    ui.text("Xbox Series · DX12")
                                                        .text_size(10.5)
                                                        .font_bold()
                                                        .text_color(if selected { ACCENT_SOFT } else { Color::hex(0xCBD5E1) });
                                                });
                                            });
                                            if selected {
                                                ui.row()
                                                    .px(7)
                                                    .py(2)
                                                    .bg(Color { r: 0.06, g: 0.22, b: 0.15, a: 0.90 })
                                                    .border(1, ACCENT)
                                                    .rounded(6)
                                                    .children(|ui| {
                                                        ui.text("ACTIVE").text_size(9.5).font_bold().text_color(ACCENT);
                                                    });
                                            }
                                        });

                                        // Bottom info pill strip over the soft lower gradient
                                        ui.row()
                                            .w_fill()
                                            .px(9)
                                            .py(5)
                                            .bg(Color { r: 0.04, g: 0.06, b: 0.10, a: 0.64 })
                                            .border(1, Color { r: 1.0, g: 1.0, b: 1.0, a: 0.08 })
                                            .rounded(9)
                                            .items_center()
                                            .justify_between()
                                            .children(|ui| {
                                                ui.column().fill().gap(1).children(|ui| {
                                                    let tid = if g.title_id.is_empty() { "Local Title" } else { g.title_id.as_str() };
                                                    ui.text(format!("Ready · {tid}"))
                                                        .text_size(11.0)
                                                        .font_bold()
                                                        .text_color(Color::hex(0xF1F5F9));
                                                    ui.text(short_path)
                                                        .text_size(10.0)
                                                        .text_color(Color::hex(0xCBD5E1));
                                                });
                                                ui.text("Right-click")
                                                    .text_size(9.5)
                                                    .text_color(Color::hex(0x94A3B8));
                                            });
                                    });
                            });

                        if card_resp.clicked() && !selected {
                            select_idx = Some(i);
                        }

                        // Restored right-click context menu on every title card
                        ui.context_menu(&card_resp).children(|ui| {
                            if !selected && ui.menu_item("Select Title").clicked() {
                                select_idx = Some(i);
                            }
                            if ui.menu_item("Rename Title...").clicked() {
                                ctx_rename = Some((i, g.name.clone()));
                            }
                            if ui.menu_item("Change Icon...").clicked() {
                                ctx_change_icon = Some(i);
                            }
                            if ui.menu_item("Change Executable (.exe)...").clicked() {
                                ctx_change_exe = Some(i);
                            }
                            if ui.menu_item("Open Title Folder").clicked() {
                                let dir = Path::new(&g.exe_path)
                                    .parent()
                                    .map(|p| p.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| g.exe_path.clone());
                                ctx_open_dir = Some(dir);
                            }
                            if ui.menu_item("Remove Title").danger().clicked() {
                                ctx_remove = Some(i);
                            }
                        });
                    }

                    // Inline "+ Add Another Title" card (matches 188px height & graphite tokens)
                    let (_, add_resp) = ui
                        .column()
                        .w(200)
                        .h(188)
                        .p(16)
                        .gap(8)
                        .bg(BG_CARD_ALT)
                        .border(1, BORDER)
                        .rounded(12)
                        .hover(|s| s.bg(BG_CARD).border(1, BORDER_HI))
                        .items_center()
                        .justify_center()
                        .children_with_response(|ui| {
                            ui.row()
                                .size(38, 38)
                                .bg(BG_PILL)
                                .border(1, BORDER_HI)
                                .rounded(19)
                                .items_center()
                                .justify_center()
                                .children(|ui| {
                                    ui.text("+").font_bold().text_size(20.0).text_color(TEXT_SEC);
                                });
                            ui.text("Add Another Title").font_bold().text_size(13.0).text_color(TEXT_PRI);
                            ui.text("Pick .exe & save folder").text_size(11.0).text_color(TEXT_MUTED);
                        });
                    if add_resp.clicked() {
                        add_clicked = true;
                    }
                });

                if let Some(i) = select_idx {
                    self.cfg.selected_game = i;
                    self.dirty = true;
                }
                if let Some((idx, name)) = ctx_rename {
                    self.rename_target_idx = Some(idx);
                    self.rename_draft = name;
                    ui.open_dialog("rename_game");
                }
                if let Some(idx) = ctx_change_icon {
                    self.icon_target_idx = Some(idx);
                    ui.show_file_dialog(
                        "change_icon",
                        FileDialog::open_file()
                            .title("Select Title Icon")
                            .filter("Images", &["png", "jpg", "jpeg"]),
                    );
                }
                if let Some(idx) = ctx_change_exe {
                    self.change_target_idx = Some(idx);
                    ui.show_file_dialog(
                        "change_game",
                        FileDialog::open_file()
                            .title("Select Title Executable")
                            .filter("Executable", &["exe"]),
                    );
                }
                if let Some(dir) = ctx_open_dir {
                    runner::open_in_explorer(&dir);
                }
                if let Some(idx) = ctx_remove {
                    if idx < self.cfg.games.len() {
                        let removed = self.cfg.games.remove(idx);
                        if self.cfg.selected_game >= self.cfg.games.len() {
                            self.cfg.selected_game = self.cfg.games.len().saturating_sub(1);
                        }
                        self.dirty = true;
                        ui.toast(format!("Removed {}", removed.name));
                    }
                }
                if add_clicked {
                    ui.show_file_dialog(
                        "add_game",
                        FileDialog::open_file()
                            .title("Select Xbox Series Title (.exe)")
                            .filter("Executable", &["exe"]),
                    );
                }

                // Selected Title Launch & Profile Bar (matches FigCraft ref!)
                let mut apply_builtin: Option<String> = None;
                let mut apply_custom: Option<String> = None;
                let mut remove_selected = false;

                // Resizable BAR banners: real hardware / BIOS / OS / NVIDIA DRS state from `rebar_probe`
                let on_native = self.cfg.native_renderer;
                let gpu_label = if self.rebar_probe.gpu_name.trim().is_empty() {
                    self.detected_gpu.name.clone()
                } else {
                    self.rebar_probe.gpu_name.clone()
                };
                let classic_btn = if on_native { Some("Switch to Classic") } else { None };
                let mut switch_classic = false;
                match self.rebar_probe.status.clone() {
                    rebar::RebarStatus::GpuUnsupported => {
                        if on_native {
                            let (sw, _) = notice_banner(
                                ui,
                                BannerTone::Warn,
                                "Resizable BAR is not supported on your GPU",
                                &format!(
                                    "{gpu_label} lacks hardware Resizable BAR, which the Native PC Renderer requires. Switch to Classic to avoid crashes."
                                ),
                                classic_btn,
                                false,
                            );
                            switch_classic = sw;
                        } else if !self.cfg.classic_deprecation_dismissed {
                            let (_, dismissed) = notice_banner(
                                ui,
                                BannerTone::Quiet,
                                "Staying on Classic (Resizable BAR not supported)",
                                &format!(
                                    "{gpu_label} lacks hardware Resizable BAR, so Classic is kept enabled for stability. Everything works as usual."
                                ),
                                None,
                                true,
                            );
                            if dismissed {
                                self.cfg.classic_deprecation_dismissed = true;
                                self.dirty = true;
                            }
                        }
                    }
                    rebar::RebarStatus::NeedsWin10DevMode { win_build } => {
                        if on_native || !self.cfg.classic_deprecation_dismissed {
                            let (sw, dismissed) = notice_banner(
                                ui,
                                BannerTone::Warn,
                                "Native needs Developer Mode on this Windows build",
                                &format!(
                                    "Windows build {win_build} requires Developer Mode (Windows Settings -> For developers) + Resizable BAR in BIOS for Native. Classic works immediately."
                                ),
                                classic_btn,
                                !on_native,
                            );
                            switch_classic = sw;
                            if dismissed {
                                self.cfg.classic_deprecation_dismissed = true;
                                self.dirty = true;
                            }
                        }
                    }
                    rebar::RebarStatus::BiosDisabled { visible_mb } => {
                        if on_native || !self.cfg.classic_deprecation_dismissed {
                            let (sw, dismissed) = notice_banner(
                                ui,
                                BannerTone::Warn,
                                "Resizable BAR is off in BIOS",
                                &format!(
                                    "{gpu_label} supports Resizable BAR, but it is OFF in your motherboard BIOS (only {visible_mb} MB visible). Enable Resizable BAR and Above 4G Decoding (CSM off) in BIOS."
                                ),
                                classic_btn,
                                !on_native,
                            );
                            switch_classic = sw;
                            if dismissed {
                                self.cfg.classic_deprecation_dismissed = true;
                                self.dirty = true;
                            }
                        }
                    }
                    rebar::RebarStatus::EnabledNeedsNvProfile => {
                        if !self.cfg.suppress_nv_profile_prompt {
                            let (apply, dismissed) = notice_banner(
                                ui,
                                BannerTone::Info,
                                "Apply the Congac NVIDIA profile",
                                "Resizable BAR is active in hardware and BIOS, but the Congac NVIDIA profile is not applied yet.",
                                Some("Apply NVIDIA Profile"),
                                true,
                            );
                            if apply {
                                self.apply_nv_profile_now(ui);
                            }
                            if dismissed {
                                self.cfg.suppress_nv_profile_prompt = true;
                                self.dirty = true;
                            }
                        }
                    }
                    rebar::RebarStatus::Ready | rebar::RebarStatus::Unknown => {
                        if !on_native && !self.cfg.classic_deprecation_dismissed {
                            let (sw, dismissed) = notice_banner(
                                ui,
                                BannerTone::Info,
                                "Classic renderer is deprecated and will be removed in 3.0",
                                "Native runs about 12 to 14 FPS faster with unified overlays and full mod support.",
                                Some("Switch to Native"),
                                true,
                            );
                            if sw {
                                ui.open_dialog("switch_native_dialog");
                            }
                            if dismissed {
                                self.cfg.classic_deprecation_dismissed = true;
                                self.dirty = true;
                            }
                        }
                    }
                }
                if switch_classic {
                    self.cfg.native_renderer = false;
                    self.cfg.renderer_user_chosen = true;
                    self.dirty = true;
                    ui.toast("Switched to Classic renderer");
                }

                // Unified Profile & Launch Bar (clean single row, quiet graphite + off-white primary CTA)
                ui.column()
                    .w_fill()
                    .p(12)
                    .gap(10)
                    .bg(BG_CARD)
                    .border(1, BORDER)
                    .rounded(12)
                    .children(|ui| {
                        ui.row().w_fill().gap(10).items_center().justify_between().children(|ui| {
                            ui.row().fill().gap(8).items_center().children(|ui| {
                                // Compact graphics preset dropdown (the full preset bar lives in Graphics)
                                let mut names: Vec<String> = PRESET_ORDER.iter().map(|(n, _)| n.to_string()).collect();
                                if self.cfg.native_renderer && self.detected_gpu.is_rtx() {
                                    names.extend(config::NATIVE_PROFILES.iter().map(|(n, _)| n.to_string()));
                                }
                                if self.cfg.native_renderer {
                                    names.push(config::PS5_PRO.to_owned());
                                }
                                names.extend(config::CONSOLE_PROFILES.iter().map(|p| p.0.to_owned()));
                                let builtins = names.len();
                                names.extend(self.cfg.custom_profiles.keys().cloned());
                                let items: Vec<(usize, &str)> =
                                    names.iter().enumerate().map(|(i, n)| (i, n.as_str())).collect();
                                let mut idx = names.iter().position(|n| *n == self.cfg.active_profile).unwrap_or(0);
                                ui.text("Preset").text_size(12.0).text_color(TEXT_MUTED);
                                let wide = if names.get(idx).is_some_and(|n| n.len() > 22) { 270 } else { 150 };
                                if ui.select(&mut idx, &items).w(wide).changed() {
                                    if let Some(n) = names.get(idx) {
                                        if idx < builtins {
                                            apply_builtin = Some(n.clone());
                                        } else {
                                            apply_custom = Some(n.clone());
                                        }
                                    }
                                }
                                if pill_chip(ui, "Manage", self.show_title_manage) {
                                    self.show_title_manage = !self.show_title_manage;
                                }
                            });

                            ui.row().gap(8).items_center().children(|ui| {
                                // Renderer switcher (Native default, Classic legacy)
                                ui.row().p(3).gap(2).bg(BG_INPUT).border(1, BORDER_SUB).rounded(8).children(|ui| {
                                    if pill_chip(ui, "Native", self.cfg.native_renderer) && !self.cfg.native_renderer {
                                        ui.open_dialog("switch_native_dialog");
                                    }
                                    if pill_chip(ui, "Classic (legacy)", !self.cfg.native_renderer) && self.cfg.native_renderer {
                                        self.cfg.native_renderer = false;
                                        self.cfg.renderer_user_chosen = true;
                                        self.dirty = true;
                                        ui.toast("Switched to Classic (legacy)");
                                    }
                                });

                                // THE ONE PRIMARY CTA ON THE SCREEN - crisp off-white primary button
                                let (cta_bg, cta_hover, cta_fg, cta_lbl) = if is_running {
                                    (DANGER, Color::hex(0xF0585D), TEXT_PRI, "Stop title")
                                } else {
                                    (PRIMARY_BTN, PRIMARY_BTN_HOVER, PRIMARY_BTN_TEXT, "Launch title")
                                };
                                let (_, cta_resp) = ui
                                    .row()
                                    .w(140)
                                    .h(38)
                                    .bg(cta_bg)
                                    .rounded(8)
                                    .hover(|s| s.bg(cta_hover))
                                    .items_center()
                                    .justify_center()
                                    .children_with_response(|ui| {
                                        ui.text(cta_lbl).font_bold().text_size(13.0).text_color(cta_fg);
                                    });
                                if cta_resp.clicked() {
                                    if is_running {
                                        if let Some(mut run) = self.running.take() {
                                            run.stop();
                                            ui.toast(format!("Stopped {}", run.title));
                                        }
                                    } else if self.detected_gpu.is_nvidia()
                                        && !self.nv_profile_verified
                                        && !self.cfg.nv_profile_applied
                                        && !self.cfg.suppress_nv_profile_prompt
                                    {
                                        ui.open_dialog("nv_profile_launch_dialog");
                                    } else {
                                        self.proceed_to_launch_or_precompile(ui);
                                    }
                                }
                            });
                        });

                        // On-demand title management strip (keeps Play uncluttered while keeping every action 1 click away)
                        if self.show_title_manage {
                            if let Some(g) = self.cfg.selected_game().cloned() {
                                let idx = self.cfg.selected_game;
                                ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});
                                ui.row().gap(6).flex_wrap().items_center().children(|ui| {
                                    if util_chip(ui, "Rename") {
                                        self.rename_target_idx = Some(idx);
                                        self.rename_draft = g.name.clone();
                                        ui.open_dialog("rename_game");
                                    }
                                    if util_chip(ui, "Change icon") {
                                        self.icon_target_idx = Some(idx);
                                        ui.show_file_dialog(
                                            "change_icon",
                                            FileDialog::open_file()
                                                .title("Select Title Icon")
                                                .filter("Images", &["png", "jpg", "jpeg"]),
                                        );
                                    }
                                    if util_chip(ui, "Change .exe") {
                                        self.change_target_idx = Some(idx);
                                        ui.show_file_dialog(
                                            "change_game",
                                            FileDialog::open_file()
                                                .title("Select Title Executable")
                                                .filter("Executable", &["exe"]),
                                        );
                                    }
                                    if util_chip(ui, "Open folder") {
                                        let dir = Path::new(&g.exe_path)
                                            .parent()
                                            .map(|p| p.to_string_lossy().into_owned())
                                            .unwrap_or_else(|| g.exe_path.clone());
                                        runner::open_in_explorer(&dir);
                                    }
                                    let cons_lbl = if self.cfg.show_console { "Console: On" } else { "Console: Off" };
                                    if util_chip(ui, cons_lbl) {
                                        self.cfg.show_console = !self.cfg.show_console;
                                        self.dirty = true;
                                    }
                                    if util_chip(ui, "Remove") {
                                        remove_selected = true;
                                    }
                                });
                            }
                        }
                    });

                if let Some(name) = apply_builtin {
                    self.apply_graphics_preset_ui(ui, &name);
                }
                if let Some(name) = apply_custom {
                    self.apply_named_profile_ui(ui, &name);
                }
                if remove_selected && self.cfg.selected_game < self.cfg.games.len() {
                    let removed = self.cfg.games.remove(self.cfg.selected_game);
                    self.cfg.selected_game = self.cfg.selected_game.min(self.cfg.games.len().saturating_sub(1));
                    self.dirty = true;
                    ui.toast(format!("Removed {}", removed.name));
                }

                // Single Unified Quick Overrides Panel (hairline 2x2 grid, zero neon washes!)
                ui.column().w_fill().p(16).gap(14).bg(BG_CARD).border(1, BORDER).rounded(12).children(|ui| {
                    ui.row().w_fill().justify_between().items_center().children(|ui| {
                        ui.row().gap(10).items_center().children(|ui| {
                            ui.text("Quick overrides").font_bold().text_size(14.0).text_color(TEXT_PRI);
                            ui.text("Live synced with in-game menu").text_size(11.5).text_color(TEXT_MUTED);
                        });
                        ui.row().px(7).py(2).bg(BG_PILL).border(1, BORDER_HI).rounded(5).children(|ui| {
                            ui.text("F10").font_bold().text_size(10.5).text_color(TEXT_PRI);
                        });
                    });
                    ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                    // Row 1: Resolution | Upscaler
                    ui.row().w_fill().gap(16).children(|ui| {
                        ui.column().fill().gap(8).children(|ui| {
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.text("Resolution").font_bold().text_size(12.5).text_color(TEXT_PRI);
                                ui.text(&self.cfg.resolution).text_size(11.5).text_color(TEXT_MUTED);
                            });
                            ui.row().w_fill().p(3).gap(3).bg(BG_INPUT).border(1, BORDER_SUB).rounded(8).children(|ui| {
                                for &(lbl, val) in &[
                                    ("720p", "1280x720"),
                                    ("900p", "1600x900"),
                                    ("1080p", "1920x1080"),
                                    ("1440p", "2560x1440"),
                                    ("4K", "3840x2160"),
                                ] {
                                    if seg_item(ui, lbl, self.cfg.resolution == val) {
                                        self.cfg.resolution = val.into();
                                        self.dirty = true;
                                    }
                                }
                            });
                        });

                        ui.row().w(1).h(62).bg(BORDER_SUB).children(|_| {});

                        ui.column().fill().gap(8).children(|ui| {
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.text("Upscaler").font_bold().text_size(12.5).text_color(TEXT_PRI);
                                ui.text(format!("{:.0}% · Preset {}", self.cfg.upscaler_scale * 100.0, self.cfg.dlss_preset))
                                    .text_size(11.5)
                                    .text_color(TEXT_MUTED);
                            });
                            ui.row().w_fill().p(3).gap(3).bg(BG_INPUT).border(1, BORDER_SUB).rounded(8).children(|ui| {
                                for &(lbl, val) in &[("Off", "off"), ("DLSS", "dlss"), ("FSR Auto", "fsr"), ("XeSS", "xess"), ("ANR", "anr")] {
                                    if seg_item(ui, lbl, self.cfg.upscaler == val) {
                                        self.cfg.upscaler = val.into();
                                        self.dirty = true;
                                    }
                                }
                            });
                        });
                    });

                    ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                    // Row 2: Frame Generation | Performance Overlay
                    ui.row().w_fill().gap(16).children(|ui| {
                        ui.column().fill().gap(8).children(|ui| {
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.text("Frame generation").font_bold().text_size(12.5).text_color(TEXT_PRI);
                                ui.text(format!("{} · Reflex {}", self.cfg.frame_generator.to_uppercase(), self.cfg.reflex))
                                    .text_size(11.5)
                                    .text_color(TEXT_MUTED);
                            });
                            ui.row().w_fill().p(3).gap(3).bg(BG_INPUT).border(1, BORDER_SUB).rounded(8).children(|ui| {
                                for &(val, lbl) in self.detected_gpu.frame_generation_opts(&self.cfg.frame_generator) {
                                    if seg_item(ui, lbl, self.cfg.frame_generation == val) {
                                        self.cfg.frame_generation = val.into();
                                        self.dirty = true;
                                    }
                                }
                            });
                        });

                        ui.row().w(1).h(62).bg(BORDER_SUB).children(|_| {});

                        ui.column().fill().gap(8).children(|ui| {
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.text("Performance overlay").font_bold().text_size(12.5).text_color(TEXT_PRI);
                                if ui.switch(&mut self.cfg.perf_overlay, "").changed() {
                                    self.dirty = true;
                                }
                            });
                            ui.text("FPS, 1% low, VRAM & shader compile ETA").text_size(11.5).text_color(TEXT_MUTED);
                            ui.row().gap(6).items_center().children(|ui| {
                                if self.cfg.native_renderer && self.cfg.perf_overlay {
                                    ui.text("Compact").text_size(11.0).text_color(TEXT_MUTED);
                                    if ui.switch(&mut self.cfg.compact_perf_overlay, "").changed() {
                                        self.dirty = true;
                                    }
                                } else {
                                    ui.text("Toggle in-game with").text_size(11.0).text_color(TEXT_MUTED);
                                }
                                ui.row().px(6).py(1).bg(BG_PILL).border(1, BORDER_HI).rounded(4).children(|ui| {
                                    ui.text("F9").font_bold().text_size(10.0).text_color(TEXT_PRI);
                                });
                            });
                        });
                    });

                    // Row 2.5 (Native): Title Intro Skip | Skip Start Screen
                    if self.cfg.native_renderer {
                        ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});
                        ui.row().w_fill().gap(16).children(|ui| {
                            ui.column().fill().gap(8).children(|ui| {
                                ui.row().w_fill().justify_between().items_center().children(|ui| {
                                    ui.text("Title intro skip").font_bold().text_size(12.5).text_color(TEXT_PRI);
                                    let desc = match self.cfg.skip_intro.as_str() {
                                        "on" => "Skips intro movies",
                                        "all" => "Skips intro & menu movies",
                                        _ => "Plays all intro videos",
                                    };
                                    ui.text(desc).text_size(11.5).text_color(TEXT_MUTED);
                                });
                                ui.row().w_fill().p(3).gap(3).bg(BG_INPUT).border(1, BORDER_SUB).rounded(8).children(|ui| {
                                    for &(lbl, val) in &[("Off", "off"), ("Intro", "on"), ("All", "all")] {
                                        if seg_item(ui, lbl, self.cfg.skip_intro == val) {
                                            self.cfg.skip_intro = val.into();
                                            self.dirty = true;
                                        }
                                    }
                                });
                            });

                            ui.row().w(1).h(62).bg(BORDER_SUB).children(|_| {});

                            ui.column().fill().gap(8).children(|ui| {
                                ui.row().w_fill().justify_between().items_center().children(|ui| {
                                    ui.text("Skip start screen").font_bold().text_size(12.5).text_color(TEXT_PRI);
                                    if ui.switch(&mut self.cfg.skip_start, "").changed() {
                                        self.dirty = true;
                                    }
                                });
                                ui.text("Auto-presses A on the title screen until the world loads")
                                    .text_size(11.5)
                                    .text_color(TEXT_MUTED);
                            });
                        });
                        ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});
                        ui.row().w_fill().justify_between().items_center().gap(12).children(|ui| {
                            ui.column().fill().gap(3).children(|ui| {
                                ui.text("Steady indirect light").font_bold().text_size(12.5).text_color(TEXT_PRI);
                                ui.text("Keeps bounced light over more frames: less grain in shade, a little slower to react to lights")
                                    .text_size(11.0)
                                    .text_color(TEXT_MUTED);
                            });
                            if ui.switch(&mut self.cfg.steady_indirect_light, "").changed() {
                                self.dirty = true;
                            }
                        });
                        ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});
                        ui.row().w_fill().justify_between().items_center().gap(12).children(|ui| {
                            ui.column().fill().gap(3).children(|ui| {
                                ui.text("Extended shadows").font_bold().text_size(12.5).text_color(TEXT_PRI);
                                ui.text("Redistributes sun shadows and extends detail around local lights. Applies on launch.")
                                    .text_size(11.0).text_color(TEXT_MUTED);
                            });
                            if ui.switch(&mut self.cfg.extended_shadows, "").changed() {
                                self.dirty = true;
                            }
                        });
                    }

                    ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                    // Row 3: Native PC Renderer shader pre-build & accurate compile status
                    ui.row().w_fill().justify_between().items_center().gap(12).children(|ui| {
                        ui.column().fill().gap(3).children(|ui| {
                            ui.row().gap(8).items_center().children(|ui| {
                                ui.text("Shader pre-compilation").font_bold().text_size(12.5).text_color(TEXT_PRI);
                                ui.row().px(6).py(1).bg(BG_PILL).border(1, BORDER_HI).rounded(4).children(|ui| {
                                    ui.text(if self.cfg.native_renderer { "Native" } else { "Classic" })
                                        .font_bold()
                                        .text_size(10.0)
                                        .text_color(if self.cfg.native_renderer { ACCENT } else { WARN });
                                });
                            });
                            ui.text("Pre-compile D3D12 pipelines up front for zero first-time stutters (~5 min Quick, ~7 min Full).")
                                .text_size(11.0)
                                .text_color(TEXT_MUTED);
                        });
                        ui.row().gap(10).items_center().children(|ui| {
                            let (badge_txt, badge_col) = match runner::native_prebuild_status(&self.cfg) {
                                runner::NativePrebuildStatus::MissingFiles => ("Native files missing", TEXT_MUTED),
                                runner::NativePrebuildStatus::Full => ("Shaders: Full", ACCENT),
                                runner::NativePrebuildStatus::Quick => ("Shaders: Quick", ACCENT_SOFT),
                                runner::NativePrebuildStatus::ComputeOnly => ("Shaders: Compute (launch once to index)", ACCENT_SOFT),
                                runner::NativePrebuildStatus::NotCompiled => ("Shaders: Not compiled", WARN),
                            };
                            ui.text(badge_txt).text_size(11.0).text_color(badge_col);
                            if !self.prebuild.running {
                                if self.cfg.native_renderer && util_chip(ui, "Quick (~5m)") {
                                    self.launch_after_prebuild = false;
                                    self.prebuild.start(&self.cfg, true, ui);
                                }
                                if util_chip(ui, "Full (~7m)") {
                                    self.launch_after_prebuild = false;
                                    self.prebuild.start(&self.cfg, false, ui);
                                }
                            } else {
                                ui.row().px(8).py(4).bg(BG_PILL).border(1, ACCENT).rounded(6).children(|ui| {
                                    ui.text("Compiling...").font_bold().text_size(11.0).text_color(ACCENT);
                                });
                            }
                        });
                    });

                    // Integrated Shader Pre-build Progress Bar + Collapsible Console Drawer
                    if self.prebuild.visible {
                        ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});
                        let is_running = self.prebuild.running;
                        let p = self.prebuild.progress.clone();
                        let frac = p.fraction();
                        let pulse = self.prebuild.pulse_phase;
                        let dot_col = if is_running {
                            ACCENT_HOVER
                        } else if self.prebuild.ok {
                            ACCENT
                        } else {
                            Color::hex(0xF5B942)
                        };
                        let stage_title = if p.label.is_empty() {
                            "Preparing shaders".to_string()
                        } else {
                            p.label.clone()
                        };
                        let right_stats = if p.total > 0 && (p.stage == "compile" || p.stage == "scan") {
                            let pct = frac.unwrap_or(0.0) * 100.0;
                            if p.stage == "compile" {
                                format!(
                                    "{} / {} ({pct:.1}%) · {:.1}/s · ETA {}",
                                    p.done,
                                    p.total,
                                    p.rate,
                                    fmt_duration_secs(p.eta_s)
                                )
                            } else {
                                format!("{} / {} ({pct:.1}%)", p.done, p.total)
                            }
                        } else if is_running {
                            format!("{} · elapsed {}", self.prebuild.mode_label, fmt_duration_secs(p.elapsed_s as i64))
                        } else {
                            self.prebuild.mode_label.clone()
                        };

                        ui.column().w_fill().p(12).gap(8).bg(Color::hex(0x13161B)).border(1, BORDER).rounded(10).children(|ui| {
                            // Top status + actions row
                            ui.row().w_fill().justify_between().items_center().gap(10).children(|ui| {
                                ui.row().gap(8).items_center().children(|ui| {
                                    ui.row().size(8, 8).bg(dot_col).rounded(4).children(|_| {});
                                    ui.text(&stage_title).font_bold().text_size(12.0).text_color(TEXT_PRI);
                                    if !self.prebuild.mode_label.is_empty() {
                                        ui.row().px(6).py(1).bg(BG_PILL).border(1, BORDER_SUB).rounded(4).children(|ui| {
                                            ui.text(&self.prebuild.mode_label).text_size(10.0).text_color(TEXT_MUTED);
                                        });
                                    }
                                });
                                ui.row().gap(8).items_center().children(|ui| {
                                    ui.text(&right_stats).text_size(11.0).text_color(TEXT_SEC);
                                    let cons_lbl = if self.prebuild.show_console {
                                        format!("Hide Console ({})", self.prebuild.logs.len())
                                    } else {
                                        format!("Console ({})", self.prebuild.logs.len())
                                    };
                                    if util_chip(ui, &cons_lbl) {
                                        self.prebuild.show_console = !self.prebuild.show_console;
                                    }
                                    if is_running {
                                        if util_chip(ui, "Cancel") {
                                            self.prebuild.cancel();
                                            ui.toast("Cancelling shader pre-build...");
                                        }
                                    } else if util_chip(ui, "Dismiss") {
                                        self.prebuild.visible = false;
                                    }
                                });
                            });

                            // GPU-painted smooth progress bar (solid calibrated accent, zero gradient slop)
                            ui.canvas(Sizing::FILL, 6).paint(move |painter| {
                                let (w, h) = painter.size();
                                painter.rounded(Rect::new(0.0, 0.0, w, h), 3.0, BG_PILL);
                                if let Some(f) = frac {
                                    let fw = (w * f.clamp(0.0, 1.0)).max(if f > 0.0 { 6.0 } else { 0.0 });
                                    if fw > 0.0 {
                                        painter.rounded(Rect::new(0.0, 0.0, fw, h), 3.0, ACCENT);
                                    }
                                } else if is_running {
                                    let seg_w = (w * 0.28).max(48.0);
                                    let x = (w + seg_w) * pulse - seg_w;
                                    let x0 = x.max(0.0);
                                    let x1 = (x + seg_w).min(w);
                                    if x1 > x0 {
                                        painter.rounded(Rect::new(x0, 0.0, x1 - x0, h), 3.0, ACCENT);
                                    }
                                }
                            });

                            // Sub-stats strip
                            if p.cached > 0 || p.failed > 0 || p.skipped > 0 || p.elapsed_s > 0.0 {
                                let mut parts = Vec::new();
                                if p.cached > 0 {
                                    parts.push(format!("Already cached: {}", p.cached));
                                }
                                if p.skipped > 0 {
                                    parts.push(format!("Filtered/dedup: {}", p.skipped));
                                }
                                if p.failed > 0 {
                                    parts.push(format!("Skipped invalid: {}", p.failed));
                                }
                                if p.elapsed_s > 0.0 {
                                    parts.push(format!("Elapsed: {}", fmt_duration_secs(p.elapsed_s as i64)));
                                }
                                if !parts.is_empty() {
                                    ui.text(parts.join("  ·  ")).text_size(10.5).text_color(TEXT_MUTED);
                                }
                            }

                            // Collapsible Console Output drawer
                            if self.prebuild.show_console {
                                ui.column()
                                    .w_fill()
                                    .h(185)
                                    .p(8)
                                    .gap(4)
                                    .bg(Color::hex(0x0B0D10))
                                    .border(1, BORDER_SUB)
                                    .rounded(8)
                                    .children(|ui| {
                                        ui.row().w_fill().justify_between().items_center().children(|ui| {
                                            ui.text("Compiler Console Output")
                                                .font_bold()
                                                .text_size(10.5)
                                                .text_color(TEXT_MUTED);
                                            if util_chip(ui, "Clear") {
                                                self.prebuild.logs.clear();
                                            }
                                        });
                                        ui.scroll().fill().children(|ui| {
                                            ui.column().w_fill().gap(2).children(|ui| {
                                                if self.prebuild.logs.is_empty() {
                                                    ui.text("Waiting for compiler output...")
                                                        .text_size(11.0)
                                                        .text_color(TEXT_MUTED);
                                                } else {
                                                    // Show newest lines at the top or chronological? Chronological (latest 150 lines)
                                                    let start = self.prebuild.logs.len().saturating_sub(150);
                                                    for line in self.prebuild.logs.iter().skip(start) {
                                                        let col = if line.contains("ERROR") || line.contains("failed") || line.contains("error") {
                                                            Color::hex(0xF87171)
                                                        } else if line.contains("WARN") || line.contains("warn") {
                                                            Color::hex(0xF5B942)
                                                        } else if line.starts_with('[') || line.starts_with("wrote ") {
                                                            ACCENT_HOVER
                                                        } else {
                                                            TEXT_SEC
                                                        };
                                                        ui.text(line).text_size(10.5).text_color(col);
                                                    }
                                                }
                                            });
                                        });
                                    });
                            }
                        });
                    }
                });
            });
        });
        });
    }

    fn draw_graphics(&mut self, ui: &mut Ui<'_>) {
        ui.column().fill().h_fill().p(22).gap(12).bg(BG_APP).children(|ui| {
            // Header + Search
            ui.row().w_fill().justify_between().items_center().gap(10).children(|ui| {
                ui.column().gap(2).children(|ui| {
                    ui.text("Graphics").font_bold().text_size(22.0).text_color(TEXT_PRI);
                    ui.text("In-game controls · F10")
                        .text_size(12.0)
                        .text_color(TEXT_SEC);
                });
                ui.row().gap(8).items_center().children(|ui| {
                    // Backend view toggle: previews / configures that renderer's exact options
                    ui.row().w(190).p(3).gap(2).bg(BG_INPUT).border(1, BORDER_SUB).rounded(8).children(|ui| {
                        let native_lbl = if self.cfg.native_renderer { "Native ●" } else { "Native" };
                        let classic_lbl = if self.cfg.native_renderer { "Classic" } else { "Classic ●" };
                        if seg_item(ui, native_lbl, self.graphics_backend_view) {
                            self.graphics_backend_view = true;
                        }
                        if seg_item(ui, classic_lbl, !self.graphics_backend_view) {
                            self.graphics_backend_view = false;
                        }
                    });
                    ui.text_input(&mut self.search_settings)
                        .w(210)
                        .placeholder("Search settings...");
                    if pill_chip(ui, "Reset", false) {
                        // Keep games, controls, named presets and update preferences.
                        self.apply_graphics_preset_ui(ui, "Default");
                    }
                });
            });

            // Previewing the non-active backend: quiet pill with 1-click "Set active"
            if self.graphics_backend_view != self.cfg.native_renderer {
                let (viewing, active) = if self.graphics_backend_view {
                    ("Native", "Classic")
                } else {
                    ("Classic", "Native")
                };
                let mut set_active = false;
                ui.row()
                    .w_fill()
                    .px(12)
                    .py(6)
                    .gap(10)
                    .bg(BG_CARD)
                    .border(1, BORDER_ACCENT)
                    .rounded(8)
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        ui.row().gap(8).items_center().children(|ui| {
                            ui.text("●").text_size(8.0).text_color(ACCENT);
                            ui.text(format!(
                                "Viewing {viewing} options. {active} is the active renderer; these settings apply when {viewing} launches."
                            ))
                            .text_size(11.5)
                            .text_color(TEXT_SEC);
                        });
                        if util_chip(ui, &format!("Set {viewing} active")) {
                            set_active = true;
                        }
                    });
                if set_active {
                    if self.graphics_backend_view {
                        ui.open_dialog("switch_native_dialog");
                    } else {
                        self.cfg.native_renderer = false;
                        self.cfg.renderer_user_chosen = true;
                        self.dirty = true;
                        ui.toast("Classic is now the active renderer");
                    }
                }
            }

            if let Some(paths) = ui.file_dialog_result("import_latewarp") {
                if let Some(src) = paths.first() {
                    let dst = config::exe_dir().join("nvngx_latewarp.dll");
                    match std::fs::copy(src, &dst) {
                        Ok(_) => {
                            ui.toast("Imported nvngx_latewarp.dll - Reflex 2 Frame Warp ready");
                        }
                        Err(e) => {
                            ui.toast(format!("Failed to copy DLL: {e}"));
                        }
                    }
                }
            }

            // Sub-tab switcher: Display & Quality | Color & HDR
            ui.row().w_fill().justify_between().items_center().gap(10).children(|ui| {
                ui.row().gap(6).items_center().children(|ui| {
                    if pill_chip(ui, "Display & Quality", self.graphics_subtab == 0) {
                        self.graphics_subtab = 0;
                    }
                    let color_lbl = if self.cfg.color.enabled {
                        "Color & HDR (Active)"
                    } else {
                        "Color & HDR"
                    };
                    if pill_chip(ui, color_lbl, self.graphics_subtab == 1) {
                        self.graphics_subtab = 1;
                    }
                });
                if self.graphics_subtab == 1 {
                    ui.text("Changes apply live in-game (<0.05 ms GPU, 0 ms when off/default)")
                        .text_size(11.0)
                        .text_color(TEXT_MUTED);
                }
            });

            if self.graphics_subtab == 1 {
                self.draw_color_hdr_panel(ui);
                return;
            }

            ui.scroll().fill().children(|ui| {
                ui.column().w_fill().gap(12).pr(6).children(|ui| {
                    // Snapshot before the controls: any manual graphics edit this frame
                    // switches the preset to Custom and auto-saves it
                    let before_gfx = self.cfg.graphics_snapshot();
                    let preset_clicked = self.draw_graphics_preset_card(ui);

                    if self.graphics_backend_view {
                        self.draw_graphics_native(ui);
                    } else {
                        self.draw_graphics_classic(ui);
                    }

                    // Collapsible Full settings.ini Browser
                    let q = self.search_settings.trim().to_ascii_lowercase();
                    let expanded = self.show_all_ini || !q.is_empty();
                    ui.row().w_fill().justify_between().items_center().children(|ui| {
                        ui.text("All settings.ini overrides").font_bold().text_size(12.5).text_color(TEXT_SEC);
                        let lbl = if expanded { "Hide Full List" } else { "Show All Settings" };
                        if pill_chip(ui, lbl, expanded) {
                            self.show_all_ini = !self.show_all_ini;
                        }
                    });

                    if expanded {
                        for &cat in IniCategory::GRAPHICS_ORDER {
                            let items: Vec<&IniSettingDef> = INI_SETTINGS
                                .iter()
                                .filter(|d| {
                                    d.category == cat
                                        && (q.is_empty()
                                            || d.label.to_ascii_lowercase().contains(&q)
                                            || d.key.to_ascii_lowercase().contains(&q))
                                })
                                .collect();
                            if items.is_empty() {
                                continue;
                            }
                            ui.column().w_fill().p(14).gap(7).bg(BG_CARD).border(1, BORDER).rounded(13).children(|ui| {
                                ui.text(cat.title()).font_bold().text_size(11.0).text_color(ACCENT);
                                for def in items {
                                    draw_ini_row(ui, &mut self.cfg, def, &mut self.dirty);
                                }
                            });
                        }
                    }

                    if !preset_clicked && self.cfg.graphics_snapshot() != before_gfx {
                        self.cfg.mark_custom_graphics_edit();
                        self.dirty = true;
                    }
                });
            });
        });
    }

    /// Graphics tab: every Native PC Renderer option in the 2-column graphite layout.
    fn draw_graphics_native(&mut self, ui: &mut Ui<'_>) {
        ui.row().w_fill().gap(14).children(|ui| {
            ui.column().fill().gap(10).children(|ui| {
                self.gfx_display_card(ui, true);
                self.gfx_upscaling_card(ui, true);
                self.gfx_frame_warp_card(ui);
            });
            ui.column().fill().gap(10).children(|ui| {
                self.gfx_rt_cards(ui, true);
                self.gfx_native_perf_card(ui);
                self.gfx_world_card(ui, false);
            });
        });
    }

    /// Graphics tab: the Classic (legacy) renderer options.
    fn draw_graphics_classic(&mut self, ui: &mut Ui<'_>) {
        ui.row().w_fill().gap(14).children(|ui| {
            ui.column().fill().gap(10).children(|ui| {
                self.gfx_display_card(ui, false);
                self.gfx_upscaling_card(ui, false);
                self.gfx_frame_warp_card(ui);
            });
            ui.column().fill().gap(10).children(|ui| {
                self.gfx_rt_cards(ui, false);
                self.gfx_world_card(ui, true);
            });
        });
    }

    fn gfx_display_card(&mut self, ui: &mut Ui<'_>, native: bool) {
        section_label(ui, "Display & ultrawide");
        ui.column().w_fill().p(14).gap(9).bg(BG_CARD).border(1, BORDER).rounded(13).children(|ui| {
            setting_select(
                ui,
                "Display Mode",
                &mut self.cfg.display_mode,
                &[
                    ("default", "Default"),
                    ("windowed", "Windowed"),
                    ("borderless", "Borderless"),
                    ("fullscreen", "Fullscreen"),
                ],
                &mut self.dirty,
            );
            setting_select(ui, "Resolution (Launch)", &mut self.cfg.resolution, RESOLUTION_OPTS, &mut self.dirty);
            setting_select(
                ui,
                "Aspect Ratio",
                &mut self.cfg.aspect_ratio,
                &[("16:9", "16:9"), ("16:10", "16:10"), ("21:9", "21:9 (Ultrawide)"), ("32:9", "32:9 (Super Ultrawide)"), ("4:3", "4:3")],
                &mut self.dirty,
            );
            tip_switch(ui, "Ultrawide Patches", "ultrawide", &mut self.cfg.ultrawide, &mut self.dirty);
            if native {
                setting_select(
                    ui,
                    "Supersampling",
                    &mut self.cfg.supersampling,
                    &[("off", "Off"), ("1.25", "1.25x"), ("1.5", "1.5x"), ("2", "2x")],
                    &mut self.dirty,
                );
                tip_switch(ui, "Stretch to Window", "stretch", &mut self.cfg.stretch, &mut self.dirty);
            }
            setting_select(ui, "Frame Rate Cap", &mut self.cfg.frame_rate, FRAME_RATE_OPTS, &mut self.dirty);
            if native {
                setting_select(
                    ui,
                    "Frame Pacing",
                    &mut self.cfg.pace,
                    &[("off", "Off"), ("auto", "Auto"), ("1", "Every frame (1)"), ("2", "Every 2nd (2)"), ("4", "Every 4th (4)")],
                    &mut self.dirty,
                );
            }
            setting_select(
                ui,
                "NVIDIA Reflex",
                &mut self.cfg.reflex,
                &[("off", "Off (Max Throughput)"), ("on", "On"), ("boost", "On + Boost")],
                &mut self.dirty,
            );
            if native {
                ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});
                setting_select(
                    ui,
                    "HUD Placement",
                    &mut self.cfg.hud_placement,
                    &[("centered", "Centered"), ("screen edges", "Screen Edges")],
                    &mut self.dirty,
                );
                setting_select(
                    ui,
                    "HUD Scale",
                    &mut self.cfg.hud_scale,
                    &[("50%", "50%"), ("75%", "75%"), ("100%", "100%"), ("125%", "125%"), ("150%", "150%")],
                    &mut self.dirty,
                );
                tip_switch(ui, "Pause Menu Bars", "pause_bars", &mut self.cfg.pause_bars, &mut self.dirty);
                tip_switch(ui, "Cutscene Bars", "cutscene_bars", &mut self.cfg.cutscene_bars, &mut self.dirty);
                setting_select(
                    ui,
                    "Skip Intro",
                    &mut self.cfg.skip_intro,
                    &[("off", "Off"), ("on", "Logo movies"), ("all", "All splash screens")],
                    &mut self.dirty,
                );
                tip_switch(ui, "Skip Start Screen", "skip_start", &mut self.cfg.skip_start, &mut self.dirty);
            } else {
                let (_, sim_resp) = ui.row().w_fill().pt(4).gap(10).items_center().justify_between().children_with_response(|ui| {
                    ui.column().fill().gap(1).children(|ui| {
                        ui.text("Simulation Fix").font_bold().text_size(12.5).text_color(TEXT_PRI);
                        ui.text("Stops slow motion below 15 FPS (raises 66.67 ms dt cap to 150 ms)")
                            .text_size(10.5)
                            .text_color(TEXT_MUTED);
                    });
                    if ui.switch(&mut self.cfg.simulation_fix, "").changed() {
                        self.dirty = true;
                        ui.toast(if self.cfg.simulation_fix {
                            "Simulation Fix ON (150 ms cap, surgical)"
                        } else {
                            "Simulation Fix OFF (stock 66.67 ms cap)"
                        });
                    }
                });
                ui.tooltip(&sim_resp, catalog::perf_tooltip("simulation_fix"));
            }
        });
    }

    fn gfx_upscaling_card(&mut self, ui: &mut Ui<'_>, native: bool) {
        section_label(ui, if native { "Upscaling & frame gen" } else { "Upscaling, XeFG SM86 & DLSS INT8" });
        ui.column().w_fill().p(14).gap(9).bg(BG_CARD).border(1, BORDER).rounded(13).children(|ui| {
            setting_select(
                ui,
                "Upscaler",
                &mut self.cfg.upscaler,
                if self.detected_gpu.is_rtx() {
                    &[("off", "Off (Native)"), ("dlss", "NVIDIA DLSS"), ("fsr", "FSR 4.1.2 Auto"), ("xess", "Intel XeSS"), ("anr", "ANR (experimental)")]
                } else { &[("off", "Off (Native)"), ("fsr", "FSR 4.1.2 Auto"), ("xess", "Intel XeSS"), ("anr", "ANR (experimental)")] },
                &mut self.dirty,
            );
            if self.cfg.upscaler == "fsr" {
                ui.text("FSR 4.1.2 on supported Radeon GPUs. AMD selects FSR 3.1.6 on other GPUs.").text_color(TEXT_SEC).text_size(12.);
            }
            if self.cfg.upscaler == "anr" {
                ui.text("Apex Neural Rendering, native renderer only. Import its SDK zip in Components first.").text_color(TEXT_SEC).text_size(12.);
            }
            setting_slider_f32(ui, "Render Scale", &mut self.cfg.upscaler_scale, 0.33..=1.0, 0.01, &mut self.dirty);
            setting_slider_f32(ui, "Sharpness", &mut self.cfg.sharpening, 0.0..=1.0, 0.05, &mut self.dirty);
            setting_select(
                ui,
                "Sharpener Mode",
                &mut self.cfg.upscaler_sharpener,
                &[("default", "Default"), ("off", "Off"), ("cas", "CAS"), ("nis", "NIS")],
                &mut self.dirty,
            );
            setting_select(
                ui,
                "Frame Gen",
                &mut self.cfg.frame_generation,
                self.detected_gpu.frame_generation_opts(&self.cfg.frame_generator),
                &mut self.dirty,
            );
            if !self.detected_gpu.is_rtx() {
                setting_select(ui, "Frame Generator", &mut self.cfg.frame_generator, &[("fsr","FSR FG 4.0.2 Auto"),("xess","Intel XeSS")], &mut self.dirty);
                self.dirty |= runner::fit_frame_generation(&mut self.cfg, &self.detected_gpu);
                ui.text("FSR FG makes 2x at most; XeSS makes 3x and 4x on Intel Arc only.").text_size(11.).text_color(TEXT_MUTED);
                ui.text("DLSS, RR, Reflex, INT8 and MFG require NVIDIA RTX.").text_size(11.).text_color(TEXT_MUTED);
                return;
            }
            let fg_before = self.cfg.frame_generator.clone();
            setting_select(ui, "Frame Generator", &mut self.cfg.frame_generator, FRAME_GENERATOR_OPTS, &mut self.dirty);
            self.dirty |= runner::fit_frame_generation(&mut self.cfg, &self.detected_gpu);
            if self.cfg.frame_generator == "xefg_sm86" && fg_before != "xefg_sm86" {
                ui.toast("XeFG SM86: Streamline DLSS-G is routed to XeSS-FG (needs bin\\sm86 and sdk\\xess)");
            }
            setting_select(
                ui,
                "DLSS Preset",
                &mut self.cfg.dlss_preset,
                &[
                    ("K", "Preset K (Transformer)"),
                    ("J", "Preset J"),
                    ("M", "Preset M"),
                    ("L", "Preset L"),
                    ("E", "Preset E (Fast CNN)"),
                ],
                &mut self.dirty,
            );
            setting_select(
                ui,
                "DLSS INT8 Mode",
                &mut self.cfg.dlss_int8_mode,
                &[
                    ("auto", "Auto (opt in under Components)"),
                    ("off", "Off (FP16)"),
                    ("auto-int8", "Auto INT8"),
                    ("auto-perf", "Auto Perf"),
                    ("m-int8", "Preset M INT8"),
                    ("m-perf", "Preset M Perf"),
                ],
                &mut self.dirty,
            );
            let (_, mfg_resp) = ui.row().w_fill().justify_between().items_center().gap(8).children_with_response(|ui| {
                ui.text("MFG Unlocker (RTX 20/30/40 FG)").text_size(12.5).text_color(TEXT_PRI);
                if ui.switch(&mut self.cfg.mfg_unlocker, "").changed() {
                    self.dirty = true;
                }
            });
            ui.tooltip(&mfg_resp, catalog::perf_tooltip("mfg_unlocker"));
        });
    }

    fn gfx_frame_warp_card(&mut self, ui: &mut Ui<'_>) {
        section_label(ui, "Reflex 2 Frame Warp");
        let fw_dll = self.cfg.latewarp_dll_path();
        let fw_has_dll = fw_dll.is_some();
        let fw_on = self.cfg.frame_warp;
        ui.column()
            .w_fill()
            .p(14)
            .gap(9)
            .bg(BG_CARD)
            .border(1, BORDER)
            .rounded(12)
            .children(|ui| {
                ui.row().w_fill().gap(10).items_center().justify_between().children(|ui| {
                    ui.column().fill().gap(2).children(|ui| {
                        ui.text("Reflex 2 Frame Warp")
                            .font_bold()
                            .text_size(12.5)
                            .text_color(TEXT_PRI);
                        if fw_has_dll {
                            ui.text("nvngx_latewarp.dll detected - warps HUDless view before display")
                                .text_size(10.5)
                                .text_color(ACCENT);
                        } else {
                            ui.text("Missing nvngx_latewarp.dll (from THE FINALS) - import below")
                                .text_size(10.5)
                                .text_color(Color::hex(0xF59E0B));
                        }
                    });
                    ui.row().gap(8).items_center().children(|ui| {
                        if pill_chip(ui, if fw_has_dll { "Replace DLL" } else { "Import DLL" }, !fw_has_dll) {
                            ui.show_file_dialog(
                                "import_latewarp",
                                FileDialog::open_file()
                                    .title("Select nvngx_latewarp.dll (from THE FINALS)")
                                    .filter("NVIDIA Latewarp DLL", &["dll"]),
                            );
                        }
                        if ui.switch(&mut self.cfg.frame_warp, "").changed() {
                            self.dirty = true;
                            ui.toast(if self.cfg.frame_warp {
                                if fw_has_dll {
                                    "Reflex 2 Frame Warp ON (synced with F10)"
                                } else {
                                    "Reflex 2 Frame Warp ON - import nvngx_latewarp.dll to activate"
                                }
                            } else {
                                "Reflex 2 Frame Warp OFF"
                            });
                        }
                    });
                });

                ui.row().w_fill().pt(2).gap(10).items_center().justify_between().children(|ui| {
                    ui.column().fill().gap(1).children(|ui| {
                        ui.text("Use with Frame Gen (Experimental)")
                            .font_bold()
                            .text_size(12.0)
                            .text_color(if fw_on { TEXT_PRI } else { TEXT_MUTED });
                        ui.text("Warps HUDless real frames before DLSS FG for lower latency")
                            .text_size(10.0)
                            .text_color(TEXT_MUTED);
                    });
                    if ui.switch(&mut self.cfg.frame_warp_with_fg, "").changed() {
                        self.dirty = true;
                    }
                });

                setting_slider_f32(
                    ui,
                    "Velocity Look-Ahead",
                    &mut self.cfg.frame_warp_lookahead,
                    0.0..=1.0,
                    0.05,
                    &mut self.dirty,
                );
                setting_slider_f32(
                    ui,
                    "Max Warp Angle (deg)",
                    &mut self.cfg.frame_warp_max_deg,
                    0.5..=8.0,
                    0.1,
                    &mut self.dirty,
                );
                setting_slider_f32(
                    ui,
                    "Input Delay (ms)",
                    &mut self.cfg.frame_warp_input_delay_ms,
                    0.0..=25.0,
                    0.5,
                    &mut self.dirty,
                );
            });
    }

    fn gfx_rt_cards(&mut self, ui: &mut Ui<'_>, native: bool) {
        section_label(ui, "Ray tracing");
        let rt_on = self.cfg.ray_tracing;
        // Master Ray Tracing Toggle Card (consistent graphite tokens in both ON & OFF states)
        let (_, rt_hdr_resp) = ui.row()
            .w_fill()
            .p(14)
            .gap(12)
            .bg(BG_CARD)
            .border(1, BORDER)
            .rounded(12)
            .items_center()
            .justify_between()
            .children_with_response(|ui| {
                ui.column().fill().gap(3).children(|ui| {
                    ui.row().gap(8).items_center().children(|ui| {
                        ui.text("Ray Tracing").font_bold().text_size(14.0).text_color(TEXT_PRI);
                        if !rt_on {
                            ui.row()
                                .px(6)
                                .py(2)
                                .bg(BG_PILL)
                                .border(1, BORDER_HI)
                                .rounded(4)
                                .children(|ui| {
                                    ui.text("Off")
                                        .text_size(10.0)
                                        .text_color(TEXT_SEC);
                                });
                        }
                    });
                    ui.text(if rt_on {
                        "Master switch: uses your RT settings below (applies on restart)"
                    } else {
                        "Master switch: disables hardware RT and BVH builds in-game (applies on restart)"
                    })
                    .text_size(11.0)
                    .text_color(TEXT_SEC);
                });
                if ui.switch(&mut self.cfg.ray_tracing, "").changed() {
                    self.dirty = true;
                    let msg = if self.cfg.ray_tracing {
                        "Ray Tracing ON: restored saved RT settings (restart title to apply)"
                    } else {
                        "Ray Tracing OFF: hardware RT disabled on next launch"
                    };
                    ui.toast(msg);
                }
            });
        ui.tooltip(&rt_hdr_resp, catalog::perf_tooltip("ray_tracing"));
        let rt_on = self.cfg.ray_tracing;
        ui.column()
            .w_fill()
            .p(14)
            .gap(8)
            .bg(BG_CARD)
            .border(1, BORDER)
            .rounded(12)
            .children(|ui| {
                if native {
                    let (_, beer_resp) = ui.row().w_fill().gap(10).items_center().justify_between().children_with_response(|ui| {
                        ui.column().fill().gap(1).children(|ui| {
                            ui.text("Max Ray Tracing (Beer RR)").font_bold().text_size(12.5).text_color(TEXT_PRI);
                            ui.text("Full RT pipeline denoised by DLSS Ray Reconstruction")
                                .text_size(10.5)
                                .text_color(TEXT_MUTED);
                        });
                        if ui.switch(&mut self.cfg.beer_rr, "").changed() {
                            self.dirty = true;
                            if self.cfg.beer_rr {
                                self.cfg.ray_tracing = true;
                                self.cfg.upscaler = "dlss".into();
                                if matches!(self.cfg.ray_reconstruction.as_str(), "off" | "default") {
                                    self.cfg.ray_reconstruction = "force on".into();
                                }
                                ui.toast("Max Ray Tracing ON (RT, DLSS and Ray Reconstruction enabled). Re-run Pre-build if render.pack is from an older version.");
                            } else {
                                ui.toast("Max Ray Tracing OFF");
                            }
                        }
                    });
                    ui.tooltip(&beer_resp, catalog::perf_tooltip("beer_rr"));
                    ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});
                }
                ui.row().w_fill().justify_between().items_center().children(|ui| {
                    ui.text("RT pipeline settings")
                        .font_bold()
                        .text_size(12.0)
                        .text_color(if rt_on { TEXT_SEC } else { TEXT_MUTED });
                    if !rt_on {
                        ui.text("Disabled while Ray Tracing is off").text_size(11.0).text_color(TEXT_MUTED);
                    }
                });
                if rt_on {
                    setting_select(
                        ui,
                        "Ray Reconstruction",
                        &mut self.cfg.ray_reconstruction,
                        &[("default", "Default (off)"), ("off", "Off"), ("on", "On"), ("force on", "Force On")],
                        &mut self.dirty,
                    );
                    if native {
                        setting_select(
                            ui,
                            "RR Preset",
                            &mut self.cfg.rr_preset,
                            &[("auto", "Auto"), ("d", "Preset D"), ("e", "Preset E"), ("f", "Preset F")],
                            &mut self.dirty,
                        );
                        setting_select(
                            ui,
                            "Path Tracing",
                            &mut self.cfg.path_tracing,
                            &[("off", "Off"), ("lite", "Lite"), ("full", "Full")],
                            &mut self.dirty,
                        );
                        tip_switch(ui, "Standalone RTAO", "standalone_rtao", &mut self.cfg.standalone_rtao, &mut self.dirty);
                        tip_switch(ui, "Distant RT Shadows", "distant_rt_shadows", &mut self.cfg.distant_rt_shadows, &mut self.dirty);
                        tip_switch(ui, "Water Light", "water_light", &mut self.cfg.water_light, &mut self.dirty);
                    }
                    for key in config::RT_INI_KEYS {
                        if let Some(def) = INI_SETTINGS.iter().find(|d| d.key == *key) {
                            draw_ini_row(ui, &mut self.cfg, def, &mut self.dirty);
                        }
                    }
                } else {
                    draw_locked_rt_row(ui, "Ray Reconstruction", &self.cfg.ray_reconstruction);
                    if native {
                        draw_locked_rt_row(ui, "Path Tracing", &self.cfg.path_tracing);
                    }
                    for key in config::RT_INI_KEYS {
                        if let Some(def) = INI_SETTINGS.iter().find(|d| d.key == *key) {
                            let saved = self.cfg.ini_values.get(def.key).map(String::as_str).unwrap_or("default");
                            draw_locked_rt_row(ui, def.label, saved);
                        }
                    }
                }
            });
    }

    fn gfx_native_perf_card(&mut self, ui: &mut Ui<'_>) {
        section_label(ui, "Native performance (SHI8 v1.4) & textures");
        ui.column().w_fill().p(14).gap(9).bg(BG_CARD).border(1, BORDER).rounded(13).children(|ui| {
            tip_switch(ui, "Job Wake Tree", "job_wake", &mut self.cfg.job_wake, &mut self.dirty);
            setting_select(
                ui,
                "Update First Priority",
                &mut self.cfg.update_first,
                &[("off", "Off"), ("above normal", "Above Normal"), ("highest", "Highest")],
                &mut self.dirty,
            );
            tip_switch(ui, "Video Memory Guard", "vram_guard", &mut self.cfg.vram_guard, &mut self.dirty);
            tip_switch(ui, "Even XeSS Frames", "xess_even", &mut self.cfg.xess_even, &mut self.dirty);
            ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});
            setting_select(ui, "Texture Detail", &mut self.cfg.texture_detail, TEXTURE_DETAIL_OPTS, &mut self.dirty);
            tip_switch(ui, "Sharper Textures", "sharper_textures", &mut self.cfg.sharper_textures, &mut self.dirty);
            setting_select(
                ui,
                "Texture LOD Bias",
                &mut self.cfg.mip_bias,
                &[
                    ("default", "Default"),
                    ("stable", "Stable"),
                    ("auto", "Auto (match upscaler)"),
                    ("auto-soft", "Auto Soft"),
                    ("off", "Off"),
                    ("-1", "-1 (Sharpest)"),
                    ("-0.5", "-0.5 (Sharper)"),
                    ("-0.25", "-0.25 (Fine detail)"),
                ],
                &mut self.dirty,
            );
            setting_select(ui, "HDR Output", &mut self.cfg.hdr, HDR_OPTS_NATIVE, &mut self.dirty);
        });
    }

    /// World detail ini rows; `with_texture_hdr` adds Texture Detail + HDR10 (Classic layout).
    fn gfx_world_card(&mut self, ui: &mut Ui<'_>, with_texture_hdr: bool) {
        section_label(ui, "World detail");
        ui.column().w_fill().p(14).gap(9).bg(BG_CARD).border(1, BORDER).rounded(13).children(|ui| {
            if with_texture_hdr {
                setting_select(ui, "Texture Detail", &mut self.cfg.texture_detail, TEXTURE_DETAIL_OPTS, &mut self.dirty);
                classic_hdr_select(ui, "HDR Output", &mut self.cfg.hdr, &mut self.dirty);
            }
            for key in [
                "draw_scale",
                "crowd_density",
                "traffic_density",
                "volumetrics_quality",
                "directional_shadow_quality",
                "reflection_quality",
                "depth_of_field",
                "vignette",
            ] {
                if let Some(def) = INI_SETTINGS.iter().find(|d| d.key == key) {
                    draw_ini_row(ui, &mut self.cfg, def, &mut self.dirty);
                }
            }
        });
    }

    fn draw_color_hdr_panel(&mut self, ui: &mut Ui<'_>) {
        let native_view = self.graphics_backend_view;
        let hdr_on = matches!(self.cfg.hdr.to_ascii_lowercase().as_str(), "on" | "renodx");
        let renodx = self.cfg.hdr.eq_ignore_ascii_case("renodx");
        let any_mod = self.cfg.color.is_any_modified();

        ui.scroll().fill().children(|ui| {
            ui.column().w_fill().gap(12).pr(6).children(|ui| {
                // Yellow Filter + HDR Output Mode (live in both Native and Classic)
                ui.column().w_fill().p(14).gap(9).bg(BG_CARD).border(1, BORDER).rounded(13).children(|ui| {
                    ui.row().w_fill().justify_between().items_center().children(|ui| {
                        ui.text("Picture").font_bold().text_size(12.0).text_color(TEXT_SEC);
                        ui.text(if native_view { "Native options" } else { "Classic options" })
                            .text_size(10.5)
                            .text_color(TEXT_MUTED);
                    });
                    setting_select(ui, "Yellow Filter", &mut self.cfg.yellow_filter, YELLOW_FILTER_OPTS, &mut self.dirty);
                    if native_view {
                        setting_select(ui, "HDR Output Mode", &mut self.cfg.hdr, HDR_OPTS_NATIVE, &mut self.dirty);
                    } else {
                        classic_hdr_select(ui, "HDR Output Mode", &mut self.cfg.hdr, &mut self.dirty);
                    }
                });

                // Top Control Card: Master Switch + Mode Badge + Reset All + Quick Presets
                ui.column().w_fill().p(14).gap(10).bg(BG_CARD).border(1, BORDER).rounded(13).children(|ui| {
                    ui.row().w_fill().justify_between().items_center().gap(12).children(|ui| {
                        ui.row().gap(12).items_center().children(|ui| {
                            if ui.switch(&mut self.cfg.color.enabled, "").changed() {
                                self.dirty = true;
                            }
                            ui.column().gap(1).children(|ui| {
                                ui.row().gap(8).items_center().children(|ui| {
                                    ui.text("Real-Time Color Grading")
                                        .font_bold()
                                        .text_size(13.5)
                                        .text_color(TEXT_PRI);
                                    let (badge_txt, badge_bg, badge_fg) = if renodx {
                                        ("RenoDX HDR", Color::hex(0x1C2836), Color::hex(0x7CC4FA))
                                    } else if hdr_on {
                                        ("HDR10 PQ", Color::hex(0x1C2836), Color::hex(0x7CC4FA))
                                    } else {
                                        ("SDR Rec.709", BG_PILL, TEXT_SEC)
                                    };
                                    ui.row().px(8).py(2).bg(badge_bg).border(1, BORDER_HI).rounded(6).children(|ui| {
                                        ui.text(badge_txt).font_bold().text_size(10.0).text_color(badge_fg);
                                    });
                                });
                                ui.text("Single-pass shader replacing swapchain copy. Auto-saves & syncs live with F10 -> Color.")
                                    .text_size(11.0)
                                    .text_color(TEXT_MUTED);
                            });
                        });

                        let (_, reset_all_resp) = ui
                            .row()
                            .px(12)
                            .py(6)
                            .bg(if any_mod { BG_PILL } else { BG_CARD_ALT })
                            .border(1, if any_mod { BORDER_HI } else { BORDER })
                            .rounded(8)
                            .hover(|s| s.bg(BG_RAISED_HI))
                            .items_center()
                            .children_with_response(|ui| {
                                ui.text("Reset All to Default")
                                    .font_bold()
                                    .text_size(11.5)
                                    .text_color(if any_mod { TEXT_PRI } else { TEXT_MUTED });
                            });
                        if reset_all_resp.clicked() {
                            self.cfg.color = config::ColorConfig::default();
                            self.dirty = true;
                            ui.toast("Reset all Color & HDR settings to default");
                        }
                    });

                    ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                    // Quick Color Presets
                    ui.row().w_fill().gap(6).items_center().flex_wrap().children(|ui| {
                        ui.text("Presets:").text_size(11.5).font_bold().text_color(TEXT_SEC);
                        for preset in [
                            "Default",
                            "Vivid Daylight",
                            "Shadow Boost",
                            "Natural Pop",
                            "Cinematic",
                            "Warm Sunset",
                        ] {
                            let active = preset == "Default" && !self.cfg.color.enabled;
                            if pill_chip(ui, preset, active) {
                                self.cfg.color.apply_preset(preset);
                                self.dirty = true;
                                ui.toast(format!("Applied color preset: {preset}"));
                            }
                        }
                    });
                });

                // 2-Column Real-Time Color Sliders
                let mut auto_enable = false;
                ui.row().w_fill().gap(14).children(|ui| {
                    // LEFT COLUMN: Tone & Daylight Recovery
                    ui.column().fill().gap(8).children(|ui| {
                        ui.text("Tone & daylight recovery")
                            .text_size(12.0)
                            .font_bold()
                            .text_color(TEXT_SEC);
                        ui.column().w_fill().p(14).gap(9).bg(BG_CARD).border(1, BORDER).rounded(13).children(|ui| {
                            if color_slider_row(
                                ui,
                                "Exposure",
                                &mut self.cfg.color.exposure,
                                -2.0..=2.0,
                                0.05,
                                0.0,
                                |v| format!("{v:+.2} EV"),
                                "Linear exposure shift. Raises overall daylight brightness cleanly.",
                                &mut self.dirty,
                            ) {
                                auto_enable = true;
                            }
                            if color_slider_row(
                                ui,
                                "Brightness",
                                &mut self.cfg.color.brightness,
                                -0.50..=0.50,
                                0.01,
                                0.0,
                                |v| format!("{:+.0}%", v * 100.0),
                                "Perceptual brightness lift or dim across the full tonal range.",
                                &mut self.dirty,
                            ) {
                                auto_enable = true;
                            }
                            if color_slider_row(
                                ui,
                                "Contrast",
                                &mut self.cfg.color.contrast,
                                0.50..=2.00,
                                0.02,
                                1.0,
                                |v| format!("{:.0}%", v * 100.0),
                                "Midtone contrast multiplier around 18% neutral gray.",
                                &mut self.dirty,
                            ) {
                                auto_enable = true;
                            }
                            if color_slider_row(
                                ui,
                                "Midtone Gamma",
                                &mut self.cfg.color.gamma,
                                0.50..=2.00,
                                0.02,
                                1.0,
                                |v| format!("{v:.2}"),
                                "Values above 1.0 brighten dark midtones in daylight without clipping skies.",
                                &mut self.dirty,
                            ) {
                                auto_enable = true;
                            }
                            if color_slider_row(
                                ui,
                                "Shadow Lift",
                                &mut self.cfg.color.shadows,
                                -0.50..=1.00,
                                0.02,
                                0.0,
                                |v| format!("{:+.0}%", v * 100.0),
                                "Recovers dark crushed shadows in broad daylight while keeping highlights intact.",
                                &mut self.dirty,
                            ) {
                                auto_enable = true;
                            }
                            if color_slider_row(
                                ui,
                                "Highlight Recovery",
                                &mut self.cfg.color.highlights,
                                -0.50..=1.00,
                                0.02,
                                0.0,
                                |v| format!("{:+.0}%", v * 100.0),
                                "Negative pulls down bright skies; positive boosts specular sunlight.",
                                &mut self.dirty,
                            ) {
                                auto_enable = true;
                            }
                            if color_slider_row(
                                ui,
                                "Black Level",
                                &mut self.cfg.color.black_level,
                                -0.20..=0.20,
                                0.01,
                                0.0,
                                |v| format!("{:+.0}%", v * 100.0),
                                "Fine black pedestal control. Negative deepens blacks; positive lifts dark interiors.",
                                &mut self.dirty,
                            ) {
                                auto_enable = true;
                            }
                            if color_slider_row(
                                ui,
                                "Daylight Clarity",
                                &mut self.cfg.color.clarity,
                                0.00..=1.00,
                                0.02,
                                0.0,
                                |v| format!("{:.0}%", v * 100.0),
                                "Subtle filmic S-curve micro-contrast and haze reduction for sharper daylight.",
                                &mut self.dirty,
                            ) {
                                auto_enable = true;
                            }
                        });
                    });

                    // RIGHT COLUMN: Color & White Balance
                    ui.column().fill().gap(8).children(|ui| {
                        ui.text("Color & white balance")
                            .text_size(12.0)
                            .font_bold()
                            .text_color(TEXT_SEC);
                        ui.column().w_fill().p(14).gap(9).bg(BG_CARD).border(1, BORDER).rounded(13).children(|ui| {
                            if color_slider_row(
                                ui,
                                "Saturation",
                                &mut self.cfg.color.saturation,
                                0.00..=2.00,
                                0.02,
                                1.0,
                                |v| format!("{:.0}%", v * 100.0),
                                "Global luma-preserving color saturation (Rec.709 for SDR, BT.2020 for HDR).",
                                &mut self.dirty,
                            ) {
                                auto_enable = true;
                            }
                            if color_slider_row(
                                ui,
                                "Smart Vibrance",
                                &mut self.cfg.color.vibrance,
                                -1.00..=1.00,
                                0.02,
                                0.0,
                                |v| format!("{:+.0}%", v * 100.0),
                                "Boosts dull/muted colors while protecting skin tones and bright neons.",
                                &mut self.dirty,
                            ) {
                                auto_enable = true;
                            }
                            if color_slider_row(
                                ui,
                                "Temperature",
                                &mut self.cfg.color.temperature,
                                -1.00..=1.00,
                                0.02,
                                0.0,
                                |v| format!("{:+.0}%", v * 100.0),
                                "White balance warmth: negative is cooler blue, positive is warmer golden light.",
                                &mut self.dirty,
                            ) {
                                auto_enable = true;
                            }
                            if color_slider_row(
                                ui,
                                "Tint",
                                &mut self.cfg.color.tint,
                                -1.00..=1.00,
                                0.02,
                                0.0,
                                |v| format!("{:+.0}%", v * 100.0),
                                "Green (negative) to magenta (positive) white-balance tint correction.",
                                &mut self.dirty,
                            ) {
                                auto_enable = true;
                            }
                            ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});
                            if color_slider_row(
                                ui,
                                "Red Gain",
                                &mut self.cfg.color.red_gain,
                                0.50..=1.50,
                                0.01,
                                1.0,
                                |v| format!("{:.0}%", v * 100.0),
                                "Fine red channel multiplier for display white-point matching.",
                                &mut self.dirty,
                            ) {
                                auto_enable = true;
                            }
                            if color_slider_row(
                                ui,
                                "Green Gain",
                                &mut self.cfg.color.green_gain,
                                0.50..=1.50,
                                0.01,
                                1.0,
                                |v| format!("{:.0}%", v * 100.0),
                                "Fine green channel multiplier for display white-point matching.",
                                &mut self.dirty,
                            ) {
                                auto_enable = true;
                            }
                            if color_slider_row(
                                ui,
                                "Blue Gain",
                                &mut self.cfg.color.blue_gain,
                                0.50..=1.50,
                                0.01,
                                1.0,
                                |v| format!("{:.0}%", v * 100.0),
                                "Fine blue channel multiplier for display white-point matching.",
                                &mut self.dirty,
                            ) {
                                auto_enable = true;
                            }
                        });
                    });
                });

                if auto_enable && !self.cfg.color.enabled {
                    self.cfg.color.enabled = true;
                }

                // Bottom Card: Native HDR10 Display Calibration
                ui.column().w_fill().gap(8).children(|ui| {
                    ui.text("HDR10 display calibration (live)")
                        .text_size(12.0)
                        .font_bold()
                        .text_color(TEXT_SEC);
                    ui.column().w_fill().p(14).gap(10).bg(BG_CARD).border(1, BORDER).rounded(13).children(|ui| {
                        ui.row().w_fill().justify_between().items_center().gap(12).children(|ui| {
                            ui.column().fill().gap(1).children(|ui| {
                                ui.text("HDR10 Output Mode (Startup)").font_bold().text_size(12.5).text_color(TEXT_PRI);
                                ui.text("Requires Windows HDR turned on. Calibrators below update live while HDR10 is active.")
                                    .text_size(11.0)
                                    .text_color(TEXT_MUTED);
                            });
                            ui.row().gap(4).items_center().children(|ui| {
                                for &(val, lbl) in &[("default", "Default"), ("off", "Off (SDR)"), ("on", "On (HDR10)")] {
                                    if pill_chip(ui, lbl, self.cfg.hdr.eq_ignore_ascii_case(val)) {
                                        self.cfg.hdr = val.to_string();
                                        self.dirty = true;
                                    }
                                }
                            });
                        });

                        ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                        ui.row().w_fill().gap(16).children(|ui| {
                            ui.column().fill().gap(9).children(|ui| {
                                color_slider_u32_row(
                                    ui,
                                    "HDR Peak Brightness",
                                    &mut self.cfg.color.hdr_peak_brightness,
                                    400..=4000,
                                    50,
                                    1000,
                                    |v| format!("{v} nits"),
                                    "Set to your HDR monitor's peak brightness in nits (default 1000).",
                                    &mut self.dirty,
                                );
                                color_slider_u32_row(
                                    ui,
                                    "HDR HUD / Paper White",
                                    &mut self.cfg.color.hdr_paper_white,
                                    80..=500,
                                    10,
                                    150,
                                    |v| format!("{v} nits"),
                                    "Controls brightness of HUD, menus, and F9/F10 overlays in HDR10 (default 150).",
                                    &mut self.dirty,
                                );
                                if color_slider_row(
                                    ui,
                                    "HDR Highlight Knee",
                                    &mut self.cfg.color.hdr_knee,
                                    0.00..=1.00,
                                    0.05,
                                    0.0,
                                    |v| format!("{:.0}%", v * 100.0),
                                    "Smooth HDR highlight roll-off toward peak nits to prevent clipping bright lights.",
                                    &mut self.dirty,
                                ) && !self.cfg.color.enabled
                                {
                                    self.cfg.color.enabled = true;
                                }
                            });
                            ui.column().fill().gap(9).children(|ui| {
                                color_slider_u32_row(
                                    ui,
                                    "HDR Brightness",
                                    &mut self.cfg.color.hdr_brightness,
                                    0..=100,
                                    5,
                                    50,
                                    |v| format!("{v}"),
                                    "Native title HDR overall intensity (0 to 100, default 50).",
                                    &mut self.dirty,
                                );
                                color_slider_u32_row(
                                    ui,
                                    "HDR Black Level",
                                    &mut self.cfg.color.hdr_black_level,
                                    0..=100,
                                    5,
                                    50,
                                    |v| format!("{v}"),
                                    "Native title HDR shadow floor (0 deepest blacks to 100, default 50).",
                                    &mut self.dirty,
                                );
                            });
                        });
                    });
                });
            });
        });
    }

    fn draw_system(&mut self, ui: &mut Ui<'_>) {
        for (id, field_idx) in [
            ("pick_congac", 0usize),
            ("pick_cache", 1),
            ("pick_data", 2),
            ("pick_shaders", 3),
            ("pick_dlss", 4),
            ("pick_xess", 5),
        ] {
            if let Some(paths) = ui.file_dialog_result(id) {
                if let Some(p) = paths.first() {
                    let s = p.to_string_lossy().into_owned();
                    match field_idx {
                        0 => self.cfg.larp_exe = s,
                        1 => {
                            self.cfg.cache_dir = s;
                            self.refresh_cache_size();
                        }
                        2 => self.cfg.data_dir = s,
                        3 => self.cfg.shader_replace_dir = s,
                        4 => self.cfg.dlss_path = s,
                        5 => self.cfg.xess_path = s,
                        _ => {}
                    }
                    self.dirty = true;
                }
            }
        }

        ui.column().fill().h_fill().p(24).gap(14).bg(BG_APP).children(|ui| {
            ui.row().w_fill().justify_between().items_center().children(|ui| {
                ui.column().gap(2).children(|ui| {
                    ui.text("System").font_bold().text_size(22.0).text_color(TEXT_PRI);
                    ui.text("Paths, shader cache, NVIDIA driver profile, and engine toggles")
                        .text_size(12.5)
                        .text_color(TEXT_MUTED);
                });
                if pill_chip(ui, "Open cache", false) {
                    runner::open_in_explorer(&resolve_path(&self.cfg.cache_dir).to_string_lossy());
                }
            });

            ui.scroll().fill().children(|ui| {
                ui.row().w_fill().gap(16).pr(6).children(|ui| {
                    // Left: Paths & Shader Cache + Runtime Environment
                    ui.column().fill().gap(12).children(|ui| {
                        ui.column().w_fill().p(16).gap(10).bg(BG_CARD).border(1, BORDER).rounded(12).children(|ui| {
                            ui.text("Paths & shader cache").font_bold().text_size(13.5).text_color(TEXT_PRI);
                            ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                            path_row(ui, "Translator binary", &mut self.cfg.larp_exe, "pick_congac", false, &mut self.dirty);
                            path_row(ui, "Shader cache folder", &mut self.cfg.cache_dir, "pick_cache", true, &mut self.dirty);
                            path_row(ui, "Saves & data folder", &mut self.cfg.data_dir, "pick_data", true, &mut self.dirty);
                            path_row(ui, "Shader replace folder", &mut self.cfg.shader_replace_dir, "pick_shaders", true, &mut self.dirty);
                            path_row(ui, "Streamline / DLSS SDK", &mut self.cfg.dlss_path, "pick_dlss", true, &mut self.dirty);
                            path_row(ui, "XeSS SDK Path", &mut self.cfg.xess_path, "pick_xess", true, &mut self.dirty);

                            ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.column().gap(2).children(|ui| {
                                    ui.text("Cache size").text_size(11.0).text_color(TEXT_MUTED);
                                    ui.text(&self.cache_size_label)
                                        .font_bold()
                                        .text_size(14.5)
                                        .text_color(TEXT_PRI);
                                });
                                ui.row().gap(6).children(|ui| {
                                    if pill_chip(ui, "Recalc", false) {
                                        self.refresh_cache_size();
                                    }
                                    let clearing = self.cache_clear_rx.is_some();
                                    let (_, clr) = ui
                                        .row()
                                        .h(30)
                                        .px(12)
                                        .bg(BG_INPUT)
                                        .border(1, Color::hex(0x4A2225))
                                        .rounded(8)
                                        .hover(|s| s.bg(Color::hex(0x281517)))
                                        .items_center()
                                        .children_with_response(|ui| {
                                            ui.text(if clearing { "Clearing..." } else { "Clear cache" })
                                                .text_size(11.5)
                                                .text_color(DANGER);
                                        });
                                    if clr.clicked() && !clearing {
                                        self.cache_clear_rx = Some(runner::clear_directory_async(resolve_path(&self.cfg.cache_dir)));
                                    }
                                });
                            });
                        });

                        // Runtime Environment Card (balances left column baseline)
                        ui.column().w_fill().p(16).gap(10).bg(BG_CARD).border(1, BORDER).rounded(12).children(|ui| {
                            ui.text("Runtime environment").font_bold().text_size(13.5).text_color(TEXT_PRI);
                            ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});
                            let sys = self.sys_cpu_ram;
                            for (k, v) in [
                                ("Console target", self.cfg.console.label().to_string()),
                                ("Detected hardware", format!("{} threads · {} GB RAM", sys.logical_threads, sys.total_ram_gib)),
                                ("Build", format!("v{} · {} · Thin LTO · Native", updater::LAUNCHER_VERSION, updater::LAUNCHER_REV)),
                            ] {
                                ui.row().w_fill().justify_between().items_center().children(|ui| {
                                    ui.text(k).text_size(12.0).text_color(TEXT_MUTED);
                                    ui.text(v).text_size(12.0).text_color(TEXT_PRI);
                                });
                            }
                            // Real Resizable BAR hardware / BIOS / OS / DRS status
                            let (rebar_txt, rebar_col) = rebar_status_label(&self.rebar_probe);
                            let rebar_detail = rebar_detail_tip(&self.rebar_probe);
                            let (_, rebar_resp) = ui.row().w_fill().justify_between().items_center().children_with_response(|ui| {
                                ui.text("Resizable BAR").text_size(12.0).text_color(TEXT_MUTED);
                                ui.row().gap(6).items_center().children(|ui| {
                                    ui.text("●").text_size(8.0).text_color(rebar_col);
                                    ui.text(&rebar_txt).text_size(12.0).text_color(TEXT_PRI);
                                });
                            });
                            ui.tooltip(&rebar_resp, &rebar_detail);

                            ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                            // Shader Compile CPU Utilization selector (Quarter / Half / Full)
                            let rec_tier = sys.recommended_tier();
                            let effective_tier: &'static str = match self.cfg.shader_compile_cpu.as_str() {
                                "quarter" => "quarter",
                                "half" => "half",
                                "full" => "full",
                                _ => rec_tier,
                            };
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.text("Shader compile CPU").font_bold().text_size(12.0).text_color(TEXT_PRI);
                                ui.text(format!("Recommended: {}", runner::SystemCpuRam::tier_label(rec_tier)))
                                    .text_size(11.0)
                                    .text_color(ACCENT_SOFT);
                            });
                            ui.row()
                                .w_fill()
                                .p(4)
                                .gap(4)
                                .bg(BG_INPUT)
                                .border(1, BORDER_SUB)
                                .rounded(8)
                                .children(|ui| {
                                    for &(val, title, pct) in &[
                                        ("quarter", "Quarter", "25%"),
                                        ("half", "Half", "50%"),
                                        ("full", "Full", "100%"),
                                    ] {
                                        let active = effective_tier == val;
                                        let is_rec = rec_tier == val;
                                        let t_count = sys.threads_for_tier(val);
                                        let sub = format!("{pct} · {t_count}T");
                                        let (_, sresp) = ui
                                            .column()
                                            .fill()
                                            .py(8)
                                            .px(6)
                                            .gap(2)
                                            .bg(if active { BG_ACTIVE_TINT } else { C_CLEAR })
                                            .border(1, if active { ACCENT } else { C_CLEAR })
                                            .rounded(6)
                                            .items_center()
                                            .hover(|s| s.bg(if active { BG_ACTIVE_TINT } else { BG_CHIP }))
                                            .children_with_response(|ui| {
                                                ui.row().gap(5).items_center().children(|ui| {
                                                    if active {
                                                        let dot_c = if is_rec { ACCENT } else { Color::hex(0xFB923C) };
                                                        ui.row().size(5, 5).bg(dot_c).rounded(3).children(|_| {});
                                                    }
                                                    ui.text(title)
                                                        .font_bold()
                                                        .text_size(12.5)
                                                        .text_color(if active { TEXT_PRI } else { TEXT_SEC });
                                                });
                                                ui.text(&sub)
                                                    .text_size(10.5)
                                                    .text_color(if active { TEXT_SEC } else { TEXT_MUTED });
                                            });
                                        if sresp.clicked() && effective_tier != val {
                                            if val == rec_tier {
                                                self.cfg.shader_compile_cpu = "auto".into();
                                                self.dirty = true;
                                                ui.toast(format!("Shader compile CPU set to {} (Recommended)", title));
                                            } else {
                                                self.pending_shader_cpu = Some(val.to_string());
                                                ui.open_dialog("shader_cpu_alert");
                                            }
                                        }
                                    }
                                });
                        });
                    });

                    // Right: NVIDIA Driver Profile (with 500 MB / 1 GB / 2 GB Heap Selector!) + Engine Toggles
                    ui.column().fill().gap(12).children(|ui| {
                        ui.column().w_fill().p(16).gap(11).bg(BG_CARD).border(1, BORDER).rounded(12).children(|ui| {
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.text("NVIDIA driver profile")
                                    .font_bold()
                                    .text_size(13.5)
                                    .text_color(TEXT_PRI);
                                ui.row().gap(6).items_center().children(|ui| {
                                    ui.row().size(6, 6).bg(ACCENT).rounded(3).children(|_| {});
                                    ui.text("Native + Classic").text_size(11.0).text_color(TEXT_SEC);
                                });
                            });
                            ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                            // SHADER HEAP SELECTOR: 500 MB (<=6 GB), 1 GB (8 GB card), 2 GB (12 GB card)
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.text("Shader heap size").font_bold().text_size(12.0).text_color(TEXT_PRI);
                                ui.text("Match GPU VRAM").text_size(11.0).text_color(TEXT_MUTED);
                            });
                            ui.row()
                                .w_fill()
                                .p(4)
                                .gap(4)
                                .bg(BG_INPUT)
                                .border(1, BORDER_SUB)
                                .rounded(8)
                                .children(|ui| {
                                    for &(val, cap, vram) in &[
                                        ("500", "500 MB", "6 GB & below"),
                                        ("1024", "1 GB", "8 GB card"),
                                        ("2048", "2 GB", "12 GB card"),
                                    ] {
                                        let active = self.cfg.nv_profile.shader_heap_mb == val
                                            || (val == "500" && self.cfg.nv_profile.shader_heap_mb == "512");
                                        let (_, hresp) = ui
                                            .column()
                                            .fill()
                                            .py(8)
                                            .px(6)
                                            .gap(2)
                                            .bg(if active { BG_ACTIVE_TINT } else { C_CLEAR })
                                            .border(1, if active { ACCENT } else { C_CLEAR })
                                            .rounded(6)
                                            .items_center()
                                            .hover(|s| s.bg(if active { BG_ACTIVE_TINT } else { BG_CHIP }))
                                            .children_with_response(|ui| {
                                                ui.row().gap(5).items_center().children(|ui| {
                                                    if active {
                                                        ui.row().size(5, 5).bg(ACCENT).rounded(3).children(|_| {});
                                                    }
                                                    ui.text(cap)
                                                        .font_bold()
                                                        .text_size(12.5)
                                                        .text_color(if active { TEXT_PRI } else { TEXT_SEC });
                                                });
                                                ui.text(vram)
                                                    .text_size(10.5)
                                                    .text_color(if active { TEXT_SEC } else { TEXT_MUTED });
                                            });
                                        if hresp.clicked() {
                                            self.cfg.nv_profile.shader_heap_mb = val.to_string();
                                            self.dirty = true;
                                        }
                                    }
                                });

                            // Compact DRS Power Mode & V-Sync controls
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.text("Power mode").text_size(12.0).text_color(TEXT_SEC);
                                ui.row().w(164).p(3).gap(3).bg(BG_INPUT).border(1, BORDER_SUB).rounded(8).children(|ui| {
                                    if seg_item(ui, "Max perf", self.cfg.nv_profile.power_mode != "normal") {
                                        self.cfg.nv_profile.power_mode = "max_perf".into();
                                        self.dirty = true;
                                    }
                                    if seg_item(ui, "Normal", self.cfg.nv_profile.power_mode == "normal") {
                                        self.cfg.nv_profile.power_mode = "normal".into();
                                        self.dirty = true;
                                    }
                                });
                            });
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.text("V-Sync").text_size(12.0).text_color(TEXT_SEC);
                                ui.row().w(164).p(3).gap(3).bg(BG_INPUT).border(1, BORDER_SUB).rounded(8).children(|ui| {
                                    if seg_item(ui, "Force off", self.cfg.nv_profile.vsync != "app") {
                                        self.cfg.nv_profile.vsync = "off".into();
                                        self.dirty = true;
                                    }
                                    if seg_item(ui, "App", self.cfg.nv_profile.vsync == "app") {
                                        self.cfg.nv_profile.vsync = "app".into();
                                        self.dirty = true;
                                    }
                                });
                            });
                            setting_switch(
                                ui,
                                "Force Resizable BAR (Optimized)",
                                &mut self.cfg.nv_profile.rbar_enabled,
                                &mut self.dirty,
                            );
                            setting_switch(
                                ui,
                                "Unlimited driver shader cache",
                                &mut self.cfg.nv_profile.shader_cache_unlimited,
                                &mut self.dirty,
                            );
                            setting_switch(
                                ui,
                                "Anisotropic & trilinear filter opts",
                                &mut self.cfg.nv_profile.tex_filter_opts,
                                &mut self.dirty,
                            );

                            ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});
                            ui.row().w_fill().gap(8).children(|ui| {
                                let (_, apply_resp) = ui
                                    .row()
                                    .fill()
                                    .h(34)
                                    .bg(PRIMARY_BTN)
                                    .rounded(8)
                                    .hover(|s| s.bg(PRIMARY_BTN_HOVER))
                                    .items_center()
                                    .justify_center()
                                    .children_with_response(|ui| {
                                        ui.text("Apply NVIDIA profile")
                                            .font_bold()
                                            .text_size(12.5)
                                            .text_color(PRIMARY_BTN_TEXT);
                                    });
                                if apply_resp.clicked() {
                                    self.apply_nv_profile_now(ui);
                                }
                                let (_, rem_resp) = ui
                                    .row()
                                    .w(104)
                                    .h(34)
                                    .bg(BG_PILL)
                                    .border(1, BORDER_HI)
                                    .rounded(8)
                                    .hover(|s| s.bg(BG_RAISED_HI))
                                    .items_center()
                                    .justify_center()
                                    .children_with_response(|ui| {
                                        ui.text("Remove").text_size(12.5).text_color(TEXT_PRI);
                                    });
                                if rem_resp.clicked() {
                                    match runner::remove_nv_profile(&self.cfg) {
                                        Ok(()) => {
                                            self.nv_profile_verified = false;
                                            self.cfg.nv_profile_applied = false;
                                            self.dirty = true;
                                            ui.toast("Removed Congac NVIDIA profile");
                                        }
                                        Err(e) => { ui.toast(e); }
                                    }
                                }
                            });
                        });

                        // Engine Toggles Card
                        ui.column().w_fill().p(16).gap(9).bg(BG_CARD).border(1, BORDER).rounded(12).children(|ui| {
                            ui.text("Engine toggles").font_bold().text_size(13.5).text_color(TEXT_PRI);
                            ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});
                            setting_switch(ui, "Async queue submission", &mut self.cfg.async_submit, &mut self.dirty);
                            setting_switch(ui, "Alias pool sharing (VRAM saver)", &mut self.cfg.alias_share, &mut self.dirty);
                            setting_switch(ui, "Heapfeed coalescing", &mut self.cfg.heapfeed_coalesce, &mut self.dirty);
                            setting_switch(ui, "MFG unlocker (RTX 20/30/40)", &mut self.cfg.mfg_unlocker, &mut self.dirty);
                            setting_switch(ui, "Debug console window", &mut self.cfg.show_console, &mut self.dirty);
                            setting_switch(ui, "D3D12 DRED diagnostics", &mut self.cfg.d3d12_dred, &mut self.dirty);
                            setting_switch(ui, "Check for updates on startup", &mut self.cfg.check_updates_on_startup, &mut self.dirty);
                            ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});
                            setting_select(
                                ui,
                                "Title intro skip (Native)",
                                &mut self.cfg.skip_intro,
                                &[("off", "Off"), ("on", "Skip intro videos"), ("all", "Skip all menu videos")],
                                &mut self.dirty,
                            );
                            tip_switch(ui, "Skip start screen (Native)", "skip_start", &mut self.cfg.skip_start, &mut self.dirty);
                            setting_switch(ui, "Pause Menu \"Quit Game\" entry", &mut self.cfg.native_quit, &mut self.dirty);
                            setting_switch(ui, "Skip Quit confirmation modal", &mut self.cfg.native_quit_skip_confirm, &mut self.dirty);
                            let (_, shared_resp) = ui.row().w_fill().justify_between().items_center().children_with_response(|ui| {
                                ui.text("Native Shared-Memory Fallback (Win10/No-ReBAR)").text_size(12.5).text_color(TEXT_PRI);
                                if ui.switch(&mut self.cfg.native_shared_fallback, "").changed() {
                                    self.dirty = true;
                                }
                            });
                            ui.tooltip(&shared_resp, catalog::perf_tooltip("native_shared_fallback"));
                            let (_, screen_resp) = ui.row().w_fill().justify_between().items_center().children_with_response(|ui| {
                                ui.text("DLSS output at monitor size (Native)").text_size(12.5).text_color(TEXT_PRI);
                                if ui.switch(&mut self.cfg.native_output_for_screen, "").changed() {
                                    self.dirty = true;
                                }
                            });
                            ui.tooltip(&screen_resp, catalog::perf_tooltip("native_output_for_screen"));
                            ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});
                            setting_select(
                                ui,
                                "Log level",
                                &mut self.cfg.log_level,
                                &[("error", "Error"), ("warn", "Warn"), ("info", "Info"), ("debug", "Debug")],
                                &mut self.dirty,
                            );
                        });
                    });
                });
            });
        });
    }
}

impl App for CongacApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.poll_components(ui);
        let mut active_async = false;
        // Graphics backend view follows the active renderer whenever it changes
        self.sync_graphics_backend_view();

        if let Some(ref rx) = self.cache_size_rx {
            match rx.try_recv() {
                Ok(bytes) => {
                    self.cache_size_label = format_bytes(bytes);
                    self.cache_size_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => active_async = true,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.cache_size_rx = None,
            }
        }
        if let Some(ref rx) = self.cache_clear_rx {
            match rx.try_recv() {
                Ok(Ok(())) => {
                    self.cache_clear_rx = None;
                    self.cache_size_label = "0.0 MB".to_string();
                    ui.toast("Shader cache cleared");
                }
                Ok(Err(e)) => {
                    self.cache_clear_rx = None;
                    ui.toast(format!("Failed to clear cache: {e}"));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => active_async = true,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.cache_clear_rx = None,
            }
        }
        if self.mods_ui.poll(ui) {
            active_async = true;
        }
        let (prebuild_active, prebuild_ok) = self.prebuild.poll(ui);
        if prebuild_active {
            active_async = true;
        }
        if prebuild_ok && self.launch_after_prebuild {
            self.launch_after_prebuild = false;
            self.launch_now(ui);
        }

        if let Some(ref mut run) = self.running {
            if !run.is_alive() {
                let name = run.title.clone();
                self.running = None;
                // Immediately pull any final in-game F10/F7 settings changes on exit
                self.force_sync_settings_ini(ui, false);
                ui.toast(format!("{name} exited"));
            } else {
                ui.request_repaint_after(Duration::from_millis(250));
            }
        } else if active_async {
            ui.request_repaint_after(Duration::from_millis(150));
        } else {
            ui.request_repaint_after(Duration::from_millis(1500));
        }
        self.poll_live_settings_ini(ui);
        self.updater.poll(ui);
        if self.updater.checking || self.updater.installing {
            ui.request_repaint_after(Duration::from_millis(120));
        }

        // Modal: Switch to Native PC Renderer (with one-click Quick/Full precompile offer)
        let threads_info = format!(
            "{} threads · {} GB RAM",
            self.sys_cpu_ram.logical_threads, self.sys_cpu_ram.total_ram_gib
        );
        let rebar_ok_for_dialog = self.rebar_hw_supported();
        ui.dialog("switch_native_dialog")
            .title("Switch to Congac Native")
            .children(|ui| {
                ui.column().w_fill().gap(12).children(|ui| {
                    if !rebar_ok_for_dialog {
                        ui.row()
                            .w_fill()
                            .px(12)
                            .py(9)
                            .bg(Color::hex(0x262014))
                            .border(1, Color::hex(0x6E5120))
                            .rounded(8)
                            .children(|ui| {
                                ui.text(format!(
                                    "Warning: Resizable BAR is not available on {} (unsupported GPU or disabled in BIOS). The Native PC Renderer requires Resizable BAR and will not work properly without it. Staying on Classic is strongly recommended.",
                                    self.detected_gpu.name
                                ))
                                .text_size(11.5)
                                .text_color(Color::hex(0xF0C060));
                            });
                    }
                    ui.text(
                        "Native runs this title about 12 to 14 FPS faster with unified overlays and full mod support. Pre-compiling shaders once prevents first-time gameplay stutters.",
                    )
                    .text_size(12.0)
                    .text_color(TEXT_SEC);

                    ui.row()
                        .w_fill()
                        .px(12)
                        .py(8)
                        .bg(BG_INPUT)
                        .border(1, BORDER)
                        .rounded(8)
                        .justify_between()
                        .items_center()
                        .children(|ui| {
                            ui.text("System").text_size(11.5).text_color(TEXT_MUTED);
                            ui.text(&threads_info).text_size(11.5).text_color(TEXT_PRI);
                        });

                    ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                    ui.row().w_fill().justify_between().items_center().gap(8).children(|ui| {
                        let (_, cancel_btn) = ui
                            .row()
                            .h(30)
                            .px(12)
                            .bg(BG_PILL)
                            .border(1, BORDER_HI)
                            .rounded(8)
                            .hover(|s| s.bg(BG_RAISED_HI))
                            .items_center()
                            .children_with_response(|ui| {
                                ui.text("Cancel").text_size(12.0).text_color(TEXT_SEC);
                            });
                        if cancel_btn.clicked() {
                            ui.close_dialog("switch_native_dialog");
                        }

                        ui.row().gap(8).items_center().children(|ui| {
                            let (_, later_btn) = ui
                                .row()
                                .h(30)
                                .px(10)
                                .bg(BG_PILL)
                                .border(1, BORDER_HI)
                                .rounded(8)
                                .hover(|s| s.bg(BG_RAISED_HI))
                                .items_center()
                                .children_with_response(|ui| {
                                    ui.text("Switch only").text_size(12.0).text_color(TEXT_PRI);
                                });
                            if later_btn.clicked() {
                                self.cfg.native_renderer = true;
                                self.cfg.renderer_user_chosen = true;
                                self.dirty = true;
                                ui.close_dialog("switch_native_dialog");
                                ui.toast("Switched to Congac Native");
                            }

                            let (_, full_btn) = ui
                                .row()
                                .h(30)
                                .px(12)
                                .bg(BG_PILL)
                                .border(1, BORDER_HI)
                                .rounded(8)
                                .hover(|s| s.bg(BG_RAISED_HI))
                                .items_center()
                                .children_with_response(|ui| {
                                    ui.text("Full (~7m)").text_size(12.0).text_color(TEXT_PRI);
                                });
                            if full_btn.clicked() {
                                self.cfg.native_renderer = true;
                                self.cfg.renderer_user_chosen = true;
                                self.dirty = true;
                                self.launch_after_prebuild = false;
                                ui.close_dialog("switch_native_dialog");
                                self.prebuild.start(&self.cfg, false, ui);
                            }

                            let (_, quick_btn) = ui
                                .row()
                                .h(30)
                                .px(14)
                                .bg(ACCENT)
                                .rounded(8)
                                .hover(|s| s.bg(ACCENT_HOVER))
                                .items_center()
                                .children_with_response(|ui| {
                                    ui.text("Quick (~5m)").font_bold().text_size(12.0).text_color(ACCENT_TEXT);
                                });
                            if quick_btn.clicked() {
                                self.cfg.native_renderer = true;
                                self.cfg.renderer_user_chosen = true;
                                self.dirty = true;
                                self.launch_after_prebuild = false;
                                ui.close_dialog("switch_native_dialog");
                                self.prebuild.start(&self.cfg, true, ui);
                            }
                        });
                    });
                });
            });

        // Modal: First-launch prompt to apply the Congac NVIDIA Driver Profile
        let nv_gpu_name = self.detected_gpu.name.clone();
        let nv_heap_label = match self.cfg.nv_profile.shader_heap_mb.as_str() {
            "500" | "512" => "500 MB (6 GB & below)",
            "1024" => "1 GB (8 GB VRAM)",
            _ => "2 GB (12 GB+ VRAM)",
        };
        ui.dialog("nv_profile_launch_dialog")
            .title("Apply NVIDIA Driver Profile")
            .children(|ui| {
                ui.column().w_fill().gap(12).children(|ui| {
                    ui.text(
                        "The Congac NVIDIA Driver Profile has not been applied yet. Applying it raises NVIDIA's 512 MB shader heap limit, enables unlimited shader disk cache, and applies to both Native and Classic to prevent Device Lost crashes.",
                    )
                    .text_size(12.0)
                    .text_color(TEXT_SEC);

                    ui.column()
                        .w_fill()
                        .px(12)
                        .py(9)
                        .gap(6)
                        .bg(BG_INPUT)
                        .border(1, BORDER)
                        .rounded(8)
                        .children(|ui| {
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.text("Detected GPU").text_size(11.5).text_color(TEXT_MUTED);
                                ui.text(&nv_gpu_name).font_bold().text_size(11.5).text_color(ACCENT_SOFT);
                            });
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.text("Shader heap").text_size(11.5).text_color(TEXT_MUTED);
                                ui.text(nv_heap_label).font_bold().text_size(11.5).text_color(TEXT_PRI);
                            });
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.text("Applies to").text_size(11.5).text_color(TEXT_MUTED);
                                ui.text("congac-native.exe & congac.exe").text_size(11.5).text_color(TEXT_SEC);
                            });
                        });

                    if ui
                        .checkbox(&mut self.cfg.suppress_nv_profile_prompt, "Don't ask again")
                        .changed()
                    {
                        self.dirty = true;
                    }

                    ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                    ui.row().w_fill().justify_between().items_center().gap(8).children(|ui| {
                        let (_, skip_btn) = ui
                            .row()
                            .h(30)
                            .px(12)
                            .bg(BG_PILL)
                            .border(1, BORDER_HI)
                            .rounded(8)
                            .hover(|s| s.bg(BG_RAISED_HI))
                            .items_center()
                            .children_with_response(|ui| {
                                ui.text("Skip & launch").text_size(12.0).text_color(TEXT_SEC);
                            });
                        if skip_btn.clicked() {
                            ui.close_dialog("nv_profile_launch_dialog");
                            self.proceed_to_launch_or_precompile(ui);
                        }

                        let (_, apply_btn) = ui
                            .row()
                            .h(30)
                            .px(14)
                            .bg(ACCENT)
                            .rounded(8)
                            .hover(|s| s.bg(ACCENT_HOVER))
                            .items_center()
                            .children_with_response(|ui| {
                                ui.text("Apply NVIDIA profile & continue")
                                    .font_bold()
                                    .text_size(12.0)
                                    .text_color(ACCENT_TEXT);
                            });
                        if apply_btn.clicked() && self.apply_nv_profile_now(ui) {
                            ui.close_dialog("nv_profile_launch_dialog");
                            self.proceed_to_launch_or_precompile(ui);
                        }
                    });
                });
            });

        // Modal: Pre-launch prompt when Native shaders have not been precompiled yet
        ui.dialog("precompile_launch_dialog")
            .title("Native shaders are not compiled yet")
            .children(|ui| {
                ui.column().w_fill().gap(12).children(|ui| {
                    ui.text(
                        "Prepare shaders now to reduce stutter on first use. Quick covers gameplay. Full prepares the complete set. Time depends on your CPU and cache.",
                    )
                    .text_size(12.0)
                    .text_color(TEXT_SEC);

                    ui.row().w_fill().gap(16).items_center().children(|ui| {
                        ui.checkbox(&mut self.prebuild_launch_on_finish, "Launch when finished");
                        if ui
                            .checkbox(&mut self.cfg.suppress_precompile_prompt, "Don't ask again")
                            .changed()
                        {
                            self.dirty = true;
                        }
                    });

                    ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                    ui.row().w_fill().justify_between().items_center().gap(8).children(|ui| {
                        let (_, anyway_btn) = ui
                            .row()
                            .h(30)
                            .px(12)
                            .bg(BG_PILL)
                            .border(1, BORDER_HI)
                            .rounded(8)
                            .hover(|s| s.bg(BG_RAISED_HI))
                            .items_center()
                            .children_with_response(|ui| {
                                ui.text("Launch anyway").text_size(12.0).text_color(TEXT_SEC);
                            });
                        if anyway_btn.clicked() {
                            ui.close_dialog("precompile_launch_dialog");
                            self.launch_now(ui);
                        }

                        ui.row().gap(8).items_center().children(|ui| {
                            let (_, full_btn) = ui
                                .row()
                                .h(30)
                                .px(12)
                                .bg(BG_PILL)
                                .border(1, BORDER_HI)
                                .rounded(8)
                                .hover(|s| s.bg(BG_RAISED_HI))
                                .items_center()
                                .children_with_response(|ui| {
                                    ui.text("Full (~7m)").text_size(12.0).text_color(TEXT_PRI);
                                });
                            if full_btn.clicked() {
                                self.launch_after_prebuild = self.prebuild_launch_on_finish;
                                ui.close_dialog("precompile_launch_dialog");
                                self.prebuild.start(&self.cfg, false, ui);
                            }

                            let (_, quick_btn) = ui
                                .row()
                                .h(30)
                                .px(14)
                                .bg(ACCENT)
                                .rounded(8)
                                .hover(|s| s.bg(ACCENT_HOVER))
                                .items_center()
                                .children_with_response(|ui| {
                                    ui.text("Quick (~5m)").font_bold().text_size(12.0).text_color(ACCENT_TEXT);
                                });
                            if quick_btn.clicked() {
                                self.launch_after_prebuild = self.prebuild_launch_on_finish;
                                ui.close_dialog("precompile_launch_dialog");
                                self.prebuild.start(&self.cfg, true, ui);
                            }
                        });
                    });
                });
            });

        // Global alert modal: RTX GPU detected with FSR Frame Generation enabled
        // Global alert modal: Non-recommended Shader Compile CPU selection
        let sys = self.sys_cpu_ram;
        let rec_tier = sys.recommended_tier();
        let pending_tier = self.pending_shader_cpu.clone().unwrap_or_else(|| rec_tier.to_string());
        let higher_than_rec =
            runner::SystemCpuRam::tier_rank(&pending_tier) > runner::SystemCpuRam::tier_rank(rec_tier);
        let sel_label = runner::SystemCpuRam::tier_label(&pending_tier);
        let rec_label = runner::SystemCpuRam::tier_label(rec_tier);
        let sel_threads = sys.threads_for_tier(&pending_tier);
        let rec_threads = sys.threads_for_tier(rec_tier);

        ui.dialog("shader_cpu_alert")
            .title("Non-Recommended CPU Utilization")
            .children(|ui| {
                ui.column().w_fill().gap(12).children(|ui| {
                    let msg = if higher_than_rec {
                        format!(
                            "Using {sel_label} CPU utilization for shader compilation on a {} GB RAM system can cause heavy memory pressure, stuttering, or out-of-memory crashes.",
                            sys.total_ram_gib
                        )
                    } else {
                        format!(
                            "Using {sel_label} CPU utilization will make initial shader compilation noticeably slower than your system can comfortably handle."
                        )
                    };
                    ui.text(&msg).text_size(12.5).text_color(TEXT_SEC);

                    ui.column()
                        .w_fill()
                        .px(12)
                        .py(9)
                        .gap(6)
                        .bg(BG_INPUT)
                        .border(1, BORDER)
                        .rounded(8)
                        .children(|ui| {
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.text("Detected system").text_size(11.5).text_color(TEXT_MUTED);
                                ui.text(format!("{} threads, {} GB RAM", sys.logical_threads, sys.total_ram_gib))
                                    .font_bold()
                                    .text_size(11.5)
                                    .text_color(TEXT_PRI);
                            });
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.text("Recommended").text_size(11.5).text_color(TEXT_MUTED);
                                ui.text(format!("{rec_label} ({rec_threads} threads)"))
                                    .font_bold()
                                    .text_size(11.5)
                                    .text_color(ACCENT_SOFT);
                            });
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.text("Selected").text_size(11.5).text_color(TEXT_MUTED);
                                ui.text(format!("{sel_label} ({sel_threads} threads)"))
                                    .font_bold()
                                    .text_size(11.5)
                                    .text_color(Color::hex(0xFB923C));
                            });
                        });

                    ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                    ui.row().w_fill().justify_end().items_center().gap(8).children(|ui| {
                        let (_, rec_btn) = ui
                            .row()
                            .h(30)
                            .px(12)
                            .bg(BG_PILL)
                            .border(1, BORDER_HI)
                            .rounded(8)
                            .hover(|s| s.bg(BG_RAISED_HI))
                            .items_center()
                            .children_with_response(|ui| {
                                ui.text("Use Recommended").text_size(12.0).text_color(TEXT_PRI);
                            });
                        if rec_btn.clicked() {
                            self.cfg.shader_compile_cpu = "auto".into();
                            self.pending_shader_cpu = None;
                            self.dirty = true;
                            ui.close_dialog("shader_cpu_alert");
                        }

                        let (_, apply_btn) = ui
                            .row()
                            .h(30)
                            .px(14)
                            .bg(ACCENT)
                            .rounded(8)
                            .hover(|s| s.bg(ACCENT_HOVER))
                            .items_center()
                            .children_with_response(|ui| {
                                ui.text("Apply Anyway")
                                    .font_bold()
                                    .text_size(12.0)
                                    .text_color(ACCENT_TEXT);
                            });
                        if apply_btn.clicked() {
                            if let Some(chosen) = self.pending_shader_cpu.take() {
                                self.cfg.shader_compile_cpu = chosen;
                                self.dirty = true;
                                ui.toast(format!("Shader compile CPU set to {sel_label}"));
                            }
                            ui.close_dialog("shader_cpu_alert");
                        }
                    });
                });
            });

        self.draw_save_profile_dialog(ui);

        // Main v2 shell: Left Sidebar (214px) + 1px divider + Active Content Pane
        ui.row().w_fill().h_fill().bg(BG_APP).children(|ui| {
            self.draw_sidebar(ui);
            ui.row().w(1).h_fill().bg(BORDER_SUB).children(|_| {});
            ui.column().fill().h_fill().bg(BG_APP).children(|ui| match self.tab {
                Tab::Play => self.draw_play(ui),
                Tab::Graphics => self.draw_graphics(ui),
                Tab::Controls => controls_ui::draw_controls_tab(
                    ui,
                    &mut self.cfg.controls,
                    &mut self.controls_ui,
                    &mut self.dirty,
                ),
                Tab::Mods => mods_ui::draw_mods_tab(ui, &mut self.mods_ui),
                Tab::Components => self.draw_components(ui),
                Tab::System => self.draw_system(ui),
                Tab::Updates => updater::render_updates_tab(ui, &mut self.updater, &mut self.cfg, &mut self.dirty, self.prebuild.running),
            });
        });

        if self.dirty {
            self.cfg.check_native_profile();
            self.save_now(ui);
        }
    }
}

const RESOLUTION_OPTS: &[(&str, &str)] = &[
    ("default", "Default"),
    ("1280x720", "1280×720 (720p)"),
    ("1280x800", "1280×800 (16:10)"),
    ("1600x900", "1600×900 (900p)"),
    ("1664x936", "1664×936"),
    ("1680x1050", "1680×1050 (16:10)"),
    ("1920x800", "1920×800 (21:9)"),
    ("1920x1080", "1920×1080 (1080p)"),
    ("1920x1200", "1920×1200 (16:10)"),
    ("2560x1080", "2560×1080 (21:9)"),
    ("2560x1440", "2560×1440 (1440p)"),
    ("2560x1600", "2560×1600 (16:10)"),
    ("3440x1440", "3440×1440 (21:9)"),
    ("3840x1600", "3840×1600 (21:9)"),
    ("3840x2160", "3840×2160 (4K)"),
    ("3840x2400", "3840×2400 (16:10)"),
    ("5120x1440", "5120×1440 (32:9)"),
];

const FRAME_RATE_OPTS: &[(&str, &str)] = &[
    ("default", "Default"),
    ("20", "20 FPS"),
    ("22", "22 FPS"),
    ("23", "23 FPS"),
    ("25", "25 FPS"),
    ("27", "27 FPS"),
    ("30", "30 FPS"),
    ("40", "40 FPS"),
    ("45", "45 FPS"),
    ("48", "48 FPS"),
    ("50", "50 FPS"),
    ("52", "52 FPS"),
    ("60", "60 FPS"),
    ("80", "80 FPS"),
    ("100", "100 FPS"),
    ("120", "120 FPS"),
    ("144", "144 FPS"),
    ("240", "240 FPS"),
    ("unlimited", "Unlimited"),
];

const FRAME_GENERATOR_OPTS: &[(&str, &str)] = &[
    ("dlss", "DLSS-G"),
    ("fsr", "FSR FG Auto"),
    ("xess", "XeSS-FG (Native)"),
    ("xefg_sm86", "XeFG SM86 (Open-Source)"),
];

const TEXTURE_DETAIL_OPTS: &[(&str, &str)] = &[
    ("default", "Default"),
    ("quarter", "Quarter"),
    ("half", "Half"),
    ("full", "Full (High)"),
];

const HDR_OPTS_NATIVE: &[(&str, &str)] = &[
    ("default", "Default"),
    ("off", "Off (SDR)"),
    ("on", "HDR10"),
    ("renodx", "RenoDX HDR"),
];

const HDR_OPTS_CLASSIC: &[(&str, &str)] = &[("default", "Default"), ("off", "Off (SDR)"), ("on", "HDR10")];

const YELLOW_FILTER_OPTS: &[(&str, &str)] = &[
    ("100%", "100% (Original)"),
    ("75%", "75%"),
    ("50%", "50%"),
    ("25%", "25%"),
    ("0%", "0% (Neutral)"),
];

/// Classic HDR selector. RenoDX HDR is Native-only, so Classic shows (and launches) it as HDR10
/// without overwriting the Native choice unless the user picks something else here.
fn classic_hdr_select(ui: &mut Ui<'_>, label: &str, hdr: &mut String, dirty: &mut bool) {
    let mut shown = if hdr.as_str() == "renodx" { "on".to_string() } else { hdr.clone() };
    let before = shown.clone();
    setting_select(ui, label, &mut shown, HDR_OPTS_CLASSIC, dirty);
    if shown != before {
        *hdr = shown;
    }
}

/// Short status text + dot color for the System tab ReBAR row.
fn rebar_status_label(p: &rebar::RebarProbe) -> (String, Color) {
    match &p.status {
        rebar::RebarStatus::Ready => ("Active · Ready for Native".into(), ACCENT),
        rebar::RebarStatus::EnabledNeedsNvProfile => ("Active · NVIDIA profile not applied".into(), ACCENT_SOFT),
        rebar::RebarStatus::BiosDisabled { visible_mb } => (format!("Off in BIOS ({visible_mb} MB visible)"), WARN),
        rebar::RebarStatus::NeedsWin10DevMode { win_build } => (format!("Needs Developer Mode (build {win_build})"), WARN),
        rebar::RebarStatus::GpuUnsupported => ("Not supported by GPU".into(), WARN),
        rebar::RebarStatus::Unknown => ("Unknown (could not query D3D12)".into(), TEXT_MUTED),
    }
}

fn rebar_detail_tip(p: &rebar::RebarProbe) -> String {
    let visible = p.visible_mb.map_or_else(|| "n/a".to_string(), |mb| format!("{mb} MB"));
    format!(
        "GPU: {}\nVRAM: {} MB · CPU-visible: {}\nGPU upload heaps: {}\nWindows build: {}{}{}",
        if p.gpu_name.is_empty() { "unknown" } else { &p.gpu_name },
        p.vram_mb,
        visible,
        if p.gpu_upload_supported { "supported" } else { "not supported" },
        p.win_build,
        if p.is_win10_or_old_win11() { " (Win10 / Win11 before 24H2)" } else { "" },
        if p.dev_mode_refused { " · Developer Mode off" } else { "" },
    )
}

fn section_label(ui: &mut Ui<'_>, text: &str) {
    ui.text(text).text_size(12.0).font_bold().text_color(TEXT_SEC);
}

/// Labeled switch row with the catalog perf tooltip for `key`.
fn tip_switch(ui: &mut Ui<'_>, label: &str, key: &str, val: &mut bool, dirty: &mut bool) {
    let (_, resp) = ui.row().w_fill().justify_between().items_center().children_with_response(|ui| {
        ui.text(label).text_size(12.5).text_color(TEXT_PRI);
        if ui.switch(val, "").changed() {
            *dirty = true;
        }
    });
    ui.tooltip(&resp, catalog::perf_tooltip(key));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BannerTone {
    Warn,
    Info,
    Quiet,
}

/// Graphite notice banner with a 2 px tone rail, optional primary action and optional dismiss.
/// Returns `(primary_clicked, dismissed)`.
fn notice_banner(
    ui: &mut Ui<'_>,
    tone: BannerTone,
    title: &str,
    body: &str,
    primary: Option<&str>,
    dismissable: bool,
) -> (bool, bool) {
    let (bg, border, rail, btn, btn_hover) = match tone {
        BannerTone::Warn => (Color::hex(0x262014), Color::hex(0x6E5120), WARN, WARN, Color::hex(0xF0B84C)),
        BannerTone::Info => (BG_CARD, BORDER_ACCENT, ACCENT, ACCENT, ACCENT_HOVER),
        BannerTone::Quiet => (BG_CARD, BORDER, TEXT_MUTED, BG_PILL, BG_RAISED_HI),
    };
    let mut clicked = false;
    let mut dismissed = false;
    ui.row()
        .w_fill()
        .px(14)
        .py(10)
        .gap(12)
        .bg(bg)
        .border(1, border)
        .rounded(10)
        .items_center()
        .justify_between()
        .children(|ui| {
            ui.row().fill().gap(10).items_center().children(|ui| {
                ui.row().w(2).h(22).bg(rail).rounded(1).children(|_| {});
                ui.column().fill().gap(1).children(|ui| {
                    ui.text(title).font_bold().text_size(12.0).text_color(TEXT_PRI);
                    ui.text(body).text_size(11.0).text_color(TEXT_SEC);
                });
            });
            ui.row().gap(8).items_center().children(|ui| {
                if let Some(label) = primary {
                    let (_, resp) = ui
                        .row()
                        .h(28)
                        .px(12)
                        .bg(btn)
                        .rounded(6)
                        .hover(|s| s.bg(btn_hover))
                        .items_center()
                        .children_with_response(|ui| {
                            ui.text(label).font_bold().text_size(11.5).text_color(ACCENT_TEXT);
                        });
                    clicked = resp.clicked();
                }
                if dismissable && util_chip(ui, "Dismiss") {
                    dismissed = true;
                }
            });
        });
    (clicked, dismissed)
}

/// Clickable segmented-bar item (calibrated emerald active state, clear contrast vs muted inactive)
fn seg_item(ui: &mut Ui<'_>, label: &str, active: bool) -> bool {
    let (_, resp) = if active {
        ui.row()
            .fill()
            .h(28)
            .bg(BG_ACTIVE_TINT)
            .border(1, ACCENT)
            .rounded(6)
            .items_center()
            .justify_center()
            .children_with_response(|ui| {
                ui.text(label).font_bold().text_size(11.5).text_color(TEXT_PRI);
            })
    } else {
        ui.row()
            .fill()
            .h(28)
            .rounded(6)
            .hover(|s| s.bg(BG_CHIP))
            .items_center()
            .justify_center()
            .children_with_response(|ui| {
                ui.text(label).text_size(11.5).text_color(TEXT_MUTED);
            })
    };
    resp.clicked()
}

/// Clickable profile / filter chip (calibrated emerald active state, unmistakably distinct from inactive)
fn pill_chip(ui: &mut Ui<'_>, label: &str, active: bool) -> bool {
    let (_, resp) = if active {
        ui.row()
            .h(28)
            .px(11)
            .bg(BG_ACTIVE_TINT)
            .border(1, ACCENT)
            .rounded(6)
            .items_center()
            .justify_center()
            .children_with_response(|ui| {
                ui.text(label).font_bold().text_size(11.5).text_color(TEXT_PRI);
            })
    } else {
        ui.row()
            .h(28)
            .px(11)
            .bg(BG_CHIP)
            .border(1, BORDER)
            .rounded(6)
            .hover(|s| s.bg(BG_RAISED_HI))
            .items_center()
            .justify_center()
            .children_with_response(|ui| {
                ui.text(label).text_size(11.5).text_color(TEXT_MUTED);
            })
    };
    resp.clicked()
}

/// Compact dark bordered utility chip (Rename, Open folder, etc.)
fn util_chip(ui: &mut Ui<'_>, label: &str) -> bool {
    let (_, resp) = ui
        .row()
        .h(26)
        .px(10)
        .bg(BG_CHIP)
        .border(1, BORDER_SUB)
        .rounded(6)
        .hover(|s| s.bg(BG_RAISED_HI))
        .items_center()
        .justify_center()
        .children_with_response(|ui| {
            ui.text(label).text_size(10.5).text_color(TEXT_SEC);
        });
    resp.clicked()
}

fn shorten_path(p: &str, max: usize) -> String {
    if p.len() <= max {
        p.to_string()
    } else {
        let tail = &p[p.len() - (max - 4)..];
        format!("…{tail}")
    }
}

fn draw_locked_rt_row(ui: &mut Ui<'_>, label: &str, saved_val: &str) {
    ui.row()
        .w_fill()
        .px(10)
        .py(6)
        .bg(BG_INPUT)
        .border(1, BORDER_SUB)
        .rounded(8)
        .items_center()
        .justify_between()
        .children(|ui| {
            ui.text(label).text_size(12.0).text_color(TEXT_MUTED);
            ui.row()
                .px(10)
                .py(3)
                .bg(BG_CARD)
                .border(1, BORDER)
                .rounded(6)
                .children(|ui| {
                    ui.text(saved_val).text_size(11.0).text_color(TEXT_MUTED);
                });
        });
}

fn draw_ini_row(ui: &mut Ui<'_>, cfg: &mut LauncherConfig, def: &IniSettingDef, dirty: &mut bool) {
    let mut cur = cfg.get_ini(def.key);
    let mut opts: Vec<(&str, &str)> = Vec::with_capacity(def.choices.len() + 1);
    opts.push(("default", "Default"));
    for &v in def.choices {
        if v != "default" {
            opts.push((v, v));
        }
    }
    let before = cur.clone();
    let tip = format!("{}\n\n{}", def.tooltip, catalog::perf_tooltip(def.key));
    setting_select_with_tip(ui, def.label, &mut cur, &opts, dirty, Some(&tip));
    if cur != before {
        cfg.set_ini(def.key, cur);
    }
}

fn label_perf_key(label: &str) -> Option<&'static str> {
    match label {
        "Display Mode" => Some("display_mode"),
        "Resolution (Launch)" => Some("resolution"),
        "Frame Rate Cap" => Some("frame_rate"),
        "NVIDIA Reflex" => Some("reflex"),
        "Upscaler" => Some("upscaler"),
        "Render Scale" => Some("upscaler_scale"),
        "Sharpness" => Some("sharpening"),
        "Sharpener Mode" => Some("upscaler_sharpener"),
        "Frame Generator" => Some("frame_generator"),
        "DLSS Preset" => Some("dlss_preset"),
        "Ray Reconstruction" => Some("ray_reconstruction"),
        "Texture Detail" => Some("texture_detail"),
        "HDR Output" | "HDR Output Mode" => Some("hdr"),
        "Aspect Ratio" => Some("aspect_ratio"),
        "Supersampling" => Some("supersampling"),
        "Frame Pacing" => Some("pace"),
        "HUD Placement" => Some("hud_placement"),
        "HUD Scale" => Some("hud_scale"),
        "Skip Intro" => Some("skip_intro"),
        "DLSS INT8 Mode" => Some("dlss_int8_mode"),
        "RR Preset" => Some("rr_preset"),
        "Path Tracing" => Some("path_tracing"),
        "Update First Priority" => Some("update_first"),
        "Texture LOD Bias" => Some("mip_bias"),
        "Yellow Filter" => Some("yellow_filter"),
        "Subrender Workers" => Some("subrender_workers"),
        "Velocity Look-Ahead" => Some("frame_warp_lookahead"),
        "Max Warp Angle (deg)" => Some("frame_warp_max_deg"),
        "Input Delay (ms)" => Some("frame_warp_input_delay_ms"),
        _ => None,
    }
}

fn setting_switch(ui: &mut Ui<'_>, label: &str, val: &mut bool, dirty: &mut bool) {
    ui.row().w_fill().justify_between().items_center().children(|ui| {
        ui.text(label).text_size(12.5).text_color(TEXT_PRI);
        if ui.switch(val, "").changed() {
            *dirty = true;
        }
    });
}

fn setting_select(
    ui: &mut Ui<'_>,
    label: &str,
    val: &mut String,
    options: &[(&str, &str)],
    dirty: &mut bool,
) {
    let tip = label_perf_key(label).map(catalog::perf_tooltip);
    setting_select_with_tip(ui, label, val, options, dirty, tip);
}

fn setting_select_with_tip(
    ui: &mut Ui<'_>,
    label: &str,
    val: &mut String,
    options: &[(&str, &str)],
    dirty: &mut bool,
    tip: Option<&str>,
) {
    let items: Vec<(usize, &str)> = options.iter().enumerate().map(|(i, (_, l))| (i, *l)).collect();
    let mut idx = options
        .iter()
        .position(|(v, _)| *v == val.as_str())
        .unwrap_or(0);
    let (_, resp) = ui.row().w_fill().justify_between().items_center().gap(8).children_with_response(|ui| {
        ui.text(label).text_size(12.5).text_color(TEXT_PRI);
        if ui.select(&mut idx, &items).w(175).changed() {
            if let Some((v, _)) = options.get(idx) {
                *val = (*v).to_string();
                *dirty = true;
            }
        }
    });
    if let Some(t) = tip {
        ui.tooltip(&resp, t);
    }
}

fn setting_slider_f32(
    ui: &mut Ui<'_>,
    label: &str,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    dirty: &mut bool,
) {
    let text = if label.contains("(deg)") {
        format!("{label}: {:.1}°", *val)
    } else if label.contains("(ms)") {
        format!("{label}: {:.1} ms", *val)
    } else {
        format!("{label}: {:.0}%", *val * 100.0)
    };
    let (_, resp) = ui.row().w_fill().justify_between().items_center().gap(8).children_with_response(|ui| {
        ui.text(text).text_size(12.5).text_color(TEXT_PRI);
        if ui.slider(val, range).step(step).w(150).changed() {
            *dirty = true;
        }
    });
    if let Some(key) = label_perf_key(label) {
        ui.tooltip(&resp, catalog::perf_tooltip(key));
    }
}

/// Real-time float slider row with value readout and per-value Reset to Default button.
/// Returns `true` when the user actively moved the slider (so caller can auto-enable grading).
#[allow(clippy::too_many_arguments)]
fn color_slider_row(
    ui: &mut Ui<'_>,
    label: &str,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    default_val: f32,
    fmt: impl Fn(f32) -> String,
    tooltip: &str,
    dirty: &mut bool,
) -> bool {
    let is_mod = (*val - default_val).abs() > 0.004;
    let mut moved = false;
    let (_, resp) = ui.column().w_fill().gap(4).children_with_response(|ui| {
        ui.row().w_fill().justify_between().items_center().gap(6).children(|ui| {
            ui.text(label)
                .text_size(12.0)
                .text_color(if is_mod { TEXT_PRI } else { TEXT_SEC });
            ui.row().gap(6).items_center().children(|ui| {
                ui.text(fmt(*val))
                    .font_bold()
                    .text_size(11.5)
                    .text_color(if is_mod { ACCENT_SOFT } else { TEXT_MUTED });
                let (_, rst) = ui
                    .row()
                    .px(6)
                    .py(1)
                    .bg(if is_mod { BG_ACTIVE_TINT } else { BG_CARD_ALT })
                    .border(1, if is_mod { BORDER_ACCENT } else { BORDER_SUB })
                    .rounded(5)
                    .hover(|s| s.bg(BG_RAISED_HI))
                    .items_center()
                    .children_with_response(|ui| {
                        ui.text("Reset")
                            .text_size(10.0)
                            .text_color(if is_mod { ACCENT } else { TEXT_MUTED });
                    });
                if rst.clicked() && is_mod {
                    *val = default_val;
                    *dirty = true;
                }
            });
        });
        if ui.slider(val, range).step(step).w_fill().changed() {
            *dirty = true;
            moved = true;
        }
    });
    ui.tooltip(&resp, tooltip);
    moved
}

/// Real-time integer slider row for native HDR calibration with per-value Reset button.
#[allow(clippy::too_many_arguments)]
fn color_slider_u32_row(
    ui: &mut Ui<'_>,
    label: &str,
    val: &mut u32,
    range: std::ops::RangeInclusive<u32>,
    step: u32,
    default_val: u32,
    fmt: impl Fn(u32) -> String,
    tooltip: &str,
    dirty: &mut bool,
) {
    let is_mod = *val != default_val;
    let mut fval = *val as f32;
    let lo = *range.start() as f32;
    let hi = *range.end() as f32;
    let (_, resp) = ui.column().w_fill().gap(4).children_with_response(|ui| {
        ui.row().w_fill().justify_between().items_center().gap(6).children(|ui| {
            ui.text(label)
                .text_size(12.0)
                .text_color(if is_mod { TEXT_PRI } else { TEXT_SEC });
            ui.row().gap(6).items_center().children(|ui| {
                ui.text(fmt(*val))
                    .font_bold()
                    .text_size(11.5)
                    .text_color(if is_mod { ACCENT_SOFT } else { TEXT_MUTED });
                let (_, rst) = ui
                    .row()
                    .px(6)
                    .py(1)
                    .bg(if is_mod { BG_ACTIVE_TINT } else { BG_CARD_ALT })
                    .border(1, if is_mod { BORDER_ACCENT } else { BORDER_SUB })
                    .rounded(5)
                    .hover(|s| s.bg(BG_RAISED_HI))
                    .items_center()
                    .children_with_response(|ui| {
                        ui.text("Reset")
                            .text_size(10.0)
                            .text_color(if is_mod { ACCENT } else { TEXT_MUTED });
                    });
                if rst.clicked() && is_mod {
                    *val = default_val;
                    *dirty = true;
                }
            });
        });
        if ui.slider(&mut fval, lo..=hi).step(step as f32).w_fill().changed() {
            let snapped = ((fval / step as f32).round() as u32 * step).clamp(*range.start(), *range.end());
            if *val != snapped {
                *val = snapped;
                *dirty = true;
            }
        }
    });
    ui.tooltip(&resp, tooltip);
}

fn path_row(
    ui: &mut Ui<'_>,
    label: &str,
    val: &mut String,
    dialog_id: &str,
    is_dir: bool,
    dirty: &mut bool,
) {
    ui.column().w_fill().gap(3).children(|ui| {
        ui.text(label).text_size(11.0).text_color(TEXT_SEC);
        ui.row().w_fill().gap(6).items_center().children(|ui| {
            if ui.text_input(val).w_fill().changed() {
                *dirty = true;
            }
            if ui.button("...").small().outline().clicked() {
                let d = if is_dir {
                    FileDialog::open_folder().title(label)
                } else {
                    FileDialog::open_file().title(label)
                };
                ui.show_file_dialog(dialog_id, d);
            }
        });
    });
}

fn load_bitmap_file(path: &Path) -> Option<Bitmap> {
    let bytes = std::fs::read(path).ok()?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext == "png" {
        Bitmap::from_png(&bytes).ok()
    } else {
        Bitmap::from_jpeg(&bytes).ok().or_else(|| Bitmap::from_png(&bytes).ok())
    }
}

/// Anti-aliased signed-distance coverage in `[0.0, 1.0]` for a rounded rectangle.
#[inline]
fn rounded_rect_coverage(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let cx = w * 0.5;
    let cy = h * 0.5;
    let qx = (x + 0.5 - cx).abs() - (cx - r);
    let qy = (y + 0.5 - cy).abs() - (cy - r);
    let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let dist = out + qx.max(qy).min(0.0) - r;
    (0.5 - dist).clamp(0.0, 1.0)
}

/// Resizes an icon to `side × side` and applies crisp anti-aliased rounded corners.
fn make_rounded_icon(src: &Bitmap, side: u32, radius: f32) -> Bitmap {
    let scaled = src.resized(side, side);
    let mut rgba = scaled.pixels().to_vec();
    let wf = side as f32;
    let hf = side as f32;
    for y in 0..side {
        for x in 0..side {
            let cov = rounded_rect_coverage(x as f32, y as f32, wf, hf, radius);
            if cov < 1.0 {
                let idx = ((y * side + x) * 4 + 3) as usize;
                rgba[idx] = ((rgba[idx] as f32) * cov).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Bitmap::from_rgba(side, side, rgba).unwrap_or(scaled)
}

/// Resizes a splash image to `w × h` (16:9), applies a soft dark gradient overlay
/// so foreground icon & text stay crisp without hiding the art, and clips to rounded corners.
fn make_splash_card_bg(src: &Bitmap, w: u32, h: u32, radius: f32) -> Bitmap {
    let scaled = src.resized(w, h);
    let mut rgba = scaled.pixels().to_vec();
    let wf = w as f32;
    let hf = h as f32;
    for y in 0..h {
        let ny = (y as f32 + 0.5) / hf;
        // Soft vertical dark gradient: gentle top (0.34), airy middle (0.16), readable bottom (0.58)
        let v_dark = if ny < 0.45 {
            let t = ny / 0.45;
            0.34 + (0.16 - 0.34) * t
        } else {
            let t = (ny - 0.45) / 0.55;
            0.16 + (0.58 - 0.16) * (t * t * (3.0 - 2.0 * t))
        };
        for x in 0..w {
            let nx = (x as f32 + 0.5) / wf;
            // Subtle left vignette behind the title icon & name
            let l_dark = ((1.0 - (nx / 0.58).min(1.0)) * 0.14).max(0.0);
            let dark = (v_dark + l_dark).clamp(0.0, 0.72);
            let keep = 1.0 - dark;
            let idx = ((y * w + x) * 4) as usize;
            // Blend toward deep slate (#080C15)
            rgba[idx] = (rgba[idx] as f32 * keep + 8.0 * dark).round().clamp(0.0, 255.0) as u8;
            rgba[idx + 1] = (rgba[idx + 1] as f32 * keep + 12.0 * dark).round().clamp(0.0, 255.0) as u8;
            rgba[idx + 2] = (rgba[idx + 2] as f32 * keep + 21.0 * dark).round().clamp(0.0, 255.0) as u8;

            let cov = rounded_rect_coverage(x as f32, y as f32, wf, hf, radius);
            if cov < 1.0 {
                rgba[idx + 3] = ((rgba[idx + 3] as f32) * cov).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Bitmap::from_rgba(w, h, rgba).unwrap_or(scaled)
}

fn format_bytes(bytes: u64) -> String {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= GB {
        format!("{:.2} GB", bytes as f64 / GB)
    } else {
        format!("{:.1} MB", bytes as f64 / MB)
    }
}

fn congac_theme() -> Theme {
    let mut t = Theme::dark();
    t.background = BG_APP;
    t.surface = BG_CARD;
    t.muted = BG_PILL;
    t.foreground = TEXT_PRI;
    t.muted_foreground = TEXT_SEC;
    t.border = BORDER;
    t.border_strong = BORDER_HI;

    t.accent = ACCENT;
    t.accent_hover = ACCENT_HOVER;
    t.accent_active = ACCENT;
    t.accent_foreground = ACCENT_TEXT;
    t.ring = ACCENT;

    t.tooltip = BG_CARD;
    t.tooltip_foreground = TEXT_PRI;

    t.font_size = 13.0;
    t.font_size_sm = 11.5;
    t.font_size_heading = 18.0;
    t.control_height = 30.0;
    t.control_height_sm = 26.0;
    t.spacing = 6.0;
    t.radius = 8.0;
    t.radius_lg = 12.0;
    t
}

fn main() -> Result<(), cpui::Error> {
    let icon = Bitmap::from_png(ICON_PNG).ok();
    let mut opts = Options::new("Congac")
        .size(1060, 740)
        .min_size(880, 580)
        .appearance(Appearance::Dark)
        .theme(congac_theme());
    if let Some(ref bmp) = icon {
        opts = opts.icon(bmp.clone());
    }
    let mut app=CongacApp::new(icon);
    if let Some(page) = std::env::args_os().find(|a| matches!(a.to_str(), Some("--components" | "--neural" | "--gpu" | "--gpu-settings"))) {
        app.tab = Tab::Components;
        app.components.open_page(&page.to_string_lossy());
    }
    cpui::run(opts, app)
}
