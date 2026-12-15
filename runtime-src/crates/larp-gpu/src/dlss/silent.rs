//! A selected upscaler that does not run is said: one line in the log with
//! the reason the layer knows, the same in the settings menu, and a short
//! form in the F9 overlay, whose row of the internal resolution had a bare
//! "N/A" for it.
//!
//! "Runs" is a picture: a dispatch of the title's that DLSS or FSR wrote
//! ([`picture`]). What cannot run in this process at all (no library, NGX
//! refuses, no hooks) is said at the first present ([`presented`]). What
//! only shows by nothing happening is said after [`PATIENCE`] presents of
//! the world without a picture: in the menus and while loading the title
//! calls no upscaler, so those presents do not count. Nothing is said while
//! the title's own upscaler is the one asked for.
//!
//! It costs a present three loads and a lock that only the menu and the
//! overlay take beside it, and a dispatch one or two stores; the reason is
//! only looked for when one is due.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

use super::{ASKED_UPSCALER, DEFAULT, DITTO, DLSS, FSR, MISSING, NOT_TAKEN, NOT_USED, OWN, TAKEN};

/// Presents of the world without a picture before the reason is looked for:
/// 10 seconds at 60 a second. The title makes its upscaler's context before
/// it first draws the world, so a run that works has its first picture
/// before the first of them.
const PATIENCE: u32 = 600;

/// For so many presents of the world without a picture the last one's sizes
/// still stand ([`runs`]).
const FRESH: u32 = 60;

/// A frame of so many draws shows the world (`crate::resident`,
/// `crate::sessionwatch`): the title's menus and loading screens have a few
/// dozen.
const WORLD_DRAWS: u64 = 1000;

/// The title's mode picks (`frame_upscaler_pick_mode`): its own TAA2, and
/// the FidelityFX path, which the layer answers.
const MODE_OWN: u32 = 6;
const MODE_FIDELITYFX: u32 = 7;

/// Where a dispatch of the title's ended without a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// The command list it names has no host list.
    List = 1,
    /// A resource it names has no host copy.
    Resource,
    /// NGX gave no parameter map.
    Parameters,
    /// NGX made no feature.
    Create,
    /// NGX refused the evaluation.
    Evaluate,
    /// AMD's or DittoSR's FidelityFX runtime.
    Runtime,
}

impl Step {
    const ALL: [Step; 6] =
        [Step::List, Step::Resource, Step::Parameters, Step::Create, Step::Evaluate, Step::Runtime];

    /// What was being done.
    pub(super) fn what(self) -> &'static str {
        match self {
            Step::List => "finding the host's list for the title's command list",
            Step::Resource => "finding the host's copy of a picture the title named",
            Step::Parameters => "allocating a parameter map",
            Step::Create => "creating the feature",
            Step::Evaluate => "evaluating",
            Step::Runtime => "dispatching to the FidelityFX runtime",
        }
    }

    /// `result` as whoever gave it says it; none where nobody did.
    fn result(self, result: u32) -> Option<String> {
        match self {
            Step::List | Step::Resource => None,
            Step::Parameters | Step::Create | Step::Evaluate => Some(super::result_text(result)),
            Step::Runtime => Some(format!("code {result}")),
        }
    }
}

/// Pictures made since the start, contexts the title made, the last dispatch
/// without a picture since the last one with it (its [`Step`] above its
/// result; 0: none), and the title's last mode pick (bit 63, whether the
/// layer answered then in bit 62, what it picked in bits 32 to 47, what it
/// was told in the low 16; 0: it never picked).
static PICTURES: AtomicU64 = AtomicU64::new(0);
static CONTEXTS: AtomicU32 = AtomicU32::new(0);
static LAST_FAILED: AtomicU64 = AtomicU64::new(0);
static LAST_PICK: AtomicU64 = AtomicU64::new(0);

/// A dispatch of the title's became a picture.
pub(super) fn picture() {
    PICTURES.fetch_add(1, Relaxed);
    LAST_FAILED.store(0, Relaxed);
}

/// A dispatch ended at `step`, where `result` was answered (0 where nothing
/// was).
pub(super) fn failed(step: Step, result: u32) {
    LAST_FAILED.store((step as u64) << 32 | u64::from(result), Relaxed);
}

fn failure(bits: u64) -> Option<(Step, u32)> {
    let step = Step::ALL.into_iter().find(|&s| s as u64 == bits >> 32)?;
    Some((step, bits as u32))
}

/// The title made a context.
pub(super) fn context_made() {
    CONTEXTS.fetch_add(1, Relaxed);
}

/// The title picked mode `picked` and was told `answered`, while the layer's
/// upscaler was the one taken (`layer`) or the title's own was.
pub(super) fn mode_picked(picked: u32, answered: u32, layer: bool) {
    let bits = 1 << 63 | u64::from(layer) << 62 | u64::from(picked & 0xFFFF) << 32 | u64::from(answered & 0xFFFF);
    LAST_PICK.store(bits, Relaxed);
}

/// What the title last picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pick {
    picked: u32,
    answered: u32,
    layer: bool,
}

fn pick(bits: u64) -> Option<Pick> {
    (bits >> 63 != 0).then_some(Pick {
        picked: (bits >> 32) as u32 & 0xFFFF,
        answered: bits as u32 & 0xFFFF,
        layer: bits >> 62 & 1 != 0,
    })
}

/// What is known of the upscaler asked for, in one place.
#[derive(Clone, Debug)]
struct Seen<'a> {
    /// As [`super::ask_upscaler`] has it: [`DEFAULT`] with no choice made.
    asked: u32,
    /// Whether it can answer; with no choice made, whether any can.
    ready: bool,
    /// [`super::wanted`]: not started with `COGNAC_UPSCALER=off`.
    wanted: bool,
    /// [`super::MISSING`] and [`super::NOT_USED`].
    missing: [Option<&'a str>; 3],
    not_used: Option<&'a str>,
    /// The upscaler the title was last told of; none before it first asked.
    taken: Option<u32>,
    /// The one it is told of once it takes the choice.
    next: u32,
    /// [`super::live`].
    live: bool,
    pick: Option<Pick>,
    contexts: u32,
    failed: Option<(Step, u32)>,
}

/// Why an upscaler that is asked for does not run.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Why {
    /// It is not there: what its readying said ([`super::missing`]).
    Missing(String),
    /// None of the layer's can answer: the title is not hooked for it, or
    /// nothing is there ([`super::not_used`]).
    NotUsed(String),
    /// The run was started with the title's upscaler left unhooked.
    Off,
    /// Dispatches come and none becomes a picture.
    Fails(Step, u32),
    /// The choice waits for the title's frame reset, or for the next start.
    Waits,
    NextStart,
    /// The title was never asked for its mode, or not since the choice.
    NotPicked,
    /// It is in a mode that calls no FidelityFX.
    Mode(u32),
    /// It is in the mode and made no context, or calls none it made.
    NoContext,
    NoDispatch,
}

impl Seen<'static> {
    fn now() -> Seen<'static> {
        let asked = ASKED_UPSCALER.load(Relaxed);
        let taken = TAKEN.load(Relaxed);
        Seen {
            asked,
            ready: match asked {
                DEFAULT => super::asked_upscaler() != OWN,
                asked => super::ready(asked),
            },
            wanted: super::wanted(),
            missing: MISSING.each_ref().map(|m| m.get().map(String::as_str)),
            not_used: NOT_USED.get().map(String::as_str),
            taken: (taken != NOT_TAKEN).then(|| super::upscaler_of(taken)),
            next: super::asked_upscaler(),
            live: super::live(),
            pick: pick(LAST_PICK.load(Relaxed)),
            contexts: CONTEXTS.load(Relaxed),
            failed: failure(LAST_FAILED.load(Relaxed)),
        }
    }
}

impl Seen<'_> {
    /// The upscaler that is missed, where the player reads of it: with no
    /// choice made the one that stands for it, or all of them.
    fn shown(&self) -> &'static str {
        match (self.asked, self.next) {
            (DEFAULT, OWN) => "upscaler",
            (DEFAULT, next) => super::name(next),
            (asked, _) => super::name(asked),
        }
    }

    /// Why the upscaler asked for cannot run in this process: known before
    /// the title draws anything. None where it can, and for the title's own.
    fn cannot(&self) -> Option<Why> {
        if self.asked == OWN {
            return None;
        }
        if !self.wanted {
            return Some(Why::Off);
        }
        // Its own reason before the general one, which follows from it.
        let own = self.asked.checked_sub(1).and_then(|i| self.missing.get(i as usize).copied().flatten());
        match (own, self.not_used) {
            (Some(why), _) if !self.ready => Some(Why::Missing(why.to_owned())),
            (_, Some(why)) => {
                // With no choice made, why each one is not there.
                let each = [DLSS, FSR, DITTO].into_iter().zip(self.missing);
                let each = each.filter_map(|(u, why)| Some(format!("{}: {}", super::name(u), why?)));
                let each = if self.asked == DEFAULT { each.collect::<Vec<_>>().join("; ") } else { String::new() };
                Some(Why::NotUsed(if each.is_empty() { why.to_owned() } else { format!("{why} ({each})") }))
            }
            _ if !self.ready && self.asked != DEFAULT => Some(Why::Missing("nothing readied it in this run".into())),
            _ => None,
        }
    }

    /// Why it has not run though it can, going by what the title did so far.
    fn does_not(&self) -> Option<Why> {
        // (Not ready here: the default, where nothing was readied at all, as
        // in a tool of ours that presents without the title.)
        if self.asked == OWN || !self.ready {
            return None;
        }
        if self.taken.is_some_and(|taken| taken != self.next) {
            return Some(if self.live { Why::Waits } else { Why::NextStart });
        }
        if let Some((step, result)) = self.failed {
            return Some(Why::Fails(step, result));
        }
        Some(match self.pick {
            None => Why::NotPicked,
            Some(p) if !p.layer => Why::NotPicked,
            Some(p) if p.answered != MODE_FIDELITYFX => Why::Mode(p.picked),
            Some(_) if self.contexts == 0 => Why::NoContext,
            Some(_) => Why::NoDispatch,
        })
    }

    /// Why it does not run: what rules it out at any time, what only its
    /// silence shows once that has lasted ([`Watch::due`]).
    fn why(&self, due: bool) -> Option<Why> {
        self.cannot().or_else(|| if due { self.does_not() } else { None })
    }

    /// [`status`].
    fn status(&self, due: bool) -> Option<(&'static str, String)> {
        match self.why(due)? {
            Why::Missing(_) | Why::NotUsed(_) | Why::Waits | Why::NextStart => None,
            why => Some((self.shown(), why.words())),
        }
    }

    /// [`short`], `unready` what DLSS's readying said in short: the reason
    /// where DLSS is the one missed, or the first of all that are.
    fn short(&self, due: bool, unready: Option<&str>) -> Option<String> {
        let unready = unready.filter(|_| !self.ready && matches!(self.asked, DLSS | DEFAULT));
        Some(self.why(due)?.short(self.shown(), unready))
    }
}

impl Why {
    /// A number for each kind of reason: one line a kind.
    fn kind(&self) -> u32 {
        match self {
            Why::Missing(_) => 0,
            Why::NotUsed(_) => 1,
            Why::Off => 2,
            Why::Fails(..) => 3,
            Why::Waits => 4,
            Why::NextStart => 5,
            Why::NotPicked => 6,
            Why::Mode(_) => 7,
            Why::NoContext => 8,
            Why::NoDispatch => 9,
        }
    }

    /// For the log and the menu.
    fn words(&self) -> String {
        match self {
            Why::Missing(why) => why.clone(),
            Why::NotUsed(why) => format!("the title's upscaler calls are not answered in this run: {why}"),
            Why::Off => "this run was started with COGNAC_UPSCALER=off, which leaves the title's upscaler unhooked".into(),
            Why::Fails(step, result) => match step.result(*result) {
                Some(result) => format!("the title's dispatches fail at {}: {result}", step.what()),
                None => format!("the title's dispatches fail at {}", step.what()),
            },
            Why::Waits => "the title has not taken the choice: it does at its next frame reset, asked for at each of its \
                           frames"
                .into(),
            Why::NextStart => "the choice is taken at the next start: the title's frame reset is not hooked in this build".into(),
            Why::NotPicked => "the title has not picked its upscaler mode since the choice (frame_upscaler_pick_mode was not \
                               called)"
                .into(),
            Why::Mode(MODE_OWN) => format!(
                "the title picked its own upscaler (mode {MODE_OWN}) and its capability bits have no FidelityFX (0x40), \
                 which the layer answers"
            ),
            Why::Mode(mode) => format!(
                "the title is in upscaler mode {mode}, which calls no FidelityFX: the layer answers mode \
                 {MODE_FIDELITYFX}, and gives it for mode {MODE_OWN} alone"
            ),
            Why::NoContext => "the title took the FidelityFX mode and made no upscaler context (ffxCreateContext was not \
                               called)"
                .into(),
            Why::NoDispatch => "the title made its upscaler context and does not dispatch it (no ffxDispatch came)".into(),
        }
    }

    /// For the F9 row, at most [`SHORT`] letters: `upscaler` is its name
    /// there ([`Seen::shown`]), `unready` what DLSS's readying said in
    /// short, where that is why.
    fn short(&self, upscaler: &str, unready: Option<&str>) -> String {
        match self {
            Why::Missing(_) => unready.map_or_else(|| format!("{upscaler}: not there, see log"), str::to_owned),
            Why::NotUsed(_) => unready.map_or_else(|| "upscaler not hooked, see log".into(), str::to_owned),
            Why::Off => "off: COGNAC_UPSCALER=off".into(),
            Why::Fails(Step::Parameters | Step::Create | Step::Evaluate, result) => format!("{upscaler} fails: {result:#x}"),
            Why::Fails(Step::Runtime, code) => format!("{upscaler} fails: code {code}"),
            Why::Fails(..) => format!("{upscaler} fails, see log"),
            Why::Waits => format!("{upscaler}: waits for frame reset"),
            Why::NextStart => format!("{upscaler}: from the next start"),
            Why::NotPicked => format!("{upscaler}: game picked no mode"),
            Why::Mode(mode) => format!("{upscaler}: game in mode {mode}"),
            Why::NoContext => format!("{upscaler}: no context made"),
            Why::NoDispatch => format!("{upscaler}: no dispatch came"),
        }
    }
}

/// What fits beside the F9 row's label ("Internal / scale").
#[cfg(test)]
const SHORT: usize = 34;

/// The name of what is asked for, in the log.
fn asked_name(asked: u32) -> &'static str {
    match asked {
        DEFAULT => "the default upscaler (DLSS, else FSR)",
        asked => super::name(asked),
    }
}

/// What the presents show of it.
#[derive(Debug)]
struct Watch {
    /// At the last present: the draws run, the pictures made, the upscaler
    /// asked for.
    drawn: u64,
    pictures: u64,
    asked: u32,
    /// Presents of the world since the last picture or choice.
    without: u32,
    /// What was said: a bit for an upscaler's kind of reason
    /// ([`Why::kind`]).
    said: u64,
    /// Something was, and no picture came since.
    spoke: bool,
}

/// What a present asks for.
#[derive(Debug, PartialEq, Eq)]
enum Turn {
    Nothing,
    /// Look for the reason.
    Look,
    /// The upscaler runs after all.
    Runs,
}

impl Watch {
    const fn new() -> Watch {
        // (No upscaler has this number: the first present is a new choice.)
        Watch { drawn: 0, pictures: 0, asked: DEFAULT - 1, without: 0, said: 0, spoke: false }
    }

    /// A present, with `drawn` draws run and `pictures` made so far and
    /// `asked` asked for.
    fn presented(&mut self, drawn: u64, pictures: u64, asked: u32) -> Turn {
        let world = drawn.wrapping_sub(std::mem::replace(&mut self.drawn, drawn)) >= WORLD_DRAWS;
        let pictured = std::mem::replace(&mut self.pictures, pictures) != pictures;
        if std::mem::replace(&mut self.asked, asked) != asked {
            (self.without, self.spoke) = (0, false);
            return Turn::Look;
        }
        if pictured {
            self.without = 0;
            return if std::mem::take(&mut self.spoke) { Turn::Runs } else { Turn::Nothing };
        }
        if !world {
            return Turn::Nothing;
        }
        self.without = self.without.saturating_add(1);
        // Again after as long: the reason may be another by then.
        if self.without.is_multiple_of(PATIENCE) { Turn::Look } else { Turn::Nothing }
    }

    /// It has not run for long enough to say what only that shows.
    fn due(&self) -> bool {
        self.without >= PATIENCE
    }

    /// The last picture's sizes are still the picture's.
    fn fresh(&self) -> bool {
        self.pictures != 0 && self.without < FRESH
    }

    /// Whether `why` is still to be said of the upscaler asked for; from
    /// here on it was.
    fn say(&mut self, why: &Why) -> bool {
        // 16 kinds for each of the four that can be asked for and missed:
        // the default first, in the place of the title's own.
        let group = if self.asked == DEFAULT { OWN } else { self.asked.min(DITTO) };
        let bit = 1u64 << (group * 16 + why.kind());
        let new = self.said & bit == 0;
        self.said |= bit;
        self.spoke |= new;
        new
    }
}

static WATCH: Mutex<Watch> = Mutex::new(Watch::new());

fn watch() -> std::sync::MutexGuard<'static, Watch> {
    WATCH.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title presents a frame (`crate::host::Host::present`).
pub(crate) fn presented() {
    let asked = ASKED_UPSCALER.load(Relaxed);
    let mut watch = watch();
    match watch.presented(crate::draw::drawn(), PICTURES.load(Relaxed), asked) {
        Turn::Nothing => {}
        Turn::Runs => tracing::info!("upscaler: {} runs after all: its first picture since", asked_name(asked)),
        Turn::Look => {
            if let Some(why) = Seen::now().why(watch.due())
                && watch.say(&why)
            {
                tracing::warn!(
                    world_frames_without_it = watch.without,
                    "upscaler: {} is selected and does not run: {}",
                    asked_name(asked),
                    why.words()
                );
            }
        }
    }
}

/// An upscaler of the layer's makes the title's pictures.
pub(super) fn runs() -> bool {
    watch().fresh()
}

/// Why the upscaler asked for does not run, for the menu's status, where its
/// other texts do not say so already.
pub(super) fn status() -> Option<(&'static str, String)> {
    let due = watch().due();
    Seen::now().status(due)
}

/// The same in short, for the F9 overlay.
pub(super) fn short() -> Option<String> {
    let due = watch().due();
    Seen::now().short(due, super::UNREADY.get().map(String::as_str))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// DLSS asked for, ready, taken, its path picked, a context made and no
    /// dispatch: each test changes what it is about.
    fn seen() -> Seen<'static> {
        Seen {
            asked: DLSS,
            ready: true,
            wanted: true,
            missing: [None; 3],
            not_used: None,
            taken: Some(DLSS),
            next: DLSS,
            live: true,
            pick: Some(Pick { picked: MODE_OWN, answered: MODE_FIDELITYFX, layer: true }),
            contexts: 1,
            failed: None,
        }
    }

    const LOST: &str = r"nvngx_dlss.dll not found at C:\Cognac\bin\nvngx_dlss.dll";

    #[test]
    fn an_upscaler_that_cannot_run_is_known_at_once_with_its_own_reason() {
        let lost = Seen { ready: false, missing: [Some(LOST), None, None], ..seen() };
        assert_eq!(lost.why(false), Some(Why::Missing(LOST.into())));
        // Its own reason goes before the general one that follows from it.
        let none = Seen { not_used: Some("neither is there"), ..lost.clone() };
        assert_eq!(none.why(false), Some(Why::Missing(LOST.into())));
        // Hooks not placed: the library is there and does not help.
        let unhooked = Seen { not_used: Some("a hook of the title's upscaler was not placed"), ..seen() };
        let why = unhooked.why(false).expect("a reason");
        assert!(matches!(why, Why::NotUsed(_)) && why.words().contains("a hook of the title's upscaler was not placed"));
        // An unknown build: nothing was readied.
        let unknown = Seen { ready: false, not_used: Some("no hooks for this build (the upscaler's pick)"), ..seen() };
        assert!(unknown.why(false).expect("a reason").words().contains("no hooks for this build"));
        // Started with it off, then asked for in the menu.
        assert_eq!(Seen { ready: false, wanted: false, ..seen() }.why(false), Some(Why::Off));
    }

    #[test]
    fn with_no_choice_made_each_missing_one_is_named() {
        let none = Seen {
            asked: DEFAULT,
            ready: false,
            next: OWN,
            missing: [Some(LOST), Some("no amd_fidelityfx_dx12.dll"), None],
            not_used: Some("neither DLSS, FSR nor DittoSR is there"),
            ..seen()
        };
        let words = none.why(false).expect("a reason").words();
        for part in ["neither DLSS, FSR nor DittoSR is there", &format!("DLSS: {LOST}"), "FSR: no amd_fidelityfx_dx12.dll"] {
            assert!(words.contains(part), "{words}");
        }
        assert!(!words.contains("DittoSR: "), "{words}");
        // FSR answers in DLSS's place: the default runs.
        assert_eq!(Seen { asked: DEFAULT, missing: [Some(LOST), None, None], next: FSR, ..seen() }.why(false), None);
    }

    /// What the player reads, in the menu and in the overlay.
    #[test]
    fn the_menu_and_the_overlay_name_the_upscaler_that_should_run() {
        let failing = Seen { failed: Some((Step::Evaluate, 0xBAD0_0005)), ..seen() };
        let (name, why) = failing.status(true).expect("a reason");
        assert!(name == "DLSS" && why.contains("evaluating"), "{name}: {why}");
        // With no choice made, the one that stands for it.
        let default = Seen { asked: DEFAULT, next: FSR, taken: Some(FSR), ..failing };
        assert_eq!(default.status(true).expect("a reason").0, "FSR");
        assert_eq!(default.short(true, None).expect("a reason"), "FSR fails: 0xbad00005");
        // Not before it has lasted.
        assert_eq!((default.status(false), default.short(false, None)), (None, None));
        // The menu has texts of its own for what is not there and for a
        // choice that waits: none twice.
        let lost = Seen { ready: false, missing: [Some(LOST), None, None], ..seen() };
        assert_eq!(lost.status(true), None);
        assert_eq!(Seen { taken: Some(OWN), ..seen() }.status(true), None);
        assert!(Seen { ready: false, wanted: false, ..seen() }.status(false).is_some());
    }

    /// The row names the library that is not there, with DLSS chosen and
    /// with no choice made and nothing there; not where that is no reason.
    #[test]
    fn the_overlay_names_the_library_that_is_not_there() {
        let unready = Some("nvngx_dlss.dll not found");
        let short = |seen: Seen| seen.short(true, unready).expect("a reason");
        let lost = Seen { ready: false, missing: [Some(LOST), None, None], ..seen() };
        assert_eq!(short(lost.clone()), "nvngx_dlss.dll not found");
        let nothing = Seen { asked: DEFAULT, next: OWN, not_used: Some("neither is there"), ..lost.clone() };
        assert_eq!(short(nothing.clone()), "nvngx_dlss.dll not found");
        // FSR is there for the default, and the hooks are not.
        assert_eq!(short(Seen { ready: true, next: FSR, ..nothing }), "upscaler not hooked, see log");
        // FSR chosen and not there.
        let fsr = Seen { asked: FSR, missing: [Some(LOST), Some("no amd_fidelityfx_dx12.dll"), None], ..lost };
        assert_eq!(short(fsr), "FSR: not there, see log");
    }

    #[test]
    fn the_titles_own_upscaler_is_never_missed() {
        let own = Seen { asked: OWN, next: OWN, taken: Some(OWN), pick: None, contexts: 0, ..seen() };
        for seen in [
            own.clone(),
            Seen { wanted: false, ..own.clone() },
            Seen { not_used: Some("no hooks"), missing: [Some(LOST); 3], ..own },
        ] {
            assert_eq!(seen.why(false), None);
            assert_eq!(seen.why(true), None);
        }
    }

    #[test]
    fn with_nothing_readied_only_a_choice_is_missed() {
        // No title, no hooks: a tool of ours that presents.
        let tool = Seen { ready: false, taken: None, pick: None, contexts: 0, ..seen() };
        assert_eq!(Seen { asked: DEFAULT, next: OWN, ..tool.clone() }.why(true), None);
        assert!(matches!(tool.why(false), Some(Why::Missing(why)) if why.contains("readied")));
    }

    /// What only shows by nothing happening: the furthest the title came.
    #[test]
    fn the_silence_of_one_that_can_run_is_explained_by_how_far_the_title_came() {
        for (seen, why) in [
            (Seen { taken: Some(OWN), ..seen() }, Why::Waits),
            (Seen { taken: Some(OWN), live: false, ..seen() }, Why::NextStart),
            (Seen { taken: None, pick: None, contexts: 0, ..seen() }, Why::NotPicked),
            // Its last pick was for its own upscaler, before the choice.
            (Seen { pick: Some(Pick { picked: 6, answered: 6, layer: false }), ..seen() }, Why::NotPicked),
            (Seen { pick: Some(Pick { picked: 6, answered: 6, layer: true }), ..seen() }, Why::Mode(6)),
            (Seen { pick: Some(Pick { picked: 3, answered: 3, layer: true }), ..seen() }, Why::Mode(3)),
            (Seen { contexts: 0, ..seen() }, Why::NoContext),
            (seen(), Why::NoDispatch),
            (Seen { failed: Some((Step::Evaluate, 0xBAD0_0005)), ..seen() }, Why::Fails(Step::Evaluate, 0xBAD0_0005)),
        ] {
            assert_eq!(seen.why(true), Some(why), "{seen:?}");
            // Not before it has lasted.
            assert_eq!(seen.why(false), None, "{seen:?}");
        }
    }

    #[test]
    fn the_reason_names_what_failed() {
        let words = Why::Fails(Step::Create, 0xBAD0_0001).words();
        assert!(words.contains("creating the feature") && words.contains("0xbad00001 (FeatureNotSupported"), "{words}");
        assert!(Why::Fails(Step::Runtime, 3).words().ends_with("code 3"));
        assert!(Why::Fails(Step::List, 0).words().ends_with(Step::List.what()));
        assert!(Why::Mode(3).words().contains("upscaler mode 3"));
        assert!(Why::Mode(6).words().contains("0x40"));
    }

    fn every_why() -> Vec<Why> {
        let mut every = vec![
            Why::Missing(LOST.into()),
            Why::NotUsed("no import ffxDispatch".into()),
            Why::Off,
            Why::Waits,
            Why::NextStart,
            Why::NotPicked,
            Why::Mode(6),
            Why::Mode(0xFFFF),
            Why::NoContext,
            Why::NoDispatch,
        ];
        every.extend(Step::ALL.map(|step| Why::Fails(step, 0xBAD0_0005)));
        every
    }

    /// The overlay's row: one line, in the letters its font draws.
    #[test]
    fn every_reason_fits_the_overlays_row() {
        let unready = super::super::unready::tests::every_short();
        assert!(unready.len() > 5);
        for upscaler in ["DLSS", "FSR", "DittoSR", "upscaler"] {
            for why in every_why() {
                for unready in std::iter::once(None).chain(unready.iter().map(|u| Some(u.as_str()))) {
                    let short = why.short(upscaler, unready);
                    assert!((4..=SHORT).contains(&short.len()) && short.is_ascii(), "{} letters: {short}", short.len());
                }
            }
        }
        assert_eq!(Why::Fails(Step::Evaluate, 0xBAD0_0005).short("DLSS", None), "DLSS fails: 0xbad00005");
        assert_eq!(Why::Missing(LOST.into()).short("DLSS", Some("nvngx_dlss.dll not found")), "nvngx_dlss.dll not found");
    }

    #[test]
    fn the_kinds_of_reason_are_told_apart() {
        let mut kinds: Vec<u32> = every_why().iter().map(Why::kind).collect();
        kinds.sort_unstable();
        kinds.dedup();
        assert_eq!(kinds, (0..10).collect::<Vec<_>>());
    }

    #[test]
    fn what_the_title_did_is_kept_whole() {
        for step in Step::ALL {
            for result in [0, 1, 0xBAD0_0005, u32::MAX] {
                assert_eq!(failure((step as u64) << 32 | u64::from(result)), Some((step, result)));
            }
        }
        assert_eq!(failure(0), None);
        assert_eq!(pick(0), None);
    }

    /// Presents of a frame of `draws` each, `count` of them: the turns that
    /// ask for something.
    fn show(watch: &mut Watch, count: u32, draws: u64, asked: u32) -> Vec<(u32, Turn)> {
        (1..=count)
            .filter_map(|i| {
                let turn = watch.presented(watch.drawn + draws, watch.pictures, asked);
                (turn != Turn::Nothing).then_some((i, turn))
            })
            .collect()
    }

    #[test]
    fn only_frames_of_the_world_without_a_picture_try_its_patience() {
        let mut watch = Watch::new();
        // The first present looks for what rules the upscaler out.
        assert_eq!(show(&mut watch, 1, 0, DLSS), [(1, Turn::Look)]);
        assert!(!watch.due());
        // However long the menus and the loading take.
        assert_eq!(show(&mut watch, 100_000, WORLD_DRAWS - 1, DLSS), []);
        assert!(!watch.due());
        assert_eq!(show(&mut watch, PATIENCE, WORLD_DRAWS, DLSS), [(PATIENCE, Turn::Look)]);
        assert!(watch.due());
        // And again after as long, for a reason that is another by then.
        assert_eq!(show(&mut watch, PATIENCE, 5000, DLSS), [(PATIENCE, Turn::Look)]);
    }

    #[test]
    fn a_picture_or_another_choice_starts_the_wait_again() {
        let mut watch = Watch::new();
        show(&mut watch, PATIENCE, 5000, DLSS);
        let drawn = watch.drawn;
        assert_eq!(watch.presented(drawn + 5000, 1, DLSS), Turn::Nothing);
        assert_eq!(show(&mut watch, PATIENCE - 1, 5000, DLSS), []);
        // The title's own for an hour, then DLSS again: from the start.
        assert_eq!(show(&mut watch, 1, 5000, OWN), [(1, Turn::Look)]);
        show(&mut watch, 10 * PATIENCE, 5000, OWN);
        assert_eq!(show(&mut watch, PATIENCE, 5000, DLSS), [(1, Turn::Look)]);
        assert!(!watch.due());
    }

    #[test]
    fn a_reason_is_said_once_for_each_upscaler_and_its_end_is_too() {
        let mut watch = Watch::new();
        show(&mut watch, PATIENCE + 1, 5000, DLSS);
        assert!(watch.say(&Why::NoDispatch));
        assert!(!watch.say(&Why::NoDispatch));
        assert!(watch.say(&Why::Fails(Step::Evaluate, 1)));
        // One line a kind, whatever the result.
        assert!(!watch.say(&Why::Fails(Step::Create, 2)));
        // Its first picture is said, the ones after it not.
        let drawn = watch.drawn;
        assert_eq!(watch.presented(drawn, 1, DLSS), Turn::Runs);
        assert_eq!(watch.presented(drawn, 2, DLSS), Turn::Nothing);
        assert!(!watch.say(&Why::NoDispatch));
        for asked in [FSR, DITTO, DEFAULT] {
            show(&mut watch, 1, 5000, asked);
            assert!(watch.say(&Why::NoDispatch), "{asked}");
            assert!(!watch.say(&Why::NoDispatch), "{asked}");
        }
        assert_eq!(watch.said.count_ones(), 5);
    }

    /// One that was missed, then another one chosen that runs: nothing of
    /// the first ended.
    #[test]
    fn another_choices_first_picture_does_not_end_the_first_ones_silence() {
        let mut watch = Watch::new();
        show(&mut watch, 1, 0, DLSS);
        assert!(watch.say(&Why::Missing(LOST.into())));
        show(&mut watch, 1, 5000, FSR);
        let drawn = watch.drawn;
        assert_eq!(watch.presented(drawn + 5000, 1, FSR), Turn::Nothing);
    }

    /// The overlay shows the last picture's sizes as long as pictures come.
    #[test]
    fn sizes_stand_only_while_pictures_come() {
        let mut watch = Watch::new();
        show(&mut watch, 10, 5000, DLSS);
        assert!(!watch.fresh(), "no picture yet");
        let drawn = watch.drawn;
        watch.presented(drawn + 5000, 1, DLSS);
        assert!(watch.fresh());
        // In a menu the last stands.
        show(&mut watch, 10_000, 40, DLSS);
        assert!(watch.fresh());
        show(&mut watch, FRESH - 1, 5000, DLSS);
        assert!(watch.fresh());
        show(&mut watch, 1, 5000, DLSS);
        assert!(!watch.fresh());
    }
}
