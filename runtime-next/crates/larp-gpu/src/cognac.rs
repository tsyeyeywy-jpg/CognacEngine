//! Cognac Next: what the Cognac project's launch contract asks of the layer
//! beyond VODKA's own switches (`UPSTREAM-VODKA.md` at the root of this tree;
//! VODKA v0.7.4 is the work of skuza and its contributors, GPL-3.0-or-later).
//!
//! The program's entry point (`apps/larp` `src/cognac.rs`) sets these once,
//! first thing in `main` and before any other thread runs; the layer reads
//! them with one relaxed load.
//!
//! - Safe mode (`COGNAC_SAFE_MODE=1`): Reflex 2 Frame Warp
//!   (`crate::framewarp::set_mode`) and DLSS Neural Rendering
//!   (`crate::dlss::nr::ask`) stay off for the run, whatever `settings.ini`,
//!   the F10 menu or another variable asks.
//! - The NVIDIA driver profile (`crate::nvprofile::ensure`) is left as it
//!   is. This program runs under the name `Cognac.exe`, which the Cognac
//!   launcher's own profile ("Cognac (shader heap)") is made for, with the
//!   heap written as a size in bytes (2048 MiB is `0x8000_0000`). VODKA's
//!   write adds a bit (`0x4000_0000`) to the value it finds, so on that
//!   profile it would make `0xC000_0000` and change the driver settings of
//!   the other Cognac runtime too. `COGNAC_NVPROFILE=write` asks for VODKA's
//!   own behaviour again.
//!
//! And what the Cognac launcher reads in a run's log, in the form of this
//! runtime's other header lines (a name, then the text from column 16):
//!
//! - the card ([`gpu_line`]), as the Cognac runtime writes it;
//! - how the two experimental features stand ([`frame_warp_line`],
//!   [`neural_line`]): `available: ...` or `not there: ...`, and behind the
//!   colon one of five words for how far the feature got:
//!
//!   | the line says               | which is                                        |
//!   |-----------------------------|-------------------------------------------------|
//!   | `not there: switched off`   | not asked for (or safe mode holds it off)       |
//!   | `not there: refused: ...`   | asked for, and it cannot run: why               |
//!   | `available: asked for: ...` | asked for, and what it needs is there           |
//!   | `available: initialised: …` | its NGX feature was made                        |
//!   | `available: working: ...`   | a first frame went through it                   |
//!
//!   The line at the start is one of the first three. The last two, and a
//!   refusal that only shows later, are written once each when they happen
//!   ([`Stage`]), to the same place (standard output, which the launch
//!   script keeps ahead of the log lines): the last line of a name says how
//!   far that run got;
//! - where the title's compute queues' work runs ([`compute_queue`]), and
//!   once a minute how much of it there was ([`second`]): with the title's
//!   own asynchronous compute off nothing goes to its compute queues, and
//!   the release log had no figure to see that by without `LARP_CARD_TIMES`.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

static SAFE_MODE: AtomicBool = AtomicBool::new(false);
static WRITE_DRIVER_PROFILE: AtomicBool = AtomicBool::new(false);

/// What the F10 menu says of a feature safe mode holds off.
pub(crate) const SAFE_MODE_STATUS: &str = "Off for this start: safe mode (COGNAC_SAFE_MODE=1).";

/// `COGNAC_SAFE_MODE`, as the entry point read it.
pub fn set_safe_mode(on: bool) {
    SAFE_MODE.store(on, Relaxed);
}

/// Whether this start keeps the experimental features off.
pub fn safe_mode() -> bool {
    SAFE_MODE.load(Relaxed)
}

/// `COGNAC_NVPROFILE=write`, as the entry point read it.
pub fn set_write_driver_profile(on: bool) {
    WRITE_DRIVER_PROFILE.store(on, Relaxed);
}

/// Whether the NVIDIA driver profile is left as it is (the default here).
pub(crate) fn driver_profile_left() -> bool {
    !WRITE_DRIVER_PROFILE.load(Relaxed)
}

/// A line of the log's header: `name`, then `text` from column 16, as every
/// line of the header has it.
pub fn header_line(name: &str, text: &str) -> String {
    format!("{name:<15}{text}")
}

// ---------------------------------------------------------------------------
// The card.

/// The log's `gpu` line as the Cognac runtime writes it (its `host.rs`
/// `card_line`), which is how the Cognac launcher reads it: the card's name,
/// its PCI ids, the driver's version as DXGI gives it (with NVIDIA's public
/// number for it on an NVIDIA card), its own memory and the budget the system
/// gives this process of it.
fn card_line(name: &str, vendor: u32, device: u32, driver: Option<u64>, own_mb: u64, budget_mb: Option<u64>) -> String {
    let driver = match driver {
        Some(v) => {
            let part = |shift: u32| (v >> shift) & 0xffff;
            let mut text = format!("driver {}.{}.{}.{}", part(48), part(32), part(16), part(0));
            if vendor == 0x10de {
                // The last digit of the third part and the fourth: 32.0.16.1088 is 610.88.
                let public = (part(16) % 10) * 10_000 + part(0);
                text.push_str(&format!(" (NVIDIA {}.{:02})", public / 100, public % 100));
            }
            text
        }
        None => "driver version not given by the system".to_owned(),
    };
    let budget = match budget_mb {
        Some(mb) => format!("the system's budget for this process {mb} MB"),
        None => "budget not given by the system".to_owned(),
    };
    header_line(
        "gpu",
        &format!("{name} (vendor {vendor:#06x}, device {device:#06x}), {driver}, {own_mb} MB of its own memory, {budget}"),
    )
}

/// The header's `gpu` line for the card the host device is on; `None` before
/// there is a host device, or where the system does not name its adapter.
pub fn gpu_line() -> Option<String> {
    let (name, vendor, device, driver, own_mb, budget_mb) = crate::host::host()?.cognac_card()?;
    Some(card_line(&name, vendor, device, driver, own_mb, budget_mb))
}

// ---------------------------------------------------------------------------
// Reflex 2 Frame Warp and DLSS Neural Rendering.

/// How far a feature got after the start: the later lines of its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    /// Asked for, and it cannot run.
    Refused = 0,
    /// Its NGX feature was made.
    Initialised = 1,
    /// A first frame went through it.
    Working = 2,
}

impl Stage {
    fn words(self) -> &'static str {
        match self {
            Stage::Refused => REFUSED,
            Stage::Initialised => "available: initialised",
            Stage::Working => "available: working",
        }
    }
}

/// What a line begins with where the feature is not asked for.
const OFF: &str = "not there: switched off";
/// Where it is asked for and cannot run.
const REFUSED: &str = "not there: refused";
/// Where it is asked for and what it needs is there at the start.
const ASKED: &str = "available: asked for";

const FRAME_WARP: usize = 0;
const NEURAL: usize = 1;
/// The names the lines begin with, as the Cognac launcher looks for them.
const NAMES: [&str; 2] = ["frame warp", "neural"];
/// The stages said so far, by feature: each is said once in a run.
static SAID: [[AtomicBool; 3]; 2] = [const { [const { AtomicBool::new(false) }; 3] }; 2];

fn say(feature: usize, stage: Stage, detail: fmt::Arguments) {
    // One load where this is come to at every frame.
    let said = &SAID[feature][stage as usize];
    if said.load(Relaxed) || said.swap(true, Relaxed) {
        return;
    }
    println!("{}", header_line(NAMES[feature], &format!("{}: {detail}", stage.words())));
}

/// Reflex 2 Frame Warp got to `stage`: a line of its name, once.
pub(crate) fn frame_warp_stage(stage: Stage, detail: fmt::Arguments) {
    say(FRAME_WARP, stage, detail);
}

/// DLSS Neural Rendering got to `stage`: a line of its name, once.
pub(crate) fn neural_stage(stage: Stage, detail: fmt::Arguments) {
    say(NEURAL, stage, detail);
}

/// The start's line of a feature; a refusal it holds is not said again when
/// the first frame comes to the same answer.
fn start_line(feature: usize, text: String) -> String {
    if text.starts_with(REFUSED) {
        SAID[feature][Stage::Refused as usize].store(true, Relaxed);
    }
    header_line(NAMES[feature], &text)
}

/// `folders`, each once, for a line of the log.
fn folder_list(folders: &[PathBuf]) -> String {
    let mut seen: Vec<String> = Vec::new();
    for folder in folders {
        let text = folder.display().to_string();
        if !seen.iter().any(|s| s.eq_ignore_ascii_case(&text)) {
            seen.push(text);
        }
    }
    seen.join("; ")
}

/// What the start knows of Reflex 2 Frame Warp.
struct Warp<'a> {
    safe_mode: bool,
    /// `frame_warp = on` in settings.ini.
    asked: bool,
    /// The host device's card is NVIDIA's.
    nvidia: bool,
    /// The NGX core started (`crate::dlss::prepare`).
    ngx: bool,
    /// DLSS, FSR or XeSS answers the title's upscaler in this run.
    upscaler: bool,
    /// `nvngx_latewarp.dll`, where it was found.
    file: Option<&'a Path>,
    /// The folders it was looked for in.
    folders: &'a [PathBuf],
}

fn frame_warp_text(w: &Warp) -> String {
    const FILE: &str = "NVIDIA's nvngx_latewarp.dll";
    let looked = || format!("looked in {} and under {}", folder_list(w.folders), crate::framewarp::NGX_LATEWARP_MODELS);
    if w.safe_mode {
        return format!("{OFF} by safe mode (COGNAC_SAFE_MODE=1)");
    }
    if !w.asked {
        let file = match w.file {
            Some(file) => format!("{FILE} is in place at {}", file.display()),
            None => format!("{FILE} is not in place either ({})", looked()),
        };
        return format!("{OFF} (frame_warp = off in settings.ini: not asked for); {file}");
    }
    if !w.nvidia {
        return format!("{REFUSED}: asked for, but the card of this run is not NVIDIA's (Reflex 2 Frame Warp is for GeForce RTX)");
    }
    let Some(file) = w.file else {
        return format!("{REFUSED}: asked for, but {FILE} was not found ({}); it is not part of this package", looked());
    };
    if !w.upscaler {
        return format!(
            "{REFUSED}: asked for, but neither DLSS, FSR nor XeSS answers the title's upscaler in this run, and the warp \
             takes its depth and camera from that step"
        );
    }
    if !w.ngx {
        return format!(
            "{REFUSED}: asked for, but the NVIDIA NGX core did not start (the line \"dlss  DLSS not there\" above says \
             why); {FILE} is at {}",
            file.display()
        );
    }
    format!(
        "{ASKED}: {FILE} is at {}, its folder on the NGX core's list; the warp (NGX feature 15) is made at the first \
         frame the camera turns, which a later line of this name says",
        file.display()
    )
}

/// The start header's line on Reflex 2 Frame Warp. `upscaler_hooked`: the
/// title's upscaler pick is detoured to the layer (`apps/larp` `run.rs`).
pub fn frame_warp_line(upscaler_hooked: bool) -> String {
    let file = crate::framewarp::latewarp_dll_path();
    let text = frame_warp_text(&Warp {
        safe_mode: safe_mode(),
        asked: crate::framewarp::active(),
        nvidia: larp_shader::emit::host_nvidia(),
        ngx: crate::dlss::ngx().is_some(),
        upscaler: upscaler_hooked && crate::dlss::on(),
        file: file.as_deref(),
        folders: &crate::framewarp::latewarp_folders(),
    });
    start_line(FRAME_WARP, text)
}

/// What the start knows of DLSS Neural Rendering.
struct Neural {
    safe_mode: bool,
    /// `neural_rendering = on` in settings.ini.
    asked: bool,
    /// DLSS, FSR or XeSS answers the title's upscaler in this run.
    upscaler: bool,
    /// The NGX core started.
    ngx: bool,
    /// The runtime check's answer (`crate::dlss::nr::checked_at_start`):
    /// the runtime it selected, or why there is none.
    check: Option<Result<&'static str, &'static str>>,
}

fn neural_text(n: &Neural) -> String {
    if n.safe_mode {
        return format!("{OFF} by safe mode (COGNAC_SAFE_MODE=1)");
    }
    if !n.asked {
        return format!("{OFF} (neural_rendering = off in settings.ini: not asked for)");
    }
    if !n.upscaler {
        return format!(
            "{REFUSED}: asked for, but neither DLSS, FSR nor XeSS answers the title's upscaler in this run, and the \
             model takes its depth and motion vectors from that step"
        );
    }
    if !n.ngx {
        return format!(
            "{REFUSED}: asked for, but the NVIDIA NGX core did not start (the line \"dlss  DLSS not there\" above says why)"
        );
    }
    match n.check {
        Some(Ok(runtime)) => format!(
            "{ASKED}: the runtime check passed, it is {runtime}; the model (NGX feature 18) is made at the first frame \
             that has depth and motion vectors, which a later line of this name says"
        ),
        Some(Err(why)) => {
            // VODKA's words name its own launcher's page; Cognac's is another.
            let where_ = if why.contains("Get Runtimes") {
                " (in Cognac: the launcher's Components page imports NVIDIA's file into bin\\dlss and the openNR build \
                 into bin\\dlss-nr-compat)"
            } else {
                ""
            };
            format!("{REFUSED}: asked for, but the runtime check says: {why}{where_}")
        }
        None => format!("{REFUSED}: asked for, but there is no host device to check the runtime on"),
    }
}

/// The start header's line on DLSS Neural Rendering. Where it is asked for
/// and can be reached at all, the runtime check of the first present is made
/// here (`crate::dlss::nr::checked_at_start`); nothing is verified and the
/// driver is not asked where it is off.
pub fn neural_line(upscaler_hooked: bool) -> String {
    let asked = crate::dlss::nr::asked();
    let upscaler = upscaler_hooked && crate::dlss::on();
    let ngx = crate::dlss::ngx().is_some();
    let check = if asked && upscaler && ngx { crate::dlss::nr::checked_at_start() } else { None };
    start_line(NEURAL, neural_text(&Neural { safe_mode: safe_mode(), asked, upscaler, ngx, check }))
}

// ---------------------------------------------------------------------------
// The title's compute queues.

/// Where the submissions of the title's four compute queues run
/// (`crate::queues`), in words.
pub fn compute_queue() -> &'static str {
    if crate::queues::for_kind(2) != crate::queues::COMPUTE {
        "the graphics host queue with everything else (LARP_ONE_QUEUE=1)"
    } else if crate::queues::async_compute() {
        "a D3D12 compute queue of their own"
    } else {
        "a second direct queue of their own (LARP_ASYNC_COMPUTE=0)"
    }
}

/// The least time between two lines of [`second`].
const EVERY: Duration = Duration::from_secs(60);
/// Since the last line, per host queue (`crate::queues::GRAPHICS`,
/// `COMPUTE`): the `ExecuteCommandLists` calls with a title submission's
/// lists, and the lists in them.
static SENDS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static LISTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Frames presented since the last line, and when that line was.
static FRAMES: AtomicU64 = AtomicU64::new(0);
static SINCE: Mutex<Option<Instant>> = Mutex::new(None);

/// `lists` lists of a title submission went to host queue `queue` in one
/// call (`Host::send_lists`, `Host::send_groups`).
#[inline]
pub(crate) fn sent(queue: usize, lists: usize) {
    SENDS[queue].fetch_add(1, Relaxed);
    LISTS[queue].fetch_add(lists as u64, Relaxed);
}

fn queues_text(seconds: u64, frames: u64, sends: [u64; 2], lists: [u64; 2], compute: &str) -> String {
    let each = |n: u64| n as f64 / frames.max(1) as f64;
    let [g, c] = [crate::queues::GRAPHICS, crate::queues::COMPUTE];
    let said = if lists[c] == 0 {
        "nothing went to the title's compute queues: its asynchronous compute is off, or had no work in this time"
    } else {
        "the title's asynchronous compute is at work"
    };
    format!(
        "host queues over the last {seconds} s ({frames} frames): graphics {:.1} lists a frame in {:.1} sends, compute \
         {:.1} lists a frame in {:.1} sends; the title's compute queues run on {compute}; {said}",
        each(lists[g]),
        each(sends[g]),
        each(lists[c]),
        each(sends[c]),
    )
}

/// From the place of the frame line's count (`Host::present`, about once a
/// second, with the `frames` of that time): once in [`EVERY`], what went to
/// the two host queues, at INFO. Two additions for each call that sends
/// lists and this once a second are all it costs.
pub(crate) fn second(frames: f64) {
    let frames = FRAMES.fetch_add(frames as u64, Relaxed) + frames as u64;
    let mut since = SINCE.lock().unwrap_or_else(|e| e.into_inner());
    let elapsed = since.get_or_insert_with(Instant::now).elapsed();
    if elapsed < EVERY {
        return;
    }
    *since = Some(Instant::now());
    FRAMES.store(0, Relaxed);
    let sends = SENDS.each_ref().map(|c| c.swap(0, Relaxed));
    let lists = LISTS.each_ref().map(|c| c.swap(0, Relaxed));
    tracing::info!("{}", queues_text(elapsed.as_secs(), frames, sends, lists, compute_queue()));
}

#[cfg(test)]
mod tests {
    use super::*;

    // No test sets the switches: the tests of this crate share one process,
    // and `dlss::nr`'s own test asks for neural rendering meanwhile. What a
    // switch does is tested where it is read, on values handed in
    // (`framewarp::allowed`, `dlss::nr::allowed`).
    #[test]
    fn safe_mode_is_off_and_the_driver_profile_is_left_alone_unless_asked() {
        assert!(!safe_mode());
        assert!(driver_profile_left());
    }

    // The Cognac runtime's own test of this line (its `host.rs`), so that the
    // launcher reads both runtimes' logs alike.
    #[test]
    fn the_card_line_is_the_cognac_runtimes() {
        assert_eq!(
            card_line("NVIDIA GeForce RTX 5060 Laptop GPU", 0x10de, 0x2d19, Some(0x0020_0000_000f_23b8), 7899, Some(7131)),
            "gpu            NVIDIA GeForce RTX 5060 Laptop GPU (vendor 0x10de, device 0x2d19), driver 32.0.15.9144 (NVIDIA \
             591.44), 7899 MB of its own memory, the system's budget for this process 7131 MB"
        );
        assert_eq!(
            card_line("AMD Radeon RX 7800 XT", 0x1002, 0x747e, None, 16_368, None),
            "gpu            AMD Radeon RX 7800 XT (vendor 0x1002, device 0x747e), driver version not given by the system, \
             16368 MB of its own memory, budget not given by the system"
        );
        // The owner's card and driver, as the stable runtime's log has them.
        assert!(
            card_line("NVIDIA GeForce RTX 3060", 0x10de, 0x2504, Some(0x0020_0000_0010_0440), 12_113, Some(11_345))
                .starts_with("gpu            NVIDIA GeForce RTX 3060 (vendor 0x10de, device 0x2504), driver 32.0.16.1088 (NVIDIA 610.88), 12113 MB")
        );
    }

    fn warp<'a>(file: Option<&'a Path>, folders: &'a [PathBuf]) -> Warp<'a> {
        Warp { safe_mode: false, asked: true, nvidia: true, ngx: true, upscaler: true, file, folders }
    }

    #[test]
    fn the_frame_warp_line_tells_off_asked_for_and_refused_apart() {
        let file = Path::new(r"D:\next\bin\dlss\nvngx_latewarp.dll");
        let folders = [PathBuf::from(r"D:\next\bin\dlss"), PathBuf::from(r"D:\next\bin"), PathBuf::from(r"D:\next\bin\DLSS")];
        // Not asked for: off, whether or not the file is there, and the folders it is looked for in.
        let off = frame_warp_text(&Warp { asked: false, ..warp(Some(file), &folders) });
        assert!(off.starts_with("not there: switched off (frame_warp = off"), "{off}");
        assert!(off.ends_with(r"is in place at D:\next\bin\dlss\nvngx_latewarp.dll"), "{off}");
        let off = frame_warp_text(&Warp { asked: false, ..warp(None, &folders) });
        assert!(off.starts_with("not there: switched off"), "{off}");
        assert!(off.contains(r"looked in D:\next\bin\dlss; D:\next\bin and under C:\ProgramData\NVIDIA\NGX\models\latewarp"), "{off}");
        // Safe mode is off too, and says so before anything else.
        let safe = frame_warp_text(&Warp { safe_mode: true, ..warp(None, &folders) });
        assert_eq!(safe, "not there: switched off by safe mode (COGNAC_SAFE_MODE=1)");
        // Asked for, and everything the start can see is there.
        let asked = frame_warp_text(&warp(Some(file), &folders));
        assert!(asked.starts_with(r"available: asked for: NVIDIA's nvngx_latewarp.dll is at D:\next\bin\dlss\nvngx_latewarp.dll"), "{asked}");
        // Asked for and refused: each reason in plain words, the missing file with where it was looked for.
        let no_file = frame_warp_text(&warp(None, &folders));
        assert!(no_file.starts_with("not there: refused: asked for, but NVIDIA's nvngx_latewarp.dll was not found (looked in D:\\next\\bin\\dlss;"), "{no_file}");
        assert!(no_file.contains("not part of this package"), "{no_file}");
        for (refused, word) in [
            (Warp { nvidia: false, ..warp(Some(file), &folders) }, "not NVIDIA's"),
            (Warp { ngx: false, ..warp(Some(file), &folders) }, "NGX core did not start"),
            (Warp { upscaler: false, ..warp(Some(file), &folders) }, "answers the title's upscaler"),
        ] {
            let text = frame_warp_text(&refused);
            assert!(text.starts_with("not there: refused: asked for, but "), "{text}");
            assert!(text.contains(word), "{text}");
        }
        // No line claims that Frame Warp needs no file of NVIDIA's.
        for text in [&off, &asked, &no_file] {
            assert!(text.contains("nvngx_latewarp.dll"), "{text}");
        }
    }

    #[test]
    fn the_neural_line_tells_off_asked_for_and_refused_apart() {
        let neural = |check| Neural { safe_mode: false, asked: true, upscaler: true, ngx: true, check };
        assert_eq!(
            neural_text(&Neural { asked: false, ..neural(None) }),
            "not there: switched off (neural_rendering = off in settings.ini: not asked for)"
        );
        assert_eq!(
            neural_text(&Neural { safe_mode: true, ..neural(Some(Ok("x"))) }),
            "not there: switched off by safe mode (COGNAC_SAFE_MODE=1)"
        );
        let asked = neural_text(&neural(Some(Ok("the openNR build in dlss-nr-compat, called directly"))));
        assert!(asked.starts_with("available: asked for: the runtime check passed, it is the openNR build in dlss-nr-compat"), "{asked}");
        let old = neural_text(&neural(Some(Err("Update the NVIDIA driver to 610.88 or newer"))));
        assert_eq!(old, "not there: refused: asked for, but the runtime check says: Update the NVIDIA driver to 610.88 or newer");
        let missing = neural_text(&neural(Some(Err("Install DLSS 5 NR via Get Runtimes"))));
        assert!(missing.starts_with("not there: refused: asked for, but the runtime check says: Install DLSS 5 NR via Get Runtimes (in Cognac:"), "{missing}");
        assert!(missing.contains(r"bin\dlss-nr-compat"), "{missing}");
        for refused in [Neural { upscaler: false, ..neural(None) }, Neural { ngx: false, ..neural(None) }, neural(None)] {
            let text = neural_text(&refused);
            assert!(text.starts_with("not there: refused: asked for, but "), "{text}");
        }
    }

    #[test]
    fn header_lines_keep_the_logs_column_and_the_names_the_launcher_looks_for() {
        // A name, then text from column 16 (the Cognac runtime's own test of its header).
        for name in NAMES.into_iter().chain(["gpu", "async compute", "Cognac build"]) {
            let line = header_line(name, "text");
            assert!(line.len() > 15 && line.as_bytes()[14] == b' ' && line.as_bytes()[15] != b' ', "{line}");
        }
        assert_eq!(header_line("frame warp", "available: asked for: x"), "frame warp     available: asked for: x");
        assert_eq!(header_line("neural", "not there: switched off"), "neural         not there: switched off");
        // The words of the later lines.
        assert_eq!(Stage::Refused.words(), "not there: refused");
        assert_eq!(Stage::Initialised.words(), "available: initialised");
        assert_eq!(Stage::Working.words(), "available: working");
    }

    #[test]
    fn the_minutes_line_says_whether_anything_went_to_the_compute_queue() {
        let none = queues_text(60, 3600, [36_000, 0], [72_000, 0], "a D3D12 compute queue of their own");
        assert_eq!(
            none,
            "host queues over the last 60 s (3600 frames): graphics 20.0 lists a frame in 10.0 sends, compute 0.0 lists a \
             frame in 0.0 sends; the title's compute queues run on a D3D12 compute queue of their own; nothing went to \
             the title's compute queues: its asynchronous compute is off, or had no work in this time"
        );
        let some = queues_text(61, 3600, [36_000, 7200], [72_000, 10_800], "a D3D12 compute queue of their own");
        assert!(some.contains("compute 3.0 lists a frame in 2.0 sends"), "{some}");
        assert!(some.ends_with("the title's asynchronous compute is at work"), "{some}");
        // No frame presented in the time: no division by nothing.
        assert!(queues_text(60, 0, [0, 0], [0, 0], "x").contains("(0 frames): graphics 0.0 lists"));
    }
}
