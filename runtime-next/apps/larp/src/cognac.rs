//! Cognac Next: the Cognac project's launch contract on this build of VODKA
//! v0.7.4 (`UPSTREAM-VODKA.md` at the root of this tree; VODKA is the work of
//! skuza and its contributors, GPL-3.0-or-later, and everything this program
//! does beyond the few lines here is theirs).
//!
//! The Cognac launcher and its `bin\launch.ps1` name a switch `COGNAC_<X>`
//! (older files `VICTORIA_<X>`); this program reads `LARP_<X>`. [`adopt`]
//! runs first in `main`, while this is the only thread and before anything
//! reads the environment:
//!
//! - each `COGNAC_<X>`, else `VICTORIA_<X>`, becomes `LARP_<X>` unless
//!   `LARP_<X>` is set already (what the user set by VODKA's own name wins);
//! - the names and values that differ between the two runtimes are
//!   translated ([`reading`]);
//! - the names of the contract this program has no reader for are left out
//!   ([`UNREAD`]) and said once in the log: a `LARP_*` variable nothing reads
//!   would still count in the pipeline warm manifest's identity (`larp_gpu`
//!   `pipeline/manifest.rs` `affects_blobs`), so a switch without effect
//!   would cost a rebuilt manifest whenever its value changed;
//! - `COGNAC_SAFE_MODE=1` is handed to the layer (`larp_gpu::cognac`):
//!   Frame Warp and Neural Rendering stay off for this start.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::Path;

/// What identifies this build in the first lines of its log. (The Cognac
/// launcher looks for the words `Cognac build` in a runtime's program.)
pub(crate) const IDENTITY: &str = "Cognac build: Cognac Next (experimental) — based on VODKA v0.7.4 18b1fcf";

/// The prefixes of the Cognac contract, the current one first.
const CONTRACT: [&str; 2] = ["COGNAC_", "VICTORIA_"];
/// The prefix this program reads.
const OWN: &str = "LARP_";

/// Names of the Cognac contract (its `bin\launch.ps1`, presets, `user.env`,
/// the launcher's feature table and the archived runs) that VODKA v0.7.4 has
/// no reader for, checked name by name against this tree: they are not made
/// into `LARP_*` variables.
const UNREAD: [&str; 29] = [
    "AGILITY",
    "ANISOTROPY",
    "BARRIER_DEDUP",
    "CITY_DETAIL",
    "CITY_FPS",
    "CITY_NATIVE_MATH",
    "EVEN_PACING",
    "FAULT_SITES",
    "FG_BACKEND",
    "FRAME_TIMES",
    "GAME_CLOCK",
    "HOST_NAME",
    "INPUT_LIVE",
    "KEEP_DRAWN_PIPELINES",
    "KEEP_DRAWN_SIBLINGS",
    "KEEP_WORLD_LOAD",
    "MIP_POOL_MB",
    "OPT_DRAIN_PARALLEL",
    "PIPELINE_CACHE_DIR",
    "PIPELINE_CAP",
    "PIPE_STATS",
    "SHADER_FAST",
    "STREAM_GIVE_UP",
    "STREAM_WARM_MB",
    "SUBMIT_STAGES",
    "TIME_OF_DAY",
    "TRAINER",
    "WC_WARM_MB",
    "WEATHER",
];

/// What [`adopt`] makes of the environment it is given.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Plan {
    /// The `LARP_*` variables to set: name and value, by name.
    pub set: Vec<(String, OsString)>,
    /// Contract variables this build has no reader for, as they were named.
    pub unread: Vec<String>,
    /// What to say once the log is open: a value that could not be taken.
    pub notes: Vec<String>,
    /// `COGNAC_SAFE_MODE` (or `VICTORIA_SAFE_MODE`) is on.
    pub safe_mode: bool,
    /// `COGNAC_NVPROFILE=write`: VODKA's own write to the driver profile.
    pub write_driver_profile: bool,
}

/// A switch's value: `Some(true)` for `1`, `on`, `true`, `yes`,
/// `Some(false)` for `0`, `off`, `false`, `no` and an empty value (the words
/// `larp_core::switch` takes), `None` for anything else.
fn switch(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "" | "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

/// What one variable of the contract is to this program.
#[derive(Debug, PartialEq)]
enum Reading {
    /// `LARP_<name>` with the same value.
    Same,
    /// `LARP_<.0>` with the value `.1`.
    As(&'static str, String),
    /// Read here or by the launch script, or its value asks for nothing:
    /// no variable is made of it.
    Nothing,
    /// No reader in this build ([`UNREAD`]).
    Unread,
    /// Not taken: why.
    Refused(String),
}

/// The reading of the contract's `name` (without its prefix, upper case)
/// with `value`. `mfg_unlocker` is the MFG Unlocker's file beside the
/// program, where there is one.
fn reading(name: &str, value: &str, mfg_unlocker: Option<&Path>) -> Reading {
    if UNREAD.contains(&name) {
        return Reading::Unread;
    }
    let word = value.trim().to_ascii_lowercase();
    match name {
        // Read by `plan` itself.
        "SAFE_MODE" | "NVPROFILE" => Reading::Nothing,
        // `frame_warp` and `neural_rendering` are keys of settings.ini only
        // in VODKA (`larp-game` `settings.rs`: `env: None`); the package's
        // `bin\launch.ps1` writes them there from these two variables.
        "FRAME_WARP" | "NEURAL_RENDERING" => match switch(value) {
            Some(false) => Reading::Nothing,
            _ => Reading::Refused(format!(
                "COGNAC_{name}={value}: this runtime takes it from settings.ini only ({} = on, as bin\\launch.ps1 \
                 writes it); the variable itself turns nothing on",
                name.to_ascii_lowercase()
            )),
        },
        // Cognac: `mnk`, `pad` or `auto`. Here the keyboard and mouse are on
        // beside the pad unless `LARP_MNK=0` (`larp-hle` `mnk.rs`).
        "CONTROLS" => match word.as_str() {
            "pad" => Reading::As("MNK", "0".to_owned()),
            "" | "auto" | "mnk" => Reading::Nothing,
            _ => Reading::Refused(format!("COGNAC_CONTROLS={value}: not mnk, pad or auto")),
        },
        // Cognac: a switch. Here the path of the DLL to load (`larp-gpu`
        // `streamline.rs` `load_mfg_unlocker`): `mfg\MFGUnlocker.dll` beside
        // the program, where the Cognac launcher's Components page puts it.
        "MFG_UNLOCKER" => match (switch(value), mfg_unlocker) {
            (Some(false), _) => Reading::Nothing,
            (Some(true), Some(dll)) => Reading::As("MFG_UNLOCKER", dll.display().to_string()),
            (Some(true), None) => Reading::Refused(
                "COGNAC_MFG_UNLOCKER=1: no mfg\\MFGUnlocker.dll beside the program, nothing is loaded".to_owned(),
            ),
            // A path, as VODKA takes it.
            (None, _) => Reading::Same,
        },
        // Cognac: `auto`, `fsr`, `dlss` or `mvfg` (its own generator, which
        // VODKA does not have). Here `dlss`, `fsr` or `xess`.
        "FRAME_GENERATOR" => match word.as_str() {
            "" | "auto" => Reading::Nothing,
            "mvfg" => Reading::Refused(
                "COGNAC_FRAME_GENERATOR=mvfg: Cognac's own generator is not in this runtime; its default is used \
                 (DLSS frame generation where it can generate, else FSR)"
                    .to_owned(),
            ),
            _ => Reading::Same,
        },
        // Cognac: `preset` leaves the profile's value.
        "REFLEX" => match word.as_str() {
            "" | "preset" => Reading::Nothing,
            _ => Reading::Same,
        },
        // Cognac: a start that makes the known pipelines and leaves. VODKA
        // v0.7.4 has no reader of `LARP_PRELOAD` left: the title would run
        // as usual, so it is said rather than passed over.
        "PRELOAD" => match switch(value) {
            Some(false) => Reading::Nothing,
            _ => Reading::Refused(format!(
                "COGNAC_PRELOAD={value}: this runtime has no start that makes the pipelines and leaves, the title \
                 runs as usual; its own preparation is the command `prepare-shaders`"
            )),
        },
        _ => Reading::Same,
    }
}

/// What to make of the variables `vars`: see the module's comment.
pub(crate) fn plan(vars: impl IntoIterator<Item = (OsString, OsString)>, mfg_unlocker: Option<&Path>) -> Plan {
    // Windows compares variable names without regard to case.
    let mut own = BTreeSet::new();
    let mut contract: [BTreeMap<String, (String, OsString)>; 2] = [BTreeMap::new(), BTreeMap::new()];
    for (key, value) in vars {
        let Some(key) = key.to_str() else { continue };
        let upper = key.to_ascii_uppercase();
        if upper.starts_with(OWN) {
            own.insert(upper);
        } else if let Some((at, name)) =
            CONTRACT.iter().enumerate().find_map(|(at, prefix)| Some((at, upper.strip_prefix(prefix)?)))
            && !name.is_empty()
        {
            contract[at].insert(name.to_owned(), (key.to_owned(), value));
        }
    }
    let mut out = Plan::default();
    let [now, former] = contract;
    // The current name before the former one, each set by name.
    let former: Vec<_> = former.into_iter().filter(|(name, _)| !now.contains_key(name)).collect();
    for (name, (key, value)) in now.into_iter().chain(former) {
        let text = value.to_string_lossy();
        match name.as_str() {
            // Any value but an off word is on: a start asked to be safe is.
            "SAFE_MODE" => out.safe_mode = switch(&text) != Some(false),
            "NVPROFILE" => out.write_driver_profile = text.trim().eq_ignore_ascii_case("write"),
            _ => {}
        }
        let (to, value) = match reading(&name, &text, mfg_unlocker) {
            Reading::Same => (format!("{OWN}{name}"), value),
            Reading::As(to, value) => (format!("{OWN}{to}"), OsString::from(value)),
            Reading::Nothing => continue,
            Reading::Unread => {
                out.unread.push(key);
                continue;
            }
            Reading::Refused(why) => {
                out.notes.push(why);
                continue;
            }
        };
        if own.insert(to.clone()) {
            out.set.push((to, value));
        }
    }
    out.set.sort();
    out
}

/// Reads the Cognac contract from the environment and sets this program's
/// own variables from it (the module's comment). First thing in `main`.
pub(crate) fn adopt() -> Plan {
    let mfg_unlocker = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("mfg").join("MFGUnlocker.dll")))
        .filter(|dll| dll.is_file());
    let plan = plan(std::env::vars_os(), mfg_unlocker.as_deref());
    for (name, value) in &plan.set {
        // SAFETY: called first in `main`, before any other thread starts.
        unsafe { std::env::set_var(name, value) };
    }
    larp_gpu::cognac::set_safe_mode(plan.safe_mode);
    larp_gpu::cognac::set_write_driver_profile(plan.write_driver_profile);
    plan
}

impl Plan {
    /// Says what this build is and what [`adopt`] did, once the log is open.
    pub(crate) fn log(&self) {
        tracing::info!("{IDENTITY}");
        if self.safe_mode {
            tracing::info!(
                "Cognac Next: safe mode (COGNAC_SAFE_MODE=1): Reflex 2 Frame Warp and DLSS Neural Rendering are off \
                 for this start, whatever settings.ini, the F10 menu or other variables ask"
            );
        }
        if !self.set.is_empty() || !self.unread.is_empty() {
            let names = |list: Vec<&str>| if list.is_empty() { "none".to_owned() } else { list.join(" ") };
            tracing::info!(
                read_as_larp = %names(self.set.iter().map(|(name, _)| name.as_str()).collect()),
                not_read_by_this_runtime = %names(self.unread.iter().map(String::as_str).collect()),
                "Cognac Next: COGNAC_* switches of the launch contract"
            );
        }
        for note in &self.notes {
            tracing::warn!("Cognac Next: {note}");
        }
        if self.write_driver_profile {
            tracing::warn!("Cognac Next: COGNAC_NVPROFILE=write: VODKA's own write to the NVIDIA driver profile of this program's name is on");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(list: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        list.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect()
    }

    fn set(plan: &Plan) -> Vec<(&str, String)> {
        plan.set.iter().map(|(name, value)| (name.as_str(), value.to_string_lossy().into_owned())).collect()
    }

    // In the style of Cognac's own test of VICTORIA_ read as COGNAC_
    // (`a_former_name_is_read_as_the_new_one_unless_that_is_set`), on the
    // process's real environment.
    #[test]
    fn a_cognac_name_is_read_as_the_larp_one_unless_that_is_set() {
        // Names of this test's own, so no other test reads them meanwhile.
        // SAFETY: these variables are read and written only by this test.
        unsafe {
            std::env::set_var("COGNAC_ADOPT_TEST_ONLY_COGNAC", "1");
            std::env::set_var("VICTORIA_ADOPT_TEST_ONLY_FORMER", "2");
            std::env::set_var("COGNAC_ADOPT_TEST_BOTH_NAMES", "cognac");
            std::env::set_var("VICTORIA_ADOPT_TEST_BOTH_NAMES", "former");
            std::env::set_var("COGNAC_ADOPT_TEST_LARP_SET", "cognac");
            std::env::set_var("LARP_ADOPT_TEST_LARP_SET", "larp");
        }
        // Only this test's names are applied: the whole of `adopt` would
        // also set the switches of the layer other tests rely on.
        let only: Vec<_> = std::env::vars_os().filter(|(k, _)| k.to_string_lossy().contains("_ADOPT_TEST_")).collect();
        for (name, value) in &plan(only, None).set {
            // SAFETY: as above.
            unsafe { std::env::set_var(name, value) };
        }
        assert_eq!(std::env::var("LARP_ADOPT_TEST_ONLY_COGNAC").as_deref(), Ok("1"));
        assert_eq!(std::env::var("LARP_ADOPT_TEST_ONLY_FORMER").as_deref(), Ok("2"));
        assert_eq!(std::env::var("LARP_ADOPT_TEST_BOTH_NAMES").as_deref(), Ok("cognac"), "the current name wins");
        assert_eq!(std::env::var("LARP_ADOPT_TEST_LARP_SET").as_deref(), Ok("larp"), "VODKA's own name wins");
        assert_eq!(std::env::var("COGNAC_ADOPT_TEST_LARP_SET").as_deref(), Ok("cognac"), "the contract's is left as it was");
    }

    #[test]
    fn the_launch_contract_is_read_as_this_runtime_names_it() {
        // What Cognac's bin\launch.ps1 sets for the owner's profile (run.txt
        // of 2026-12-15), with the folders.
        let plan = plan(
            vars(&[
                ("COGNAC_CACHE_DIR", r"D:\next\cache"),
                ("COGNAC_DATA_DIR", r"D:\next\data"),
                ("COGNAC_DLSS_PATH", r"D:\next\bin\dlss"),
                ("COGNAC_FSR_PATH", r"D:\next\bin\fsr"),
                ("COGNAC_RESOLUTION", "2560x1440"),
                ("COGNAC_UPSCALER", "dlss"),
                ("COGNAC_UPSCALER_SCALE", "0.667"),
                ("COGNAC_DLSS_PRESET", "K"),
                ("COGNAC_TEXTURE_DETAIL", "0"),
                ("COGNAC_SHARPENING", "0.4"),
                ("COGNAC_FRAME_GENERATION", "off"),
                ("COGNAC_DISPLAY_MODE", "borderless"),
                ("COGNAC_FRAME_RATE", "120"),
                ("COGNAC_KEPT_MIPS_MB", "2560"),
                ("COGNAC_WARM_MANIFEST", "1"),
                ("COGNAC_DS_TRIGGERS", "1"),
                ("COGNAC_PROMPTS", "auto"),
                ("COGNAC_CONTROLS", "mnk"),
                ("COGNAC_MFG_UNLOCKER", "0"),
                // No reader in VODKA v0.7.4.
                ("COGNAC_ANISOTROPY", "16x"),
                ("COGNAC_CITY_DETAIL", "1"),
                ("COGNAC_CITY_FPS", "ab"),
                ("COGNAC_CITY_NATIVE_MATH", "1"),
                ("COGNAC_FRAME_TIMES", r"D:\next\logs\frames.csv"),
                ("COGNAC_KEEP_DRAWN_PIPELINES", "1"),
                ("COGNAC_KEEP_DRAWN_SIBLINGS", "1"),
                ("COGNAC_KEEP_WORLD_LOAD", "1"),
                ("COGNAC_PIPELINE_CACHE_DIR", r"D:\next\cache\pipelines"),
                ("COGNAC_TRAINER", "1"),
                // Not of the contract: left alone.
                ("RUST_LOG", "info"),
                ("PATH", r"C:\Windows"),
            ]),
            None,
        );
        assert_eq!(
            set(&plan),
            [
                ("LARP_CACHE_DIR", r"D:\next\cache".to_owned()),
                ("LARP_DATA_DIR", r"D:\next\data".to_owned()),
                ("LARP_DISPLAY_MODE", "borderless".to_owned()),
                ("LARP_DLSS_PATH", r"D:\next\bin\dlss".to_owned()),
                ("LARP_DLSS_PRESET", "K".to_owned()),
                ("LARP_DS_TRIGGERS", "1".to_owned()),
                ("LARP_FRAME_GENERATION", "off".to_owned()),
                ("LARP_FRAME_RATE", "120".to_owned()),
                ("LARP_FSR_PATH", r"D:\next\bin\fsr".to_owned()),
                ("LARP_KEPT_MIPS_MB", "2560".to_owned()),
                ("LARP_PROMPTS", "auto".to_owned()),
                ("LARP_RESOLUTION", "2560x1440".to_owned()),
                ("LARP_SHARPENING", "0.4".to_owned()),
                ("LARP_TEXTURE_DETAIL", "0".to_owned()),
                ("LARP_UPSCALER", "dlss".to_owned()),
                ("LARP_UPSCALER_SCALE", "0.667".to_owned()),
                ("LARP_WARM_MANIFEST", "1".to_owned()),
            ]
        );
        assert_eq!(
            plan.unread,
            [
                "COGNAC_ANISOTROPY",
                "COGNAC_CITY_DETAIL",
                "COGNAC_CITY_FPS",
                "COGNAC_CITY_NATIVE_MATH",
                "COGNAC_FRAME_TIMES",
                "COGNAC_KEEP_DRAWN_PIPELINES",
                "COGNAC_KEEP_DRAWN_SIBLINGS",
                "COGNAC_KEEP_WORLD_LOAD",
                "COGNAC_PIPELINE_CACHE_DIR",
                "COGNAC_TRAINER",
            ]
        );
        assert!(plan.notes.is_empty(), "{:?}", plan.notes);
        assert!(!plan.safe_mode && !plan.write_driver_profile);
        // A name nothing reads never becomes a LARP_* variable (it would
        // count in the warm manifest's identity).
        for name in UNREAD {
            let (now, former) = (format!("COGNAC_{name}"), format!("VICTORIA_{name}"));
            let made = super::plan(vars(&[(now.as_str(), "1"), (former.as_str(), "1")]), None);
            assert!(made.set.is_empty(), "{name}: {:?}", made.set);
            assert_eq!(made.unread, [now], "{name}");
        }
        // Cognac's start that makes the pipelines and leaves has no reader
        // here: asked for, it is said, since the title would run as usual.
        let preload = super::plan(vars(&[("COGNAC_PRELOAD", "1")]), None);
        assert!(preload.set.is_empty() && preload.unread.is_empty(), "{preload:?}");
        assert_eq!(preload.notes.len(), 1);
        assert_eq!(super::plan(vars(&[("COGNAC_PRELOAD", "0")]), None), Plan::default());
    }

    #[test]
    fn names_and_values_that_differ_are_translated() {
        let dll = Path::new(r"D:\next\bin\mfg\MFGUnlocker.dll");
        let one = |name: &str, value: &str, dll: Option<&Path>| {
            let plan = plan(vars(&[(name, value)]), dll);
            (set(&plan).into_iter().map(|(n, v)| (n.to_owned(), v)).collect::<Vec<_>>(), plan.notes.len())
        };
        let to = |name: &str, value: &str| vec![(name.to_owned(), value.to_owned())];
        // The pad alone: VODKA's keyboard and mouse switch, off.
        assert_eq!(one("COGNAC_CONTROLS", "pad", None), (to("LARP_MNK", "0"), 0));
        for value in ["mnk", "auto", "MNK", ""] {
            assert_eq!(one("COGNAC_CONTROLS", value, None), (vec![], 0), "{value:?}");
        }
        assert_eq!(one("COGNAC_CONTROLS", "wheel", None), (vec![], 1));
        // Cognac's switch is VODKA's path of the DLL.
        assert_eq!(one("COGNAC_MFG_UNLOCKER", "1", Some(dll)), (to("LARP_MFG_UNLOCKER", r"D:\next\bin\mfg\MFGUnlocker.dll"), 0));
        assert_eq!(one("COGNAC_MFG_UNLOCKER", "1", None), (vec![], 1), "asked for and not there: said, nothing loaded");
        for off in ["0", "off", "false", "no", ""] {
            assert_eq!(one("COGNAC_MFG_UNLOCKER", off, Some(dll)), (vec![], 0), "{off:?}");
        }
        assert_eq!(one("COGNAC_MFG_UNLOCKER", r"E:\tools\MFGUnlocker.dll", None), (to("LARP_MFG_UNLOCKER", r"E:\tools\MFGUnlocker.dll"), 0));
        // Generators: Cognac's own one is not here.
        for value in ["fsr", "dlss", "xess"] {
            assert_eq!(one("COGNAC_FRAME_GENERATOR", value, None), (to("LARP_FRAME_GENERATOR", value), 0));
        }
        assert_eq!(one("COGNAC_FRAME_GENERATOR", "auto", None), (vec![], 0));
        assert_eq!(one("COGNAC_FRAME_GENERATOR", "mvfg", None), (vec![], 1));
        // Reflex: `preset` is the launcher's word for "as the profile has it".
        assert_eq!(one("COGNAC_REFLEX", "preset", None), (vec![], 0));
        assert_eq!(one("COGNAC_REFLEX", "boost", None), (to("LARP_REFLEX", "boost"), 0));
        // Keys of settings.ini only: the variable alone turns nothing on, and that is said.
        for name in ["COGNAC_FRAME_WARP", "COGNAC_NEURAL_RENDERING"] {
            assert_eq!(one(name, "1", None), (vec![], 1), "{name}");
            assert_eq!(one(name, "0", None), (vec![], 0), "{name}");
        }
        // The rest by its own name: VODKA's readers take these values as they are.
        assert_eq!(one("COGNAC_FRAME_WARP_MAX_DEG", "2.5", None), (to("LARP_FRAME_WARP_MAX_DEG", "2.5"), 0));
        assert_eq!(one("COGNAC_WEATHER_FIX", "1", None), (to("LARP_WEATHER_FIX", "1"), 0));
        assert_eq!(one("COGNAC_RAIN_FIX", "1", None), (to("LARP_RAIN_FIX", "1"), 0));
        assert_eq!(one("COGNAC_RR", "1", None), (to("LARP_RR", "1"), 0));
        assert_eq!(one("cognac_frame_rate", "60", None), (to("LARP_FRAME_RATE", "60"), 0), "names without regard to case");
        // A translated name gives way to VODKA's own as well.
        let both = plan(vars(&[("COGNAC_CONTROLS", "pad"), ("LARP_MNK", "1")]), None);
        assert!(both.set.is_empty(), "{:?}", both.set);
    }

    #[test]
    fn safe_mode_is_read_here_and_never_made_a_larp_variable() {
        for (name, value, safe) in [
            ("COGNAC_SAFE_MODE", "1", true),
            ("COGNAC_SAFE_MODE", "on", true),
            ("COGNAC_SAFE_MODE", " TRUE ", true),
            ("COGNAC_SAFE_MODE", "yes please", true),
            ("VICTORIA_SAFE_MODE", "1", true),
            ("COGNAC_SAFE_MODE", "0", false),
            ("COGNAC_SAFE_MODE", "off", false),
            ("COGNAC_SAFE_MODE", "", false),
            ("COGNAC_SAFE", "1", false),
        ] {
            let plan = plan(vars(&[(name, value)]), None);
            assert_eq!(plan.safe_mode, safe, "{name}={value:?}");
            assert!(plan.set.iter().all(|(n, _)| n != "LARP_SAFE_MODE"), "{name}={value:?}: {:?}", plan.set);
        }
        // Whatever else asks for the experimental features, safe mode is
        // what the layer is told (`larp_gpu::framewarp::set_mode` and
        // `larp_gpu::dlss::nr::ask` then refuse every request; their tests).
        let plan = plan(
            vars(&[
                ("COGNAC_SAFE_MODE", "1"),
                ("COGNAC_FRAME_WARP", "1"),
                ("COGNAC_NEURAL_RENDERING", "1"),
                ("COGNAC_FRAME_WARP_MAX_DEG", "4.0"),
                ("LARP_FRAME_WARP_WITH_FG", "1"),
            ]),
            None,
        );
        assert!(plan.safe_mode);
        assert_eq!(set(&plan), [("LARP_FRAME_WARP_MAX_DEG", "4.0".to_owned())]);
        assert!(!super::plan(vars(&[]), None).safe_mode, "off unless asked");
        // The driver profile: written only when asked in so many words.
        assert!(super::plan(vars(&[("COGNAC_NVPROFILE", "write")]), None).write_driver_profile);
        for value in ["1", "on", "", "read"] {
            assert!(!super::plan(vars(&[("COGNAC_NVPROFILE", value)]), None).write_driver_profile, "{value:?}");
        }
    }

    #[test]
    fn the_identity_line_names_both_projects() {
        assert!(IDENTITY.contains("Cognac Next (experimental) — based on VODKA v0.7.4 18b1fcf"));
        assert!(IDENTITY.contains("Cognac build"), "what the Cognac launcher looks for in a runtime's program");
    }
}
