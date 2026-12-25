//! The card's memory as one budget for the whole layer: what the system
//! allows, what the layer aims to stay under, and what each pool may be
//! asked to give up for it.
//!
//! The system accounts a budget of the card's own memory to the process and
//! does not refuse what goes past it: it moves the excess to the PC's
//! memory, the card then reads it from there, and frames take seconds until
//! the device is removed (two release runs on a card with a budget of
//! 7.1 GB, as a Series S: 11.8 and 13.6 GB in use at the removal). Nothing
//! of the title's sizes itself by the host's card (its budgets are constants
//! by console), so the bound is the layer's to keep. `crate::hostmem` is
//! the account of what each pool holds; this module is what is done with it.
//!
//! **The figures.** The system's budget and use ([`figures`]) are asked once
//! a frame and held: every reader in a frame goes by the same figures, and
//! a copy made on a title thread costs no call into the system. The launch
//! may name a lower budget (`larp run --card-budget`, [`ask`]): for a
//! card other programs share, and for a run on a large card that is to
//! behave as a small one.
//!
//! **The target** is the budget less a margin ([`Figures::target`]): the
//! system's budget moves by hundreds of MB while a title runs, and what no
//! pool names (the runtime's and the driver's own) grows with it. The layer
//! aims to keep the use at or under the target.
//!
//! **The classes.** A pool is of one class ([`Class`]), which says what is
//! done with it when the use nears the target, in this order:
//! - a cache is dropped (the kept mip textures, `crate::mips` `Store::trim`;
//!   free space of the layer's heaps);
//! - what can be placed in the PC's memory instead is placed there
//!   ([`may_place`], asked when a copy is made);
//! - the title's own demand is left to the title, which bounds it by its
//!   stream budget: that budget stepped down while the world ran had the
//!   title retry refused loads tens of thousands of times a frame and shed
//!   slowly, so nothing here moves it; the player can ask for coarser
//!   streamed textures (the texture detail, [`ask_texture_drop`]), which the
//!   title then streams by its own level choice;
//! - the rest is required and is never refused.
//!
//! What was given up is counted in every build and said with the account's
//! line ([`line`]).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::hostmem::Pool;

/// What may be done with a pool's memory when the use nears the target
/// (module comment), in the order it is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Class {
    /// Held to save work, made again from what the title or the layer still
    /// has: dropped first.
    Cache = 0,
    /// On the card for speed, with a variant in the PC's memory.
    Placeable,
    /// What the title streams, bounded by its own stream budget.
    TitleDemand,
    /// What the title's frame cannot do without.
    Required,
}

/// Every class, in [`Class`]'s order, with its name in the line.
pub(crate) const CLASSES: [(Class, &str); 4] = [
    (Class::Cache, "cache"),
    (Class::Placeable, "placeable"),
    (Class::TitleDemand, "the title's streaming"),
    (Class::Required, "required"),
];

/// The class of `pool`'s memory on the card. The streamed textures are two
/// classes in one pool: the kept ones are a cache, counted apart by the
/// caller (`crate::mips::kept_bytes`).
pub(crate) fn class(pool: Pool) -> Class {
    match pool {
        Pool::Streamed | Pool::Geometry => Class::TitleDemand,
        Pool::Copies | Pool::Bind => Class::Placeable,
        Pool::Textures
        | Pool::FedHeap
        | Pool::RayTracing
        | Pool::FrameGen
        | Pool::Sharpen
        | Pool::Upload
        | Pool::ReadBack
        | Pool::Diagnostics
        | Pool::AliasPool => Class::Required,
    }
}

/// The budget the launch asked for, in bytes; 0: the system's.
static ASKED: AtomicU64 = AtomicU64::new(0);

/// The launch names a budget of the card's memory (`larp run
/// --card-budget`), in bytes: it takes the place of the system's where it
/// is lower. Call before the title runs.
pub fn ask(budget: Option<u64>) {
    ASKED.store(budget.unwrap_or(0), Relaxed);
    if let Some(b) = budget {
        tracing::info!("card memory: budget {} MB (--card-budget); the lower of it and the system's holds", b >> 20);
    }
}

/// The card's memory as the layer goes by it, in bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Figures {
    /// The budget: the system's, or the launch's where that is lower.
    pub(crate) budget: u64,
    /// The system's own budget.
    pub(crate) system: u64,
    /// The card's own memory in use, by the system's count.
    pub(crate) used: u64,
}

impl Figures {
    /// What the layer aims to stay under: the budget less a sixteenth of
    /// it, at least [`MARGIN_LEAST`].
    pub(crate) fn target(&self) -> u64 {
        self.budget.saturating_sub((self.budget / 16).max(MARGIN_LEAST))
    }

    /// The free space the streamed textures' heaps are held at while the
    /// use is near the target (`crate::mips` `Store::trim`): what the
    /// textures of the next frames take with no heap made. A sixteenth of
    /// the budget, between [`RESERVE_LEAST`] and [`RESERVE_MOST`].
    pub(crate) fn reserve(&self) -> u64 {
        (self.budget / 16).clamp(RESERVE_LEAST, RESERVE_MOST)
    }
}

/// The least margin between the budget and the target.
const MARGIN_LEAST: u64 = 256 << 20;
/// The bounds of [`Figures::reserve`].
const RESERVE_LEAST: u64 = 256 << 20;
const RESERVE_MOST: u64 = 1 << 30;

/// How long figures are held when no frame begins (a load).
const HELD: Duration = Duration::from_millis(50);

/// The last look at the system: the frame and the time of it, what it
/// gave, and the bytes of the streamed textures' heaps then.
struct Look {
    frame: u64,
    at: Option<Instant>,
    figures: Option<Figures>,
    heaps: u64,
}

static LOOK: Mutex<Look> = Mutex::new(Look { frame: 0, at: None, figures: None, heaps: 0 });

// Keep the compact alias pool on the Performance profile. Let a 12 GiB
// adapter absorb streaming bursts without treating its whole DXGI grant
// as disposable. Small grants already have target() and reserve(). An
// eighth is left to bursts and to the PC's other programs: with a fifth,
// 1.4.1.7 let kept textures go with 3.8 GB of the grant free.
fn effective_budget(system: u64, asked: u64, performance: bool) -> u64 {
    if asked != 0 {
        system.min(asked)
    } else if performance {
        system.min((system - system / 8).clamp(7168 << 20, 9984 << 20))
    } else {
        system
    }
}

#[test]
fn performance_respects_dxgi_and_manual_limits() {
    assert_eq!(effective_budget(5600 << 20, 0, true), 5600 << 20);
    assert_eq!(effective_budget(11000 << 20, 0, true), 9625 << 20);
    assert_eq!(effective_budget(16000 << 20, 0, true), 9984 << 20);
    assert_eq!(effective_budget(11000 << 20, 7168 << 20, true), 7168 << 20);
    assert_eq!(effective_budget(11000 << 20, 0, false), 11000 << 20);
}

/// The launcher's profiles the layer has answers of its own for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Profile {
    /// Any other: nothing is governed.
    Other,
    /// Series X Performance: the frame time first.
    Performance,
    /// RTX 3060, 1440p with rays: 1536x864 into 2560x1440, held to 25 frames
    /// a second and 6 GB of the card.
    RayTraced,
    /// RTX 3060 - 1440p and its RT mode: aimed at 30 frames a second with the options as picked.
    Optimized,
    /// One of [`CITY`]: held to a frame time in the city's streets.
    City,
}

fn profile_of(name: Option<&str>) -> Profile {
    match name {
        Some("series-x-performance") => Profile::Performance,
        Some(RAY_TRACED) => Profile::RayTraced,
        Some(OPTIMIZED | OPTIMIZED_RT) => Profile::Optimized,
        Some(name) if city_of(name).is_some() => Profile::City,
        _ => Profile::Other,
    }
}

/// A profile made for a drive through the city, by the launcher's key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct City {
    pub key: &'static str,
    /// As the launcher's list and the panel (F9) have it.
    pub name: &'static str,
    /// The frame time `crate::frame` holds it to, in ms of a real frame.
    pub frame_ms: u32,
    /// The last step it may take from the title's options for that.
    pub steps: u8,
}

/// RTX 3060, 1440p, in the city. What the drive of 24 December cost there
/// was 65 to 70 ms of the card a frame, the most of it for what is drawn and
/// not for how large: so these lower what is drawn, and step by it.
///
/// `city-stable-25` stands last, as the settings file and the menu keep a
/// profile by its place. It is held to 25 frames a second from above and
/// steps finer ([`City::fine`]).
pub const CITY: [City; 6] = [
    City { key: "city-stable-20", name: "RTX 3060 — City Stable 20", frame_ms: 50, steps: 4 },
    City { key: "city-quality", name: "RTX 3060 — City Quality", frame_ms: 50, steps: 2 },
    City { key: "city-performance", name: "RTX 3060 — City Performance", frame_ms: 40, steps: 4 },
    City { key: "city-smooth-40", name: "RTX 3060 — City Smooth 40", frame_ms: 50, steps: 4 },
    City { key: "city-smooth-60", name: "RTX 3060 — City Smooth 60", frame_ms: 50, steps: 4 },
    City { key: "city-stable-25", name: "RTX 3060 — City Stable 25", frame_ms: 40, steps: 8 },
];

impl City {
    /// Eight small steps in place of four: each changes less at once, and
    /// what the cards' measurements said costs the most goes first
    /// (`larp_hle` `settings::fine`).
    pub fn fine(&self) -> bool {
        self.steps > 4
    }

    /// The profiles whose model and picture are kept to a fixed budget of
    /// the card: its share of a frame has to fit in what is left of 50 or
    /// 40 ms (`crate::nr`).
    pub(crate) fn stable(&self) -> bool {
        matches!(self.key, "city-stable-20" | "city-stable-25")
    }
}

fn city_of(name: &str) -> Option<&'static City> {
    CITY.iter().find(|c| c.key == name)
}

/// The city profile taken in the menu while the title runs, one more than
/// its place in [`CITY`]; 0: the launch's profile stands.
static TAKEN: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The menu (F10) takes a city profile, or goes back to the launch's. The
/// card's budget stays the launch's: heaps are sized by it once.
pub fn take_city(which: Option<usize>) {
    let to = which.filter(|&i| i < CITY.len()).map_or(0, |i| i as u8 + 1);
    if TAKEN.swap(to, Relaxed) != to {
        tracing::info!(profile = city().map_or("the launch's", |c| c.key), "profile: taken in the menu");
    }
}

/// The city profile of the run, the menu's before the launch's.
pub fn city() -> Option<&'static City> {
    static LAUNCH: std::sync::OnceLock<Option<&'static City>> = std::sync::OnceLock::new();
    match TAKEN.load(Relaxed) {
        0 => *LAUNCH.get_or_init(|| city_of(&std::env::var("COGNAC_PROFILE_NAME").ok()?)),
        n => CITY.get(usize::from(n) - 1),
    }
}

/// The ray-traced profile's key in the launcher.
pub(crate) const RAY_TRACED: &str = "rtx3060-1440p-rt";
/// The two modes of RTX 3060 - 1440p there.
pub(crate) const OPTIMIZED: &str = "rtx3060-1440p";
pub(crate) const OPTIMIZED_RT: &str = "rtx3060-1440p-quality";

fn profile() -> Profile {
    if TAKEN.load(Relaxed) != 0 {
        return Profile::City;
    }
    static PROFILE: std::sync::OnceLock<Profile> = std::sync::OnceLock::new();
    *PROFILE.get_or_init(|| profile_of(std::env::var("COGNAC_PROFILE_NAME").ok().as_deref()))
}

/// Whether the launcher selected the Series X performance profile for this run.
pub fn performance_profile() -> bool {
    profile() == Profile::Performance
}

/// Whether it selected the ray-traced one.
pub fn ray_traced_profile() -> bool {
    profile() == Profile::RayTraced
}

/// Whether it selected one of the two modes that never step the title's
/// options down, whatever the pace (`crate::frame`).
pub fn optimized_profile() -> bool {
    profile() == Profile::Optimized
}

/// Whether the run is held to a frame time: any of these. What is
/// theirs alike is the threads left to the title on a PC of 8 cores, the
/// memory made ready ahead of a burst and, but for the last, the steps of
/// `crate::frame`.
pub fn governed_profile() -> bool {
    profile() != Profile::Other
}

#[test]
fn the_governed_profiles_are_told_by_their_keys() {
    assert_eq!(profile_of(Some("series-x-performance")), Profile::Performance);
    assert_eq!(profile_of(Some("rtx3060-1440p-rt")), Profile::RayTraced);
    assert_eq!(profile_of(Some("rtx3060-1440p")), Profile::Optimized);
    assert_eq!(profile_of(Some("rtx3060-1440p-quality")), Profile::Optimized);
    for city in &CITY {
        assert_eq!(profile_of(Some(city.key)), Profile::City, "{}", city.key);
        assert_eq!(city_of(city.key), Some(city));
        assert!((1..=8).contains(&city.steps) && (40..=50).contains(&city.frame_ms));
    }
    // Kept by their places in settings files: a new one goes last.
    assert_eq!(CITY.map(|c| c.key), [
        "city-stable-20", "city-quality", "city-performance", "city-smooth-40", "city-smooth-60", "city-stable-25",
    ]);
    assert_eq!(CITY.map(|c| c.fine()), [false, false, false, false, false, true]);
    assert_eq!(CITY.map(|c| c.stable()), [true, false, false, false, false, true]);
    for other in [None, Some(""), Some("city"), Some("City-Quality"), Some("1440p-quality"), Some("RTX3060-1440P-RT"), Some("PS5-Pro")] {
        assert_eq!(profile_of(other), Profile::Other, "{other:?}");
    }
}

/// The largest budget of the launch's that is a tight one.
const TIGHT_MOST: u64 = 6656 << 20;

/// Whether the launch asked for so little of the card (`--card-budget`)
/// that what its heaps hold free counts: heaps are smaller then, so that
/// one goes back sooner, for more calls of the driver's that make them. In
/// the run of 24 December (RTX 3060, 1536x864) 1.0 to 1.2 GB of the 7.3 to
/// 8.1 GB in use were free space of heaps that something small held.
pub(crate) fn tight() -> bool {
    tight_for(ASKED.load(Relaxed))
}

fn tight_for(asked: u64) -> bool {
    asked != 0 && asked <= TIGHT_MOST
}

#[test]
fn only_a_small_budget_of_the_launchs_is_tight() {
    assert!(!tight_for(0));
    assert!(tight_for(6144 << 20));
    assert!(!tight_for(7168 << 20));
}

/// The figures of this frame and the streamed textures' heaps' bytes at the
/// look that gave them; the system is asked at the first call of a frame
/// (and after [`HELD`] where none begins). `None`: the system reports none,
/// or no host is made yet (the frame line's telemetry asks too, and must
/// not make one).
fn look() -> (Option<Figures>, u64) {
    // Before the look is kept: a later caller with a host gets its own.
    let Some(host) = crate::host::host_if_initialized() else {
        return (None, 0);
    };
    let frame = crate::frame::current();
    let mut l = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if l.at.is_some_and(|at| l.frame == frame && at.elapsed() < HELD) {
        return (l.figures, l.heaps);
    }
    let asked = ASKED.load(Relaxed);
    let performance = performance_profile() || city().is_some();
    l.figures = host.video_memory().map(|[system, used, ..]| Figures {

        budget: effective_budget(system, asked, performance),
        system,
        used,
    });
    l.heaps = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps);
    PLACED_SINCE.store(0, Relaxed);
    (l.frame, l.at) = (frame, Some(Instant::now()));
    add(LOOKS, 1);
    if l.figures.is_some_and(|f| f.used > f.target()) {
        add(LOOKS_OVER, 1);
    }
    (l.figures, l.heaps)
}

/// The card's memory as the layer goes by it this frame; `None`: the
/// system reports no figures.
pub(crate) fn figures() -> Option<Figures> {
    look().0
}

/// Last available sample for logging. Calling look here could refresh the
/// budget and reset the allocation counters just to produce a report.
pub(crate) fn last_figures() -> Option<Figures> {
    LOOK.try_lock().ok()?.figures
}

/// Whether the card's memory is short, judged once a second ([`Short`]).
static SHORT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether what the run keeps of the card is nearly all in use: the city's
/// sharper textures at a distance are let go of then (`larp_hle`
/// `settings`), before the system moves something to the PC's memory, which
/// is a stop of the picture.
pub fn short() -> bool {
    SHORT.load(Relaxed)
}

/// Seconds near the budget before it counts as short, and seconds well
/// under it before it no longer does: textures that come and go are seen.
const SHORT_AFTER: u8 = 3;
const ROOM_AFTER: u8 = 30;

#[derive(Default)]
struct Short {
    seconds: u8,
    on: bool,
}

impl Short {
    /// One second with `used` of `budget` bytes.
    fn second(&mut self, used: u64, budget: u64) -> bool {
        let part = |percent: u64| budget / 100 * percent;
        let (over, after) = if self.on { (used < part(88), ROOM_AFTER) } else { (used > part(96), SHORT_AFTER) };
        self.seconds = if budget != 0 && over { self.seconds + 1 } else { 0 };
        if self.seconds >= after {
            (self.on, self.seconds) = (!self.on, 0);
        }
        self.on
    }
}

/// Once a second, from the frame meter.
pub(crate) fn second() {
    static STATE: std::sync::Mutex<Short> = std::sync::Mutex::new(Short { seconds: 0, on: false });
    let Some(figures) = last_figures() else { return };
    let on = STATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).second(figures.used, figures.budget);
    if SHORT.swap(on, Relaxed) != on {
        tracing::info!(used_mb = figures.used >> 20, budget_mb = figures.budget >> 20, on, "card memory: short of room");
    }
}

#[test]
fn memory_is_short_after_seconds_and_has_room_after_many() {
    let gb = |n: f64| (n * (1u64 << 30) as f64) as u64;
    let mut s = Short::default();
    let budget = gb(9.4);
    assert!(![9.2, 9.2, 8.0, 9.2, 9.2].iter().any(|&n| s.second(gb(n), budget)), "never three in a row");
    assert!((0..3).map(|_| s.second(gb(9.2), budget)).last().unwrap());
    // Between the two bounds it stays.
    assert!((0..100).all(|_| s.second(gb(8.6), budget)));
    assert!((0..29).all(|_| s.second(gb(8.0), budget)));
    assert!(!s.second(gb(8.0), budget));
    // No figures of a budget say nothing.
    assert!((0..9).all(|_| !Short::default().second(gb(9.0), 0)));
}

/// The texture detail the player asked for (`larp_game` `settings.rs`
/// `Target::TextureDetail`): how many levels below the title's choice every
/// streamed texture is asked for, 0 to 2. The title's own band choice is
/// replaced whole by one that takes this many bands off its answer
/// (`apps/larp` `hooks.rs` `stream_band`); the title then drops the
/// levels through its own jobs and sets its own views. Textures loaded
/// whole with their resource have no bands and keep every level.
static TEXTURE_DROP: AtomicU64 = AtomicU64::new(0);

/// Whether the title's band choice is the layer's (`stream_band` placed).
static TEXTURE_DROP_PLACED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The player's texture detail: `levels` below the title's choice.
pub fn ask_texture_drop(levels: u32) {
    let levels = levels.min(MOST_TEXTURE_DROP);
    if TEXTURE_DROP.swap(u64::from(levels), Relaxed) != u64::from(levels) {
        tracing::info!("card memory: streamed textures {levels} levels below the title's choice");
    }
}

/// The most levels [`ask_texture_drop`] takes: the bands are four, and the
/// coarsest stays.
const MOST_TEXTURE_DROP: u32 = 2;

/// The levels below the title's choice; read at every band the title
/// chooses.
pub fn texture_drop() -> u32 {
    TEXTURE_DROP.load(Relaxed) as u32
}

/// The title's band choice is the layer's: [`ask_texture_drop`] reaches it.
pub fn texture_drop_placed() {
    TEXTURE_DROP_PLACED.store(true, Relaxed);
}

/// The texture detail's line for the menu: empty when it takes effect.
pub fn texture_drop_status() -> String {
    if TEXTURE_DROP_PLACED.load(Relaxed) {
        String::new()
    } else {
        larp_core::i18n::text("status.texture_drop_inactive").to_owned()
    }
}

/// Whether the streamed textures' heaps may grow by `bytes`: the use, with
/// what those heaps grew by since the frame's look, stays at or under the
/// target. With no figures, they may.
pub(crate) fn may_grow(bytes: u64) -> bool {
    let (Some(f), at_look) = look() else { return true };
    let grown = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps.saturating_sub(at_look));
    f.used + grown + bytes <= f.target()
}

/// Whether a copy of title memory of `bytes` may be made in the card's
/// memory instead of the PC's (`crate::shadow`): with it the use stays
/// under four fifths of the system's budget. Not of a lower one the launch
/// asked for: that bounds caches, and a buffer shaders read each frame costs
/// more across the bus than its few MB save. Copies are made as the world loads,
/// before its textures and targets are on the card: the fifth is theirs.
/// With no figures, it may. What was allowed since the frame's look is
/// counted with the use: a load makes many copies between two looks.
pub(crate) fn may_place(bytes: u64) -> bool {
    let Some(f) = figures() else { return true };
    let may = f.used + PLACED_SINCE.load(Relaxed) + bytes <= f.system / 10 * 8;
    if may {
        PLACED_SINCE.fetch_add(bytes, Relaxed);
    }
    may
}

/// Whether the host copies of the title's alias pool share memory as the
/// title's resources share pages (`crate::poolheap`): on a card whose
/// budget is under [`SHARE_UNDER`]. Sharing saves memory and nothing else,
/// so a card with room keeps a host copy of its own for each resource.
/// `COGNAC_ALIAS_SHARE=1` or `0` says it for the run, whatever the card.
pub(crate) fn share_pool() -> bool {
    static ASKED: std::sync::LazyLock<Option<bool>> =
        std::sync::LazyLock::new(|| match std::env::var("COGNAC_ALIAS_SHARE").as_deref() {
            Ok("1") => Some(true),
            Ok("0") => Some(false),
            _ => None,
        });
    // By the first figures there are, and then for the run: the budget
    // moves while the title runs, and a pool laid out is not taken apart.
    static BY_BUDGET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    ASKED.unwrap_or_else(|| match BY_BUDGET.get() {
        Some(&share) => share,
        None => {
            if crate::host::is_uma_if_ready() {
                *BY_BUDGET.get_or_init(|| true)
            } else {
                figures().is_some_and(|f| *BY_BUDGET.get_or_init(|| f.budget < SHARE_UNDER))
            }
        }
    })
}

/// Whether the small host copies are packed into heaps they share
/// (`crate::copyheaps`): on an AMD card whose budget is under
/// [`SHARE_UNDER`], on Windows ([`packs_on`]), where a committed buffer of
/// 64 KiB takes 256 KiB. Packing saves memory and nothing else, so other
/// cards make each copy committed. `COGNAC_PACK_COPIES=1` or `0` says it for
/// the run, whatever the card.
pub(crate) fn pack_copies() -> bool {
    static ASKED: std::sync::LazyLock<Option<bool>> =
        std::sync::LazyLock::new(|| match std::env::var("COGNAC_PACK_COPIES").as_deref() {
            Ok("1") => Some(true),
            Ok("0") => Some(false),
            _ => None,
        });
    // By the first figures there are, and then for the run, as
    // [`share_pool`].
    static BY_CARD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    ASKED.unwrap_or_else(|| match BY_CARD.get() {
        Some(&pack) => pack,
        None => figures().is_some_and(|f| {
            *BY_CARD.get_or_init(|| {
                packs_on(crate::host::host().is_some_and(|h| h.is_amd()), crate::host::on_wine(), f.budget)
            })
        }),
    })
}

/// [`pack_copies`]' rule by the card: an AMD card's, with a budget under
/// [`SHARE_UNDER`], on Windows' own driver. Under Wine the calls go to
/// vkd3d-proton, whose small committed buffers were not measured, so there
/// each copy stays committed (`COGNAC_PACK_COPIES=1` still packs them).
fn packs_on(amd: bool, wine: bool, budget: u64) -> bool {
    amd && !wine && budget < SHARE_UNDER
}

/// The budget under which the alias pool's host copies share memory
/// ([`share_pool`]): as a Series S, with a host copy each, the layer held
/// 9.4 to 9.7 GB on the card. (The system's budget is under the card's
/// size: a card of 10 GB has about 9.)
const SHARE_UNDER: u64 = 10 << 30;

/// The bytes [`may_place`] allowed since the last look at the system.
static PLACED_SINCE: AtomicU64 = AtomicU64::new(0);

// What was given up and what went past the target, since the last line.
const LOOKS: usize = 0;
const LOOKS_OVER: usize = 1;
/// Kept textures dropped for the target, and their bytes.
pub(crate) const KEPT_DROPPED: usize = 2;
pub(crate) const KEPT_DROPPED_BYTES: usize = 3;
/// Textures placed in a heap made past the target (no room in the heaps
/// there were), and textures larger than a heap, given one of their own.
pub(crate) const PAST_TARGET: usize = 4;
pub(crate) const OWN_HEAP: usize = 5;
/// Streamed textures placed; those of them placed on 4 KiB, and the bytes
/// that took less than the default alignment would have
/// (`crate::texheap`).
pub(crate) const PLACED: usize = 6;
pub(crate) const PLACED_SMALL: usize = 7;
pub(crate) const PLACED_SMALL_SAVED: usize = 8;
const COUNTS: usize = 9;

static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

/// Counts `n` of `what` (one of the constants above).
pub(crate) fn add(what: usize, n: u64) {
    COUNT[what].fetch_add(n, Relaxed);
}

/// The budget's part of the account's line (`crate::hostmem` `line`), with
/// `kept` bytes of kept textures and the account `a`; the counts are since
/// the last call.
pub(crate) fn line(a: &crate::hostmem::Account, kept: u64) -> String {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].swap(0, Relaxed));
    let mb = |b: u64| b >> 20;
    let Some(f) = figures() else {
        return "; the card's budget: the system reports no figures, so nothing is bounded".to_owned();
    };
    let mut by = [0u64; CLASSES.len()];
    for (pool, bytes) in a.largest(crate::hostmem::Place::Card) {
        by[class(pool) as usize] += bytes;
    }
    // The kept textures are the streamed pool's cache; the heaps' free
    // space is nobody's.
    let kept = kept.min(by[Class::TitleDemand as usize]);
    by[Class::TitleDemand as usize] -= kept;
    by[Class::Cache as usize] += kept + a.free[crate::hostmem::Place::Card as usize];
    let named: u64 = by.iter().sum();
    by[Class::Required as usize] += f.used.saturating_sub(named);
    let classes = CLASSES.iter().map(|&(class, name)| format!("{name} {}", mb(by[class as usize]))).collect::<Vec<_>>().join(", ");
    let heaps = crate::texheap::blocks().map_or(String::new(), |[blocks, pooled, all]| {
        format!(
            "; the streamed textures' heaps: {blocks} of {} MB, {} MB in heaps of one texture",
            mb(crate::texheap::block()),
            mb(all.saturating_sub(pooled))
        )
    });
    format!(
        "; the card's budget: target {} of a budget of {}{}, the use {} it by {}; by class: {classes} (what no pool names \
         is with the required){heaps}; since the last line: {} of {} looks over the target, {} kept textures dropped for \
         it ({} MB), {} textures placed in a heap made past it, {} given a heap of their own; of {} streamed textures \
         placed {} on 4 KiB, {} MB less than at 64 KiB",
        mb(f.target()),
        mb(f.budget),
        if ASKED.load(Relaxed) != 0 { " (--card-budget)" } else { "" },
        if f.used > f.target() { "over" } else { "under" },
        mb(f.used.abs_diff(f.target())),
        c[LOOKS_OVER],
        c[LOOKS],
        c[KEPT_DROPPED],
        mb(c[KEPT_DROPPED_BYTES]),
        c[PAST_TARGET],
        c[OWN_HEAP],
        c[PLACED],
        c[PLACED_SMALL],
        mb(c[PLACED_SMALL_SAVED]),
    )
}

#[cfg(test)]
mod tests {
    use super::packs_on;

    #[test]
    fn copies_are_packed_only_on_an_amd_card_short_of_memory() {
        let gb = |n: u64| n << 30;
        // An 8 GB AMD card (a budget of about 6.5 to 7.4 GB): packed.
        assert!(packs_on(true, false, gb(6) + (512 << 20)));
        assert!(packs_on(true, false, gb(10) - 1));
        // A larger AMD card, and any other vendor's: as before.
        assert!(!packs_on(true, false, gb(10)));
        assert!(!packs_on(true, false, gb(15)));
        assert!(!packs_on(false, false, gb(6)));
        assert!(!packs_on(false, false, gb(23)));
    }

    #[test]
    fn copies_are_not_packed_by_default_under_wine() {
        let gb = |n: u64| n << 30;
        // The same 8 GB AMD card under vkd3d-proton: not measured there, so
        // as before.
        assert!(!packs_on(true, true, gb(6) + (512 << 20)));
        assert!(!packs_on(true, true, gb(10) - 1));
        assert!(!packs_on(false, true, gb(6)));
    }
}
