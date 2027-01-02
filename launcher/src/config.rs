use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameEntry {
    pub name: String,
    pub exe_path: String,
    pub title_id: String,
    pub thumb_path: Option<String>,
    #[serde(default)]
    pub splash_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConsoleTarget {
    SeriesS,
    SeriesX,
}

impl ConsoleTarget {
    pub const fn cli_arg(self) -> &'static str {
        match self {
            ConsoleTarget::SeriesS => "series-s",
            ConsoleTarget::SeriesX => "series-x",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            ConsoleTarget::SeriesS => "Series S",
            ConsoleTarget::SeriesX => "Series X",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NvProfileConfig {
    pub shader_heap_mb: String,      // "500", "1024", "2048"
    pub power_mode: String,          // "max_perf", "normal"
    pub vsync: String,               // "off", "app"
    pub tex_filter_quality: String,  // "high_perf", "perf", "quality"
    #[serde(default = "default_true")]
    pub rbar_enabled: bool,          // Force Resizable BAR (0x000F00BA/BB/FF + 0x00C09D09 Optimized)
    #[serde(default = "default_true")]
    pub shader_cache_unlimited: bool,// Unlimited driver shader disk cache (0x00198FFF + 0x00AC8497)
    #[serde(default = "default_true")]
    pub tex_filter_opts: bool,       // Anisotropic + Trilinear filtering optimizations (0x0084CD70/E73211/2ECAF2)
    pub pipelined_copy: bool,        // Experimental: DX12 Pipelined Copy Engine
    pub subchannel_cache: String,    // Experimental (Ampere): "default", "3d_compute", "all"
    pub sysmem_tex_copy: String,     // Experimental: "off", "base", "all_mips"
    pub heap_compression: String,    // Experimental: "entire", "on_map"
}

impl Default for NvProfileConfig {
    fn default() -> Self {
        Self {
            shader_heap_mb: "2048".into(),
            power_mode: "max_perf".into(),
            vsync: "off".into(),
            tex_filter_quality: "high_perf".into(),
            rbar_enabled: true,
            shader_cache_unlimited: true,
            tex_filter_opts: true,
            pipelined_copy: false,
            subchannel_cache: "default".into(),
            sysmem_tex_copy: "base".into(),
            heap_compression: "on_map".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ControlsConfig {
    #[serde(default = "default_true")]
    pub kbm_support: bool,           // Master switch: false -> CONGAC_KBM_SUPPORT=0 + CONGAC_MNK=0 (full KBM decouple)
    pub preset: String,              // "PC Keyboard & Mouse", "Xbox Controller", "PlayStation / DualSense", "Hybrid (Auto)"
    pub mode: String,                // "auto", "mnk", "pad" -> CONGAC_CONTROLS
    pub prompts: String,             // "auto", "keys", "xbox", "playstation" -> CONGAC_PROMPTS
    pub mouse_sensitivity: f32,      // 0.10 ..= 4.00 -> CONGAC_MOUSE_SENS & controls.ini
    pub map_drag_sens: f32,          // 0.25 ..= 3.00 -> CONGAC_MAP_DRAG_SENS
    pub invert_y: bool,              // CONGAC_MOUSE_INVERT_Y
    pub wheel_invert: bool,          // CONGAC_WHEEL_SCROLL_INVERT
    pub vehicle_auto_center: bool,   // CONGAC_VEHICLE_AUTO_CENTER
    pub keyboard_driving: bool,      // CONGAC_KEYBOARD_DRIVING
    pub ds_triggers: bool,           // CONGAC_DS_TRIGGERS
    pub ds_lightbar: bool,           // CONGAC_DS_LIGHTBAR
    pub keybinds: BTreeMap<String, String>,
    #[serde(default = "default_jf_native")]
    pub input_backend: String,       // "jf_native", "builtin", "controller"
    #[serde(default)]
    pub jf: JfNativeControlsConfig,  // mods\native-input\native-input.ini + bindings.ini
}

fn default_jf_native() -> String {
    "jf_native".into()
}

/// Settings for Congac Native PC Controls (built in, `bin\congac_controls.dll`), mirrored into
/// `mods\native-input\native-input.ini` and `mods\native-input\bindings.ini`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct JfNativeControlsConfig {
    pub menu_key: String,              // "F1" ..= "F12"
    pub language: String,              // "auto" or a language code
    pub phone_only: bool,
    pub log: bool,
    pub aim_sensitivity: f32,          // 0.0003 ..= 0.0060
    pub scope_sensitivity: String,     // "same" or a number
    pub steady_aim_sensitivity: f32,   // 0.05 ..= 1.0
    pub aim_toggle: bool,
    pub interact_toggle: bool,
    pub phone_mouse_mode: String,      // "touch", "trackball"
    pub phone_mouse_step: u32,         // 5 ..= 120
    pub mouse_car: String,             // "camera", "vehicle"
    pub mouse_bike: String,
    pub mouse_boat: String,
    pub mouse_plane: String,
    pub mouse_helicopter: String,
    pub mouse_plane_axes: String,      // "roll", "yaw"
    pub mouse_plane_invert: bool,
}

impl Default for JfNativeControlsConfig {
    fn default() -> Self {
        Self {
            menu_key: "F2".into(),
            language: "auto".into(),
            phone_only: false,
            log: false,
            aim_sensitivity: 0.0015,
            scope_sensitivity: "same".into(),
            steady_aim_sensitivity: 0.30,
            aim_toggle: false,
            interact_toggle: false,
            phone_mouse_mode: "touch".into(),
            phone_mouse_step: 70,
            mouse_car: "camera".into(),
            mouse_bike: "camera".into(),
            mouse_boat: "camera".into(),
            mouse_plane: "camera".into(),
            mouse_helicopter: "camera".into(),
            mouse_plane_axes: "roll".into(),
            mouse_plane_invert: false,
        }
    }
}

impl Default for ControlsConfig {
    fn default() -> Self {
        Self {
            kbm_support: true,
            preset: "Hybrid (Auto)".into(),
            mode: "auto".into(),
            prompts: "auto".into(),
            mouse_sensitivity: 1.0,
            map_drag_sens: 1.0,
            invert_y: false,
            wheel_invert: false,
            vehicle_auto_center: true,
            keyboard_driving: true,
            ds_triggers: true,
            ds_lightbar: true,
            keybinds: default_keybinds(),
            input_backend: default_jf_native(),
            jf: JfNativeControlsConfig::default(),
        }
    }
}

pub fn default_keybinds() -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    for &(key, val) in &[
        ("MoveUp", "W"),
        ("MoveDown", "S"),
        ("MoveLeft", "A"),
        ("MoveRight", "D"),
        ("LookUp", "Num8, I"),
        ("LookDown", "Num5, K"),
        ("LookLeft", "Num4, J"),
        ("LookRight", "Num6, L"),
        ("RT", "Mouse1"),
        ("LT", "Mouse2"),
        ("A", "Shift, Enter"),
        ("B", "R, Backspace"),
        ("X", "Space"),
        ("Y", "F"),
        ("LB", "Tab"),
        ("RB", "Q, Mouse5"),
        ("LS", "Ctrl"),
        ("RS", "C, Mouse3"),
        ("Menu", "Esc, P"),
        ("View", "V"),
        ("DpadUp", "Up"),
        ("DpadDown", "Down, Z"),
        ("DpadLeft", "Left"),
        ("DpadRight", "E, Right"),
        // Mode-specific native actions recognized by bindings.ini
        ("Handbrake", "Space"),
        ("Headlights", "H"),
        ("VehicleAim", "Mouse2"),
        ("AircraftYawLeft", "Q"),
        ("AircraftYawRight", "E"),
        ("QuickThrow", "G"),
        ("SwitchShoulder", "X"),
        ("Dive", "Ctrl"),
        ("Focus", "CapsLock, Mouse4"),
        ("RightStickMouse", "Alt"),
    ] {
        m.insert(key.into(), val.into());
    }
    m
}

/// Keys in `bindings.ini` that take a single key (or `none`), not a comma list.
pub fn is_single_key_bind(key: &str) -> bool {
    matches!(
        key,
        "Headlights"
            | "QuickThrow"
            | "SwitchShoulder"
            | "Dive"
            | "VehicleAim"
            | "Handbrake"
            | "AircraftYawLeft"
            | "AircraftYawRight"
            | "RightStickMouse"
    )
}

/// Normalizes user-typed key names into the exact tokens `bindings.ini` parses.
pub fn normalize_bind_value(raw: &str) -> String {
    raw.split(',')
        .map(|part| {
            let t = part.trim();
            if t.len() == 1 && t.as_bytes()[0].is_ascii_alphanumeric() {
                return t.to_ascii_uppercase();
            }
            let compact: String = t.chars().filter(|c| !c.is_whitespace() && *c != '_' && *c != '-').collect();
            match compact.to_ascii_lowercase().as_str() {
                "none" | "unbound" | "off" => "none".to_string(),
                "lmb" | "lclick" | "leftclick" | "mouseleft" | "leftmouse" | "m1" | "mouse1" => "Mouse1".to_string(),
                "rmb" | "rclick" | "rightclick" | "mouseright" | "rightmouse" | "m2" | "mouse2" => "Mouse2".to_string(),
                "mmb" | "mclick" | "middleclick" | "mousemiddle" | "middlemouse" | "m3" | "mouse3" => "Mouse3".to_string(),
                "m4" | "xbutton1" | "mouseback" | "mouse4" => "Mouse4".to_string(),
                "m5" | "xbutton2" | "mouseforward" | "mouse5" => "Mouse5".to_string(),
                "wheelup" | "scrollup" | "mwheelup" => "WheelUp".to_string(),
                "wheeldown" | "scrolldown" | "mwheeldown" => "WheelDown".to_string(),
                "esc" | "escape" => "Esc".to_string(),
                "ctrl" | "control" => "Ctrl".to_string(),
                "lctrl" | "leftctrl" | "lcontrol" | "leftcontrol" => "LCtrl".to_string(),
                "rctrl" | "rightctrl" | "rcontrol" | "rightcontrol" => "RCtrl".to_string(),
                "shift" => "Shift".to_string(),
                "lshift" | "leftshift" => "LShift".to_string(),
                "rshift" | "rightshift" => "RShift".to_string(),
                "alt" => "Alt".to_string(),
                "lalt" | "leftalt" => "LAlt".to_string(),
                "ralt" | "rightalt" => "RAlt".to_string(),
                "tab" => "Tab".to_string(),
                "enter" | "return" => "Enter".to_string(),
                "backspace" | "back" => "Backspace".to_string(),
                "space" | "spacebar" => "Space".to_string(),
                "up" | "arrowup" | "uparrow" => "Up".to_string(),
                "down" | "arrowdown" | "downarrow" => "Down".to_string(),
                "left" | "arrowleft" | "leftarrow" => "Left".to_string(),
                "right" | "arrowright" | "rightarrow" => "Right".to_string(),
                "caps" | "capslock" => "CapsLock".to_string(),
                "ins" | "insert" => "Insert".to_string(),
                "del" | "delete" => "Delete".to_string(),
                "home" => "Home".to_string(),
                "end" => "End".to_string(),
                "pgup" | "pageup" => "PageUp".to_string(),
                "pgdn" | "pagedown" => "PageDown".to_string(),
                "num0" | "numpad0" => "Num0".to_string(),
                "num1" | "numpad1" => "Num1".to_string(),
                "num2" | "numpad2" => "Num2".to_string(),
                "num3" | "numpad3" => "Num3".to_string(),
                "num4" | "numpad4" => "Num4".to_string(),
                "num5" | "numpad5" => "Num5".to_string(),
                "num6" | "numpad6" => "Num6".to_string(),
                "num7" | "numpad7" => "Num7".to_string(),
                "num8" | "numpad8" => "Num8".to_string(),
                "num9" | "numpad9" => "Num9".to_string(),
                "f1" => "F1".to_string(),
                "f2" => "F2".to_string(),
                "f3" => "F3".to_string(),
                "f4" => "F4".to_string(),
                "f5" => "F5".to_string(),
                "f6" => "F6".to_string(),
                "f7" => "F7".to_string(),
                "f8" => "F8".to_string(),
                "f9" => "F9".to_string(),
                "f10" => "F10".to_string(),
                "f11" => "F11".to_string(),
                "f12" => "F12".to_string(),
                "comma" | "," => "Comma".to_string(),
                "period" | "dot" | "." => "Period".to_string(),
                "minus" | "-" => "Minus".to_string(),
                "equals" | "plus" | "=" => "Equals".to_string(),
                "slash" | "/" => "Slash".to_string(),
                "backslash" | "\\" => "Backslash".to_string(),
                "semicolon" | ";" => "Semicolon".to_string(),
                "quote" | "apostrophe" | "'" => "Quote".to_string(),
                "grave" | "tilde" | "`" => "Grave".to_string(),
                "lbracket" | "[" => "LBracket".to_string(),
                "rbracket" | "]" => "RBracket".to_string(),
                _ => t.to_string(),
            }
        })
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Validates a normalized bind value against the exact tokens `congac.exe`'s `bindings.ini` parser accepts.
pub fn validate_bind_value(bind_key: &str, raw: &str) -> Result<String, String> {
    let norm = normalize_bind_value(raw);
    if norm.is_empty() || norm.eq_ignore_ascii_case("none") {
        return Ok("none".to_string());
    }
    let parts: Vec<&str> = norm.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    for tok in &parts {
        let valid = (tok.len() == 1 && tok.as_bytes()[0].is_ascii_alphanumeric())
            || matches!(
                tok.to_ascii_uppercase().as_str(),
                "MOUSE1" | "MOUSE2" | "MOUSE3" | "MOUSE4" | "MOUSE5"
                    | "WHEELUP" | "WHEELDOWN"
                    | "BACKSPACE" | "TAB" | "ENTER"
                    | "SHIFT" | "LSHIFT" | "RSHIFT"
                    | "CTRL" | "LCTRL" | "RCTRL"
                    | "ALT" | "LALT" | "RALT"
                    | "CAPSLOCK" | "ESC" | "SPACE"
                    | "PAGEUP" | "PAGEDOWN" | "END" | "HOME"
                    | "LEFT" | "UP" | "RIGHT" | "DOWN"
                    | "INSERT" | "DELETE"
                    | "NUM0" | "NUM1" | "NUM2" | "NUM3" | "NUM4"
                    | "NUM5" | "NUM6" | "NUM7" | "NUM8" | "NUM9"
                    | "F1" | "F2" | "F3" | "F4" | "F5" | "F6"
                    | "F7" | "F8" | "F9" | "F10" | "F11" | "F12"
                    | "SEMICOLON" | "EQUALS" | "COMMA" | "MINUS"
                    | "PERIOD" | "SLASH" | "GRAVE" | "LBRACKET"
                    | "BACKSLASH" | "RBRACKET" | "QUOTE"
            );
        if !valid {
            return Err(format!("Unknown key '{tok}'. Use e.g. W, Space, Shift, Ctrl, Tab, Mouse1..5, Num8, Up, Esc, or none."));
        }
    }
    if is_single_key_bind(bind_key) && parts.len() > 1 {
        return Ok(parts[0].to_string());
    }
    Ok(parts.join(", "))
}

fn default_true() -> bool {
    true
}

fn default_auto() -> String {
    "auto".into()
}

fn default_fw_lookahead() -> f32 {
    0.50
}

fn default_fw_max_deg() -> f32 {
    1.9
}

pub const RT_INI_KEYS: &[&str] = &[
    "bvh_quality",
    "rt_directional_shadows",
    "rt_local_shadows",
    "rt_lod_light_shadows",
    "rt_dynamic_shadows",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsProfile {
    pub resolution: String,
    pub display_mode: String,
    pub hdr: String,
    pub frame_rate: String,
    pub upscaler: String,
    pub dlss_preset: String,
    pub upscaler_scale: f32,
    pub sharpening: f32,
    pub upscaler_sharpener: String,
    #[serde(default = "default_true")]
    pub ray_tracing: bool,
    pub ray_reconstruction: String,
    pub frame_generation: String,
    pub frame_generator: String,
    pub mfg_unlocker: bool,
    pub reflex: String,
    #[serde(default)]
    pub simulation_fix: bool,
    pub texture_detail: String,
    pub subrender_workers: String,
    pub ini_values: BTreeMap<String, String>,
    // v2.2.0 graphics fields (defaulted for older congac-config.json files)
    pub beer_rr: bool,
    pub rr_preset: String,
    pub path_tracing: String,
    pub standalone_rtao: bool,
    #[serde(default = "default_true")]
    pub distant_rt_shadows: bool,
    #[serde(default = "default_true")]
    pub water_light: bool,
    pub sharper_textures: bool,
    pub mip_bias: String,
    pub supersampling: String,
    // Older user profiles and the built-in presets leave native-only overrides alone.
    pub steady_indirect_light: Option<bool>,
    pub extended_shadows: Option<bool>,
    pub dlss_int8_mode: Option<String>,
    pub frame_warp: Option<bool>,
}

impl Default for SettingsProfile {
    fn default() -> Self {
        Self {
            resolution: "default".into(),
            display_mode: "default".into(),
            hdr: "default".into(),
            frame_rate: "60".into(),
            upscaler: "dlss".into(),
            dlss_preset: "E".into(),
            upscaler_scale: 0.58,
            sharpening: 0.2,
            upscaler_sharpener: "default".into(),
            ray_tracing: true,
            ray_reconstruction: "default".into(),
            frame_generation: "2x".into(),
            frame_generator: "dlss".into(),
            mfg_unlocker: false,
            reflex: "off".into(),
            simulation_fix: false,
            texture_detail: "full".into(),
            subrender_workers: "default".into(),
            ini_values: BTreeMap::new(),
            beer_rr: false,
            rr_preset: "auto".into(),
            path_tracing: "off".into(),
            standalone_rtao: false,
            distant_rt_shadows: true,
            water_light: true,
            sharper_textures: false,
            mip_bias: "default".into(),
            supersampling: "off".into(),
            steady_indirect_light: None,
            extended_shadows: None,
            dlss_int8_mode: None,
            frame_warp: None,
        }
    }
}

/// The 7 graphics presets in display order (Graphics tab segment bar and Play page dropdown).
pub const PRESET_ORDER: &[(&str, &str)] = &[
    ("Custom", "Your own settings. Any manual change is saved here automatically."),
    ("Low", "Potato mode: RT off, DLSS Performance, quarter textures and minimum world detail for max FPS."),
    ("Balanced", "Great FPS with clean visuals: RT off, DLSS Balanced, full textures, medium shadows and GI."),
    ("Medium", "Solid mid-range: hardware RT at Low, DLSS Quality, medium shadows, lighting and water."),
    ("Default", "Stock console defaults: every settings.ini override goes back to default, RT on."),
    ("High", "Sharp high fidelity: RT High with Ray Reconstruction, DLSS Quality Preset K, sharper textures."),
    ("Ultra", "Maximum visuals: RT Ultra, DLSS Ultra Quality Preset K, 125% draw distance and density."),
];

/// Goes up whenever [`AppConfig::set_native_quality`] sets something else, so that those who play with a 1:1 preset get it.
const NATIVE_EDITION: u32 = 5;

/// Resolution-specific profiles are offered separately on supported native GPUs.
pub const NATIVE_PROFILES: &[(&str, &str)] =
    &[("900p 1:1", "1600x900"), ("1080p 1:1", "1920x1080"), (ENHANCED, "1600x900"), (STEADY_3060, "1600x900"), (STEADY_NATIVE, "1600x900")];

/// The 1:1 profile whose light DLSS Ray Reconstruction makes.
pub const ENHANCED: &str = "Cognac RTX 3060 — Enhanced 900p RT + RR";
/// The settings there were when it was chosen for the first time are saved under this name.
pub const BEFORE_ENHANCED: &str = "Before Enhanced RT + RR";

/// 1600x900 made of 1072x608 by DLSS, with rays and Ray Reconstruction, and 40 ms for each frame. Its quality is fixed: nothing is made coarser
/// when a frame takes longer.
pub const STEADY_3060: &str = "RTX 3060 · 900p · 25 FPS";
pub const BEFORE_STEADY_3060: &str = "Before RTX 3060 · 25 FPS";
/// Drawn at its full size, 1600x900, with the Series X's settings or better ones, and openNR on a picture of three quarters of the size each way:
/// 1200x676. No setting is below what the title itself takes on that console, rays included. The cap is out of the card's reach in the city.
/// Like the other it never allows the experimental model: where nobody did, it is the profile without it.
pub const STEADY_NATIVE: &str = "RTX 3060 — Native 900p — RR + RT + openNR 75%";
pub const BEFORE_STEADY_NATIVE: &str = "Before RTX 3060 · Native 900p";
/// A picture as Sony's larger console makes it: 2560x1440 made 3840x2160 by the card's own upscaler (there PSSR), with rays for light, reflections and
/// shadows. The title runs as on the Series X: it has no PlayStation settings on a PC. It is no 1:1 profile and no start for anybody: it is asked for.
pub const PS5_PRO: &str = "PS5 Pro";
const PS5_PRO_SIZE: &str = "3840x2160";
/// DLSS Quality and its like, two thirds each way, as [`LauncherConfig::upscaler_mode_to_scale`] has it.
const PS5_PRO_SCALE: f32 = 0.67;
/// What the two consoles do by themselves: their own size, upscaler, settings and rays, motion blur, depth of field and heat haze included. Nothing of the
/// launcher's is in them, and the card and the PC have no say: one file of settings for every computer.
pub const CONSOLE_S: &str = "Console Series S — Original";
pub const CONSOLE_X: &str = "Console Series X — Original";
pub const CONSOLE_PROFILES: [(&str, ConsoleTarget, &str); 2] =
    [(CONSOLE_S, ConsoleTarget::SeriesS, "1920x1080"), (CONSOLE_X, ConsoleTarget::SeriesX, "3840x2160")];

fn console_original(name: &str) -> Option<(ConsoleTarget, &'static str)> {
    CONSOLE_PROFILES.iter().find(|p| p.0 == name).map(|p| (p.1, p.2))
}
/// The frame cap of a first start: the one the game has by itself.
const START_RATE: &str = "30";
/// What there was is saved under this name when the profile for the card is taken in its place.
pub const BEFORE_START: &str = "Before the profile for this card";
/// What `Unlimited` is for Native: the highest cap its setting offers.
const NATIVE_HIGHEST_RATE: &str = "240";

/// What is fixed in a profile made for an RTX 3060.
struct Steady {
    name: &'static str,
    /// The settings there were when it was chosen for the first time are saved under this name.
    before: &'static str,
    /// Of the picture's size, as [`LauncherConfig::upscaler_mode_to_scale`] has DLSS Quality and DLAA.
    scale: f32,
    /// The frame cap, as the title's own setting has it.
    rate: &'static str,
    /// The Series X's settings, and openNR at 75 % where it is allowed.
    open_nr: bool,
}

const STEADY: [Steady; 2] = [
    Steady { name: STEADY_3060, before: BEFORE_STEADY_3060, scale: 0.67, rate: "25", open_nr: false },
    Steady { name: STEADY_NATIVE, before: BEFORE_STEADY_NATIVE, scale: 1.0, rate: "22", open_nr: true },
];

fn steady(name: &str) -> Option<&'static Steady> {
    STEADY.iter().find(|s| s.name == name)
}

/// With it textures nobody shows are kept only as far as the game stays under so many MiB of the card's memory (`LARP_PC_VRAM_AIM_MB`).
/// No picture becomes coarser for it.
pub const STEADY_VRAM_AIM_MB: u32 = 6144;

/// Whether it is the console's own look, as a new player has it.
pub fn is_console_original(name: &str) -> bool {
    [CONSOLE_S, CONSOLE_X].contains(&name)
}

/// Whether it is one of those with a frame cap for an RTX 3060.
pub fn is_steady(name: &str) -> bool {
    steady(name).is_some()
}

pub fn native_profile_size(name: &str) -> Option<&'static str> {
    NATIVE_PROFILES.iter().find_map(|&(key, size)| (key == name).then_some(size))
}

/// Description of a preset (empty for unknown or user-named profiles).
pub fn preset_description(name: &str) -> &'static str {
    if name == ENHANCED {
        return "1600x900 drawn 1:1 with hardware RT at the game's own level and DLSS Ray Reconstruction, full textures. Needs an NVIDIA RTX card with DXR 1.1 and 10 GB. Costs more than a quarter of the frame rate of 900p 1:1. Your settings before it are kept under Saved.";
    }
    if name == CONSOLE_S {
        return "The game as it is on the Xbox Series S: 1920x1080 with its own upscaler, every quality setting and ray tracing at the console's own value, motion blur, depth of field and heat haze as there. No frame generation, nothing of the launcher's. This is what a new player starts with, whatever the card.";
    }
    if name == CONSOLE_X {
        return "The game as it is on the Xbox Series X: 3840x2160 with its own upscaler, every quality setting and ray tracing at the console's own value, motion blur, depth of field and heat haze as there. No frame generation, nothing of the launcher's. Heavy: a 4K picture for a card of the console's class or better.";
    }
    if name == PS5_PRO {
        return "Close to PS5 Pro: drawn at 2560x1440 and made 3840x2160 by DLSS Quality, FSR or XeSS in place of PSSR. Ray-traced light (high), reflections and shadows, high textures and water, detail distance 150%. The sun's ray-traced shadows stay at the level that is free of glowing hair, so shadow maps are medium, not low. Runs the game's Series X settings underneath. Meant for 16 GB of video memory: very heavy for an RTX 3060. Series S or Series X brings your settings back.";
    }
    if name == STEADY_3060 {
        return "Drawn smaller (1072x608) and made 1600x900 by DLSS Quality (preset E), with hardware RT, Ray Reconstruction and full textures, capped at 25 FPS. Fixed quality, no frame generation. openNR stays off unless you already use it, then 50% and one pass. Not yet proven in long play. Your settings before it are kept under Saved.";
    }
    if name == STEADY_NATIVE {
        return "Series X settings or better, drawn at the full 1600x900 (DLAA) with hardware RT, Ray Reconstruction and openNR at 75% (1200x676, one pass). Full textures, high shadows and water, full draw distance, no frame generation. The sharpest picture and the slowest: an RTX 3060 stays well below 20 FPS in the city with both models on. openNR comes on only where you have allowed it under Components. Your settings before it are kept under Saved.";
    }
    if native_profile_size(name).is_some() {
        return "Full resolution with DLAA, full textures, the engine's own ray-traced light and high quality water. Frame generation is off.";
    }
    PRESET_ORDER.iter().find(|(n, _)| *n == name).map(|(_, d)| *d).unwrap_or("")
}

/// `settings.ini` keys that are personal preferences rather than graphics quality.
/// Built-in presets never touch them, and editing them does not switch the preset to Custom.
pub const PRESET_KEEP_INI_KEYS: &[&str] = &[
    "first_person",
    "gamma",
    "sync_interval",
    "desired_fps",
    "aim_vignette",
    "dark_edges",
    "damage_models_enabled",
    "async_compute_enabled",
    "transfer_queues_enabled",
];

fn ini_map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// Built-in graphics preset (`Low`, `Balanced`, `Medium`, `Default`, `High`, `Ultra`).
/// Only graphics fields are meaningful; display, frame generation and other system fields
/// are kept from the current config by `LauncherConfig::apply_graphics_preset`.
pub fn builtin_profile(name: &str) -> Option<SettingsProfile> {
    let base = SettingsProfile::default();
    let p = match name {
        "Low" => SettingsProfile {
            dlss_preset: "E".into(),
            upscaler_scale: 0.50,
            ray_tracing: false,
            ray_reconstruction: "off".into(),
            texture_detail: "quarter".into(),
            distant_rt_shadows: false,
            water_light: false,
            sharper_textures: false,
            ini_values: ini_map(&[
                ("draw_scale", "30%"),
                ("crowd_density", "25%"),
                ("traffic_density", "25%"),
                ("lod_scale", "0.25"),
                ("grass_lod", "0.25"),
                ("small_cull_threshold", "4"),
                ("vrs_enabled", "on"),
                ("motion_blur", "off"),
                ("depth_of_field", "off"),
                ("heat_haze", "off"),
                ("vignette", "off"),
                ("directional_shadow_quality", "low"),
                ("directional_screen_space_shadow_quality", "0"),
                ("local_shadow_quality", "low"),
                ("shadow_soft_shadows", "low"),
                ("shadow_grass_shadows", "low"),
                ("shadow_alpha_shadow_quality", "low"),
                ("shadow_alpha_tinted_shadows", "off"),
                ("shadow_long_shadows", "off"),
                ("shadow_particle_shadows", "off"),
                ("world_height_shadow_quality", "0"),
                ("volumetrics_quality", "low"),
                ("volumetrics_lighting_quality", "low"),
                ("volumetrics_raymarch_resolution_unclamped", "off"),
                ("global_illumination_quality", "low"),
                ("lighting_quality", "low"),
                ("reflection_quality", "low"),
                ("mirror_quality", "low"),
                ("ssro_sample_count", "1"),
                ("alpha_transmission", "low"),
                ("subsurface_scatter_quality", "low"),
                ("water_quality", "low"),
                ("water_lighting_quality", "low"),
                ("water_simulation_quality", "low"),
                ("water_surface_wave_sim_quality", "low"),
                ("water_tessellation_quality", "low"),
                ("water_reflection_res_x", "256"),
                ("water_reflection_res_y", "128"),
                ("water_reflection_ssr", "off"),
                ("particle_quality", "low"),
                ("tessellation", "low"),
                ("decal_quality", "low"),
                ("deepsurface_quality", "low"),
                ("pom_quality", "low"),
                ("fur_display_quality", "low"),
                ("hair_simulation_quality", "low"),
                ("hair_gpu_memory_budget", "low"),
                ("tree_quality", "low"),
                ("tree_tessellation_enabled", "off"),
                ("imposter_quality", "low"),
                ("vehicle_lod_bias", "-1"),
                ("vehicle_hd_count", "1"),
                ("texture_quality", "low"),
                ("texture_streaming_quality", "low"),
                ("ped_max_texture_quality", "low"),
                ("ped_prop_max_texture_quality", "low"),
                ("vehicle_max_texture_quality", "low"),
                ("weapon_max_texture_quality", "low"),
                ("lens_flares_screen_res_div_exponent", "4"),
                ("bvh_quality", "low"),
                ("rt_directional_shadows", "low"),
                ("rt_local_shadows", "low"),
                ("rt_lod_light_shadows", "off"),
                ("rt_dynamic_shadows", "off"),
            ]),
            ..base
        },
        "Balanced" => SettingsProfile {
            dlss_preset: "E".into(),
            upscaler_scale: 0.58,
            ray_tracing: false,
            ray_reconstruction: "off".into(),
            texture_detail: "full".into(),
            distant_rt_shadows: false,
            water_light: true,
            ini_values: ini_map(&[
                ("draw_scale", "80%"),
                ("crowd_density", "75%"),
                ("traffic_density", "75%"),
                ("directional_shadow_quality", "medium"),
                ("local_shadow_quality", "low"),
                ("shadow_soft_shadows", "low"),
                ("shadow_grass_shadows", "low"),
                ("shadow_particle_shadows", "off"),
                ("shadow_long_shadows", "off"),
                ("volumetrics_quality", "low"),
                ("volumetrics_lighting_quality", "low"),
                ("volumetrics_raymarch_resolution_unclamped", "off"),
                ("global_illumination_quality", "medium"),
                ("lighting_quality", "medium"),
                ("reflection_quality", "low"),
                ("mirror_quality", "low"),
                ("water_quality", "medium"),
                ("water_reflection_ssr", "off"),
                ("water_tessellation_quality", "low"),
                ("particle_quality", "low"),
                ("hair_simulation_quality", "low"),
                ("fur_display_quality", "low"),
                ("tessellation", "low"),
                ("tree_tessellation_enabled", "off"),
                ("lod_scale", "0.75"),
                ("grass_lod", "0.5"),
                ("small_cull_threshold", "1"),
                ("texture_quality", "high"),
                ("vrs_enabled", "on"),
                ("motion_blur", "off"),
            ]),
            ..base
        },
        "Medium" => SettingsProfile {
            dlss_preset: "E".into(),
            upscaler_scale: 0.67,
            ray_tracing: true,
            ray_reconstruction: "off".into(),
            beer_rr: false,
            path_tracing: "off".into(),
            texture_detail: "full".into(),
            distant_rt_shadows: false,
            water_light: true,
            ini_values: ini_map(&[
                ("bvh_quality", "low"),
                ("rt_directional_shadows", "low"),
                ("rt_local_shadows", "low"),
                ("rt_lod_light_shadows", "off"),
                ("rt_dynamic_shadows", "off"),
                ("directional_shadow_quality", "medium"),
                ("local_shadow_quality", "medium"),
                ("shadow_soft_shadows", "medium"),
                ("shadow_grass_shadows", "medium"),
                ("volumetrics_quality", "medium"),
                ("volumetrics_lighting_quality", "medium"),
                ("volumetrics_raymarch_resolution_unclamped", "off"),
                ("global_illumination_quality", "medium"),
                ("lighting_quality", "medium"),
                ("reflection_quality", "medium"),
                ("mirror_quality", "medium"),
                ("water_quality", "medium"),
                ("water_lighting_quality", "medium"),
                ("particle_quality", "medium"),
                ("tessellation", "medium"),
                ("hair_simulation_quality", "medium"),
                ("tree_quality", "medium"),
                ("texture_quality", "high"),
                ("draw_scale", "100%"),
                ("crowd_density", "100%"),
                ("traffic_density", "100%"),
                ("motion_blur", "off"),
            ]),
            ..base
        },
        // Clean stock console defaults: an empty `ini_values` makes `write_settings_ini()`
        // reset every known title override in settings.ini back to `default`.
        "Default" => SettingsProfile {
            dlss_preset: "default".into(),
            upscaler_scale: 0.67,
            ray_tracing: true,
            ray_reconstruction: "default".into(),
            beer_rr: false,
            path_tracing: "off".into(),
            standalone_rtao: false,
            distant_rt_shadows: true,
            water_light: true,
            sharper_textures: false,
            mip_bias: "default".into(),
            supersampling: "off".into(),
            texture_detail: "default".into(),
            ini_values: BTreeMap::new(),
            ..base
        },
        "High" => SettingsProfile {
            dlss_preset: "K".into(),
            upscaler_scale: 0.67,
            ray_tracing: true,
            ray_reconstruction: "on".into(),
            beer_rr: false,
            path_tracing: "off".into(),
            texture_detail: "full".into(),
            sharper_textures: true,
            distant_rt_shadows: true,
            water_light: true,
            ini_values: ini_map(&[
                ("bvh_quality", "high"),
                ("rt_directional_shadows", "high"),
                ("rt_local_shadows", "medium"),
                ("rt_lod_light_shadows", "on"),
                ("rt_dynamic_shadows", "on"),
                ("directional_shadow_quality", "high"),
                ("local_shadow_quality", "high"),
                ("shadow_soft_shadows", "high"),
                ("shadow_grass_shadows", "high"),
                ("shadow_alpha_shadow_quality", "high"),
                ("shadow_long_shadows", "on"),
                ("shadow_particle_shadows", "on"),
                ("volumetrics_quality", "high"),
                ("volumetrics_lighting_quality", "high"),
                ("volumetrics_raymarch_resolution_unclamped", "off"),
                ("global_illumination_quality", "high"),
                ("lighting_quality", "high"),
                ("reflection_quality", "high"),
                ("mirror_quality", "high"),
                ("ssro_sample_count", "4"),
                ("water_quality", "high"),
                ("water_lighting_quality", "high"),
                ("water_simulation_quality", "high"),
                ("water_tessellation_quality", "high"),
                ("water_reflection_ssr", "on"),
                ("particle_quality", "high"),
                ("tessellation", "high"),
                ("hair_simulation_quality", "high"),
                ("fur_display_quality", "high"),
                ("tree_quality", "high"),
                ("decal_quality", "high"),
                ("deepsurface_quality", "high"),
                ("pom_quality", "high"),
                ("texture_quality", "high"),
                ("draw_scale", "100%"),
                ("crowd_density", "100%"),
                ("traffic_density", "100%"),
                ("motion_blur", "off"),
            ]),
            ..base
        },
        "Ultra" => SettingsProfile {
            dlss_preset: "K".into(),
            upscaler_scale: 0.77,
            ray_tracing: true,
            ray_reconstruction: "on".into(),
            beer_rr: false,
            path_tracing: "off".into(),
            texture_detail: "full".into(),
            sharper_textures: true,
            distant_rt_shadows: true,
            water_light: true,
            ini_values: ini_map(&[
                ("bvh_quality", "ultra"),
                ("rt_directional_shadows", "ultra"),
                ("rt_local_shadows", "ultra"),
                ("rt_lod_light_shadows", "on"),
                ("rt_dynamic_shadows", "on"),
                ("directional_shadow_quality", "ultra"),
                ("directional_screen_space_shadow_quality", "3"),
                ("local_shadow_quality", "ultra"),
                ("shadow_soft_shadows", "ultra"),
                ("shadow_grass_shadows", "ultra"),
                ("shadow_alpha_shadow_quality", "ultra"),
                ("shadow_alpha_tinted_shadows", "on"),
                ("shadow_long_shadows", "on"),
                ("shadow_particle_shadows", "on"),
                ("world_height_shadow_quality", "3"),
                ("volumetrics_quality", "ultra"),
                ("volumetrics_lighting_quality", "ultra"),
                ("global_illumination_quality", "ultra"),
                ("lighting_quality", "ultra"),
                ("reflection_quality", "ultra"),
                ("mirror_quality", "ultra"),
                ("ssro_sample_count", "8"),
                ("alpha_transmission", "ultra"),
                ("subsurface_scatter_quality", "ultra"),
                ("water_quality", "ultra"),
                ("water_lighting_quality", "ultra"),
                ("water_simulation_quality", "ultra"),
                ("water_surface_wave_sim_quality", "ultra"),
                ("water_tessellation_quality", "ultra"),
                ("water_reflection_res_x", "2048"),
                ("water_reflection_res_y", "1024"),
                ("water_reflection_ssr", "on"),
                ("particle_quality", "ultra"),
                ("tessellation", "ultra"),
                ("decal_quality", "ultra"),
                ("deepsurface_quality", "ultra"),
                ("pom_quality", "ultra"),
                ("fur_display_quality", "ultra"),
                ("hair_simulation_quality", "ultra"),
                ("hair_gpu_memory_budget", "ultra"),
                ("tree_quality", "ultra"),
                ("tree_tessellation_enabled", "on"),
                ("imposter_quality", "ultra"),
                ("vehicle_hd_count", "8"),
                ("texture_quality", "ultra"),
                ("texture_streaming_quality", "ultra"),
                ("ped_max_texture_quality", "ultra"),
                ("ped_prop_max_texture_quality", "ultra"),
                ("vehicle_max_texture_quality", "ultra"),
                ("weapon_max_texture_quality", "ultra"),
                ("draw_scale", "125%"),
                ("crowd_density", "125%"),
                ("traffic_density", "125%"),
                ("lod_scale", "1.5"),
                ("grass_lod", "1.5"),
                ("small_cull_threshold", "0"),
                ("motion_blur", "off"),
            ]),
            ..base
        },
        _ => return None,
    };
    Some(p)
}

/// Real-time SDR & HDR10/scRGB color grading + native HDR display calibration.
/// Synced 100% bidirectionally with `settings.ini` (`[color]`) and in-game F10.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorConfig {
    pub enabled: bool,
    pub exposure: f32,        // -2.0 ..= 2.0 EV (default 0.0)
    pub brightness: f32,      // -0.5 ..= 0.5 (default 0.0)
    pub contrast: f32,        // 0.5 ..= 2.0 (default 1.0)
    pub gamma: f32,           // 0.5 ..= 2.0 (default 1.0)
    pub shadows: f32,         // -0.5 ..= 1.0 (default 0.0)
    pub highlights: f32,      // -0.5 ..= 1.0 (default 0.0)
    pub black_level: f32,     // -0.2 ..= 0.2 (default 0.0)
    pub saturation: f32,      // 0.0 ..= 2.0 (default 1.0)
    pub vibrance: f32,        // -1.0 ..= 1.0 (default 0.0)
    pub temperature: f32,     // -1.0 ..= 1.0 (default 0.0)
    pub tint: f32,            // -1.0 ..= 1.0 (default 0.0)
    pub red_gain: f32,        // 0.5 ..= 1.5 (default 1.0)
    pub green_gain: f32,      // 0.5 ..= 1.5 (default 1.0)
    pub blue_gain: f32,       // 0.5 ..= 1.5 (default 1.0)
    pub clarity: f32,         // 0.0 ..= 1.0 (default 0.0)
    pub hdr_knee: f32,        // 0.0 ..= 1.0 (default 0.0)
    // Native HDR10 title & HUD calibration (live via settings.ini)
    pub hdr_peak_brightness: u32, // 400 ..= 4000 nits (default 1000)
    pub hdr_black_level: u32,     // 0 ..= 100 (default 50)
    pub hdr_brightness: u32,      // 0 ..= 100 (default 50)
    pub hdr_paper_white: u32,     // 80 ..= 500 nits (default 150)
}

impl Default for ColorConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            exposure: 0.0,
            brightness: 0.0,
            contrast: 1.0,
            gamma: 1.0,
            shadows: 0.0,
            highlights: 0.0,
            black_level: 0.0,
            saturation: 1.0,
            vibrance: 0.0,
            temperature: 0.0,
            tint: 0.0,
            red_gain: 1.0,
            green_gain: 1.0,
            blue_gain: 1.0,
            clarity: 0.0,
            hdr_knee: 0.0,
            hdr_peak_brightness: 1000,
            hdr_black_level: 50,
            hdr_brightness: 50,
            hdr_paper_white: 150,
        }
    }
}

impl ColorConfig {
    pub fn apply_preset(&mut self, name: &str) {
        let hdr_peak = self.hdr_peak_brightness;
        let hdr_black = self.hdr_black_level;
        let hdr_bright = self.hdr_brightness;
        let hdr_pw = self.hdr_paper_white;
        *self = Self::default();
        self.hdr_peak_brightness = hdr_peak;
        self.hdr_black_level = hdr_black;
        self.hdr_brightness = hdr_bright;
        self.hdr_paper_white = hdr_pw;
        match name {
            "Default" => {
                self.enabled = false;
            }
            "Vivid Daylight" => {
                self.enabled = true;
                self.exposure = 0.25;
                self.shadows = 0.40;
                self.highlights = -0.10;
                self.contrast = 1.08;
                self.gamma = 1.06;
                self.saturation = 1.18;
                self.vibrance = 0.28;
                self.clarity = 0.25;
            }
            "Shadow Boost" => {
                self.enabled = true;
                self.exposure = 0.20;
                self.shadows = 0.60;
                self.gamma = 1.12;
                self.black_level = 0.02;
                self.highlights = -0.15;
                self.vibrance = 0.15;
            }
            "Natural Pop" => {
                self.enabled = true;
                self.shadows = 0.22;
                self.contrast = 1.06;
                self.saturation = 1.10;
                self.vibrance = 0.22;
                self.clarity = 0.18;
            }
            "Cinematic" => {
                self.enabled = true;
                self.contrast = 1.16;
                self.black_level = -0.03;
                self.shadows = 0.12;
                self.highlights = -0.15;
                self.saturation = 1.06;
                self.vibrance = 0.15;
                self.temperature = 0.10;
                self.clarity = 0.30;
            }
            "Warm Sunset" => {
                self.enabled = true;
                self.exposure = 0.15;
                self.shadows = 0.28;
                self.temperature = 0.28;
                self.tint = 0.04;
                self.saturation = 1.15;
                self.vibrance = 0.25;
                self.clarity = 0.20;
            }
            _ => {}
        }
    }

    pub fn is_any_modified(&self) -> bool {
        let d = Self::default();
        self.enabled
            || (self.exposure - d.exposure).abs() > 0.005
            || (self.brightness - d.brightness).abs() > 0.005
            || (self.contrast - d.contrast).abs() > 0.005
            || (self.gamma - d.gamma).abs() > 0.005
            || (self.shadows - d.shadows).abs() > 0.005
            || (self.highlights - d.highlights).abs() > 0.005
            || (self.black_level - d.black_level).abs() > 0.005
            || (self.saturation - d.saturation).abs() > 0.005
            || (self.vibrance - d.vibrance).abs() > 0.005
            || (self.temperature - d.temperature).abs() > 0.005
            || (self.tint - d.tint).abs() > 0.005
            || (self.red_gain - d.red_gain).abs() > 0.005
            || (self.green_gain - d.green_gain).abs() > 0.005
            || (self.blue_gain - d.blue_gain).abs() > 0.005
            || (self.clarity - d.clarity).abs() > 0.005
            || (self.hdr_knee - d.hdr_knee).abs() > 0.005
            || self.hdr_peak_brightness != d.hdr_peak_brightness
            || self.hdr_black_level != d.hdr_black_level
            || self.hdr_brightness != d.hdr_brightness
            || self.hdr_paper_white != d.hdr_paper_white
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default = "LauncherConfig::of_old_files")]
pub struct LauncherConfig {
    /// Nobody has chosen anything yet: there was neither a file of the launcher's nor the game's settings. ([`LauncherConfig::default`])
    #[serde(skip)]
    pub fresh: bool,
    #[serde(skip)]
    pub adapter_luid: Option<u64>,
    #[serde(skip)]
    pub frame_table: Option<PathBuf>,
    #[serde(skip)]
    pub ngx_report: Option<PathBuf>,
    #[serde(skip)]
    pub direct_nr: bool,
    #[serde(skip)]
    pub selected_rtx: Option<crate::runner::RtxGen>,
    #[serde(skip)]
    pub selected_vendor: Option<u32>,
    /// For which kind of card the shader pack is to be ([`crate::gpu::Card::pack`]).
    #[serde(skip)]
    pub selected_pack: Option<String>,
    /// Last native NGX result, keyed by GPU model, driver and exact signed model digest.
    pub last_ngx: Option<[String; 4]>,
    /// Opt-in only. A new card, driver or component requires a new choice.
    pub open_nr_binding: Option<[String; 3]>,
    pub last_open_nr: Option<[String; 3]>,
    /// Last completed measurements on this adapter. No local paths in the saved data.
    pub component_runs: Option<crate::gpu::SavedRuns>,
    #[serde(skip)]
    pub open_nr_result: Option<PathBuf>,
    pub components_english: bool,
    pub int8_auto_opt_in: bool,
    pub amd_antilag: bool,
    pub rdna_compat: bool,
    /// OptiScaler-F5 beside the game for each start, with its Neural Rendering in the place of the engine's own ([`crate::f5`]). Off by default.
    #[serde(default)]
    pub optiscaler_f5: bool,
    pub games: Vec<GameEntry>,
    pub selected_game: usize,
    pub console: ConsoleTarget,
    pub active_profile: String,
    pub custom_profiles: BTreeMap<String, SettingsProfile>,
    /// Auto-saved `Custom` graphics preset (updated on every manual or in-game F10 graphics edit)
    #[serde(default)]
    pub custom_preset: Option<SettingsProfile>,
    /// The frame cap there was before [`STEADY_3060`] brought its own. It comes back with the next preset.
    #[serde(default)]
    pub rate_before: Option<String>,
    /// The console there was before [`STEADY_NATIVE`] chose the Series X.
    pub console_before: Option<ConsoleTarget>,
    /// The profile and the settings there were before [`PS5_PRO`], for the way back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_ps5_pro: Option<(String, SettingsProfile)>,

    // Display & Upscaling (CONGAC_* / settings.ini)
    pub resolution: String,        // "default", "1280x720", "1920x1080", "2560x1440", "3840x2160", 16:10 sizes
    pub display_mode: String,      // "default", "borderless", "windowed"
    pub hdr: String,               // "default", "off", "on", "renodx"
    pub frame_rate: String,        // menu choices in FRAME_RATE_OPTS
    pub upscaler: String,          // "default", "off", "dlss", "fsr", "xess", "anr"
    pub dlss_preset: String,       // "default", "E", "M", "K", "J", "C"
    pub upscaler_scale: f32,       // 0.33 ..= 1.00
    pub sharpening: f32,           // 0.0 ..= 1.0
    pub upscaler_sharpener: String,// "default", "rcas", "cas"
    #[serde(default = "default_true")]
    pub ray_tracing: bool,         // Master RT toggle (default: true); false overrides all RT settings off in-game
    pub ray_reconstruction: String,// "default", "off", "on"
    pub frame_generation: String,  // "default", "off", "2x", "3x", "4x"
    pub frame_generator: String,   // "default", "fsr", "dlss", "xess"
    pub mfg_unlocker: bool,        // CONGAC_MFG_UNLOCKER + CONGAC_FG_BACKEND=streamline when DLSS
    pub reflex: String,            // "default", "off", "on", "boost"
    #[serde(default)]
    pub simulation_fix: bool,      // Surgical low-FPS dt-clamp fix (66.67 ms -> 150 ms)
    #[serde(default)]
    pub frame_warp: bool,          // NVIDIA Reflex 2 Frame Warp (nvngx_latewarp.dll, synced with settings.ini & F10)
    #[serde(default = "default_true")]
    pub frame_warp_with_fg: bool,  // CONGAC_FRAME_WARP_WITH_FG (experimental warp alongside DLSS FG)
    #[serde(default = "default_fw_lookahead")]
    pub frame_warp_lookahead: f32, // CONGAC_FRAME_WARP_LOOKAHEAD (0.0 ..= 1.0 velocity projection)
    #[serde(default = "default_fw_max_deg")]
    pub frame_warp_max_deg: f32,   // CONGAC_FRAME_WARP_MAX_DEG (0.5 ..= 8.0, 1.9 keeps clean single-pass gather)
    #[serde(default)]
    pub frame_warp_input_delay_ms: f32, // CONGAC_FRAME_WARP_INPUT_DELAY_MS (0.0 ..= 25.0 ms)
    pub texture_detail: String,    // "default", "full", "1 level down", "2 levels down"
    pub perf_overlay: bool,
    pub compact_perf_overlay: bool,
    #[serde(default)]
    pub steady_indirect_light: bool, // LARP_STEADY_INDIRECT_LIGHT
    pub extended_shadows: bool,

    // Internal CPU / GPU / Shaders (CONGAC_* env vars)
    pub cpu_cores: u32,            // 0 = auto, else CONGAC_CORES
    pub subrender_workers: String, // "default", "5", "6", "7", "8" (CONGAC_SUBRENDER_WORKERS)
    pub stall_s: String,           // "off", "1", "2", "5"
    pub async_submit: bool,        // CONGAC_ASYNC_SUBMIT
    pub heapfeed_coalesce: bool,   // CONGAC_HEAPFEED_COALESCE
    pub copy_on_graphics: bool,    // CONGAC_COPY_ON_GRAPHICS
    pub one_queue: bool,           // CONGAC_ONE_QUEUE
    pub alias_share: bool,         // CONGAC_ALIAS_SHARE
    pub warp_renderer: bool,       // CONGAC_WARP

    pub pipeline_wait_ms: u32,     // CONGAC_PIPELINE_WAIT_MS
    pub pipeline_wait_all: bool,   // CONGAC_PIPELINE_WAIT_ALL
    pub pipeline_lasting_ms: u32,  // CONGAC_PIPELINE_LASTING_MS
    pub shader_opt: String,        // "default", "0", "1", "2", "3"
    #[serde(default = "default_auto")]
    pub shader_compile_cpu: String,// "auto", "quarter", "half", "full" -> CONGAC_PIPELINE_WORKERS
    pub shader_loop_limit: String, // "default" or number
    pub dxil_compiler: bool,       // CONGAC_DXIL
    pub shader_save: bool,         // CONGAC_SHADER_SAVE
    pub skip_pipelines: bool,      // CONGAC_SKIP_PIPELINES

    // Diagnostics & Debug
    pub show_console: bool,        // false = hidden console + quiet/no-debug CPU-saving mode
    pub log_level: String,         // "error", "warn", "info", "debug", "trace"
    pub card_times: bool,          // CONGAC_CARD_TIMES
    pub gpu_timing: bool,          // CONGAC_GPU_TIMING
    pub d3d12_debug: bool,         // CONGAC_D3D12_DEBUG
    pub d3d12_dred: bool,          // CONGAC_D3D12_DRED
    pub d3d12_gbv: bool,           // CONGAC_D3D12_GBV
    pub pix_capture: bool,         // CONGAC_PIX
    pub aftermath: bool,           // CONGAC_AFTERMATH
    pub tracy_fine: bool,          // CONGAC_TRACY_FINE
    pub heap_check: bool,          // CONGAC_HEAP_CHECK

    // Paths
    pub larp_exe: String,
    pub data_dir: String,
    pub cache_dir: String,
    pub temp_dir: String,
    pub shader_replace_dir: String,
    pub dlss_path: String,
    pub fsr_path: String,
    pub input_script: String,

    // All settings.ini key -> value overrides ("default" omits override)
    pub ini_values: BTreeMap<String, String>,

    // Controls (KB+M, controller presets, sensitivity scalers & controls.ini)
    pub controls: ControlsConfig,

    // Native NVIDIA Driver Profile (applied via congac.exe nv-profile using NVAPI DRS)
    pub nv_profile: NvProfileConfig,

    // Real-time SDR & HDR color grading + native HDR calibration (live synced with settings.ini)
    #[serde(default)]
    pub color: ColorConfig,

    // Automatic GitHub release update checks on launcher startup
    #[serde(default = "default_true")]
    pub check_updates_on_startup: bool,

    // Suppress the RTX "use DLSS Frame Gen instead of FSR" recommendation popup
    #[serde(default)]
    pub suppress_rtx_fsr_alert: bool,

    // Native PC Renderer (direct D3D12 native engine, default on ReBAR GPUs since v2.1.0; Classic deprecated for 3.0)
    #[serde(default = "default_true")]
    pub native_renderer: bool,

    // Tracks whether the user explicitly chose Native or Classic (used so RTX 20-series stays Classic by default)
    #[serde(default)]
    pub renderer_user_chosen: bool,

    // Dismiss the Classic renderer deprecation / ReBAR notice banner on the Play page
    #[serde(default)]
    pub classic_deprecation_dismissed: bool,

    // Skip the "precompile shaders before launch" prompt when shaders are not yet compiled
    #[serde(default)]
    pub suppress_precompile_prompt: bool,

    // Tracks whether the Congac NVIDIA DRS driver profile has been applied
    #[serde(default)]
    pub nv_profile_applied: bool,

    // Skip the first-launch "Apply NVIDIA Driver Profile" prompt
    #[serde(default)]
    pub suppress_nv_profile_prompt: bool,

    // Which edition of the 1:1 presets this configuration last got (0: from before 2.3.4), see NATIVE_EDITION
    #[serde(default)]
    pub native_edition: u32,

    // v2.2.0 picture, ray tracing, HUD and engine options (synced with settings.ini)
    pub yellow_filter: String,        // "100%", "75%", "50%", "25%", "0%"
    pub aspect_ratio: String,         // "16:9", "16:10", "21:9", "32:9", "4:3"
    pub ultrawide: bool,              // CONGAC_ULTRAWIDE / LARP_ULTRAWIDE
    pub dlss_int8_mode: String,       // "auto", "off", "auto-int8", "auto-perf", "m-int8", "m-perf"
    pub beer_rr: bool,                // Max Ray Tracing (Beer RR)
    pub rr_preset: String,            // "auto", "d", "e", "f"
    pub path_tracing: String,         // "off", "lite", "full"
    pub standalone_rtao: bool,
    pub distant_rt_shadows: bool,
    pub water_light: bool,
    pub sharper_textures: bool,
    pub mip_bias: String,             // "default", "stable", "auto", "auto-soft", "off", "-1", "-0.5"
    pub hud_placement: String,        // "centered", "screen edges"
    pub hud_scale: String,            // "50%", "75%", "100%", "125%", "150%"
    pub pause_bars: bool,
    pub cutscene_bars: bool,
    pub supersampling: String,        // "off", "1.25", "1.5", "2"
    pub stretch: bool,
    pub pace: String,                 // "off", "auto", "1", "2", "4"
    pub skip_intro: String,           // "off", "on", "all"
    pub skip_start: bool,
    pub job_wake: bool,
    pub update_first: String,         // "off", "above normal", "highest"
    pub vram_guard: bool,
    pub xess_even: bool,
    pub native_shared_fallback: bool, // LARP_PC_RENDER_SHARED=1 (Win10 / no-ReBAR opt-in)
    pub native_output_for_screen: bool, // LARP_PC_OUTPUT_FOR_SCREEN: DLSS/RR makes the monitor's size of a smaller Resolution
    pub native_quit: bool,            // CONGAC_NATIVE_QUIT
    pub native_quit_skip_confirm: bool, // CONGAC_NATIVE_QUIT_SKIP_CONFIRM
    pub xess_path: String,            // CONGAC_XESS_PATH / LARP_XESS_PATH
}

/// What a new player starts with on any computer: [`CONSOLE_S`]. Profiles for a card are offered and never taken by themselves
/// ([`LauncherConfig::take_profile_for`]).
impl Default for LauncherConfig {
    fn default() -> Self {
        let mut cfg = Self::of_old_files();
        cfg.set_console_original(CONSOLE_S);
        cfg
    }
}

impl LauncherConfig {
    /// What a file means that does not name a value, and what the launcher itself started with up to 2.4.4: 1280x720, Series S, no rays, under the name of
    /// Custom. It has to stay what it was, or an old file would change without its player.
    pub fn of_old_files() -> Self {
        let games = Vec::new();

        let mut ini_values = BTreeMap::new();
        ini_values.insert("bvh_quality".into(), "low".into());
        ini_values.insert("rt_directional_shadows".into(), "low".into());
        ini_values.insert("rt_local_shadows".into(), "low".into());
        ini_values.insert("rt_lod_light_shadows".into(), "off".into());
        ini_values.insert("rt_dynamic_shadows".into(), "off".into());

        Self {
            fresh: false,
            before_ps5_pro: None, adapter_luid: None, selected_rtx: None, selected_vendor: None, selected_pack: None, frame_table: None, ngx_report: None, direct_nr: false, last_ngx: None,
            open_nr_binding: None, last_open_nr: None, component_runs: None, open_nr_result: None, components_english: true, int8_auto_opt_in: false, amd_antilag: false, rdna_compat: false, optiscaler_f5: false,
            games,
            selected_game: 0,
            console: ConsoleTarget::SeriesS,
            active_profile: "Custom".into(),
            custom_profiles: BTreeMap::new(),
            custom_preset: None,
            rate_before: None,
            console_before: None,

            resolution: "1280x720".into(),
            display_mode: "default".into(),
            hdr: "default".into(),
            frame_rate: "48".into(),
            upscaler: "off".into(),
            dlss_preset: "E".into(),
            upscaler_scale: 0.50,
            sharpening: 0.2,
            upscaler_sharpener: "default".into(),
            ray_tracing: false,
            ray_reconstruction: "off".into(),
            frame_generation: "off".into(),
            frame_generator: "dlss".into(),
            mfg_unlocker: false,
            reflex: "on".into(),
            simulation_fix: false,
            frame_warp: false,
            frame_warp_with_fg: true,
            frame_warp_lookahead: 0.50,
            frame_warp_max_deg: 1.9,
            frame_warp_input_delay_ms: 0.0,
            texture_detail: "default".into(),
            perf_overlay: true,
            compact_perf_overlay: false,
            steady_indirect_light: false,
            extended_shadows: false,

            cpu_cores: 0,
            subrender_workers: "default".into(),
            stall_s: "1".into(),
            async_submit: true,
            heapfeed_coalesce: true,
            copy_on_graphics: false,
            one_queue: false,
            alias_share: true,
            warp_renderer: false,

            pipeline_wait_ms: 16,
            pipeline_wait_all: false,
            pipeline_lasting_ms: 5000,
            shader_opt: "default".into(),
            shader_compile_cpu: "auto".into(),
            shader_loop_limit: "default".into(),
            dxil_compiler: false,
            shader_save: false,
            skip_pipelines: false,

            show_console: false,
            log_level: "info".into(),
            card_times: false,
            gpu_timing: false,
            d3d12_debug: false,
            d3d12_dred: false,
            d3d12_gbv: false,
            pix_capture: false,
            aftermath: false,
            tracy_fine: false,
            heap_check: false,

            larp_exe: r".\congac.exe".into(),
            data_dir: r".\data".into(),
            cache_dir: r".\cache".into(),
            temp_dir: r".\tmp".into(),
            shader_replace_dir: r".\shader-replace".into(),
            dlss_path: r".\sdk\dlss".into(),
            fsr_path: r".\sdk\fsr".into(),
            input_script: String::new(),

            ini_values,
            controls: ControlsConfig::default(),
            nv_profile: NvProfileConfig::default(),
            color: ColorConfig::default(),
            check_updates_on_startup: true,
            suppress_rtx_fsr_alert: false,
            native_renderer: true,
            renderer_user_chosen: false,
            classic_deprecation_dismissed: false,
            suppress_precompile_prompt: false,
            nv_profile_applied: false,
            suppress_nv_profile_prompt: false,
            native_edition: NATIVE_EDITION,

            yellow_filter: "100%".into(),
            aspect_ratio: "16:9".into(),
            ultrawide: false,
            dlss_int8_mode: "auto".into(),
            beer_rr: false,
            rr_preset: "auto".into(),
            path_tracing: "off".into(),
            standalone_rtao: false,
            distant_rt_shadows: true,
            water_light: true,
            sharper_textures: false,
            mip_bias: "default".into(),
            hud_placement: "centered".into(),
            hud_scale: "100%".into(),
            pause_bars: true,
            cutscene_bars: true,
            supersampling: "off".into(),
            stretch: false,
            pace: "off".into(),
            skip_intro: "off".into(),
            skip_start: false,
            job_wake: true,
            update_first: "off".into(),
            vram_guard: true,
            xess_even: true,
            native_shared_fallback: false,
            native_output_for_screen: false,
            native_quit: true,
            native_quit_skip_confirm: false,
            xess_path: r".\sdk\xess".into(),
        }
    }
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Resolves relative portable paths (e.g. `.\data`, `.\congac.exe`) against the launcher's own folder.
pub fn resolve_path(raw: &str) -> PathBuf {
    let p = Path::new(raw);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        exe_dir().join(p)
    }
}

/// Congac Native PC Controls, built in: `bin\congac_controls.dll`.
pub const JF_CONTROLS_DLL: &str = r".\bin\congac_controls.dll";
/// The user-mod copy older releases shipped, used only where the built-in one is absent.
pub const JF_CONTROLS_LEGACY_DLL: &str = r".\mods\native_input.dll";
/// Where Congac Native PC Controls keeps its settings (passed as `CONGAC_PC_CONTROLS_DIR`), as it always has.
pub const JF_CONTROLS_DIR: &str = r".\mods\native-input";

/// The Congac Native PC Controls DLL that is there: `bin\congac_controls.dll`, else the legacy `mods\native_input.dll`.
pub fn jf_controls_dll() -> Option<PathBuf> {
    [JF_CONTROLS_DLL, JF_CONTROLS_LEGACY_DLL].into_iter().map(resolve_path).find(|p| p.is_file())
}

/// Whether `file_name` in `mods\` is Congac Native PC Controls (built in, never a user mod).
pub fn is_jf_controls_file(file_name: &str) -> bool {
    let low = file_name.to_ascii_lowercase();
    let low = low.trim_end_matches(".disabled");
    low == "native_input.dll" || low == "congac_controls.dll"
}


fn is_function_key(key: &str) -> bool {
    key.strip_prefix('F')
        .and_then(|n| n.parse::<u32>().ok())
        .is_some_and(|n| (1..=12).contains(&n))
}

fn set_if_diff<T: PartialEq>(field: &mut T, v: T) -> bool {
    if *field != v {
        *field = v;
        true
    } else {
        false
    }
}

fn set_steer_mode(field: &mut String, raw: &str) -> bool {
    let l = raw.trim().to_ascii_lowercase();
    if matches!(l.as_str(), "camera" | "vehicle") && *field != l {
        *field = l;
        true
    } else {
        false
    }
}

/// Formats a float with at most `decimals` places, trimming trailing zeros.
fn trim_float(v: f32, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".to_string() } else { s.to_string() }
}

/// Iterates `key = value` pairs of a simple INI file (comments and section headers skipped).
fn ini_pairs(txt: &str) -> Vec<(String, String)> {
    txt.lines()
        .filter_map(|line| {
            let t = line.trim();
            if t.is_empty() || t.starts_with(';') || t.starts_with('#') || t.starts_with('[') {
                return None;
            }
            let (k, v) = t.split_once('=')?;
            let v = v.split([';', '#']).next().unwrap_or("").trim();
            Some((k.trim().to_string(), v.to_string()))
        })
        .collect()
}

/// Replaces the given keys (case-insensitive) in an INI file in place and appends any that are
/// missing, preserving all other keys, comments, sections and ordering.
fn merge_ini_file(path: &Path, values: &[(&str, String)]) -> Result<(), String> {
    let existing = fs::read_to_string(path).unwrap_or_default();
    let mut out = String::with_capacity(existing.len() + 512);
    let mut written = vec![false; values.len()];
    for line in existing.lines() {
        let t = line.trim();
        // native_input.dll only understands `#` comments; a `;` line (older launcher builds wrote
        // `; Written by Congac Launcher ...` on line 1) breaks its parser and disables all input.
        // Self-heal by rewriting every `;` comment line as a `#` comment.
        if let Some(rest) = t.strip_prefix(';') {
            out.push('#');
            out.push_str(rest);
            out.push_str("\r\n");
            continue;
        }
        if !t.is_empty() && !t.starts_with('#') && !t.starts_with('[') {
            if let Some((k, _)) = t.split_once('=') {
                let k = k.trim();
                if let Some(idx) = values.iter().position(|(name, _)| name.eq_ignore_ascii_case(k)) {
                    if !written[idx] {
                        written[idx] = true;
                        out.push_str(&format!("{} = {}\r\n", values[idx].0, values[idx].1));
                    }
                    continue;
                }
            }
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    if existing.is_empty() {
        out.push_str("# Written by Congac Launcher -> Controls (JF PC Native Controls)\r\n");
    }
    for (idx, (k, v)) in values.iter().enumerate() {
        if !written[idx] {
            out.push_str(&format!("{k} = {v}\r\n"));
        }
    }
    if out == existing {
        return Ok(());
    }
    let tmp = path.with_extension("ini.tmp");
    if fs::write(&tmp, &out).is_ok() && fs::rename(&tmp, path).is_ok() {
        Ok(())
    } else {
        let _ = fs::remove_file(&tmp);
        fs::write(path, out).map_err(|e| e.to_string())
    }
}

pub fn config_path() -> PathBuf {
    exe_dir().join("congac-config.json")
}

/// Inspects an Xbox game executable path, infers display name, and locates `xbs_logo_480.png` (or `.jpg`).
pub fn make_game_entry(exe_path: &Path, known_title_id: Option<&str>) -> GameEntry {
    let dir = exe_path.parent().unwrap_or_else(|| Path::new("."));
    let folder_name = dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Xbox Title");

    let name = detect_display_name(dir).unwrap_or_else(|| {
        if folder_name.eq_ignore_ascii_case("Content") || folder_name.eq_ignore_ascii_case("Game") {
            "Title".to_string()
        } else {
            folder_name.replace('_', " ")
        }
    });

    let thumb_path = find_xbs_logo(dir).map(|p| p.to_string_lossy().into_owned());
    let splash_path = find_xbs_splash(dir).map(|p| p.to_string_lossy().into_owned());
    let title_id = known_title_id
        .map(str::to_string)
        .unwrap_or_else(|| detect_title_id(dir).unwrap_or_else(|| "7952987A".into()));

    GameEntry {
        name,
        exe_path: exe_path.to_string_lossy().into_owned(),
        title_id,
        thumb_path,
        splash_path,
    }
}

pub fn detect_display_name(dir: &Path) -> Option<String> {
    let manifest = ["appxmanifest.xml", "AppxManifest.xml"]
        .iter()
        .map(|f| dir.join(f))
        .find(|p| p.exists())?;
    let text = fs::read_to_string(manifest).ok()?;

    // Prefer <DisplayName>...</DisplayName> inside <Properties>
    if let Some(s) = text.find("<DisplayName>") {
        let rest = &text[s + "<DisplayName>".len()..];
        if let Some(e) = rest.find("</DisplayName>") {
            let val = rest[..e].trim();
            if !val.is_empty() && !val.starts_with("ms-resource:") {
                return Some(val.to_string());
            }
        }
    }
    // Fallback: DisplayName="..." attribute on <uap:VisualElements ...>
    if let Some(s) = text.find("DisplayName=\"") {
        let rest = &text[s + "DisplayName=\"".len()..];
        if let Some(e) = rest.find('"') {
            let val = rest[..e].trim();
            if !val.is_empty() && !val.starts_with("ms-resource:") {
                return Some(val.to_string());
            }
        }
    }
    None
}

pub fn find_xbs_splash(dir: &Path) -> Option<PathBuf> {
    // Check appxmanifest.xml <uap:SplashScreen Image="..." /> first
    if let Some(manifest) = ["appxmanifest.xml", "AppxManifest.xml"]
        .iter()
        .map(|f| dir.join(f))
        .find(|p| p.exists())
    {
        if let Ok(text) = fs::read_to_string(manifest) {
            if let Some(s) = text.find("SplashScreen") {
                let rest = &text[s..];
                if let Some(img_idx) = rest.find("Image=\"") {
                    let after = &rest[img_idx + "Image=\"".len()..];
                    if let Some(end) = after.find('"') {
                        let rel = after[..end].trim();
                        let p = dir.join(rel);
                        if p.exists() {
                            return Some(p);
                        }
                    }
                }
            }
        }
    }
    let candidates = [
        "xbs_splash.png",
        "xbs_splash.jpg",
        "xbs_splash.jpeg",
        "Assets\\xbs_splash.png",
        "assets\\xbs_splash.png",
    ];
    for rel in candidates {
        let p = dir.join(rel);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

pub fn find_xbs_logo(dir: &Path) -> Option<PathBuf> {
    let candidates = [
        "xbs_logo_480.png",
        "xbs_logo_480.jpg",
        "xbs_logo_480.jpeg",
        "Assets\\xbs_logo_480.png",
        "assets\\xbs_logo_480.png",
        "Image\\xbs_logo_480.png",
    ];
    for rel in candidates {
        let p = dir.join(rel);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn detect_title_id(dir: &Path) -> Option<String> {
    let cfg = dir.join("MicrosoftGame.config");
    let text = fs::read_to_string(cfg).ok()?;
    let start = text.find("<TitleId>")? + "<TitleId>".len();
    let end = text[start..].find("</TitleId>")? + start;
    let id = text[start..end].trim();
    if !id.is_empty() {
        Some(id.to_string())
    } else {
        None
    }
}

impl LauncherConfig {
    pub fn load() -> Self {
        let mut cfg = Self::read_at(&config_path());
        // (The game has been played without this file: its settings are somebody's, and no start of ours is to take their place.)
        if cfg.fresh && cfg.settings_ini_path().is_file() {
            cfg = Self::of_old_files();
        }
        cfg.refresh_game_metadata();
        cfg.load_settings_ini();
        cfg.load_bindings_ini();
        cfg.load_jf_ini();
        cfg.migrate_active_profile();
        cfg
    }

    /// The launcher's file as it is, and a start of its own where there is none. One that cannot be understood is kept beside it: the next save would be the
    /// end of everything in it.
    fn read_at(p: &Path) -> Self {
        match fs::read_to_string(p) {
            Ok(raw) => serde_json::from_str::<LauncherConfig>(&raw).unwrap_or_else(|_| {
                let kept = p.with_extension("json.unreadable");
                if !kept.exists() {
                    let _ = fs::copy(p, &kept);
                }
                Self::of_old_files()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self { fresh: true, ..Self::default() },
            Err(_) => Self::of_old_files(),
        }
    }

    /// The profile that suits a card, for a player who asks for it. Each name says what it is, [`Self::what_is_on`] says it in full, and why it is
    /// not [`ENHANCED`] is [`crate::gpu::Card::lacks_for_enhanced`]. Controls, games and folders stay.
    fn start_on(&mut self, card: Option<&crate::gpu::Card>, ram_gib: u32) {
        let (name, size) = match card {
            Some(c) => c.suits(),
            None => ("Balanced", "1280x720"),
        };
        let of = if name == ENHANCED { Self::enhanced() } else { Self::of_old_files() };
        self.fresh = false;
        (self.rate_before, self.console_before) = (None, None);
        // (Nothing of what there was before is to stay behind.)
        self.apply_profile(name, of.capture_profile());
        self.resolution = size.into();
        self.frame_rate = START_RATE.into();
        // The larger console's settings want its memory too.
        self.console = if name == ENHANCED && ram_gib >= 24 { ConsoleTarget::SeriesX } else { ConsoleTarget::SeriesS };
        if name != ENHANCED {
            self.upscaler = card.map_or("off", |c| c.own_upscaler()).into();
            self.apply_graphics_preset(name);
        }
    }

    /// [`ENHANCED`] on its own, with the larger console's settings and 30 frames a second.
    fn enhanced() -> Self {
        let mut cfg = Self::of_old_files();
        cfg.console = ConsoleTarget::SeriesX;
        cfg.frame_rate = START_RATE.into();
        cfg.set_native_quality("1600x900", true);
        cfg.active_profile = ENHANCED.into();
        cfg
    }

    /// One of [`CONSOLE_PROFILES`]: every setting of the picture at the title's own value for that console. (`off`: the title's own upscaler.)
    fn set_console_original(&mut self, name: &str) {
        let Some((console, size)) = console_original(name) else { return };
        let stock = builtin_profile("Default").expect("the title's own values");
        self.apply_graphics_fields(stock);
        self.console = console;
        self.resolution = size.into();
        self.upscaler = "off".into();
        self.upscaler_sharpener = "default".into();
        self.sharpening = 0.0;
        self.ray_tracing = true;
        // The console has none.
        self.ray_reconstruction = "off".into();
        self.frame_rate = START_RATE.into();
        self.frame_generation = "off".into();
        self.frame_warp = false;
        self.frame_warp_with_fg = false;
        self.supersampling = "off".into();
        self.steady_indirect_light = false;
        self.extended_shadows = false;
        // (The one key of ours the title has no value for: what another profile wrote would stay in the file.)
        self.ini_values.insert("neural_rendering".into(), "off".into());
        self.active_profile = name.into();
    }

    /// Whether these are still the values the launcher itself started with up to 2.4.4, under the name of `Custom`. They are nobody's choice, but may have
    /// been played with: they are named for what they are and never changed by themselves.
    pub fn is_old_start(&self) -> bool {
        let plain = |cfg: &Self| {
            let mut p = cfg.capture_profile();
            // (The launcher fits the generator to the card, and has made Auto of Off.)
            (p.frame_generator, p.dlss_int8_mode, p.mfg_unlocker) = (String::new(), None, false);
            p.ini_values.retain(|_, v| v != "default");
            p
        };
        self.active_profile == "Custom" && self.console == ConsoleTarget::SeriesS && plain(self) == plain(&Self::of_old_files())
    }

    /// The profile for this card, because the player asks for it. What there was is kept under [`BEFORE_START`].
    pub fn take_profile_for(&mut self, card: Option<&crate::gpu::Card>, ram_gib: u32) {
        if !self.custom_profiles.contains_key(BEFORE_START) {
            self.custom_profiles.insert(BEFORE_START.into(), self.capture_profile());
        }
        self.custom_preset = Some(self.capture_profile());
        self.start_on(card, ram_gib);
    }

    /// What is really drawn with these settings, in one line, whatever the profile is called: the same values that [`Self::write_settings_ini`] writes.
    pub fn what_is_on(&self) -> String {
        let size = if self.resolution == "default" { "the screen's size" } else { &self.resolution };
        let upscaler = match if self.beer_rr && self.ray_tracing { "dlss" } else { self.upscaler.as_str() } {
            "off" => None,
            "dlss" => Some("DLSS"),
            "fsr" => Some("FSR"),
            "xess" => Some("XeSS"),
            "anr" => Some("ANR"),
            _ => Some("the game's own upscaler"),
        };
        let mut all = vec![match upscaler {
            None => format!("Draws {size}, no upscaler"),
            Some(by) if self.upscaler_scale >= 0.985 => format!("Draws {size} in full ({by} 1:1)"),
            Some(by) => format!("Draws {:.0}% of {size} each way, {by} makes the rest", self.upscaler_scale * 100.0),
        }];
        all.push(format!("Xbox {} settings", self.console.label()));
        let is = |key: &str, val: &str| self.ini_values.get(key).is_some_and(|v| v == val);
        if !self.ray_tracing {
            all.push("ray tracing OFF, so no Ray Reconstruction".into());
        } else {
            // (By what the game has on the Series X: structures high, moving shadows on, the sun's and the lamps' shadows low.)
            let mut less = Vec::new();
            if is("bvh_quality", "low") || is("bvh_quality", "off") || is("bvh_quality", "medium") { less.push("coarser structures") }
            if is("rt_dynamic_shadows", "off") { less.push("no shadows of moving objects") }
            if is("rt_directional_shadows", "off") { less.push("no sun shadows") }
            if is("rt_local_shadows", "off") { less.push("no lamp shadows") }
            all.push(if less.is_empty() { "hardware RT on".into() } else { format!("hardware RT on, below the console: {}", less.join(", ")) });
            all.push(match self.ray_reconstruction.as_str() {
                "off" if self.beer_rr => "Ray Reconstruction on",
                "default" if self.beer_rr => "Ray Reconstruction on",
                "off" => "Ray Reconstruction OFF",
                "default" => "Ray Reconstruction as the game has it",
                _ => "Ray Reconstruction on",
            }.into());
        }
        all.push(match self.frame_rate.as_str() {
            "0" | "default" => "the game's own frame cap".into(),
            "unlimited" => "no frame cap".into(),
            rate => format!("{rate} FPS cap"),
        });
        all.push(match self.frame_generation.as_str() {
            "off" | "default" | "" => "no generated frames".into(),
            by => format!("generated frames {by}"),
        });
        all.join(" · ")
    }

    /// Populates missing splash art, icons, and manifest `DisplayName` on existing entries.
    pub fn refresh_game_metadata(&mut self) {
        for g in &mut self.games {
            let dir = Path::new(&g.exe_path)
                .parent()
                .unwrap_or_else(|| Path::new("."));
            let generic_name = g.name.trim().is_empty()
                || g.name.eq_ignore_ascii_case("Title")
                || g.name.eq_ignore_ascii_case("Game")
                || g.name.eq_ignore_ascii_case("Xbox Title");
            if generic_name {
                if let Some(dn) = detect_display_name(dir) {
                    g.name = dn;
                }
            }
            if g.thumb_path.as_ref().is_none_or(|p| !Path::new(p).exists()) {
                if let Some(p) = find_xbs_logo(dir) {
                    g.thumb_path = Some(p.to_string_lossy().into_owned());
                }
            }
            if g.splash_path.as_ref().is_none_or(|p| !Path::new(p).exists()) {
                if let Some(p) = find_xbs_splash(dir) {
                    g.splash_path = Some(p.to_string_lossy().into_owned());
                }
            }
        }
    }

    pub fn save_config_json_only(&self) -> Result<(), String> {
        let p = config_path();
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(&p, json).map_err(|e| e.to_string())
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_config_json_only()?;
        self.write_settings_ini()?;
        self.write_controls_ini()?;
        self.write_jf_ini()?;
        Ok(())
    }

    pub fn controls_ini_path(&self) -> PathBuf {
        exe_dir().join("bindings.ini")
    }

    pub fn load_bindings_ini(&mut self) -> bool {
        let path = self.controls_ini_path();
        let Ok(txt) = fs::read_to_string(&path) else {
            return false;
        };
        let defaults = default_keybinds();
        // Prune obsolete legacy snake_case keys from older congac-config.json files
        self.controls.keybinds.retain(|k, _| defaults.contains_key(k));
        for (k, v) in &defaults {
            self.controls.keybinds.entry(k.clone()).or_insert_with(|| v.clone());
        }
        let mut changed = false;
        for line in txt.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') || line.starts_with('[') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let k = k.trim();
            let v = v.trim();
            if k.eq_ignore_ascii_case("Sensitivity") {
                if let Ok(raw) = v.parse::<f32>() {
                    let scaled = (raw / 0.135).clamp(0.10, 4.00);
                    if (self.controls.mouse_sensitivity - scaled).abs() > 0.02 {
                        self.controls.mouse_sensitivity = scaled;
                        changed = true;
                    }
                }
            } else if k.eq_ignore_ascii_case("InvertY") {
                let inv = matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes");
                if self.controls.invert_y != inv {
                    self.controls.invert_y = inv;
                    changed = true;
                }
            } else if k.eq_ignore_ascii_case("KeyboardDriving") {
                let kd = matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes");
                if self.controls.keyboard_driving != kd {
                    self.controls.keyboard_driving = kd;
                    changed = true;
                }
            } else if k.eq_ignore_ascii_case("VehicleAutoCenter") {
                let ac = !matches!(v.to_ascii_lowercase().as_str(), "0" | "false" | "off" | "no");
                if self.controls.vehicle_auto_center != ac {
                    self.controls.vehicle_auto_center = ac;
                    changed = true;
                }
            } else if k.eq_ignore_ascii_case("Prompts") {
                let p = v.to_ascii_lowercase();
                if matches!(p.as_str(), "auto" | "keys" | "xbox" | "playstation") && self.controls.prompts != p {
                    self.controls.prompts = p;
                    changed = true;
                }
            } else if let Some(canon) = defaults.keys().find(|dk| dk.eq_ignore_ascii_case(k)) {
                let norm = normalize_bind_value(v);
                if self.controls.keybinds.get(canon).map(|s| s.as_str()) != Some(norm.as_str()) {
                    self.controls.keybinds.insert(canon.clone(), norm);
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn write_controls_ini(&self) -> Result<(), String> {
        let path = self.controls_ini_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let c = &self.controls;
        let defaults = default_keybinds();
        let bind = |key: &str| -> String {
            let raw = c
                .keybinds
                .get(key)
                .or_else(|| defaults.get(key))
                .map(|s| s.as_str())
                .unwrap_or("none");
            let norm = normalize_bind_value(raw);
            if norm.is_empty() { "none".to_string() } else { norm }
        };
        let sens = (0.135 * c.mouse_sensitivity.clamp(0.10, 4.00)).clamp(0.015, 0.80);
        let aim_sens = (0.0015 * c.mouse_sensitivity.clamp(0.10, 4.00)).clamp(0.0002, 0.010);
        let mut out = String::new();
        out.push_str("# Edit in Congac Launcher -> Controls, or live in-game via F10 -> Controls.\r\n");
        out.push_str(&format!("Enabled = {}\r\n", if c.kbm_support && c.mode != "pad" { 1 } else { 0 }));
        out.push_str(&format!("Sensitivity = {sens:.4}\r\n"));
        out.push_str("NativeAim = 1\r\n");
        out.push_str(&format!("AimSensitivity = {aim_sens:.5}\r\n"));
        out.push_str(&format!("InvertY = {}\r\n", if c.invert_y { 1 } else { 0 }));
        out.push_str("MenuMouse = 1\r\n");
        out.push_str(&format!("Prompts = {}\r\n", c.prompts));
        out.push_str(&format!("KeyboardDriving = {}\r\n", if c.keyboard_driving { 1 } else { 0 }));
        out.push_str(&format!("VehicleAutoCenter = {}\r\n", if c.vehicle_auto_center { "on" } else { "off" }));
        out.push_str("NativeActions = 1\r\n");
        out.push_str("WheelWeaponSwitch = 1\r\n");
        out.push_str("Sprint = none\r\n");
        out.push_str("SprintMode = tap\r\n");
        for &key in &[
            "Headlights",
            "QuickThrow",
            "SwitchShoulder",
            "Dive",
            "VehicleAim",
            "Handbrake",
            "AircraftYawLeft",
            "AircraftYawRight",
            "Focus",
            "RightStickMouse",
            "MoveUp",
            "MoveDown",
            "MoveLeft",
            "MoveRight",
            "RT",
            "LT",
            "A",
            "B",
            "X",
            "Y",
            "LB",
            "RB",
            "LS",
            "RS",
            "Menu",
            "View",
            "DpadUp",
            "DpadDown",
            "DpadLeft",
            "DpadRight",
            "LookUp",
            "LookDown",
            "LookLeft",
            "LookRight",
        ] {
            out.push_str(&format!("{key} = {}\r\n", bind(key)));
        }
        let tmp = path.with_extension("ini.tmp");
        if fs::write(&tmp, &out).is_ok() && fs::rename(&tmp, &path).is_ok() {
            Ok(())
        } else {
            let _ = fs::remove_file(&tmp);
            fs::write(&path, out).map_err(|e| e.to_string())
        }
    }

    /// Folder of the Congac Native PC Controls settings (`mods\native-input`, [`JF_CONTROLS_DIR`]).
    pub fn jf_dir() -> PathBuf {
        resolve_path(JF_CONTROLS_DIR)
    }

    /// Reads `mods\native-input\native-input.ini` and `bindings.ini` into `self.controls.jf`.
    /// Returns `true` if any value changed.
    pub fn load_jf_ini(&mut self) -> bool {
        let dir = Self::jf_dir();
        let mut changed = false;
        let parse_bool = |v: &str| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes");
        let lower = |v: &str| v.trim().to_ascii_lowercase();

        if let Ok(txt) = fs::read_to_string(dir.join("native-input.ini")) {
            let jf = &mut self.controls.jf;
            for (k, v) in ini_pairs(&txt) {
                match k.to_ascii_lowercase().as_str() {
                    "menukey" => {
                        let key = v.trim().to_ascii_uppercase();
                        if is_function_key(&key) && jf.menu_key != key {
                            jf.menu_key = key;
                            changed = true;
                        }
                    }
                    "language" => {
                        let l = lower(&v);
                        if !l.is_empty() && jf.language != l {
                            jf.language = l;
                            changed = true;
                        }
                    }
                    "phoneonly" => changed |= set_if_diff(&mut jf.phone_only, parse_bool(&v)),
                    "log" => changed |= set_if_diff(&mut jf.log, parse_bool(&v)),
                    _ => {}
                }
            }
        }

        if let Ok(txt) = fs::read_to_string(dir.join("bindings.ini")) {
            for (k, v) in ini_pairs(&txt) {
                let jf = &mut self.controls.jf;
                match k.to_ascii_lowercase().as_str() {
                    "aimsensitivity" => {
                        if let Ok(f) = v.trim().parse::<f32>() {
                            let f = f.clamp(0.0003, 0.0060);
                            if (jf.aim_sensitivity - f).abs() > 0.000_01 {
                                jf.aim_sensitivity = f;
                                changed = true;
                            }
                        }
                    }
                    "scopesensitivity" => {
                        let l = lower(&v);
                        if (l == "same" || l.parse::<f32>().is_ok()) && jf.scope_sensitivity != l {
                            jf.scope_sensitivity = l;
                            changed = true;
                        }
                    }
                    "steadyaimsensitivity" => {
                        if let Ok(f) = v.trim().parse::<f32>() {
                            let f = f.clamp(0.05, 1.0);
                            if (jf.steady_aim_sensitivity - f).abs() > 0.001 {
                                jf.steady_aim_sensitivity = f;
                                changed = true;
                            }
                        }
                    }
                    "aimtoggle" => changed |= set_if_diff(&mut jf.aim_toggle, parse_bool(&v)),
                    "interacttoggle" => changed |= set_if_diff(&mut jf.interact_toggle, parse_bool(&v)),
                    "phonemousemode" => {
                        let l = lower(&v);
                        if matches!(l.as_str(), "touch" | "trackball") && jf.phone_mouse_mode != l {
                            jf.phone_mouse_mode = l;
                            changed = true;
                        }
                    }
                    "phonemousestep" => {
                        if let Ok(n) = v.trim().parse::<f32>() {
                            let n = (n.round().max(0.0) as u32).clamp(5, 120);
                            changed |= set_if_diff(&mut jf.phone_mouse_step, n);
                        }
                    }
                    "mousecar" => changed |= set_steer_mode(&mut jf.mouse_car, &v),
                    "mousebike" => changed |= set_steer_mode(&mut jf.mouse_bike, &v),
                    "mouseboat" => changed |= set_steer_mode(&mut jf.mouse_boat, &v),
                    "mouseplane" => changed |= set_steer_mode(&mut jf.mouse_plane, &v),
                    "mousehelicopter" => changed |= set_steer_mode(&mut jf.mouse_helicopter, &v),
                    "mouseplaneaxes" => {
                        let l = lower(&v);
                        if matches!(l.as_str(), "roll" | "yaw") && jf.mouse_plane_axes != l {
                            jf.mouse_plane_axes = l;
                            changed = true;
                        }
                    }
                    "mouseplaneinvert" => changed |= set_if_diff(&mut jf.mouse_plane_invert, parse_bool(&v)),
                    "inverty" => changed |= set_if_diff(&mut self.controls.invert_y, parse_bool(&v)),
                    "vehicleautocenter" => {
                        // Accepts `on` / `1` / `true` / `yes` (current) and `off` / `0` / `false` / `no`
                        let on = match lower(&v).as_str() {
                            "off" | "0" | "false" | "no" => false,
                            _ => true, // `on` / `1` / `true`; unknown values keep the stock default (on)
                        };
                        changed |= set_if_diff(&mut self.controls.vehicle_auto_center, on);
                    }
                    _ => {}
                }
            }
        }
        changed
    }

    /// Writes Congac Native PC Controls settings into `mods\native-input\native-input.ini` and
    /// `bindings.ini`, keeping every other user key, comment and section intact.
    /// Skipped (Ok) when the controls are not installed and their folder does not exist yet.
    pub fn write_jf_ini(&self) -> Result<(), String> {
        let dir = Self::jf_dir();
        let dll_present = jf_controls_dll().is_some();
        if !dir.is_dir() {
            if !dll_present {
                return Ok(());
            }
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        }
        let jf = &self.controls.jf;
        let b = |v: bool| if v { "1".to_string() } else { "0".to_string() };
        let menu_key = if is_function_key(&jf.menu_key.to_ascii_uppercase()) {
            jf.menu_key.to_ascii_uppercase()
        } else {
            "F2".to_string()
        };
        let language = if jf.language.trim().is_empty() { "auto".to_string() } else { jf.language.trim().to_string() };
        merge_ini_file(
            &dir.join("native-input.ini"),
            &[
                ("MenuKey", menu_key),
                ("Language", language),
                ("PhoneOnly", b(jf.phone_only)),
                ("Log", b(jf.log)),
            ],
        )?;
        let steer = |v: &str| if v == "vehicle" { "vehicle".to_string() } else { "camera".to_string() };
        merge_ini_file(
            &dir.join("bindings.ini"),
            &[
                ("AimSensitivity", trim_float(jf.aim_sensitivity.clamp(0.0003, 0.0060), 5)),
                (
                    "ScopeSensitivity",
                    if jf.scope_sensitivity.trim().is_empty() { "same".to_string() } else { jf.scope_sensitivity.trim().to_string() },
                ),
                ("SteadyAimSensitivity", trim_float(jf.steady_aim_sensitivity.clamp(0.05, 1.0), 2)),
                ("InvertY", b(self.controls.invert_y)),
                ("VehicleAutoCenter", if self.controls.vehicle_auto_center { "on" } else { "off" }.to_string()),
                ("AimToggle", b(jf.aim_toggle)),
                ("InteractToggle", b(jf.interact_toggle)),
                (
                    "PhoneMouseMode",
                    if jf.phone_mouse_mode == "trackball" { "trackball".to_string() } else { "touch".to_string() },
                ),
                ("PhoneMouseStep", jf.phone_mouse_step.clamp(5, 120).to_string()),
                ("MouseCar", steer(&jf.mouse_car)),
                ("MouseBike", steer(&jf.mouse_bike)),
                ("MouseBoat", steer(&jf.mouse_boat)),
                ("MousePlane", steer(&jf.mouse_plane)),
                ("MouseHelicopter", steer(&jf.mouse_helicopter)),
                (
                    "MousePlaneAxes",
                    if jf.mouse_plane_axes == "yaw" { "yaw".to_string() } else { "roll".to_string() },
                ),
                ("MousePlaneInvert", b(jf.mouse_plane_invert)),
            ],
        )
    }

    pub fn selected_game(&self) -> Option<&GameEntry> {
        self.games.get(self.selected_game)
    }

    pub fn settings_ini_path(&self) -> PathBuf {
        let tid = self
            .selected_game()
            .map(|g| g.title_id.as_str())
            .unwrap_or("7952987A");
        resolve_path(&self.data_dir).join(tid).join("settings.ini")
    }

    pub fn get_ini(&self, key: &str) -> String {
        self.ini_values
            .get(key)
            .cloned()
            .unwrap_or_else(|| "default".to_string())
    }

    pub fn set_ini(&mut self, key: &str, value: String) {
        if value == "default" {
            self.ini_values.remove(key);
        } else {
            self.ini_values.insert(key.to_string(), value);
        }
    }

    /// Maps an `upscaler_scale` float to an exact `settings.ini` `upscaler_mode` preset name
    /// if it's within 0.015 of one of the 6 standard modes.
    pub fn upscaler_mode_preset(scale: f32) -> Option<&'static str> {
        const MODES: &[(&str, f32)] = &[
            ("native", 1.0),
            ("ultra quality", 0.77),
            ("quality", 0.6667),
            ("balanced", 0.58),
            ("performance", 0.50),
            ("ultra performance", 0.3333),
        ];
        MODES
            .iter()
            .find(|(_, v)| (scale - *v).abs() <= 0.015)
            .map(|(name, _)| *name)
    }

    /// Maps a `settings.ini` `upscaler_mode` string back to `upscaler_scale: f32`.
    pub fn upscaler_mode_to_scale(val: &str) -> Option<f32> {
        match val.trim().to_ascii_lowercase().as_str() {
            "native" => Some(1.0),
            "ultra quality" => Some(0.77),
            "quality" => Some(0.67),
            "balanced" => Some(0.58),
            "performance" => Some(0.50),
            "ultra performance" => Some(0.33),
            other => other.parse::<f32>().ok().filter(|v| (0.33..=1.0).contains(v)),
        }
    }

    /// Maps `sharpening` (0.0..=1.0) to `settings.ini` `upscaler_sharpening` (`off`, `0.1`..`0.9`, `1`).
    pub fn sharpening_to_ini(val: f32) -> String {
        let clamped = val.clamp(0.0, 1.0);
        let tenths = (clamped * 10.0).round() as u32;
        match tenths {
            0 => "off".into(),
            10 => "1".into(),
            n => format!("0.{n}"),
        }
    }

    /// Maps `settings.ini` `upscaler_sharpening` string back to `f32`.
    pub fn sharpening_from_ini(val: &str) -> Option<f32> {
        let t = val.trim();
        if t.eq_ignore_ascii_case("off") {
            Some(0.0)
        } else {
            t.parse::<f32>().ok().filter(|v| (0.0..=1.0).contains(v))
        }
    }

    /// Reads `settings.ini` into BOTH `self.ini_values` and all top-level/color fields.
    /// Guarantees 100% bidirectional symmetry with in-game F10 / F7 edits.
    /// Returns `true` if any value in `self` changed (used for live in-game sync).
    pub fn load_settings_ini(&mut self) -> bool {
        let path = self.settings_ini_path();
        let Ok(content) = fs::read_to_string(&path) else {
            return false;
        };
        let mut changed = false;
        let set_str = |field: &mut String, val: &str, changed: &mut bool| {
            let norm = if val.eq_ignore_ascii_case("default") {
                "default"
            } else {
                val
            };
            if field != norm {
                *field = norm.to_string();
                *changed = true;
            }
        };
        let set_f32 = |field: &mut f32, val: &str, default_v: f32, lo: f32, hi: f32, changed: &mut bool| {
            let parsed = if val.eq_ignore_ascii_case("default") {
                Some(default_v)
            } else {
                val.trim().parse::<f32>().ok().filter(|v| v.is_finite()).map(|v| v.clamp(lo, hi))
            };
            if let Some(v) = parsed {
                if (*field - v).abs() > 0.002 {
                    *field = v;
                    *changed = true;
                }
            }
        };
        let set_u32 = |field: &mut u32, val: &str, default_v: u32, lo: u32, hi: u32, changed: &mut bool| {
            let parsed = if val.eq_ignore_ascii_case("default") {
                Some(default_v)
            } else {
                val.trim().parse::<f32>().ok().filter(|v| v.is_finite()).map(|v| (v.round() as u32).clamp(lo, hi))
            };
            if let Some(v) = parsed {
                if *field != v {
                    *field = v;
                    *changed = true;
                }
            }
        };

        let set_str_def = |field: &mut String, val: &str, default_v: &str, changed: &mut bool| {
            let norm = if val.eq_ignore_ascii_case("default") || val.is_empty() {
                default_v.to_string()
            } else {
                val.to_ascii_lowercase()
            };
            if *field != norm {
                *field = norm;
                *changed = true;
            }
        };
        let set_bool = |field: &mut bool, val: &str, default_v: bool, changed: &mut bool| {
            let v = val.trim().to_ascii_lowercase();
            let on = if v == "default" || v.is_empty() {
                default_v
            } else {
                matches!(v.as_str(), "on" | "1" | "true" | "yes")
            };
            if *field != on {
                *field = on;
                *changed = true;
            }
        };

        let mut seen_extra_keys = std::collections::HashSet::<String>::new();
        let rt_enabled_in_ini = false;

        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') || trimmed.starts_with('[') {
                continue;
            }
            if let Some((k, v)) = trimmed.split_once('=') {
                let key = k.trim();
                let val = v.split([';', '#']).next().unwrap_or("").trim();
                let is_default = val.eq_ignore_ascii_case("default");
                match key {
                    "display_mode" => set_str(&mut self.display_mode, val, &mut changed),
                    "hdr" => {
                        let l = val.to_ascii_lowercase();
                        // Keep a Native RenoDX choice when Classic wrote it back as HDR10
                        let keep_renodx = self.hdr == "renodx" && l == "on" && !self.native_renderer;
                        if !keep_renodx && matches!(l.as_str(), "default" | "off" | "on" | "renodx") {
                            set_str(&mut self.hdr, &l, &mut changed);
                        }
                    }
                    "frame_rate" if self.native_renderer && self.frame_rate == "unlimited" && val == NATIVE_HIGHEST_RATE => {}
                    "frame_rate" => set_str(&mut self.frame_rate, val, &mut changed),
                    "upscaler" => set_str(&mut self.upscaler, val, &mut changed),
                    "upscaler_mode" => {
                        if is_default {
                            if (self.upscaler_scale - 0.50).abs() > 0.005 {
                                self.upscaler_scale = 0.50;
                                changed = true;
                            }
                        } else if let Some(s) = Self::upscaler_mode_to_scale(val) {
                            if (self.upscaler_scale - s).abs() > 0.005 {
                                self.upscaler_scale = s;
                                changed = true;
                            }
                        }
                    }
                    "upscaler_sharpening" => {
                        if is_default {
                            if (self.sharpening - 0.2).abs() > 0.005 {
                                self.sharpening = 0.2;
                                changed = true;
                            }
                        } else if let Some(s) = Self::sharpening_from_ini(val) {
                            if (self.sharpening - s).abs() > 0.005 {
                                self.sharpening = s;
                                changed = true;
                            }
                        }
                    }
                    "upscaler_sharpener" => set_str(&mut self.upscaler_sharpener, val, &mut changed),
                    "ray_tracing" => {
                        let on = !matches!(val.trim().to_ascii_lowercase().as_str(), "off" | "0" | "false" | "no");
                        if self.ray_tracing != on {
                            self.ray_tracing = on;
                            changed = true;
                        }
                    }
                    "ray_reconstruction" => {
                        if self.ray_tracing {
                            set_str(&mut self.ray_reconstruction, val, &mut changed);
                        }
                    }
                    "frame_generation" => set_str(&mut self.frame_generation, val, &mut changed),
                    "frame_generator" => {
                        // XeFG SM86 is written as `dlss` (SM86 hooks Streamline DLSS-G and routes it to XeSS-FG)
                        if !(self.frame_generator == "xefg_sm86" && val.eq_ignore_ascii_case("dlss")) {
                            set_str(&mut self.frame_generator, val, &mut changed);
                        }
                    }
                    "reflex" => set_str(&mut self.reflex, val, &mut changed),
                    "simulation_fix" => {
                        let on = matches!(
                            val.trim().to_ascii_lowercase().as_str(),
                            "on" | "1" | "true" | "yes"
                        );
                        if self.simulation_fix != on {
                            self.simulation_fix = on;
                            changed = true;
                        }
                    }
                    "frame_warp" => {
                        let on = matches!(
                            val.trim().to_ascii_lowercase().as_str(),
                            "on" | "1" | "true" | "yes" | "auto" | "nvidia" | "reflex2" | "latewarp"
                        );
                        if self.frame_warp != on {
                            self.frame_warp = on;
                            changed = true;
                        }
                    }
                    "texture_detail" => set_str(&mut self.texture_detail, val, &mut changed),
                    // Color & HDR calibration keys
                    "color_grade" => {
                        let on = matches!(
                            val.trim().to_ascii_lowercase().as_str(),
                            "on" | "1" | "true" | "yes"
                        );
                        if self.color.enabled != on {
                            self.color.enabled = on;
                            changed = true;
                        }
                    }
                    "color_exposure" => set_f32(&mut self.color.exposure, val, 0.0, -2.0, 2.0, &mut changed),
                    "color_brightness" => set_f32(&mut self.color.brightness, val, 0.0, -0.5, 0.5, &mut changed),
                    "color_contrast" => set_f32(&mut self.color.contrast, val, 1.0, 0.5, 2.0, &mut changed),
                    "color_gamma" => set_f32(&mut self.color.gamma, val, 1.0, 0.5, 2.0, &mut changed),
                    "color_shadows" => set_f32(&mut self.color.shadows, val, 0.0, -0.5, 1.0, &mut changed),
                    "color_highlights" => set_f32(&mut self.color.highlights, val, 0.0, -0.5, 1.0, &mut changed),
                    "color_black_level" => set_f32(&mut self.color.black_level, val, 0.0, -0.2, 0.2, &mut changed),
                    "color_saturation" => set_f32(&mut self.color.saturation, val, 1.0, 0.0, 2.0, &mut changed),
                    "color_vibrance" => set_f32(&mut self.color.vibrance, val, 0.0, -1.0, 1.0, &mut changed),
                    "color_temperature" => set_f32(&mut self.color.temperature, val, 0.0, -1.0, 1.0, &mut changed),
                    "color_tint" => set_f32(&mut self.color.tint, val, 0.0, -1.0, 1.0, &mut changed),
                    "color_red_gain" => set_f32(&mut self.color.red_gain, val, 1.0, 0.5, 1.5, &mut changed),
                    "color_green_gain" => set_f32(&mut self.color.green_gain, val, 1.0, 0.5, 1.5, &mut changed),
                    "color_blue_gain" => set_f32(&mut self.color.blue_gain, val, 1.0, 0.5, 1.5, &mut changed),
                    "color_clarity" => set_f32(&mut self.color.clarity, val, 0.0, 0.0, 1.0, &mut changed),
                    "color_hdr_knee" => set_f32(&mut self.color.hdr_knee, val, 0.0, 0.0, 1.0, &mut changed),
                    "hdr_peak_brightness" => set_u32(&mut self.color.hdr_peak_brightness, val, 1000, 400, 4000, &mut changed),
                    "hdr_black_level" => set_u32(&mut self.color.hdr_black_level, val, 50, 0, 100, &mut changed),
                    "hdr_brightness" => set_u32(&mut self.color.hdr_brightness, val, 50, 0, 100, &mut changed),
                    "hdr_paper_white" => set_u32(&mut self.color.hdr_paper_white, val, 150, 80, 500, &mut changed),
                    "yellow_filter" => set_str_def(&mut self.yellow_filter, val, "100%", &mut changed),
                    "aspect_ratio" => set_str_def(&mut self.aspect_ratio, val, "16:9", &mut changed),
                    "beer_rr" => set_bool(&mut self.beer_rr, val, false, &mut changed),
                    "rr_preset" => set_str_def(&mut self.rr_preset, val, "auto", &mut changed),
                    "path_tracing" => set_str_def(&mut self.path_tracing, val, "off", &mut changed),
                    "standalone_rtao" => set_bool(&mut self.standalone_rtao, val, false, &mut changed),
                    "distant_rt_shadows" => set_bool(&mut self.distant_rt_shadows, val, true, &mut changed),
                    "water_light" => set_bool(&mut self.water_light, val, true, &mut changed),
                    "sharper_textures" => set_bool(&mut self.sharper_textures, val, false, &mut changed),
                    "mip_bias" => set_str_def(&mut self.mip_bias, val, "default", &mut changed),
                    "hud_placement" => set_str_def(&mut self.hud_placement, val, "centered", &mut changed),
                    "hud_scale" => set_str_def(&mut self.hud_scale, val, "100%", &mut changed),
                    "pause_bars" => set_bool(&mut self.pause_bars, val, true, &mut changed),
                    "cutscene_bars" => set_bool(&mut self.cutscene_bars, val, true, &mut changed),
                    "supersampling" => set_str_def(&mut self.supersampling, val, "off", &mut changed),
                    "stretch" => set_bool(&mut self.stretch, val, false, &mut changed),
                    "pace" => set_str_def(&mut self.pace, val, "off", &mut changed),
                    "skip_intro" => {
                        let norm = match val.to_ascii_lowercase().as_str() {
                            "0" | "off" | "false" | "no" | "default" => "off",
                            "1" | "on" | "true" | "yes" => "on",
                            "2" | "all" => "all",
                            _ => "off",
                        };
                        set_str_def(&mut self.skip_intro, norm, "off", &mut changed);
                    }
                    "skip_start" => set_bool(&mut self.skip_start, val, false, &mut changed),
                    "job_wake" => set_bool(&mut self.job_wake, val, true, &mut changed),
                    "update_first" => set_str_def(&mut self.update_first, val, "off", &mut changed),
                    "vram_guard" => set_bool(&mut self.vram_guard, val, true, &mut changed),
                    "xess_even" => set_bool(&mut self.xess_even, val, true, &mut changed),
                    "resolution" => { /* at_launch only - managed by CONGAC_RESOLUTION */ }
                    _ => {
                        let is_rt_key = RT_INI_KEYS.contains(&key);
                        seen_extra_keys.insert(key.to_string());
                        if !self.ray_tracing && is_rt_key {
                            continue;
                        }
                        if is_default {
                            if self.ini_values.remove(key).is_some() {
                                changed = true;
                            }
                        } else if self.ini_values.get(key).map(String::as_str) != Some(val) {
                            self.ini_values.insert(key.to_string(), val.to_string());
                            changed = true;
                        }
                    }
                }
            }
        }
        let _ = rt_enabled_in_ini;
        // Clear any stale ini_values key that was removed from settings.ini completely
        let stale: Vec<String> = self
            .ini_values
            .keys()
            .filter(|k| {
                !seen_extra_keys.contains(k.as_str())
                    && (self.ray_tracing || !RT_INI_KEYS.contains(&k.as_str()))
            })
            .cloned()
            .collect();
        for k in stale {
            self.ini_values.remove(&k);
            changed = true;
        }
        changed
    }

    /// Snapshot of every profile-managed setting (system and graphics fields).
    pub fn capture_profile(&self) -> SettingsProfile {
        SettingsProfile {
            resolution: self.resolution.clone(),
            display_mode: self.display_mode.clone(),
            hdr: self.hdr.clone(),
            frame_rate: self.frame_rate.clone(),
            upscaler: self.upscaler.clone(),
            dlss_preset: self.dlss_preset.clone(),
            upscaler_scale: self.upscaler_scale,
            sharpening: self.sharpening,
            upscaler_sharpener: self.upscaler_sharpener.clone(),
            ray_tracing: self.ray_tracing,
            ray_reconstruction: self.ray_reconstruction.clone(),
            frame_generation: self.frame_generation.clone(),
            frame_generator: self.frame_generator.clone(),
            mfg_unlocker: self.mfg_unlocker,
            reflex: self.reflex.clone(),
            simulation_fix: self.simulation_fix,
            texture_detail: self.texture_detail.clone(),
            subrender_workers: self.subrender_workers.clone(),
            ini_values: self.ini_values.clone(),
            beer_rr: self.beer_rr,
            rr_preset: self.rr_preset.clone(),
            path_tracing: self.path_tracing.clone(),
            standalone_rtao: self.standalone_rtao,
            distant_rt_shadows: self.distant_rt_shadows,
            water_light: self.water_light,
            sharper_textures: self.sharper_textures,
            mip_bias: self.mip_bias.clone(),
            supersampling: self.supersampling.clone(),
            steady_indirect_light: Some(self.steady_indirect_light),
            extended_shadows: Some(self.extended_shadows),
            dlss_int8_mode: Some(self.dlss_int8_mode.clone()),
            frame_warp: Some(self.frame_warp),
        }
    }

    /// Graphics-only view of the current settings, used to detect manual graphics edits.
    /// Display, frame generation and other system fields, plus personal `settings.ini` keys
    /// (`PRESET_KEEP_INI_KEYS`), are normalized so changing them never flips the preset to Custom.
    pub fn graphics_snapshot(&self) -> SettingsProfile {
        let d = SettingsProfile::default();
        let mut p = self.capture_profile();
        p.resolution = d.resolution;
        p.display_mode = d.display_mode;
        p.hdr = d.hdr;
        p.frame_rate = d.frame_rate;
        p.upscaler = d.upscaler;
        p.frame_generation = d.frame_generation;
        p.frame_warp = d.frame_warp;
        p.frame_generator = d.frame_generator;
        p.mfg_unlocker = d.mfg_unlocker;
        p.reflex = d.reflex;
        p.simulation_fix = d.simulation_fix;
        p.subrender_workers = d.subrender_workers;
        // (`default` is no choice: reading the game's file leaves such a key out, and that is no edit of the player's.)
        p.ini_values.retain(|k, v| !PRESET_KEEP_INI_KEYS.contains(&k.as_str()) && v != "default");
        p
    }

    /// Applies only the graphics fields of `p`, keeping resolution, display mode, HDR,
    /// frame rate, upscaler, frame generation, Reflex and personal `settings.ini` keys.
    fn apply_graphics_fields(&mut self, p: SettingsProfile) {
        self.dlss_preset = p.dlss_preset;
        self.upscaler_scale = p.upscaler_scale;
        self.sharpening = p.sharpening;
        self.upscaler_sharpener = p.upscaler_sharpener;
        self.ray_tracing = p.ray_tracing;
        self.ray_reconstruction = p.ray_reconstruction;
        self.texture_detail = p.texture_detail;
        self.beer_rr = p.beer_rr;
        self.rr_preset = p.rr_preset;
        self.path_tracing = p.path_tracing;
        self.standalone_rtao = p.standalone_rtao;
        self.distant_rt_shadows = p.distant_rt_shadows;
        self.water_light = p.water_light;
        self.sharper_textures = p.sharper_textures;
        self.mip_bias = p.mip_bias;
        self.supersampling = p.supersampling;
        if let Some(on) = p.steady_indirect_light { self.steady_indirect_light = on; }
        if let Some(on) = p.extended_shadows { self.extended_shadows = on; }
        if let Some(mode) = p.dlss_int8_mode { self.dlss_int8_mode = mode; }
        let mut ini: BTreeMap<String, String> = p
            .ini_values
            .into_iter()
            .filter(|(k, _)| !PRESET_KEEP_INI_KEYS.contains(&k.as_str()))
            .collect();
        for (k, v) in &self.ini_values {
            if PRESET_KEEP_INI_KEYS.contains(&k.as_str()) {
                ini.insert(k.clone(), v.clone());
            }
        }
        self.ini_values = ini;
        // Prevent missing character skin bake (black shiny skin) and exposure drops
        if self.pipeline_lasting_ms < 5000 {
            self.pipeline_lasting_ms = 5000;
        }
        self.skip_pipelines = false;
    }

    /// The native profiles include output size as well as render scale. `rebuilt`: DLSS Ray Reconstruction makes the light ([`ENHANCED`]).
    /// Keep personal controls, colour calibration, the frame cap and any
    /// above-normal view distance or material settings.
    fn set_native_quality(&mut self, resolution: &str, rebuilt: bool) {
        self.resolution = resolution.into();
        self.upscaler = "dlss".into();
        self.dlss_preset = "E".into();
        self.dlss_int8_mode = "auto".into();
        self.upscaler_scale = 1.0;
        self.supersampling = "off".into();
        self.sharpening = 0.3;
        self.upscaler_sharpener = "rcas".into();
        self.frame_generation = "off".into();
        self.frame_warp = false;
        self.frame_warp_with_fg = false;
        // The engine's own light. Without rays an estimate stands in for it: the first scene was half as bright as it
        // is meant to be and cloth in the shade had streaks that moved. On an RTX 3060 at 1600x900 the rays take about 1 ms.
        self.ray_tracing = true;
        self.native_edition = NATIVE_EDITION;
        self.ray_reconstruction = if rebuilt { "on" } else { "off" }.into();
        if rebuilt {
            // Model F. It makes finer things than E did and would be too sharp with 0.3: of cloth, a road and houses in 1600x900 1:1 this comes the
            // nearest to what is right (`picture_bench.rs`, way 33: 35.7 dB and not 34.6, and as sharp as the real thing where E stayed at 0.88 of it).
            self.rr_preset = "auto".into();
            self.sharpening = 0.1;
        }
        self.beer_rr = false;
        self.path_tracing = "off".into();
        self.standalone_rtao = false;
        self.distant_rt_shadows = false;
        self.steady_indirect_light = true;
        // Use the launcher's moderate cascade distribution and local-light
        // range. Leave both shadow atlas sizes at the selected quality.
        self.extended_shadows = true;
        self.water_light = true;
        self.texture_detail = "full".into();
        self.sharper_textures = true;
        self.mip_bias = if rebuilt { "-0.5" } else { "-0.25" }.into();
        for key in [
            "texture_quality", "texture_streaming_quality", "alpha_transmission", "lighting_quality",
            "mirror_quality", "reflection_quality", "directional_shadow_quality", "local_shadow_quality",
            "shadow_soft_shadows", "shadow_alpha_shadow_quality", "shadow_grass_shadows",
            "water_quality", "water_simulation_quality", "water_lighting_quality",
            "water_tessellation_quality", "water_surface_wave_sim_quality", "decal_quality",
        ] {
            if self.ini_values.get(key).is_none_or(|v| v != "ultra") {
                self.ini_values.insert(key.into(), "high".into());
            }
        }
        for (key, val) in [
            ("ped_max_texture_quality", "ultra"), ("ped_prop_max_texture_quality", "ultra"),
            ("vehicle_max_texture_quality", "ultra"), ("shadow_long_shadows", "on"),
            ("shadow_alpha_tinted_shadows", "on"), ("water_reflection_ssr", "on"),
            ("reflection_estimate", "on"), ("light_estimate", "1"),
            ("fog_cap", "0.5"), ("motion_blur", "off"), ("depth_of_field", "off"),
            ("heat_haze", "off"), ("vrs_enabled", "off"), ("neural_rendering", "off"),
            ("bvh_quality", "low"), ("rt_directional_shadows", "low"), ("rt_local_shadows", "low"),
            ("rt_lod_light_shadows", "off"), ("rt_dynamic_shadows", "off"),
        ] {
            self.ini_values.insert(key.into(), val.into());
        }
        if rebuilt {
            // The game's own on the larger console: structures high, and moving things cast shadows. (The others above are what it has there by itself.)
            for key in ["bvh_quality", "rt_dynamic_shadows"] {
                self.ini_values.insert(key.into(), "default".into());
            }
        }
        // What the Low preset leaves behind would stay here for good: one detailed vehicle at a time and the others as
        // painted boxes, small things gone early. The title's own values come back.
        for key in ["vehicle_hd_count", "vehicle_lod_bias", "small_cull_threshold"] {
            self.ini_values.insert(key.into(), "default".into());
        }
        for key in [
            "subsurface_scatter_quality", "pom_quality", "particle_quality", "tree_quality", "imposter_quality",
            "global_illumination_quality", "volumetrics_quality", "volumetrics_lighting_quality",
        ] {
            if self.ini_values.get(key).is_none_or(|v| v == "low") {
                self.ini_values.insert(key.into(), "medium".into());
            }
        }
        if self.ini_values.get("weapon_max_texture_quality").is_none_or(|v| v == "low" || v == "medium") {
            self.ini_values.insert("weapon_max_texture_quality".into(), "high".into());
        }
        self.ini_values.insert("shadow_particle_shadows".into(), "on".into());
        self.ini_values.insert("lens_flares_screen_res_div_exponent".into(), "2".into());
        // Boost keeps the card's clocks up while it waits, which only heats it.
        self.reflex = "on".into();
        // Planar water has its own 2:1 target. Preserve a larger target selected
        // on either axis, including a custom profile that only set its width.
        let axis = |key: &str| self.ini_values.get(key).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
        let large = axis("water_reflection_res_x") > 1024 || axis("water_reflection_res_y") > 512;
        let (w, h) = if large { ("2048", "1024") } else { ("1024", "512") };
        self.ini_values.insert("water_reflection_res_x".into(), w.into());
        self.ini_values.insert("water_reflection_res_y".into(), h.into());
        for (key, val) in [("draw_scale", "100%"), ("lod_scale", "1"), ("grass_lod", "1"), ("ssro_sample_count", "4")] {
            let number = |s: &str| s.trim_end_matches('%').parse::<f32>().unwrap_or(0.0);
            if self.ini_values.get(key).is_none_or(|v| number(v) < number(val)) {
                self.ini_values.insert(key.into(), val.into());
            }
        }
    }

    /// One of [`NATIVE_PROFILES`], and how large its picture is.
    fn set_native(&mut self, name: &str, size: &str) {
        match steady(name) {
            Some(of) if of.open_nr => self.set_steady_nr(size, of),
            Some(of) => self.set_steady_3060(size, "50%", of),
            None => self.set_native_quality(size, name == ENHANCED),
        }
    }

    /// [`STEADY_NATIVE`]. (People and traffic are the player's own choice, and stay.)
    fn set_steady_nr(&mut self, size: &str, of: &Steady) {
        self.set_steady_3060(size, "75%", of);
        if self.open_nr_binding.is_some() {
            self.ini_values.insert("neural_rendering".into(), "on".into());
        }
        self.console = ConsoleTarget::SeriesX;
        // Those of the title's passes that cost the most and show the least, as high as on the Series X or higher (it has reflections and the water's
        // triangles low).
        for key in [
            "lighting_quality", "reflection_quality", "global_illumination_quality", "shadow_alpha_shadow_quality", "shadow_grass_shadows",
            "water_tessellation_quality",
        ] {
            self.ini_values.insert(key.into(), "medium".into());
        }
        // The console's own, where another preset has left less behind.
        for key in ["fur_display_quality", "hair_simulation_quality", "hair_gpu_memory_budget", "deepsurface_quality", "tessellation"] {
            if self.ini_values.get(key).is_some_and(|v| v == "low" || v == "medium") {
                self.ini_values.insert(key.into(), "default".into());
            }
        }
        for key in ["volumetrics_quality", "volumetrics_lighting_quality"] {
            self.ini_values.insert(key.into(), "high".into());
        }
    }

    /// [`STEADY_3060`]: the same surfaces, light and textures as the 1:1 profiles, drawn smaller and made large by DLSS, at an even rate.
    fn set_steady_3060(&mut self, size: &str, part: &str, of: &Steady) {
        // The experimental model is no profile's choice. Whoever allowed it for this card, driver and file and has it on keeps it, in its cheaper form.
        let allowed = self.open_nr_binding.is_some();
        let neural = allowed && self.ini_values.get("neural_rendering").is_some_and(|v| v == "on");
        self.set_native_quality(size, true);
        self.upscaler_scale = of.scale;
        // (Textures are read as fine as the larger picture needs them, and no finer: -0.25 is for a picture drawn at its full size.)
        if of.scale < 1.0 {
            self.mip_bias = "stable".into();
            self.sharpening = 0.3;
            // (As it was released. What it draws less than the console is in [`Self::what_is_on`].)
            self.ini_values.insert("bvh_quality".into(), "low".into());
            self.ini_values.insert("rt_dynamic_shadows".into(), "off".into());
        }
        self.frame_rate = of.rate.into();
        if allowed {
            for (key, val) in [("neural_rendering", if neural { "on" } else { "off" }), ("neural_rendering_scale", part), ("nr_passes", "1")] {
                self.ini_values.insert(key.into(), val.into());
            }
        }
    }

    /// [`PS5_PRO`]. People, traffic and the frame cap are the player's own choice, and stay.
    fn set_ps5_pro(&mut self) {
        let rtx = self.selected_rtx.unwrap_or_else(|| crate::runner::detect_primary_gpu().rtx_gen) != crate::runner::RtxGen::None;
        self.set_native_quality(PS5_PRO_SIZE, rtx);
        self.upscaler = match self.selected_vendor {
            _ if rtx => "dlss",
            Some(0x8086) => "xess",
            _ => "fsr",
        }
        .into();
        self.upscaler_scale = PS5_PRO_SCALE;
        self.sharpening = 0.3;
        self.mip_bias = "stable".into();
        self.console = ConsoleTarget::SeriesX;
        for key in ["global_illumination_quality", "subsurface_scatter_quality", "pom_quality", "particle_quality", "volumetrics_quality", "volumetrics_lighting_quality"] {
            self.ini_values.insert(key.into(), "high".into());
        }
        // The renderer holds the sun's rays at low, and the lamps' at the title's own level (`settings/held.rs`): the maps still have work to do.
        for key in ["directional_shadow_quality", "local_shadow_quality"] {
            self.ini_values.insert(key.into(), "medium".into());
        }
        // The title's own on the larger console. (Trees vanish above it.)
        for key in [
            "bvh_quality", "rt_dynamic_shadows", "rt_local_shadows", "tree_quality", "imposter_quality", "tessellation", "deepsurface_quality",
            "fur_display_quality", "hair_simulation_quality", "hair_gpu_memory_budget",
        ] {
            self.ini_values.insert(key.into(), "default".into());
        }
        for key in ["lod_scale", "grass_lod"] {
            self.ini_values.insert(key.into(), "1.5".into());
        }
    }

    /// A console is chosen. From [`PS5_PRO`] what there was before it comes back. From one console as it is to the other: its size comes too.
    pub fn choose_console(&mut self, console: ConsoleTarget) {
        if console_original(&self.active_profile).is_some() {
            let name = CONSOLE_PROFILES.iter().find(|p| p.1 == console).expect("both are there").0;
            self.set_console_original(name);
            return;
        }
        if self.active_profile == PS5_PRO {
            match self.before_ps5_pro.take() {
                Some((name, before)) => self.apply_profile(&name, before),
                None => _ = self.apply_graphics_preset("Custom"),
            }
        }
        self.console_before = None;
        self.console = console;
    }

    /// One of [`STEADY`] is left for another preset: the cap there was before it comes back, unless the player has chosen another one since. So does the
    /// console.
    fn rate_back(&mut self) {
        if let Some(rate) = self.rate_before.take() && steady(&self.active_profile).is_none_or(|s| s.rate == self.frame_rate) {
            self.frame_rate = rate;
        }
        self.console_back();
    }

    fn console_back(&mut self) {
        if let Some(console) = self.console_before.take() && self.console == ConsoleTarget::SeriesX {
            self.console = console;
        }
    }

    /// An output change on the Play page must not leave a misleading 1:1 badge.
    pub fn check_native_profile(&mut self) {
        if self.departs_from_native(self.ray_tracing) {
            self.mark_custom_graphics_edit();
        }
    }

    /// Whether a 1:1 profile is chosen and the settings are no longer that profile's. (`rays`: ray tracing is on.)
    fn departs_from_native(&self, rays: bool) -> bool {
        if self.active_profile == PS5_PRO {
            return !self.native_renderer || self.resolution != PS5_PRO_SIZE || self.upscaler == "off" || self.upscaler_scale != PS5_PRO_SCALE
                || !self.ray_tracing || self.console != ConsoleTarget::SeriesX || self.frame_generation != "off" || self.supersampling != "off";
        }
        if let Some((console, size)) = console_original(&self.active_profile) {
            return self.resolution != size || self.console != console || self.upscaler != "off" || !rays || self.ray_reconstruction != "off"
                || self.frame_generation != "off" || self.frame_warp || self.supersampling != "off";
        }
        let steady = steady(&self.active_profile);
        let rebuilt = steady.is_some() || self.active_profile == ENHANCED;
        let scale = steady.map_or(1.0, |s| s.scale);
        native_profile_size(&self.active_profile).is_some_and(|size| {
            !self.native_renderer || self.resolution != size || self.upscaler != "dlss"
                || steady.is_some_and(|s| s.open_nr && self.console != ConsoleTarget::SeriesX || self.frame_rate != s.rate)
                || self.upscaler_scale != scale || self.frame_generation != "off" || self.frame_warp
                || rebuilt != (self.ray_reconstruction != "off") || rebuilt && !rays || self.supersampling != "off"
        })
    }

    /// Switches to a built-in graphics preset. Returns `false` for unknown names.
    /// Leaving `Custom` always stores the current settings in `custom_preset` first, and
    /// choosing `Custom` restores them (or captures the current settings if none were saved).
    pub fn apply_graphics_preset(&mut self, name: &str) -> bool {
        if name == "Custom" {
            match self.custom_preset.clone() {
                Some(saved) => self.apply_graphics_fields(saved),
                None => self.custom_preset = Some(self.capture_profile()),
            }
            self.rate_back();
            self.active_profile = "Custom".into();
            return true;
        }
        if name == PS5_PRO {
            if !self.native_renderer { return false; }
            if self.active_profile == "Custom" {
                self.custom_preset = Some(self.capture_profile());
            }
            if self.active_profile != name {
                self.rate_back();
                self.before_ps5_pro = Some((self.active_profile.clone(), self.capture_profile()));
                self.console_before = Some(self.console);
            }
            self.set_ps5_pro();
            self.active_profile = name.to_string();
            return true;
        }
        if console_original(name).is_some() {
            if self.active_profile == "Custom" {
                self.custom_preset = Some(self.capture_profile());
            }
            self.rate_back();
            self.console_before = None;
            self.before_ps5_pro = None;
            self.set_console_original(name);
            return true;
        }
        if let Some(size) = native_profile_size(name) {
            if !self.native_renderer { return false; }
            if self.active_profile == "Custom" {
                self.custom_preset = Some(self.capture_profile());
            }
            if name == ENHANCED && self.active_profile != name && !self.custom_profiles.contains_key(BEFORE_ENHANCED) {
                self.custom_profiles.insert(BEFORE_ENHANCED.into(), self.capture_profile());
            }
            let of = steady(name);
            if of.is_none() {
                self.rate_back();
            }
            if let Some(of) = of.filter(|_| self.active_profile != name) {
                if !self.custom_profiles.contains_key(of.before) {
                    self.custom_profiles.insert(of.before.into(), self.capture_profile());
                }
                // (From one of them to another, the cap of before is still the one of before all.)
                if self.rate_before.is_none() {
                    self.rate_before = Some(self.frame_rate.clone());
                }
                self.console_back();
                if of.open_nr {
                    self.console_before = Some(self.console);
                }
            }
            self.set_native(name, size);
            self.active_profile = name.to_string();
            return true;
        }
        let Some(p) = builtin_profile(name) else {
            return false;
        };
        if self.active_profile == "Custom" {
            self.custom_preset = Some(self.capture_profile());
        }
        self.rate_back();
        self.apply_graphics_fields(p);
        self.active_profile = name.to_string();
        true
    }

    /// [`Self::apply_graphics_preset`] on a card whose own upscaler is `upscaler`. The console's profiles turn every upscaler off; the quality a preset
    /// after them names is that of the card's.
    pub fn apply_preset_on(&mut self, name: &str, upscaler: &str) -> bool {
        let from_console = console_original(&self.active_profile).is_some();
        let applied = self.apply_graphics_preset(name);
        if applied && from_console && matches!(name, "Low" | "Balanced" | "Medium" | "High" | "Ultra") && self.upscaler == "off" {
            self.upscaler = upscaler.into();
        }
        applied
    }

    /// Marks a manual (launcher or in-game F10) graphics edit: switches to `Custom` and auto-saves it.
    pub fn mark_custom_graphics_edit(&mut self) {
        // (What was there is the player's own from here on, its cap and console too.)
        self.rate_before = None;
        self.console_before = None;
        self.before_ps5_pro = None;
        self.active_profile = "Custom".into();
        self.custom_preset = Some(self.capture_profile());
    }

    /// Maps retired preset names (`Performance`, `Quality`, `Stock Xbox`) and unknown names to `Custom`.
    pub fn migrate_active_profile(&mut self) {
        let known = PRESET_ORDER.iter().any(|(n, _)| *n == self.active_profile)
            || native_profile_size(&self.active_profile).is_some()
            || self.active_profile == PS5_PRO
            || console_original(&self.active_profile).is_some()
            || self.custom_profiles.contains_key(&self.active_profile);
        // Once for each edition: whoever plays with a 1:1 preset gets what it is now. (An edit of the graphics makes it
        // Custom, so nothing of the player's own is lost, and what is turned off after that stays off.)
        if self.native_edition < NATIVE_EDITION {
            // (Rays alone may be off here without its being another profile: it is the refresh that turns them on.)
            if self.departs_from_native(true) {
                self.mark_custom_graphics_edit();
            }
            if self.native_renderer && let Some(size) = native_profile_size(&self.active_profile) {
                self.set_native(&self.active_profile.clone(), size);
            }
            // (Off was what there was before there was an Auto, not a choice. Whoever turns it off from here on keeps that.)
            if self.native_edition < 4 && self.dlss_int8_mode == "off" {
                self.dlss_int8_mode = "auto".into();
            }
            self.native_edition = NATIVE_EDITION;
        }
        self.check_native_profile();
        if !known {
            self.active_profile = "Custom".into();
        }
        if self.active_profile == "Custom" && self.custom_preset.is_none() {
            self.custom_preset = Some(self.capture_profile());
        }
    }

    pub fn apply_profile(&mut self, name: &str, p: SettingsProfile) {
        self.active_profile = name.to_string();
        self.rate_before = None;
        self.resolution = p.resolution;
        self.display_mode = p.display_mode;
        self.hdr = p.hdr;
        self.frame_rate = p.frame_rate;
        self.upscaler = p.upscaler;
        self.dlss_preset = p.dlss_preset;
        self.upscaler_scale = p.upscaler_scale;
        self.sharpening = p.sharpening;
        self.upscaler_sharpener = p.upscaler_sharpener;
        self.ray_tracing = p.ray_tracing;
        self.ray_reconstruction = p.ray_reconstruction;
        self.frame_generation = p.frame_generation;
        if let Some(on) = p.frame_warp { self.frame_warp = on; }
        self.frame_generator = p.frame_generator;
        self.mfg_unlocker = p.mfg_unlocker;
        self.reflex = p.reflex;
        self.simulation_fix = p.simulation_fix;
        self.texture_detail = p.texture_detail;
        self.subrender_workers = p.subrender_workers;
        self.ini_values = p.ini_values;
        self.beer_rr = p.beer_rr;
        self.rr_preset = p.rr_preset;
        self.path_tracing = p.path_tracing;
        self.standalone_rtao = p.standalone_rtao;
        self.distant_rt_shadows = p.distant_rt_shadows;
        self.water_light = p.water_light;
        self.sharper_textures = p.sharper_textures;
        self.mip_bias = p.mip_bias;
        self.supersampling = p.supersampling;
        if let Some(on) = p.steady_indirect_light { self.steady_indirect_light = on; }
        if let Some(on) = p.extended_shadows { self.extended_shadows = on; }
        if let Some(mode) = p.dlss_int8_mode { self.dlss_int8_mode = mode; }
        // Apply clean safe NVIDIA driver profile defaults alongside presets
        self.nv_profile = NvProfileConfig::default();
        // Prevent missing character skin bake (black shiny skin) and exposure drops
        if self.pipeline_lasting_ms < 5000 {
            self.pipeline_lasting_ms = 5000;
        }
        self.skip_pipelines = false;
    }

    pub fn write_settings_ini(&self) -> Result<(), String> {
        let path = self.settings_ini_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        let mut merged = self.ini_values.clone();
        // Sync top-level picture overrides into settings.ini (not `resolution`, which is at_launch via CONGAC_RESOLUTION)
        merged.remove("resolution");
        merged.insert("display_mode".into(), self.display_mode.clone());
        // RenoDX HDR is Native-only; Classic gets HDR10
        merged.insert(
            "hdr".into(),
            if self.hdr == "renodx" && !self.native_renderer { "on".to_string() } else { self.hdr.clone() },
        );
        if self.native_renderer && self.frame_rate == "unlimited" {
            // (Native's setting has no such word, and would leave the title's own cap in place.)
            merged.insert("frame_rate".into(), NATIVE_HIGHEST_RATE.into());
        } else if self.frame_rate != "0" {
            merged.insert("frame_rate".into(), self.frame_rate.clone());
        } else {
            merged.insert("frame_rate".into(), "default".into());
        }
        let beer_active = self.beer_rr && self.ray_tracing;
        // Max Ray Tracing (Beer RR) needs DLSS Ray Reconstruction to initialize
        merged.insert(
            "upscaler".into(),
            if beer_active { "dlss".to_string() } else { self.upscaler.clone() },
        );
        if let Some(preset) = Self::upscaler_mode_preset(self.upscaler_scale) {
            merged.insert("upscaler_mode".into(), preset.into());
        }
        merged.insert("upscaler_sharpening".into(), Self::sharpening_to_ini(self.sharpening));
        merged.insert("upscaler_sharpener".into(), self.upscaler_sharpener.clone());
        if self.ray_tracing {
            merged.insert("ray_tracing".into(), "hardware".into());
            // Force RR on for Beer RT so it initializes even on 8-12 GB cards without stepping aside
            let rr = if beer_active && matches!(self.ray_reconstruction.as_str(), "off" | "default") {
                "force on".to_string()
            } else {
                self.ray_reconstruction.clone()
            };
            merged.insert("ray_reconstruction".into(), rr);
            merged.insert("beer_rr".into(), if beer_active { "on" } else { "off" }.into());
        } else {
            merged.insert("beer_rr".into(), "off".into());
            merged.insert("ray_tracing".into(), "off".into());
            merged.insert("ray_reconstruction".into(), "off".into());
            merged.insert("bvh_quality".into(), "low".into());
            merged.insert("rt_directional_shadows".into(), "low".into());
            merged.insert("rt_local_shadows".into(), "low".into());
            merged.insert("rt_lod_light_shadows".into(), "off".into());
            merged.insert("rt_dynamic_shadows".into(), "off".into());
        }
        merged.insert("frame_generation".into(), self.frame_generation.clone());
        // XeFG SM86 hooks Streamline DLSS-G and routes it to XeSS-FG, so the title sees `dlss`
        merged.insert(
            "frame_generator".into(),
            if self.frame_generator == "xefg_sm86" { "dlss".to_string() } else { self.frame_generator.clone() },
        );
        merged.insert("reflex".into(), self.reflex.clone());
        if self.native_renderer {
            merged.remove("simulation_fix");
        } else {
            merged.insert("simulation_fix".into(), if self.simulation_fix { "on" } else { "off" }.into());
        }
        merged.insert(
            "frame_warp".into(),
            if self.frame_warp { "on" } else { "off" }.into(),
        );
        merged.insert("texture_detail".into(), self.texture_detail.clone());

        // v2.2.0 picture, ray tracing, HUD and engine options
        let onoff = |v: bool| -> String { if v { "on" } else { "off" }.to_string() };
        merged.insert("yellow_filter".into(), self.yellow_filter.clone());
        merged.insert("aspect_ratio".into(), self.aspect_ratio.clone());
        merged.insert("rr_preset".into(), self.rr_preset.clone());
        merged.insert("path_tracing".into(), self.path_tracing.clone());
        merged.insert("standalone_rtao".into(), onoff(self.standalone_rtao));
        merged.insert("distant_rt_shadows".into(), onoff(self.distant_rt_shadows));
        merged.insert("water_light".into(), onoff(self.water_light));
        merged.insert("sharper_textures".into(), onoff(self.sharper_textures));
        merged.insert("mip_bias".into(), self.mip_bias.clone());
        merged.insert("hud_placement".into(), self.hud_placement.clone());
        merged.insert("hud_scale".into(), self.hud_scale.clone());
        merged.insert("pause_bars".into(), onoff(self.pause_bars));
        merged.insert("cutscene_bars".into(), onoff(self.cutscene_bars));
        merged.insert("supersampling".into(), self.supersampling.clone());
        merged.insert("stretch".into(), onoff(self.stretch));
        merged.insert("pace".into(), self.pace.clone());
        merged.insert("skip_intro".into(), self.skip_intro.clone());
        merged.insert("skip_start".into(), onoff(self.skip_start));
        merged.insert("job_wake".into(), onoff(self.job_wake));
        merged.insert("update_first".into(), self.update_first.clone());
        merged.insert("vram_guard".into(), onoff(self.vram_guard));
        merged.insert("xess_even".into(), onoff(self.xess_even));

        // Real-time SDR & HDR color grading + native HDR calibration
        let fmt_f32 = |v: f32, def: f32| -> String {
            if (v - def).abs() < 0.002 {
                "default".to_string()
            } else {
                let s = format!("{v:.2}");
                let s = s.trim_end_matches('0').trim_end_matches('.');
                if s == "-0" || s.is_empty() { "0".to_string() } else { s.to_string() }
            }
        };
        let fmt_u32 = |v: u32, def: u32| -> String {
            if v == def { "default".to_string() } else { v.to_string() }
        };
        let c = &self.color;
        merged.insert("color_grade".into(), if c.enabled { "on" } else { "off" }.into());
        merged.insert("color_exposure".into(), fmt_f32(c.exposure, 0.0));
        merged.insert("color_brightness".into(), fmt_f32(c.brightness, 0.0));
        merged.insert("color_contrast".into(), fmt_f32(c.contrast, 1.0));
        merged.insert("color_gamma".into(), fmt_f32(c.gamma, 1.0));
        merged.insert("color_shadows".into(), fmt_f32(c.shadows, 0.0));
        merged.insert("color_highlights".into(), fmt_f32(c.highlights, 0.0));
        merged.insert("color_black_level".into(), fmt_f32(c.black_level, 0.0));
        merged.insert("color_saturation".into(), fmt_f32(c.saturation, 1.0));
        merged.insert("color_vibrance".into(), fmt_f32(c.vibrance, 0.0));
        merged.insert("color_temperature".into(), fmt_f32(c.temperature, 0.0));
        merged.insert("color_tint".into(), fmt_f32(c.tint, 0.0));
        merged.insert("color_red_gain".into(), fmt_f32(c.red_gain, 1.0));
        merged.insert("color_green_gain".into(), fmt_f32(c.green_gain, 1.0));
        merged.insert("color_blue_gain".into(), fmt_f32(c.blue_gain, 1.0));
        merged.insert("color_clarity".into(), fmt_f32(c.clarity, 0.0));
        merged.insert("color_hdr_knee".into(), fmt_f32(c.hdr_knee, 0.0));
        merged.insert("hdr_peak_brightness".into(), fmt_u32(c.hdr_peak_brightness, 1000));
        merged.insert("hdr_black_level".into(), fmt_u32(c.hdr_black_level, 50));
        merged.insert("hdr_brightness".into(), fmt_u32(c.hdr_brightness, 50));
        merged.insert("hdr_paper_white".into(), fmt_u32(c.hdr_paper_white, 150));

        // Every key the launcher manages. A managed key missing from `merged` was reset to
        // default (by the user or a preset), so its stale value must not survive in settings.ini.
        let known_keys: std::collections::HashSet<&str> = crate::catalog::INI_SETTINGS
            .iter()
            .map(|d| d.key)
            .chain(RT_INI_KEYS.iter().copied())
            .collect();

        if let Ok(existing) = fs::read_to_string(&path) {
            let mut out = String::with_capacity(existing.len() + 1024);
            let mut written_keys = std::collections::HashSet::new();
            for line in existing.lines() {
                let trimmed = line.trim();
                if !trimmed.is_empty() && !trimmed.starts_with(';') && !trimmed.starts_with('#') && !trimmed.starts_with('[') {
                    if let Some((k, _)) = trimmed.split_once('=') {
                        let key = k.trim();
                        // This dt clamp belongs to the classic renderer. Keep its preference in JSON.
                        if self.native_renderer && key == "simulation_fix" {
                            continue;
                        }
                        if !written_keys.insert(key.to_string()) {
                            // Deduplicate any accidentally duplicated keys
                            continue;
                        }
                        if let Some(val) = merged.get(key) {
                            out.push_str(key);
                            out.push_str(" = ");
                            out.push_str(val);
                            out.push_str("\r\n");
                        } else if known_keys.contains(key) {
                            out.push_str(key);
                            out.push_str(" = default\r\n");
                        } else {
                            // Preserve unknown third-party / Native-only keys verbatim
                            out.push_str(line);
                            out.push_str("\r\n");
                        }
                        continue;
                    }
                }
                out.push_str(line);
                out.push_str("\r\n");
            }
            // Append any extra non-default keys not yet present (group color/hdr under [color])
            let mut extra_color: Vec<(&String, &String)> = Vec::new();
            let mut extra_other: Vec<(&String, &String)> = Vec::new();
            for (k, v) in &merged {
                if !written_keys.contains(k) && v != "default" {
                    if k.starts_with("color_") || k.starts_with("hdr_") {
                        extra_color.push((k, v));
                    } else {
                        extra_other.push((k, v));
                    }
                }
            }
            for (k, v) in extra_other {
                out.push_str(k);
                out.push_str(" = ");
                out.push_str(v);
                out.push_str("\r\n");
            }
            if !extra_color.is_empty() {
                if !existing.lines().any(|l| l.trim().eq_ignore_ascii_case("[color]")) {
                    out.push_str("\r\n[color]\r\n");
                }
                for (k, v) in extra_color {
                    out.push_str(k);
                    out.push_str(" = ");
                    out.push_str(v);
                    out.push_str("\r\n");
                }
            }
            // Atomic write-then-rename so congac.exe never reads a half-written file
            let tmp = path.with_extension("ini.tmp");
            if fs::write(&tmp, &out).is_ok() && fs::rename(&tmp, &path).is_ok() {
                // done
            } else {
                fs::write(&path, out).map_err(|e| e.to_string())?;
            }
        } else {
            let mut out = String::from("; Generated by Congac Launcher\r\n[picture]\r\n");
            let mut color_lines = Vec::new();
            for (k, v) in &merged {
                if v != "default" {
                    if k.starts_with("color_") || k.starts_with("hdr_") {
                        color_lines.push(format!("{k} = {v}\r\n"));
                    } else {
                        out.push_str(&format!("{k} = {v}\r\n"));
                    }
                }
            }
            if !color_lines.is_empty() {
                out.push_str("\r\n[color]\r\n");
                for l in color_lines {
                    out.push_str(&l);
                }
            }
            fs::write(&path, out).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Locates `nvngx_latewarp.dll` in the same folders `congac.exe` searches.
    pub fn latewarp_dll_path(&self) -> Option<PathBuf> {
        let mut dirs: Vec<PathBuf> = Vec::new();
        let base = exe_dir();
        dirs.push(base.clone());
        dirs.push(base.join("dlss"));
        dirs.push(base.join("sdk").join("dlss"));
        dirs.push(base.join("streamline"));
        if !self.dlss_path.trim().is_empty() {
            dirs.push(resolve_path(&self.dlss_path));
        }
        for dir in &dirs {
            let dll = dir.join("nvngx_latewarp.dll");
            if dll.is_file() {
                return Some(dll);
            }
        }
        fn find_rec(dir: &Path, target: &str, depth: usize) -> Option<PathBuf> {
            if depth == 0 || !dir.is_dir() {
                return None;
            }
            for entry in fs::read_dir(dir).ok()?.flatten() {
                let p = entry.path();
                if p.is_file()
                    && p.file_name()
                        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(target))
                {
                    return Some(p);
                }
                if p.is_dir() {
                    if let Some(hit) = find_rec(&p, target, depth - 1) {
                        return Some(hit);
                    }
                }
            }
            None
        }
        find_rec(Path::new(r"C:\ProgramData\NVIDIA\NGX\models\latewarp"), "nvngx_latewarp.dll", 4)
    }
}

#[cfg(test)]
mod jf_ini_tests {
    use super::{ini_pairs, merge_ini_file, trim_float};

    #[test]
    fn merge_preserves_extra_keys_and_comments() {
        let dir = std::env::temp_dir().join(format!("congac-jf-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("bindings.ini");
        std::fs::write(&path, "# user comment\n[Mouse]\naimsensitivity = 0.002\nCustomKey = keep me\n").unwrap();
        merge_ini_file(&path, &[("AimSensitivity", "0.0015".into()), ("MouseCar", "vehicle".into())]).unwrap();
        let out = std::fs::read_to_string(&path).unwrap();
        assert!(out.contains("# user comment"));
        assert!(out.contains("[Mouse]"));
        assert!(out.contains("CustomKey = keep me"));
        assert!(out.contains("AimSensitivity = 0.0015"));
        assert!(!out.contains("0.002\r\n"));
        assert!(out.contains("MouseCar = vehicle"));
        let pairs = ini_pairs(&out);
        assert_eq!(pairs.iter().filter(|(k, _)| k.eq_ignore_ascii_case("AimSensitivity")).count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn heals_semicolon_header_and_writes_hash_comments() {
        let dir = std::env::temp_dir().join(format!("congac-jf-heal-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        // Older launcher builds wrote a `;` header that native_input.dll cannot parse
        let old = dir.join("bindings.ini");
        std::fs::write(&old, "; Written by Congac Launcher -> Controls (JF PC Native Controls)\r\nVehicleAutoCenter = 1\r\n").unwrap();
        merge_ini_file(&old, &[("VehicleAutoCenter", "on".into())]).unwrap();
        let out = std::fs::read_to_string(&old).unwrap();
        assert!(out.starts_with("# Written by Congac Launcher"));
        assert!(!out.lines().any(|l| l.trim_start().starts_with(';')));
        assert!(out.contains("VehicleAutoCenter = on"));
        // Fresh files get a `#` header too
        let fresh = dir.join("native-input.ini");
        let _ = std::fs::remove_file(&fresh);
        merge_ini_file(&fresh, &[("MenuKey", "F2".into())]).unwrap();
        let out = std::fs::read_to_string(&fresh).unwrap();
        assert!(out.starts_with("# Written by Congac Launcher"));
        assert!(!out.contains(';'));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn portable_first_run_needs_no_optional_frame_generation_dlls() {
        let mut cfg = super::LauncherConfig::default();
        assert_eq!(cfg.frame_rate, "30");
        assert_eq!((cfg.frame_generation.as_str(), cfg.mfg_unlocker, cfg.frame_warp), ("off", false, false));
        assert!(cfg.check_updates_on_startup);
        cfg.check_updates_on_startup = false;
        cfg.custom_profiles.insert("Use later".into(), cfg.capture_profile());
        cfg.apply_graphics_preset("Default");
        assert!(cfg.custom_profiles.contains_key("Use later"));
        assert!(!cfg.check_updates_on_startup);
        assert_eq!((cfg.frame_rate.as_str(), cfg.frame_generation.as_str()), ("30", "off"));
    }

    #[test]
    fn trims_floats() {
        assert_eq!(trim_float(0.0015, 5), "0.0015");
        assert_eq!(trim_float(0.30, 2), "0.3");
        assert_eq!(trim_float(1.0, 2), "1");
    }
}

#[cfg(test)]
mod preset_tests {
    use super::{LauncherConfig, PRESET_ORDER, builtin_profile};
    use crate::catalog::INI_SETTINGS;
    use std::fs;
    use std::path::PathBuf;

    fn temp_cfg(tag: &str) -> (LauncherConfig, PathBuf) {
        let dir = std::env::temp_dir().join(format!("congac-preset-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cfg = LauncherConfig {
            data_dir: dir.to_string_lossy().into_owned(),
            ..LauncherConfig::of_old_files()
        };
        (cfg, dir)
    }

    /// `(key, value)` of every catalog-managed key line in settings.ini.
    fn managed_lines(cfg: &LauncherConfig) -> Vec<(String, String)> {
        let txt = fs::read_to_string(cfg.settings_ini_path()).unwrap();
        txt.lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            .filter(|(k, _)| INI_SETTINGS.iter().any(|d| d.key == k))
            .collect()
    }

    const THIRD_PARTY: &str = "third_party_mod_key";

    fn graphics_ini(cfg: &LauncherConfig) -> std::collections::BTreeMap<String, String> {
        let mut m = cfg.ini_values.clone();
        m.remove(THIRD_PARTY);
        m
    }

    #[test]
    fn native_writes_the_real_cap_and_leaves_the_classic_clamp_in_json() {
        let (mut cfg, dir) = temp_cfg("native-cap");
        cfg.native_renderer = false;
        cfg.simulation_fix = true;
        cfg.frame_rate = "48".into();
        cfg.frame_generation = "off".into();
        cfg.write_settings_ini().unwrap();
        let file = cfg.settings_ini_path();
        assert!(fs::read_to_string(&file).unwrap().contains("simulation_fix = on"));
        cfg.native_renderer = true;
        cfg.write_settings_ini().unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(!text.contains("simulation_fix"));
        assert!(text.contains("frame_rate = 48"));
        assert!(text.contains("frame_generation = off"));
        assert!(cfg.simulation_fix);
        cfg.native_renderer = false;
        cfg.write_settings_ini().unwrap();
        assert!(fs::read_to_string(&file).unwrap().contains("simulation_fix = on"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn whole_numbers_become_auto_once_and_stay_off_when_turned_off() {
        let (mut cfg, dir) = temp_cfg("int8-auto");
        (cfg.active_profile, cfg.dlss_int8_mode, cfg.native_edition) = ("Custom".into(), "off".into(), 3);
        cfg.migrate_active_profile();
        assert_eq!((cfg.dlss_int8_mode.as_str(), cfg.active_profile.as_str(), cfg.native_edition), ("auto", "Custom", super::NATIVE_EDITION));
        cfg.dlss_int8_mode = "off".into();
        cfg.migrate_active_profile();
        assert_eq!(cfg.dlss_int8_mode, "off");
        // (A mode somebody chose is not touched.)
        (cfg.dlss_int8_mode, cfg.native_edition) = ("m-perf".into(), 3);
        cfg.migrate_active_profile();
        assert_eq!(cfg.dlss_int8_mode, "m-perf");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn native_profiles_round_trip_at_one_to_one() {
        let (mut cfg, dir) = temp_cfg("one-to-one");
        cfg.native_renderer = true;
        cfg.upscaler_scale = 0.58;
        cfg.frame_generation = "3x".into();
        cfg.frame_warp = true;
        cfg.frame_warp_with_fg = true;
        cfg.ray_reconstruction = "on".into();
        cfg.texture_detail = "1 level down".into();
        cfg.ini_values.insert("draw_scale".into(), "125%".into());
        cfg.ini_values.insert("lighting_quality".into(), "ultra".into());
        for &(name, size) in super::NATIVE_PROFILES.iter().filter(|p| !super::is_steady(p.0)) {
            assert!(cfg.apply_graphics_preset(name));
            cfg.write_settings_ini().unwrap();
            let ini = fs::read_to_string(cfg.settings_ini_path()).unwrap();
            let rebuilt = name == super::ENHANCED;
            assert_eq!(cfg.dlss_int8_mode, "auto");
            for line in ["upscaler_mode = native", "frame_generation = off", "motion_blur = off", "ray_tracing = hardware",
                         if rebuilt { "ray_reconstruction = on" } else { "ray_reconstruction = off" }, "texture_detail = full", "frame_warp = off", "reflection_estimate = on",
                         if rebuilt { "mip_bias = -0.5" } else { "mip_bias = -0.25" }, if rebuilt { "upscaler_sharpening = 0.1" } else { "upscaler_sharpening = 0.3" }] {
                assert_eq!(ini.lines().filter(|s| s.trim() == line).count(), 1, "{line}");
            }
            cfg.load_settings_ini();
            cfg.migrate_active_profile();
            assert_eq!(cfg.active_profile, name);
            assert_eq!(cfg.resolution, size);
            assert_eq!(cfg.upscaler_scale, 1.0);
            assert_eq!(cfg.ini_values["draw_scale"], "125%");
            assert_eq!(cfg.ini_values["lighting_quality"], "ultra");
            assert!(!cfg.frame_warp_with_fg);
            // One kept from an earlier edition gets the preset as it is now, once; what is turned off later stays off, in the same preset.
            cfg.ray_tracing = false;
            cfg.ini_values.insert("water_quality".into(), "medium".into());
            for (key, val) in [("vehicle_hd_count", "1"), ("vehicle_lod_bias", "-1"), ("small_cull_threshold", "4"), ("pom_quality", "low")] {
                cfg.ini_values.insert(key.into(), val.into());
            }
            cfg.native_edition = 0;
            cfg.migrate_active_profile();
            assert!(cfg.ray_tracing && cfg.native_edition == super::NATIVE_EDITION);
            assert_eq!(cfg.ini_values["water_quality"], "high");
            for key in ["vehicle_hd_count", "vehicle_lod_bias", "small_cull_threshold"] {
                assert_eq!(cfg.ini_values[key], "default", "{key}");
            }
            assert_eq!(cfg.ini_values["pom_quality"], "medium");
            assert_eq!(cfg.ini_values["lighting_quality"], "ultra");
            assert_eq!(cfg.resolution, size);
            // (Without rays there is nothing to reconstruct: that is another profile.)
            cfg.ray_tracing = false;
            cfg.migrate_active_profile();
            assert!(!cfg.ray_tracing);
            assert_eq!(cfg.active_profile, if rebuilt { "Custom" } else { name });
        }
        // What there was before the one with Ray Reconstruction is kept, and is not taken anew each time.
        let before = cfg.custom_profiles[super::BEFORE_ENHANCED].clone();
        assert_eq!((before.resolution.as_str(), before.ray_reconstruction.as_str()), ("1920x1080", "off"));
        assert!(cfg.apply_graphics_preset("900p 1:1") && cfg.apply_graphics_preset(super::ENHANCED));
        assert_eq!(cfg.custom_profiles[super::BEFORE_ENHANCED].resolution, "1920x1080");
        cfg.ray_reconstruction = "off".into();
        cfg.check_native_profile();
        assert_eq!(cfg.active_profile, "Custom");
        assert!(cfg.apply_graphics_preset("900p 1:1"));
        cfg.resolution = "1280x720".into();
        cfg.check_native_profile();
        assert_eq!(cfg.active_profile, "Custom");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_steady_profile_has_its_own_cap_and_gives_the_old_one_back() {
        let (mut cfg, dir) = temp_cfg("steady");
        (cfg.native_renderer, cfg.frame_rate, cfg.frame_warp) = (true, "60".into(), true);
        cfg.resolution = "1920x1080".into();
        let custom = cfg.graphics_snapshot();
        assert!(cfg.apply_graphics_preset(super::STEADY_3060));
        cfg.write_settings_ini().unwrap();
        let ini = fs::read_to_string(cfg.settings_ini_path()).unwrap();
        for line in ["frame_rate = 25", "upscaler = dlss", "upscaler_mode = quality", "ray_tracing = hardware", "ray_reconstruction = on", "texture_detail = full",
                     "sharper_textures = on", "mip_bias = stable", "frame_generation = off", "frame_warp = off", "neural_rendering = off"] {
            assert_eq!(ini.lines().filter(|s| s.trim() == line).count(), 1, "{line}");
        }
        cfg.load_settings_ini();
        cfg.migrate_active_profile();
        assert_eq!((cfg.active_profile.as_str(), cfg.resolution.as_str(), cfg.dlss_preset.as_str()), (super::STEADY_3060, "1600x900", "E"));
        assert!(!cfg.frame_warp && cfg.frame_generation == "off");
        // Chosen twice it does not take its own cap for the one of before.
        assert!(cfg.apply_graphics_preset(super::STEADY_3060));
        assert!(cfg.apply_graphics_preset("Custom"));
        assert_eq!((cfg.frame_rate.as_str(), cfg.rate_before.as_deref()), ("60", None));
        assert_eq!(cfg.graphics_snapshot(), custom);
        assert_eq!(cfg.custom_profiles[super::BEFORE_STEADY_3060].frame_rate, "60");
        // Another cap is the player's, and another profile.
        assert!(cfg.apply_graphics_preset(super::STEADY_3060));
        cfg.frame_rate = "30".into();
        cfg.check_native_profile();
        assert_eq!(cfg.active_profile, "Custom");
        assert!(cfg.apply_graphics_preset("900p 1:1"));
        assert_eq!((cfg.frame_rate.as_str(), cfg.upscaler_scale, cfg.mip_bias.as_str()), ("30", 1.0, "-0.25"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn no_cap_is_the_highest_one_for_native() {
        let (mut cfg, dir) = temp_cfg("no-cap");
        for (native, rate) in [(true, "240"), (false, "unlimited")] {
            (cfg.native_renderer, cfg.frame_rate) = (native, "unlimited".into());
            cfg.write_settings_ini().unwrap();
            assert!(fs::read_to_string(cfg.settings_ini_path()).unwrap().lines().any(|l| l.trim() == format!("frame_rate = {rate}")));
            cfg.load_settings_ini();
            assert_eq!(cfg.frame_rate, "unlimited");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_profile_with_open_nr_is_a_series_x_and_gives_everything_back() {
        use super::ConsoleTarget::{SeriesS, SeriesX};
        let (mut cfg, dir) = temp_cfg("steady-nr");
        (cfg.native_renderer, cfg.frame_rate, cfg.console) = (true, "40".into(), SeriesS);
        cfg.ini_values.insert("crowd_density".into(), "25%".into());
        cfg.ini_values.insert("hair_simulation_quality".into(), "low".into());
        cfg.open_nr_binding = Some(["RTX 3060", "610.88", "hash"].map(String::from));
        let custom = cfg.graphics_snapshot();
        // By way of the other one: the cap of before both comes back, and what it wrote into the game's file does not stay.
        assert!(cfg.apply_graphics_preset(super::STEADY_3060));
        cfg.write_settings_ini().unwrap();
        assert_eq!((cfg.console, cfg.ini_values["neural_rendering"].as_str()), (SeriesS, "off"));
        assert!(cfg.apply_graphics_preset(super::STEADY_NATIVE));
        cfg.write_settings_ini().unwrap();
        let ini = fs::read_to_string(cfg.settings_ini_path()).unwrap();
        // (It draws the whole 1600x900, with the rays the console has or better ones.)
        assert_eq!((cfg.resolution.as_str(), cfg.upscaler_scale, cfg.mip_bias.as_str()), ("1600x900", 1.0, "-0.5"));
        for line in ["rt_directional_shadows = low", "frame_rate = 22", "upscaler = dlss", "upscaler_mode = native", "ray_tracing = hardware", "ray_reconstruction = on", "texture_detail = full", "rt_local_shadows = low",
                     "neural_rendering = on", "neural_rendering_scale = 75%", "nr_passes = 1", "frame_generation = off", "frame_warp = off", "path_tracing = off", "draw_scale = 100%",
                     "lighting_quality = medium", "directional_shadow_quality = high", "local_shadow_quality = high", "water_quality = high", "volumetrics_quality = high",
                     "texture_quality = high", "ped_max_texture_quality = ultra", "crowd_density = 25%"] {
            assert_eq!(ini.lines().filter(|s| s.trim() == line).count(), 1, "{line}");
        }
        for key in ["bvh_quality", "rt_dynamic_shadows"] {
            assert!(!ini.lines().any(|s| s.split_once('=').is_some_and(|(k, v)| k.trim() == key && v.trim() != "default")), "{key}");
        }
        cfg.load_settings_ini();
        cfg.migrate_active_profile();
        assert_eq!((cfg.active_profile.as_str(), cfg.console), (super::STEADY_NATIVE, SeriesX));
        // (What a lower preset left behind is the console's own again.)
        assert!(!ini.lines().any(|s| s.trim() == "hair_simulation_quality = low"));
        // The Series S is another profile, and the player's choice.
        let mut other = cfg.clone();
        other.console = SeriesS;
        other.check_native_profile();
        assert_eq!((other.active_profile.as_str(), other.console), ("Custom", SeriesS));
        // The way back by another 1:1 profile.
        let mut full = cfg.clone();
        assert!(full.custom_profiles.contains_key(super::BEFORE_STEADY_NATIVE));
        assert!(full.apply_graphics_preset("900p 1:1"));
        assert_eq!((full.frame_rate.as_str(), full.console, full.ray_reconstruction.as_str()), ("40", SeriesS, "off"));
        cfg.write_settings_ini().unwrap();
        assert!(cfg.apply_graphics_preset("Custom"));
        assert_eq!((cfg.frame_rate.as_str(), cfg.console, cfg.graphics_snapshot()), ("40", SeriesS, custom));
        assert!(cfg.rate_before.is_none() && cfg.console_before.is_none());
        // Without permission for the model it stays off.
        cfg.open_nr_binding = None;
        assert!(cfg.apply_graphics_preset(super::STEADY_NATIVE));
        assert_eq!(cfg.ini_values["neural_rendering"], "off");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_steady_profile_never_turns_the_experimental_model_on() {
        let nr = |cfg: &LauncherConfig| ["neural_rendering", "neural_rendering_scale", "nr_passes"].map(|k| cfg.ini_values.get(k).cloned().unwrap_or_default());
        for (bound, on, is) in [(false, "off", ["off", "", ""]), (false, "on", ["off", "", ""]), (true, "off", ["off", "50%", "1"]), (true, "on", ["on", "50%", "1"])] {
            let mut cfg = LauncherConfig { native_renderer: true, ..LauncherConfig::default() };
            cfg.open_nr_binding = bound.then(|| ["RTX 3060", "610.88", "hash"].map(String::from));
            cfg.ini_values.insert("neural_rendering".into(), on.into());
            assert!(cfg.apply_graphics_preset(super::STEADY_3060));
            assert_eq!(nr(&cfg), is.map(String::from), "{bound} {on}");
            assert_eq!(cfg.open_nr_binding.is_some(), bound);
        }
        assert!(LauncherConfig::of_old_files().active_profile == "Custom" && LauncherConfig::default().rate_before.is_none());
    }

    fn card(name: &str, vendor: u32, gb: u64, dxr: bool) -> crate::gpu::Card {
        crate::gpu::Card { name: name.into(), vendor, mb: gb * 1024 - 100, dxr, details: "probed".into(), ..Default::default() }
    }

    #[test]
    fn a_new_player_starts_with_the_console_as_it_is() {
        use super::{CONSOLE_S, CONSOLE_X, ConsoleTarget::{SeriesS, SeriesX}};
        let (_, dir) = temp_cfg("first");
        let mut cfg = LauncherConfig { data_dir: dir.to_string_lossy().into_owned(), ..LauncherConfig::read_at(&dir.join("none.json")) };
        assert!(cfg.fresh);
        assert_eq!((cfg.active_profile.as_str(), cfg.resolution.as_str(), cfg.console), (CONSOLE_S, "1920x1080", SeriesS));
        // Nothing of the launcher's: no key of the title's settings is named, motion blur, depth of field and heat haze among them.
        for (name, size, console) in [(CONSOLE_S, "1920x1080", SeriesS), (CONSOLE_X, "3840x2160", SeriesX)] {
            assert!(cfg.apply_graphics_preset(name));
            assert!(cfg.ini_values.iter().all(|(k, v)| v == if k == "neural_rendering" { "off" } else { "default" }), "{:?}", cfg.ini_values);
            cfg.write_settings_ini().unwrap();
            assert_eq!((cfg.active_profile.as_str(), cfg.resolution.as_str(), cfg.console), (name, size, console));
            assert_eq!((cfg.upscaler.as_str(), cfg.frame_generation.as_str(), cfg.frame_warp, cfg.ray_reconstruction.as_str(), cfg.frame_rate.as_str()), ("off", "off", false, "off", "30"));
            // What the game is given says the same, and it is still that profile after the file has been read again.
            fs::write(cfg.settings_ini_path(), "motion_blur = off\ndepth_of_field = off\nheat_haze = off\ntexture_quality = low\nbvh_quality = low\nneural_rendering = on\n").unwrap();
            cfg.write_settings_ini().unwrap();
            let ini = fs::read_to_string(cfg.settings_ini_path()).unwrap();
            // (A run of the game with just what a new player gets.)
            if let Ok(to) = std::env::var("CONGAC_TEST_INI_TO") {
                fs::write(std::path::Path::new(&to).join(format!("{}.ini", console.cli_arg())), &ini).unwrap();
            }
            for key in ["motion_blur", "depth_of_field", "heat_haze", "texture_quality", "bvh_quality", "rt_directional_shadows", "directional_shadow_quality", "vrs_enabled"] {
                let named: Vec<&str> = ini.lines().filter_map(|l| l.split_once('=')).filter(|(k, _)| k.trim() == key).map(|(_, v)| v.trim()).collect();
                assert!(named.iter().all(|v| *v == "default"), "{name} {key}: {named:?}");
            }
            for line in ["upscaler = off", "upscaler_mode = quality", "ray_tracing = hardware", "ray_reconstruction = off", "frame_generation = off", "frame_rate = 30", "supersampling = off", "neural_rendering = off"] {
                assert_eq!(ini.lines().filter(|l| l.trim() == line).count(), 1, "{name}: {line}");
            }
            let mut again: LauncherConfig = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
            again.load_settings_ini();
            again.migrate_active_profile();
            assert_eq!((again.active_profile.as_str(), again.graphics_snapshot(), again.resolution.as_str()), (name, cfg.graphics_snapshot(), size));
            // An edit makes it the player's own.
            again.resolution = "1600x900".into();
            again.check_native_profile();
            assert_eq!(again.active_profile, "Custom");
        }
        // The other console brings its own size.
        cfg.choose_console(SeriesS);
        assert_eq!((cfg.active_profile.as_str(), cfg.resolution.as_str()), (CONSOLE_S, "1920x1080"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_preset_after_the_console_has_the_upscaler_it_speaks_of() {
        let (_, dir) = temp_cfg("after-console");
        let mut cfg = LauncherConfig::read_at(&dir.join("none.json"));
        assert!(cfg.apply_preset_on("Low", "fsr"));
        assert_eq!((cfg.upscaler.as_str(), cfg.active_profile.as_str()), ("fsr", "Low"));
        // What the player turned off stays off, and the console's own stays the console's.
        cfg.upscaler = "off".into();
        assert!(cfg.apply_preset_on("Medium", "fsr"));
        assert_eq!(cfg.upscaler, "off");
        assert!(cfg.apply_preset_on(super::CONSOLE_X, "dlss") && cfg.upscaler == "off");
        assert!(cfg.apply_preset_on("Default", "dlss") && cfg.upscaler == "off");
        fs::remove_dir_all(dir).unwrap();
    }

    /// With `CONGAC_TEST_PROFILES_TO` naming a folder: what the game is given by every profile, for measured runs of the profiles as they are.
    #[test]
    fn every_profile_writes_its_settings() {
        for (i, (name, _)) in super::PRESET_ORDER.iter().enumerate() {
            let (_, dir) = temp_cfg(&format!("profile{i}"));
            let mut cfg = LauncherConfig { data_dir: dir.to_string_lossy().into_owned(), ..LauncherConfig::read_at(&dir.join("none.json")) };
            assert!(cfg.apply_graphics_preset(name), "{name}");
            cfg.write_settings_ini().unwrap();
            let ini = fs::read_to_string(cfg.settings_ini_path()).unwrap();
            assert!(ini.lines().any(|l| l.trim() == format!("upscaler = {}", cfg.upscaler)), "{name}");
            if let Ok(to) = std::env::var("CONGAC_TEST_PROFILES_TO") {
                let of = format!("; {name}|{}|{}|{}|{}|{}|{}", cfg.console.cli_arg(), cfg.resolution, cfg.dlss_preset, cfg.steady_indirect_light, cfg.extended_shadows, cfg.upscaler_scale);
                fs::write(std::path::Path::new(&to).join(format!("{i:02}.ini")), format!("{of}\n{ini}")).unwrap();
            }
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn the_profile_for_a_card_is_what_it_can_do_and_says_so() {
        use super::ConsoleTarget::{SeriesS, SeriesX};
        for (card, ram, name, size, console, rays, rebuilt, upscaler, short) in [
            (Some(card("NVIDIA GeForce RTX 3060", 0x10de, 12, true)), 32, super::ENHANCED, "1600x900", SeriesX, true, true, "dlss", ""),
            // (The larger console's settings want its memory.)
            (Some(card("NVIDIA GeForce RTX 3060", 0x10de, 12, true)), 16, super::ENHANCED, "1600x900", SeriesS, true, true, "dlss", ""),
            (Some(card("NVIDIA GeForce RTX 2060", 0x10de, 12, true)), 32, "Medium", "1600x900", SeriesS, true, false, "dlss", "RTX 3060"),
            (Some(card("NVIDIA GeForce RTX 4060", 0x10de, 8, true)), 32, "Balanced", "1600x900", SeriesS, false, false, "dlss", "10 GB of its own memory (this one has 8)"),
            (Some(card("AMD Radeon RX 7800 XT", 0x1002, 16, true)), 32, "Medium", "1600x900", SeriesS, true, false, "fsr", "NVIDIA RTX"),
            (Some(card("AMD Radeon RX 5700 XT", 0x1002, 8, false)), 32, "Balanced", "1600x900", SeriesS, false, false, "fsr", "DXR 1.1"),
            (Some(card("NVIDIA GeForce GTX 1650", 0x10de, 4, false)), 16, "Low", "1280x720", SeriesS, false, false, "fsr", "NVIDIA RTX"),
            (Some(crate::gpu::Card { name: "?".into(), mb: 12000, ..Default::default() }), 32, "Low", "1280x720", SeriesS, false, false, "fsr", "can be asked"),
            (None, 32, "Balanced", "1280x720", SeriesS, false, false, "off", ""),
        ] {
            let (_, dir) = temp_cfg("start");
            let mut cfg = LauncherConfig { fresh: true, data_dir: dir.to_string_lossy().into_owned(), ..LauncherConfig::default() };
            cfg.controls.mouse_sensitivity = 0.0021;
            cfg.start_on(card.as_ref(), ram);
            let what = card.as_ref().map_or("nothing", |c| &c.name);
            assert_eq!((cfg.active_profile.as_str(), cfg.resolution.as_str(), cfg.console, cfg.upscaler.as_str()), (name, size, console, upscaler), "{what}");
            assert_eq!((cfg.ray_tracing, cfg.ray_reconstruction == "on", cfg.frame_rate.as_str(), cfg.frame_generation.as_str()), (rays, rebuilt, "30", "off"), "{what}");
            assert!(!cfg.fresh && cfg.custom_preset.is_none() && cfg.controls.mouse_sensitivity == 0.0021, "{what}");
            // It says itself what there is, and the card why there is no more.
            let says = cfg.what_is_on();
            assert!(says.contains(size) && says.contains(console.label()) && says.contains("30 FPS cap") && says.contains("no generated frames"), "{says}");
            assert_eq!((says.contains("ray tracing OFF"), says.contains("Ray Reconstruction on")), (!rays, rebuilt), "{says}");
            if let Some(card) = &card {
                let lacks = card.lacks_for_enhanced().join(", ");
                assert_eq!(lacks.is_empty(), name == super::ENHANCED, "{what}: {lacks}");
                assert!(lacks.contains(short), "{what}: {lacks}");
            }
            // What the game is given is that profile, and it is still that profile after it has been read again.
            cfg.write_settings_ini().unwrap();
            let ini = fs::read_to_string(cfg.settings_ini_path()).unwrap();
            let has = |line: &str| ini.lines().any(|l| l.trim() == line);
            assert!(has(if rays { "ray_tracing = hardware" } else { "ray_tracing = off" }), "{what}");
            assert!(has(if rebuilt { "ray_reconstruction = on" } else { "ray_reconstruction = off" }), "{what}");
            assert!(has("frame_rate = 30") && has(&format!("upscaler = {upscaler}")), "{what}");
            let before = (cfg.graphics_snapshot(), says);
            cfg.load_settings_ini();
            cfg.migrate_active_profile();
            assert_eq!((cfg.active_profile.as_str(), cfg.console), (name, console), "{what}");
            assert_eq!((cfg.graphics_snapshot(), cfg.what_is_on()), before, "{what}");
            fs::remove_dir_all(dir).unwrap();
        }
        // The one for the card this build is tuned on hides nothing below the console.
        assert!(LauncherConfig::enhanced().what_is_on().contains("hardware RT on · Ray Reconstruction on"), "{}", LauncherConfig::enhanced().what_is_on());
    }

    #[test]
    fn the_ps5_pro_is_what_it_says_and_gives_everything_back() {
        use super::{ConsoleTarget::{SeriesS, SeriesX}, PS5_PRO};
        use crate::runner::RtxGen;
        for (rtx, vendor, upscaler, rebuilt) in [
            (Some(RtxGen::Rtx30), 0x10de, "dlss", true), (Some(RtxGen::None), 0x1002, "fsr", false), (Some(RtxGen::None), 0x8086, "xess", false),
        ] {
            let (mut cfg, dir) = temp_cfg("ps5-pro");
            cfg.native_renderer = true;
            (cfg.selected_rtx, cfg.selected_vendor) = (rtx, Some(vendor));
            assert!(cfg.apply_graphics_preset("Balanced"));
            (cfg.resolution, cfg.frame_rate) = ("1600x900".into(), "60".into());
            cfg.ini_values.insert("crowd_density".into(), "25%".into());
            let before = cfg.graphics_snapshot();
            // Twice: the second time changes nothing, nor what comes back.
            assert!(cfg.apply_graphics_preset(PS5_PRO) && cfg.apply_graphics_preset(PS5_PRO));
            assert_eq!((cfg.resolution.as_str(), cfg.upscaler.as_str(), cfg.console, cfg.frame_rate.as_str()), ("3840x2160", upscaler, SeriesX, "60"));
            cfg.write_settings_ini().unwrap();
            let ini = fs::read_to_string(cfg.settings_ini_path()).unwrap();
            for line in ["upscaler_mode = quality", "ray_tracing = hardware", "frame_generation = off", "global_illumination_quality = high", "reflection_quality = high",
                         "directional_shadow_quality = medium", "texture_quality = high", "lod_scale = 1.5", "grass_lod = 1.5", "crowd_density = 25%",
                         if rebuilt { "ray_reconstruction = on" } else { "ray_reconstruction = off" }] {
                assert_eq!(ini.lines().filter(|l| l.trim() == line).count(), 1, "{line}");
            }
            cfg.load_settings_ini();
            cfg.migrate_active_profile();
            assert_eq!(cfg.active_profile, PS5_PRO);
            // It outlives the launcher.
            let mut cfg: LauncherConfig = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
            let mut edited = cfg.clone();
            edited.resolution = "1920x1080".into();
            edited.check_native_profile();
            assert_eq!(edited.active_profile, "Custom");
            let mut other = cfg.clone();
            assert!(other.apply_graphics_preset("Low"));
            assert_eq!(other.console, SeriesS);
            cfg.choose_console(SeriesS);
            assert_eq!((cfg.active_profile.as_str(), cfg.console), ("Balanced", SeriesS));
            assert_eq!(cfg.graphics_snapshot(), before);
            fs::remove_dir_all(dir).unwrap();
        }
        let (mut cfg, dir) = temp_cfg("ps5-pro-classic");
        cfg.native_renderer = false;
        assert!(!cfg.apply_graphics_preset(PS5_PRO));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_older_file_keeps_every_value_of_its_player() {
        let (_, dir) = temp_cfg("older");
        let file = dir.join("congac-config.json");
        // A file of 2.4.4 that nobody has touched: what it says is what it stays, and it is called what it is.
        let mut old = LauncherConfig { data_dir: dir.to_string_lossy().into_owned(), ..LauncherConfig::of_old_files() };
        old.custom_preset = Some(old.capture_profile());
        fs::write(&file, serde_json::to_string(&old).unwrap()).unwrap();
        let mut cfg = LauncherConfig::read_at(&file);
        cfg.write_settings_ini().unwrap();
        cfg.load_settings_ini();
        cfg.migrate_active_profile();
        assert!(!cfg.fresh && cfg.is_old_start());
        assert_eq!((cfg.active_profile.as_str(), cfg.capture_profile()), ("Custom", old.capture_profile()));
        assert_eq!(cfg.what_is_on(), "Draws 1280x720, no upscaler · Xbox Series S settings · ray tracing OFF, so no Ray Reconstruction · 48 FPS cap · no generated frames");
        // Another start is taken only when asked for, and the way back is there.
        cfg.take_profile_for(Some(&card("NVIDIA GeForce RTX 3060", 0x10de, 12, true)), 32);
        assert_eq!((cfg.active_profile.as_str(), cfg.is_old_start()), (super::ENHANCED, false));
        assert_eq!(cfg.custom_profiles[super::BEFORE_START], old.capture_profile());
        assert!(cfg.apply_graphics_preset("Custom"));
        assert_eq!(cfg.graphics_snapshot(), old.graphics_snapshot());

        // A player's own: any one value of it makes it theirs, and all of it stays.
        let mut own = old.clone();
        (own.resolution, own.ray_tracing, own.ray_reconstruction, own.frame_rate) = ("2560x1440".into(), true, "on".into(), "60".into());
        own.ini_values.insert("water_quality".into(), "ultra".into());
        own.ini_values.insert("rt_dynamic_shadows".into(), "off".into());
        own.custom_profiles.insert("Evening".into(), own.capture_profile());
        own.custom_preset = Some(own.capture_profile());
        fs::write(&file, serde_json::to_string(&own).unwrap()).unwrap();
        let mut cfg = LauncherConfig::read_at(&file);
        cfg.write_settings_ini().unwrap();
        cfg.load_settings_ini();
        cfg.migrate_active_profile();
        assert!(!cfg.is_old_start());
        assert_eq!((cfg.active_profile.as_str(), cfg.capture_profile()), ("Custom", own.capture_profile()));
        assert_eq!((&cfg.custom_profiles, &cfg.custom_preset), (&own.custom_profiles, &own.custom_preset));
        // (What is drawn with less than the console has is said.)
        assert!(cfg.what_is_on().contains("below the console: coarser structures, no shadows of moving objects"), "{}", cfg.what_is_on());

        // What 2.4.5 itself started with on an RTX 3060 stays too: no update puts the console's start in the place of anybody's settings.
        let mut of_245 = LauncherConfig { data_dir: dir.to_string_lossy().into_owned(), ..LauncherConfig::of_old_files() };
        of_245.start_on(Some(&card("NVIDIA GeForce RTX 3060", 0x10de, 12, true)), 32);
        for active in [super::ENHANCED, super::STEADY_NATIVE, super::STEADY_3060, "900p 1:1", "Medium", "Balanced", "Low", super::PS5_PRO] {
            let mut had = of_245.clone();
            assert!(had.apply_graphics_preset(active));
            fs::write(&file, serde_json::to_string(&had).unwrap()).unwrap();
            _ = fs::remove_file(had.settings_ini_path());
            let mut cfg = LauncherConfig::read_at(&file);
            cfg.write_settings_ini().unwrap();
            cfg.load_settings_ini();
            cfg.migrate_active_profile();
            assert_eq!((cfg.fresh, cfg.active_profile.as_str(), cfg.resolution.as_str(), cfg.console), (false, active, had.resolution.as_str(), had.console));
            assert_eq!(cfg.graphics_snapshot(), had.graphics_snapshot(), "{active}");
        }

        // A file from before a value had a name means what it meant then, not what a new player gets.
        fs::write(&file, r#"{"active_profile":"Custom","ray_tracing":false}"#).unwrap();
        let cfg = LauncherConfig::read_at(&file);
        assert_eq!((cfg.capture_profile(), cfg.console), (LauncherConfig::of_old_files().capture_profile(), super::ConsoleTarget::SeriesS));

        // One that cannot be read is not the end of it.
        fs::write(&file, "{ \"games\": [").unwrap();
        let cfg = LauncherConfig::read_at(&file);
        assert!(!cfg.fresh);
        assert_eq!(fs::read_to_string(dir.join("congac-config.json.unreadable")).unwrap(), "{ \"games\": [");
        // And where there is none, somebody is new here.
        assert!(LauncherConfig::read_at(&dir.join("none.json")).fresh);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reading_the_games_file_is_no_edit_of_the_players() {
        let (mut cfg, dir) = temp_cfg("no-edit");
        cfg.native_renderer = true;
        assert!(cfg.apply_graphics_preset(super::ENHANCED));
        cfg.write_settings_ini().unwrap();
        let before = cfg.graphics_snapshot();
        cfg.load_settings_ini();
        assert_eq!(cfg.graphics_snapshot(), before);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn switching_presets_overwrites_stale_settings_ini_keys() {
        let (mut cfg, dir) = temp_cfg("switch");
        cfg.resolution = "2560x1440".into();
        cfg.frame_generation = "3x".into();

        // Ultra writes every quality key as `ultra` into settings.ini
        assert!(cfg.apply_graphics_preset("Ultra"));
        cfg.write_settings_ini().unwrap();
        assert!(managed_lines(&cfg).iter().any(|(_, v)| v == "ultra"));
        let path = cfg.settings_ini_path();
        let mut txt = fs::read_to_string(&path).unwrap();
        txt.push_str(&format!("{THIRD_PARTY} = keep_me\r\n"));
        fs::write(&path, txt).unwrap();

        // Ultra -> Low: no stale `ultra` value may survive or be read back
        assert!(cfg.apply_graphics_preset("Low"));
        cfg.write_settings_ini().unwrap();
        let before_load = cfg.graphics_snapshot();
        cfg.load_settings_ini();
        let lines = managed_lines(&cfg);
        assert!(!lines.iter().any(|(_, v)| v == "ultra"), "stale ultra leaked: {lines:?}");
        assert!(!cfg.ini_values.values().any(|v| v == "ultra"));
        assert_eq!(graphics_ini(&cfg), builtin_profile("Low").unwrap().ini_values);
        assert!(!cfg.ray_tracing);
        assert_eq!(cfg.texture_detail, "quarter");
        assert!((cfg.upscaler_scale - 0.50).abs() < 0.01);
        // Round trip is stable, so the live poll never flips the preset to Custom by itself
        let mut after_load = cfg.graphics_snapshot();
        after_load.ini_values.remove(THIRD_PARTY);
        assert_eq!(after_load, before_load);
        // System fields stay untouched by graphics presets
        assert_eq!(cfg.resolution, "2560x1440");
        assert_eq!(cfg.frame_generation, "3x");

        // Ultra -> Default: every managed key goes back to `default`
        assert!(cfg.apply_graphics_preset("Ultra"));
        cfg.write_settings_ini().unwrap();
        assert!(cfg.apply_graphics_preset("Default"));
        cfg.write_settings_ini().unwrap();
        cfg.load_settings_ini();
        let lines = managed_lines(&cfg);
        assert!(!lines.is_empty());
        assert!(lines.iter().all(|(_, v)| v == "default"), "non-default managed key: {lines:?}");
        assert!(graphics_ini(&cfg).is_empty(), "stale overrides: {:?}", cfg.ini_values);
        assert!(cfg.ray_tracing);
        assert_eq!(cfg.active_profile, "Default");

        // Unknown third-party keys are preserved verbatim
        let txt = fs::read_to_string(&path).unwrap();
        assert!(txt.contains(&format!("{THIRD_PARTY} = keep_me")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn custom_preset_is_saved_and_restored() {
        let (mut cfg, dir) = temp_cfg("custom");
        assert!(cfg.apply_graphics_preset("High"));
        // Manual edit -> Custom (auto-saved)
        cfg.set_ini("water_quality", "low".into());
        cfg.upscaler_scale = 0.62;
        cfg.mark_custom_graphics_edit();
        assert_eq!(cfg.active_profile, "Custom");
        let custom = cfg.graphics_snapshot();

        assert!(cfg.apply_graphics_preset("Low"));
        assert_eq!(cfg.active_profile, "Low");
        assert_ne!(cfg.graphics_snapshot(), custom);

        assert!(cfg.apply_graphics_preset("Custom"));
        assert_eq!(cfg.active_profile, "Custom");
        assert_eq!(cfg.graphics_snapshot(), custom);

        // Built-in -> built-in never overwrites the saved Custom preset
        assert!(cfg.apply_graphics_preset("Ultra"));
        assert!(cfg.apply_graphics_preset("Balanced"));
        assert!(cfg.apply_graphics_preset("Custom"));
        assert_eq!(cfg.graphics_snapshot(), custom);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn preset_order_and_personal_keys() {
        let names: Vec<&str> = PRESET_ORDER.iter().map(|(n, _)| *n).collect();
        assert_eq!(names, ["Custom", "Low", "Balanced", "Medium", "Default", "High", "Ultra"]);
        for n in &names[1..] {
            assert!(builtin_profile(n).is_some(), "{n}");
        }
        let mut cfg = LauncherConfig::default();
        cfg.set_ini("gamma", "0.9".into());
        assert!(cfg.apply_graphics_preset("Default"));
        assert_eq!(cfg.get_ini("gamma"), "0.9");
        // Old preset names migrate to Custom
        cfg.active_profile = "Stock Xbox".into();
        cfg.migrate_active_profile();
        assert_eq!(cfg.active_profile, "Custom");
        assert!(cfg.custom_preset.is_some());
    }

    #[test]
    fn old_profiles_deserialize_with_new_fields_defaulted() {
        let p: super::SettingsProfile = serde_json::from_str(r#"{"resolution":"1920x1080"}"#).unwrap();
        assert_eq!(p.resolution, "1920x1080");
        assert!(p.distant_rt_shadows && p.water_light && !p.beer_rr);
        assert_eq!(p.supersampling, "off");
    }
}
