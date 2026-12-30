//! The settings' folder ([`settings_dir`]), its log and its options, and the launcher's keyboard path turned off.

use std::ffi::OsString;
use std::fs::File;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;

const OPTIONS: &str = "native-input.ini";
/// Written as the options file when there is none.
const DEFAULT_OPTIONS: &str = include_str!("../../../docs/native-input.example.ini");

/// Sets the folder, the log and the options up, and turns the launcher's keyboard path off (not for the phone alone:
/// `larp_hle::standalone::phone_only`).
/// `None`: there is no folder to write in, and nothing was changed.
pub fn start(module: usize) -> Option<()> {
    let dll = module_path(module)?;
    let dir = settings_dir(&dll, std::env::var_os(DIR_VARIABLE).filter(|v| !v.is_empty()).map(PathBuf::from))?;
    std::fs::create_dir_all(&dir).ok()?;
    let options = dir.join(OPTIONS);
    let written = if options.exists() { Ok(()) } else { std::fs::write(&options, DEFAULT_OPTIONS) };
    let text = std::fs::read_to_string(&options).unwrap_or_default();
    let log = dir.join("native-input.log");
    if logging(&text) {
        log_to(&log);
    } else {
        // An old log would only mislead whoever reads it.
        let _ = std::fs::remove_file(&log);
    }
    tracing::info!(version = env!("CARGO_PKG_VERSION"), dll = %dll.display(), dir = %dir.display(), "Congac PC Controls");
    if let Err(e) = written {
        tracing::warn!(error = %e, "the default options could not be written");
    }
    let key = menu_key(&text).unwrap_or_else(|| {
        tracing::warn!("{OPTIONS}: MenuKey is not F1 to F24; F2 is used");
        0x71
    });
    let phone_only = phone_only(&text);
    larp_hle::standalone::start(dir.clone(), key, phone_only);
    if phone_only {
        tracing::info!("PhoneOnly = 1: the phone by touch and nothing else; the launcher's keyboard and mouse stay as they are");
    } else {
        quiet_launcher();
        crate::launcher_click::install();
    }
    Some(())
}

/// Where the launcher says the settings are (`native-input.ini`, `bindings.ini`, `native-bindings.ini`).
const DIR_VARIABLE: &str = "CONGAC_PC_CONTROLS_DIR";

/// The settings' folder: `named` (`CONGAC_PC_CONTROLS_DIR`) when the launcher sets it; else, for the built-in
/// `<root>\bin\congac_controls.dll`, `<root>\mods\native-input`, where the bindings have always been; else
/// `native-input` beside the DLL (a copy in `mods\`, as before).
fn settings_dir(dll: &Path, named: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(dir) = named {
        return Some(dir);
    }
    let beside = dll.parent()?;
    let in_bin = beside.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin"));
    match beside.parent().filter(|_| in_bin) {
        Some(root) => Some(root.join("mods").join("native-input")),
        None => Some(beside.join("native-input")),
    }
}

fn module_path(module: usize) -> Option<PathBuf> {
    let mut name = vec![0u16; 32768];
    // SAFETY: our module and a buffer of that many characters.
    let len = unsafe { GetModuleFileNameW(module as _, name.as_mut_ptr(), name.len() as u32) } as usize;
    (len != 0 && len < name.len()).then(|| OsString::from_wide(&name[..len]).into())
}

/// The value of the option `name` in the options' text.
fn option<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|l| l.split(['#', ';']).next()?.split_once('='))
        .find(|(n, _)| n.trim().eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim())
}

fn yes(value: &str) -> bool {
    ["1", "on", "true", "yes"].iter().any(|yes| value.eq_ignore_ascii_case(yes))
}

fn phone_only(text: &str) -> bool {
    option(text, "PhoneOnly").is_some_and(yes)
}

/// `Log = 1` turns the log on; it is off when the line is missing.
fn logging(text: &str) -> bool {
    option(text, "Log").is_some_and(yes)
}

/// `MenuKey`'s virtual key in the options' text (`None`: not a key we take).
fn menu_key(text: &str) -> Option<u8> {
    let value = option(text, "MenuKey").unwrap_or("F2");
    let number: u8 = value.strip_prefix(['F', 'f'])?.parse().ok()?;
    (1..=24).contains(&number).then(|| 0x6F + number)
}

/// Switches that leave the launcher with pads alone, so that no key presses twice and the places
/// we hook are free. VODKA reads the first two, larp-more-better 0.9 the third, LARP and Darner the next two, all of them
/// the sixth. VIctory Bogdy and Darner have the same switches under their own
/// prefixes; Darner's native version has TrueKeys built in, which the first of them turns off with Darner's own keys.
const QUIET: [(&str, &str); 16] = [
    ("LARP_MNK", "0"),
    ("LARP_NATIVE_INPUT", "0"),
    ("LARP_NATIVE_KBM_PASSTHROUGH", "1"),
    ("LARP_CONTROLS", "pad"),
    ("LARP_MAP_MOUSE", "0"),
    ("LARP_PROMPTS", "xbox"),
    ("BOGDY_MNK", "0"),
    ("BOGDY_CONTROLS", "pad"),
    ("BOGDY_PROMPTS", "xbox"),
    ("DARNER_MNK", "0"),
    ("DARNER_CONTROLS", "pad"),
    ("DARNER_MAP_MOUSE", "0"),
    ("DARNER_PROMPTS", "xbox"),
    ("CONGAC_MNK", "0"),
    ("CONGAC_CONTROLS", "pad"),
    ("CONGAC_PROMPTS", "xbox"),
];

/// `LARP_PROMPTS` (or `BOGDY_PROMPTS`) as the launcher set it, before [`quiet_launcher`] put `xbox` in it.
static LAUNCHER_PROMPTS: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
static KEEPS_ITS_OWN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// The button icons the launcher was asked for in its environment (`LARP_PROMPTS`), if any.
pub fn launcher_prompts() -> Option<&'static str> {
    LAUNCHER_PROMPTS.get()?.as_deref()
}

/// Whether larp-more-better was told to keep its own keyboard and mouse beside a mod's (`LARP_NATIVE_KBM_PASSTHROUGH = 0`).
/// Since 0.9 it knows this mod by its file and leaves them to it otherwise.
pub fn launcher_keeps_its_own() -> bool {
    KEEPS_ITS_OWN.get().copied().unwrap_or(false)
}

fn no(value: &str) -> bool {
    ["0", "off", "false", "no"].iter().any(|no| value.trim().eq_ignore_ascii_case(no))
}

fn quiet_launcher() {
    let _ = LAUNCHER_PROMPTS.set(["LARP_PROMPTS", "BOGDY_PROMPTS", "DARNER_PROMPTS"].iter().find_map(|name| std::env::var(name).ok()));
    let _ = KEEPS_ITS_OWN.set(std::env::var("LARP_NATIVE_KBM_PASSTHROUGH").is_ok_and(|value| no(&value)));
    for (name, value) in QUIET {
        // SAFETY: Windows' environment calls are safe from any thread.
        unsafe { std::env::set_var(name, value) };
    }
    tracing::info!("the launcher's own keyboard and mouse path is turned off ({})", QUIET.map(|(n, v)| format!("{n}={v}")).join(", "));
}

fn log_to(path: &Path) {
    let Ok(file) = File::create(path) else { return };
    let level = match std::env::var("NATIVE_INPUT_LOG").as_deref() {
        Ok("trace") => tracing::Level::TRACE,
        Ok("debug") => tracing::Level::DEBUG,
        _ => tracing::Level::INFO,
    };
    let _ = tracing_subscriber::fmt().with_writer(Mutex::new(file)).with_ansi(false).with_max_level(level).try_init();
    std::panic::set_hook(Box::new(|info| tracing::error!("panic: {info}")));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_stay_where_the_bindings_are() {
        let root = Path::new(r"C:\Congac");
        assert_eq!(settings_dir(&root.join(r"bin\congac_controls.dll"), None), Some(root.join(r"mods\native-input")));
        assert_eq!(settings_dir(&root.join(r"BIN\congac_controls.dll"), None), Some(root.join(r"mods\native-input")));
        assert_eq!(settings_dir(&root.join(r"mods\native_input.dll"), None), Some(root.join(r"mods\native-input")));
        let named = PathBuf::from(r"D:\elsewhere");
        assert_eq!(settings_dir(&root.join(r"bin\congac_controls.dll"), Some(named.clone())), Some(named));
    }

    #[test]
    fn the_menu_key() {
        assert_eq!(menu_key(DEFAULT_OPTIONS), Some(0x71));
        assert_eq!(menu_key(""), Some(0x71));
        assert_eq!(menu_key("menukey = f11 # mine"), Some(0x7A));
        assert_eq!(menu_key("MenuKey = F25"), None);
        assert_eq!(menu_key("MenuKey = Q"), None);
    }

    #[test]
    fn the_phone_alone_is_asked_for() {
        assert!(!phone_only(DEFAULT_OPTIONS) && !phone_only("") && !phone_only("# PhoneOnly = 1"));
        assert!(phone_only("MenuKey = F2\r\nphoneonly=1 # mine\r\n") && phone_only("PhoneOnly = On"));
        assert!(DEFAULT_OPTIONS.contains("\nPhoneOnly = 0"), "it is there to change");
    }

    #[test]
    fn the_log_is_off_unless_turned_on() {
        assert!(!logging(DEFAULT_OPTIONS) && !logging("") && !logging("# Log = 1") && !logging("Log = 0"));
        assert!(logging("MenuKey = F2\r\nlog=1 # mine\r\n") && logging("Log = On"));
        assert!(DEFAULT_OPTIONS.contains("\nLog = 0"), "it is there to change");
    }

    #[test]
    fn the_launcher_keeps_its_own_only_when_told() {
        assert!(no("0") && no(" Off ") && no("FALSE"));
        assert!(!no("1") && !no("auto") && !no(""));
    }
}
