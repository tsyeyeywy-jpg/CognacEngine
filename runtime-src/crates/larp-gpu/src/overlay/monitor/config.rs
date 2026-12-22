//! The monitor's settings and their file, `PerformanceOverlay.json` in the
//! data folder: read at the start and again when another program (the
//! launcher) changed it, written a moment after the last change here, to a
//! temporary file that then takes its place. A file that cannot be read as
//! settings is kept beside it for a look and the defaults are used.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::time::{Duration, Instant, SystemTime};

/// What the monitor shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Full,
    Compact,
    Mini,
    Fps,
    Advanced,
}

impl Mode {
    pub const ALL: [Mode; 5] = [Mode::Full, Mode::Compact, Mode::Mini, Mode::Fps, Mode::Advanced];

    pub fn key(self) -> &'static str {
        match self {
            Mode::Full => "full",
            Mode::Compact => "compact",
            Mode::Mini => "mini",
            Mode::Fps => "fps",
            Mode::Advanced => "advanced",
        }
    }

    pub fn of(key: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.key() == key)
    }

    /// The next one, as Shift+F9 goes through them.
    pub fn next(self) -> Mode {
        let at = Mode::ALL.iter().position(|&m| m == self).unwrap_or(0);
        Mode::ALL[(at + 1) % Mode::ALL.len()]
    }
}

/// Where the panel is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    /// Where it was dragged to ([`Config::at`]).
    Custom,
}

impl Corner {
    pub const ALL: [Corner; 5] = [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight, Corner::Custom];

    pub fn key(self) -> &'static str {
        match self {
            Corner::TopLeft => "top-left",
            Corner::TopRight => "top-right",
            Corner::BottomLeft => "bottom-left",
            Corner::BottomRight => "bottom-right",
            Corner::Custom => "custom",
        }
    }

    pub fn of(key: &str) -> Option<Corner> {
        Corner::ALL.into_iter().find(|c| c.key() == key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    On,
    /// The panel appears and goes at once; the bars still glide.
    Reduced,
    Off,
}

/// A part that can be hidden, by its key in the file.
pub const SHOWS: [(&str, bool); 17] = [
    ("fps", true),
    ("frame_time", true),
    ("low_1", true),
    ("low_01", true),
    ("cpu", true),
    ("gpu", true),
    ("graph", true),
    ("percentiles", true),
    ("graphics", true),
    ("temperatures", false),
    ("display", true),
    ("vram", true),
    ("ram", true),
    ("version", true),
    ("stutters", false),
    ("analysis", false),
    ("mini_graph", true),
];

/// The sections that fold, by their key in the file.
pub const SECTIONS: [&str; 9] =
    ["graphics", "display", "memory", "cpu_timing", "gpu_timing", "pipelines", "stalls", "memory_detail", "system"];

pub const SCALES: [u32; 12] = [50, 60, 70, 75, 80, 90, 100, 110, 125, 150, 175, 200];
pub const SECONDS: [u32; 4] = [5, 10, 30, 60];

/// What a key combination does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Toggle = 0,
    NextMode = 1,
    FullMini = 2,
    Edit = 3,
    ResetStatistics = 4,
    Benchmark = 5,
    Screenshot = 6,
}

pub const ACTS: [(Act, &str, Combo); 7] = [
    (Act::Toggle, "toggle", Combo { key: 0x78, shift: false, ctrl: false, alt: false }),
    (Act::NextMode, "next_mode", Combo { key: 0x78, shift: true, ctrl: false, alt: false }),
    (Act::FullMini, "full_mini", Combo { key: 0x78, shift: false, ctrl: true, alt: false }),
    (Act::Edit, "edit", Combo { key: 0x78, shift: false, ctrl: false, alt: true }),
    (Act::ResetStatistics, "reset_statistics", Combo { key: 0x78, shift: true, ctrl: true, alt: false }),
    (Act::Benchmark, "benchmark", Combo { key: 0x78, shift: false, ctrl: true, alt: true }),
    (Act::Screenshot, "hide_for_screenshot", Combo { key: 0x78, shift: true, ctrl: false, alt: true }),
];

/// A key with what is held beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Combo {
    /// The virtual key (0: none, the action has no key).
    pub key: u8,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl Combo {
    /// `Ctrl+Shift+F9`; an empty text or `none` is no key.
    pub fn parse(text: &str) -> Option<Combo> {
        let mut c = Combo { key: 0, shift: false, ctrl: false, alt: false };
        if text.trim().is_empty() || text.trim().eq_ignore_ascii_case("none") {
            return Some(c);
        }
        for word in text.split('+').map(str::trim) {
            match word.to_ascii_lowercase().as_str() {
                "shift" => c.shift = true,
                "ctrl" | "control" => c.ctrl = true,
                "alt" => c.alt = true,
                key if c.key == 0 => c.key = key_of(key)?,
                _ => return None,
            }
        }
        (c.key != 0).then_some(c)
    }

    pub fn text(self) -> String {
        if self.key == 0 {
            return "none".into();
        }
        let mut s = String::new();
        for (on, name) in [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")] {
            if on {
                s.push_str(name);
            }
        }
        s + &key_name(self.key)
    }
}

const NAMED: [(u8, &str); 12] = [
    (0x2D, "Insert"), (0x2E, "Delete"), (0x24, "Home"), (0x23, "End"), (0x21, "PageUp"), (0x22, "PageDown"),
    (0x13, "Pause"), (0x91, "ScrollLock"), (0x6A, "Num*"), (0x6B, "NumPlus"), (0x6D, "Num-"), (0x6F, "Num/"),
];

fn key_of(name: &str) -> Option<u8> {
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
        return (1..=24).contains(&n).then_some(0x6F + n);
    }
    if let Some(&(vk, _)) = NAMED.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)) {
        return Some(vk);
    }
    match name.as_bytes() {
        [c] if c.is_ascii_alphanumeric() => Some(c.to_ascii_uppercase()),
        _ => None,
    }
}

fn key_name(key: u8) -> String {
    match key {
        0x70..=0x87 => format!("F{}", key - 0x6F),
        _ => NAMED.iter().find(|(vk, _)| *vk == key).map_or_else(|| char::from(key).to_string(), |(_, n)| (*n).into()),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Shown from the start.
    pub enabled: bool,
    pub mode: Mode,
    pub corner: Corner,
    /// Of the room left beside the panel, 0 to 1, for [`Corner::Custom`].
    pub at: (f32, f32),
    pub scale: u32,
    pub opacity: u32,
    /// The letters' size beside the layout's own, in percent.
    pub font: u32,
    pub accent: [u8; 3],
    pub seconds: u32,
    pub motion: Motion,
    /// How fast the animations run, in percent.
    pub speed: u32,
    /// Whether the memory bar's colour follows how full it is; else the accent.
    pub memory_levels: bool,
    pub fps_with_ms: bool,
    pub locked: bool,
    /// The frame rate the analysis measures against.
    pub target_fps: u32,
    /// The panel of 1.4.0.9 in place of this one.
    pub classic: bool,
    pub warnings: bool,
    pub hide_in_cutscenes: bool,
    pub hide_in_menu: bool,
    pub hide_while_firing: bool,
    /// Bits by [`SHOWS`].
    pub shows: u32,
    /// Folded sections, bits by [`SECTIONS`].
    pub folded: u32,
    /// By [`ACTS`].
    pub keys: [Combo; ACTS.len()],
}

impl Default for Config {
    fn default() -> Self {
        Config {
            enabled: false,
            mode: Mode::Full,
            corner: Corner::TopLeft,
            at: (0.0, 0.0),
            scale: 100,
            opacity: 95,
            font: 100,
            accent: [0xFF, 0x26, 0x78],
            seconds: 10,
            motion: Motion::On,
            speed: 100,
            memory_levels: false,
            fps_with_ms: false,
            locked: false,
            target_fps: 30,
            classic: false,
            warnings: false,
            hide_in_cutscenes: false,
            hide_in_menu: false,
            hide_while_firing: false,
            shows: SHOWS.iter().enumerate().fold(0, |bits, (i, s)| bits | u32::from(s.1) << i),
            folded: 0,
            keys: ACTS.map(|a| a.2),
        }
    }
}

impl Config {
    pub fn shows(&self, key: &str) -> bool {
        SHOWS.iter().position(|s| s.0 == key).is_none_or(|i| self.shows >> i & 1 != 0)
    }

    pub fn is_folded(&self, key: &str) -> bool {
        SECTIONS.iter().position(|s| *s == key).is_some_and(|i| self.folded >> i & 1 != 0)
    }

    pub fn fold(&mut self, key: &str) {
        if let Some(i) = SECTIONS.iter().position(|s| *s == key) {
            self.folded ^= 1 << i;
        }
    }

    /// One of the ready sets, over the look; the keys and the place stay.
    pub fn preset(&mut self, name: &str) -> bool {
        let base = Config {
            keys: self.keys,
            corner: self.corner,
            at: self.at,
            enabled: self.enabled,
            accent: self.accent,
            ..Config::default()
        };
        let with = |on: &[&str]| SHOWS.iter().enumerate().fold(base.shows, |b, (i, s)| b | u32::from(on.contains(&s.0)) << i);
        *self = match name {
            "default" => base,
            "compact" => Config { mode: Mode::Compact, ..base },
            "minimal" => Config { mode: Mode::Fps, motion: Motion::Off, ..base },
            "benchmark" => Config { mode: Mode::Full, motion: Motion::Off, seconds: 30, shows: with(&["stutters"]), ..base },
            "developer" => {
                Config { mode: Mode::Advanced, seconds: 30, shows: with(&["stutters", "analysis", "temperatures"]), warnings: true, ..base }
            }
            _ => return false,
        };
        true
    }

    pub fn write(&self) -> String {
        let mut out = String::from("{\n");
        let mut line = |key: &str, value: String| {
            out.push_str(&format!("  \"{key}\": {value},\n"));
        };
        let text = |t: &str| format!("\"{t}\"");
        line("version", "1".into());
        line("enabled", self.enabled.to_string());
        line("mode", text(self.mode.key()));
        line("position", text(self.corner.key()));
        line("x", format!("{:.4}", self.at.0));
        line("y", format!("{:.4}", self.at.1));
        line("ui_scale", self.scale.to_string());
        line("background_opacity", self.opacity.to_string());
        line("font_size", self.font.to_string());
        line("accent_color", text(&format!("#{:02X}{:02X}{:02X}", self.accent[0], self.accent[1], self.accent[2])));
        line("graph_seconds", self.seconds.to_string());
        line("animations", text(match self.motion { Motion::On => "on", Motion::Reduced => "reduced", Motion::Off => "off" }));
        line("animation_speed", self.speed.to_string());
        line("vram_bar", text(if self.memory_levels { "levels" } else { "accent" }));
        line("fps_only_with_ms", self.fps_with_ms.to_string());
        line("lock_position", self.locked.to_string());
        line("target_fps", self.target_fps.to_string());
        line("style", text(if self.classic { "classic" } else { "modern" }));
        line("warnings", self.warnings.to_string());
        line("hide_in_cutscenes", self.hide_in_cutscenes.to_string());
        line("hide_in_menu", self.hide_in_menu.to_string());
        line("hide_while_firing", self.hide_while_firing.to_string());
        let object = |items: Vec<String>| format!("{{ {} }}", items.join(", "));
        line("show", object(SHOWS.iter().map(|(k, _)| format!("\"{k}\": {}", self.shows(k))).collect()));
        line("folded", object(SECTIONS.iter().map(|k| format!("\"{k}\": {}", self.is_folded(k))).collect()));
        let keys = object(ACTS.iter().map(|(a, k, _)| format!("\"{k}\": \"{}\"", self.keys[*a as usize].text())).collect());
        out.push_str(&format!("  \"hotkeys\": {keys}\n}}\n"));
        out
    }

    /// The settings in `text`; what it does not have keeps its default, a
    /// value out of its range is brought into it.
    pub fn read(text: &str) -> Option<Config> {
        let Json::Object(fields) = Json::parse(text)? else { return None };
        let mut c = Config::default();
        for (key, value) in &fields {
            match key.as_str() {
                "show" | "folded" | "hotkeys" => {
                    let Json::Object(inner) = value else { continue };
                    for (name, value) in inner {
                        c.set_in(key, name, value);
                    }
                }
                _ => {
                    c.set(key, &value.text());
                }
            }
        }
        Some(c)
    }

    fn set_in(&mut self, group: &str, name: &str, value: &Json) {
        let on = matches!(value, Json::True);
        let put = |bits: &mut u32, at: Option<usize>| {
            if let Some(i) = at {
                *bits = *bits & !(1 << i) | u32::from(on) << i;
            }
        };
        match group {
            "show" => put(&mut self.shows, SHOWS.iter().position(|s| s.0 == name)),
            "folded" => put(&mut self.folded, SECTIONS.iter().position(|s| *s == name)),
            _ => {
                if let Some((act, _, _)) = ACTS.iter().find(|a| a.1 == name)
                    && let Some(combo) = Combo::parse(&value.text())
                {
                    self.keys[*act as usize] = combo;
                }
            }
        }
    }

    /// Sets one field by its key in the file; false if there is none of it
    /// or the value is not one of its.
    pub fn set(&mut self, key: &str, value: &str) -> bool {
        let value = value.trim();
        let on = matches!(value, "1" | "on" | "true");
        let number = value.parse::<f32>().ok().filter(|v| v.is_finite());
        let whole = |lo: u32, hi: u32| number.map(|v| (v.round().max(0.0) as u32).clamp(lo, hi));
        fn put<T>(to: &mut T, value: Option<T>) -> bool {
            value.map(|v| *to = v).is_some()
        }
        match key {
            "enabled" => self.enabled = on,
            "mode" => return put(&mut self.mode, Mode::of(value)),
            "position" => return put(&mut self.corner, Corner::of(value)),
            "x" => return put(&mut self.at.0, number.map(|v| v.clamp(0.0, 1.0))),
            "y" => return put(&mut self.at.1, number.map(|v| v.clamp(0.0, 1.0))),
            "ui_scale" => return put(&mut self.scale, whole(50, 200)),
            "background_opacity" => return put(&mut self.opacity, whole(40, 100)),
            "font_size" => return put(&mut self.font, whole(85, 115)),
            "accent_color" => return put(&mut self.accent, colour(value)),
            "graph_seconds" => {
                return put(&mut self.seconds, whole(5, 60).map(|v| *SECONDS.iter().min_by_key(|s| s.abs_diff(v)).unwrap_or(&10)));
            }
            "animations" => {
                self.motion = match value {
                    "off" | "0" | "false" => Motion::Off,
                    "reduced" => Motion::Reduced,
                    _ => Motion::On,
                }
            }
            "animation_speed" => return put(&mut self.speed, whole(25, 400)),
            "vram_bar" => self.memory_levels = value == "levels",
            "fps_only_with_ms" => self.fps_with_ms = on,
            "lock_position" => self.locked = on,
            "target_fps" => return put(&mut self.target_fps, whole(10, 360)),
            "style" => self.classic = value == "classic",
            "warnings" => self.warnings = on,
            "hide_in_cutscenes" => self.hide_in_cutscenes = on,
            "hide_in_menu" => self.hide_in_menu = on,
            "hide_while_firing" => self.hide_while_firing = on,
            "preset" => return self.preset(value),
            _ => match key.strip_prefix("show_").and_then(|k| SHOWS.iter().position(|s| s.0 == k)) {
                Some(i) => self.shows = self.shows & !(1 << i) | u32::from(on) << i,
                None => return false,
            },
        }
        true
    }

    /// A field's value as [`Config::set`] takes it.
    pub fn value(&self, key: &str) -> Option<String> {
        if let Some(k) = key.strip_prefix("show_") {
            return SHOWS.iter().any(|s| s.0 == k).then(|| self.shows(k).to_string());
        }
        let Some(Json::Object(fields)) = Json::parse(&self.write()) else { return None };
        fields.iter().find(|f| f.0 == key).map(|f| f.1.text())
    }
}

fn colour(text: &str) -> Option<[u8; 3]> {
    let hex = text.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// As much of JSON as the file needs.
#[derive(Debug, PartialEq)]
enum Json {
    Null,
    True,
    False,
    Number(f64),
    Text(String),
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    fn parse(text: &str) -> Option<Json> {
        let bytes = text.trim_start_matches('\u{FEFF}').as_bytes();
        let mut at = 0;
        let v = Json::value(bytes, &mut at, 0)?;
        Json::space(bytes, &mut at);
        (at == bytes.len()).then_some(v)
    }

    fn text(&self) -> String {
        match self {
            Json::True => "true".into(),
            Json::False => "false".into(),
            Json::Number(n) => n.to_string(),
            Json::Text(t) => t.clone(),
            Json::Null | Json::List(_) | Json::Object(_) => String::new(),
        }
    }

    fn space(b: &[u8], at: &mut usize) {
        while b.get(*at).is_some_and(u8::is_ascii_whitespace) {
            *at += 1;
        }
    }

    fn value(b: &[u8], at: &mut usize, depth: u32) -> Option<Json> {
        if depth > 8 {
            return None;
        }
        Json::space(b, at);
        let word = |at: &mut usize, w: &str, v: Json| b[*at..].starts_with(w.as_bytes()).then(|| { *at += w.len(); v });
        match *b.get(*at)? {
            b't' => word(at, "true", Json::True),
            b'f' => word(at, "false", Json::False),
            b'n' => word(at, "null", Json::Null),
            b'"' => Json::string(b, at).map(Json::Text),
            open @ (b'{' | b'[') => {
                *at += 1;
                let close = if open == b'{' { b'}' } else { b']' };
                let (mut fields, mut list) = (Vec::new(), Vec::new());
                Json::space(b, at);
                if *b.get(*at)? == close {
                    *at += 1;
                } else {
                    loop {
                        Json::space(b, at);
                        if open == b'{' {
                            let key = Json::string(b, at)?;
                            Json::space(b, at);
                            if *b.get(*at)? != b':' {
                                return None;
                            }
                            *at += 1;
                            fields.push((key, Json::value(b, at, depth + 1)?));
                        } else {
                            list.push(Json::value(b, at, depth + 1)?);
                        }
                        Json::space(b, at);
                        let c = *b.get(*at)?;
                        *at += 1;
                        if c == close {
                            break;
                        }
                        if c != b',' {
                            return None;
                        }
                    }
                }
                Some(if open == b'{' { Json::Object(fields) } else { Json::List(list) })
            }
            _ => {
                let from = *at;
                while b.get(*at).is_some_and(|c| matches!(c, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')) {
                    *at += 1;
                }
                std::str::from_utf8(&b[from..*at]).ok()?.parse().ok().map(Json::Number)
            }
        }
    }

    fn string(b: &[u8], at: &mut usize) -> Option<String> {
        if *b.get(*at)? != b'"' {
            return None;
        }
        *at += 1;
        let mut out = Vec::new();
        loop {
            let c = *b.get(*at)?;
            *at += 1;
            match c {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let e = *b.get(*at)?;
                    *at += 1;
                    match e {
                        b'"' | b'\\' | b'/' => out.push(e),
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'b' | b'f' => {}
                        b'u' => {
                            let n = u32::from_str_radix(std::str::from_utf8(b.get(*at..*at + 4)?).ok()?, 16).ok()?;
                            *at += 4;
                            let mut buf = [0; 4];
                            out.extend(char::from_u32(n).unwrap_or('?').encode_utf8(&mut buf).bytes());
                        }
                        _ => return None,
                    }
                }
                _ => out.push(c),
            }
        }
    }
}

struct Held {
    config: Config,
    /// When a change here is to be written ([`WRITE_AFTER`] past the last).
    write_at: Option<Instant>,
    /// The file's time when it was last read or written here.
    seen: Option<SystemTime>,
}

const WRITE_AFTER: Duration = Duration::from_millis(1200);

/// One more at each change: what is drawn from the settings reads them anew.
static CHANGES: AtomicU64 = AtomicU64::new(1);

pub fn changes() -> u64 {
    CHANGES.load(Acquire)
}

/// The settings' file, beside the saves' folder's other files of the layer.
pub fn path() -> Option<PathBuf> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| {
        let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        set("COGNAC_OVERLAY_CONFIG").or_else(|| set("COGNAC_DATA_DIR").map(|d| d.join("PerformanceOverlay.json")))
    })
    .clone()
}

fn modified(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn load(path: &std::path::Path) -> (Config, Option<SystemTime>) {
    let seen = modified(path);
    match std::fs::read(path) {
        Ok(bytes) => match std::str::from_utf8(&bytes).ok().and_then(Config::read) {
            Some(config) => (config, seen),
            None => {
                let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let kept = path.with_file_name(format!("PerformanceOverlay.broken-{stamp}.json"));
                let moved = std::fs::rename(path, &kept).is_ok();
                tracing::warn!(kept = %kept.display(), moved, "F9 monitor: its settings could not be read; the defaults are used");
                (Config::default(), None)
            }
        },
        Err(_) => (Config::default(), None),
    }
}

fn held() -> MutexGuard<'static, Held> {
    static HELD: OnceLock<Mutex<Held>> = OnceLock::new();
    HELD.get_or_init(|| {
        let (config, seen) = path().map_or_else(|| (Config::default(), None), |p| load(&p));
        Mutex::new(Held { config, write_at: None, seen })
    })
    .lock()
    .unwrap_or_else(|e| e.into_inner())
}

pub fn get() -> Config {
    held().config.clone()
}

/// Changes the settings; what `f` leaves as it was is no change.
pub fn change<R>(f: impl FnOnce(&mut Config) -> R) -> R {
    let mut h = held();
    let before = h.config.clone();
    let r = f(&mut h.config);
    if h.config != before {
        h.write_at = Some(Instant::now() + WRITE_AFTER);
        CHANGES.fetch_add(1, AcqRel);
    }
    r
}

/// How long until the settings are to be written, if they are.
pub fn write_in() -> Option<Duration> {
    held().write_at.map(|at| at.saturating_duration_since(Instant::now()))
}

/// Writes the settings if their time has come, else takes over what another
/// program wrote. For the monitor's own thread, at most every second.
pub fn keep() {
    let Some(path) = path() else {
        held().write_at = None;
        return;
    };
    let due = {
        let mut h = held();
        match h.write_at {
            Some(at) if at <= Instant::now() => {
                h.write_at = None;
                Some(h.config.write())
            }
            Some(_) => return,
            None => None,
        }
    };
    if let Some(text) = due {
        // (Not under the lock: a present must not wait for the disk.)
        let aside = path.with_extension("json.tmp");
        let done = std::fs::write(&aside, text).and_then(|()| std::fs::rename(&aside, &path));
        if let Err(error) = done {
            tracing::warn!(%error, path = %path.display(), "F9 monitor: its settings were not written");
        }
        held().seen = modified(&path);
        return;
    }
    let now = modified(&path);
    if now.is_some() && now != held().seen {
        let (config, seen) = load(&path);
        let mut h = held();
        if h.write_at.is_none() {
            h.seen = seen;
            if h.config != config {
                h.config = config;
                CHANGES.fetch_add(1, AcqRel);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_reads_back() {
        let mut c = Config::default();
        c.mode = Mode::Mini;
        c.corner = Corner::Custom;
        c.at = (0.25, 0.75);
        c.opacity = 60;
        c.accent = [1, 200, 30];
        c.fold("memory");
        c.shows ^= 1 << 3;
        c.keys[Act::Edit as usize] = Combo::parse("Ctrl+Insert").unwrap();
        assert_eq!(Config::read(&c.write()), Some(c));
        assert_eq!(Config::read(&Config::default().write()), Some(Config::default()));
    }

    #[test]
    fn a_field_says_what_it_was_set_to() {
        let mut c = Config::default();
        for (key, value) in [("mode", "mini"), ("position", "bottom-right"), ("ui_scale", "125"), ("show_analysis", "true"), ("style", "classic"), ("graph_seconds", "30")] {
            assert!(c.set(key, value), "{key}");
            assert_eq!(c.value(key).as_deref(), Some(value));
        }
        assert!(!c.set("show_nothing", "1") && c.value("nothing").is_none());
    }

    #[test]
    fn a_broken_file_is_not_settings_and_odd_values_are_brought_in_range() {
        for bad in ["", "{", "[1,2]", "{\"mode\": }", "{\"mode\":\"full\"} x", "null"] {
            assert_eq!(Config::read(bad), None, "{bad:?}");
        }
        let c = Config::read(r#"{"ui_scale": 900, "background_opacity": 3, "graph_seconds": 12, "mode": "none", "new": [1, {}]}"#).unwrap();
        assert_eq!((c.scale, c.opacity, c.seconds, c.mode), (200, 40, 10, Mode::Full));
    }

    #[test]
    fn key_combinations_read_and_say_themselves() {
        for (_, _, combo) in ACTS {
            assert_eq!(Combo::parse(&combo.text()), Some(combo));
        }
        assert_eq!(Combo::parse("ctrl + shift + f9").unwrap().text(), "Ctrl+Shift+F9");
        assert_eq!(Combo::parse("Shift"), None);
        assert_eq!(Combo::parse("F9+F10"), None);
        assert_eq!(Combo::parse("none").unwrap().key, 0);
        // No two actions share a combination from the start.
        for (i, a) in ACTS.iter().enumerate() {
            assert!(ACTS[..i].iter().all(|b| b.2 != a.2));
        }
    }

    #[test]
    fn presets_keep_the_place_and_the_keys() {
        let mut c = Config { corner: Corner::BottomRight, ..Config::default() };
        c.keys[0] = Combo::parse("F8").unwrap();
        for name in ["default", "compact", "minimal", "benchmark", "developer"] {
            assert!(c.preset(name));
            assert_eq!((c.corner, c.keys[0].text().as_str()), (Corner::BottomRight, "F8"));
        }
        assert!(!c.preset("none such"));
    }
}
