//! The weather and the time of day the player chose, build 1.0.2.1 only:
//! the settings' `weather` and `time_of_day` rows (`COGNAC_WEATHER`,
//! `COGNAC_TIME_OF_DAY`). With both at default nothing is hooked and nothing
//! of the title's is read or written.
//!
//! Everything runs at the entry of the title's weather update (+0x2370f50),
//! on the thread the title runs it on: in the hook of the weather fix
//! (`crate::weather`) where that is on, else in one of its own. A look every
//! three seconds, and one a frame only for the seconds the clock is run on.
//!
//! **The weather** is asked for through the bodies of two of the title's
//! script natives, under the locks their callers take:
//!
//! - set weather (+0x3e950f0): a type by its name's hash, over fifteen
//!   seconds, and kept. The title blends to it as to any weather of a
//!   script's and then has it as its forced type, so there is no cut.
//! - clear the kept weather (+0x3eb8510): the title goes back to its own
//!   schedule, at once where the schedule has this weather (the title moves
//!   the schedule to it), else over forty-five seconds.
//!
//! The types' names are not in the program: each choice is a few names the
//! engine has had for it ([`Weather::names`]), and one counts only if the
//! title's own lookup (+0x1cd5210) finds it. Of those the first is taken
//! whose rain and fog are what the choice says by the title's own measure
//! (+0x245ef0d: fog above a half is fog, any rain is rain).
//!
//! **The time** is never set, which would be a cut: the clock is run on to
//! the hour chosen in a few seconds, and then almost stands.
//!
//! - Running on. The title's clock (+0x15120b0) adds a minute for every so
//!   many milliseconds of its timer since the minute began (+0x7f028ec), as
//!   often as there are so many. Each frame that beginning is put back a
//!   little, and the title counts the minutes itself. The pace stays the
//!   title's, and there is nothing to take back: once the beginning is let
//!   be, the clock goes on as ever. A frame gets two game minutes at most;
//!   from two and a half the title would take it for a jump (+0x3565e20)
//!   and start smoothing its light anew.
//! - Standing, and the cycle. A game minute takes 5000 milliseconds divided
//!   by two factors (+0x10344a0). One is the title's: a curve over the day in
//!   its data, 1 without (+0x4345340), so how long its day takes cannot be
//!   read in the program. The other (+0x7f028e0) it sets to 1 when a session
//!   starts and reads in that one function. That one is written, and with it
//!   the minute's beginning, so that the clock's seconds stay where they are.
//!
//! The title's own ways were left alone on purpose. Setting the time
//! (+0x3013920) is a cut. Adding to it (+0x3013930), as the title's presets
//! do each frame to ease it, takes whole minutes only and writes all of the
//! clock, which the clock's own update might be doing on another thread. A
//! pause (+0x29974e0) could not be told from a script's. The milliseconds a
//! minute takes (+0x30138d0) are a script's to set, and seventeen places
//! more go by them without the factors, some in 32 bits that a slow clock
//! would overflow. The scripts' real seconds become game time by the pace
//! with its factors, and stay what they are.
//!
//! **Hands off.** Nothing is begun while the title's mission flag is set,
//! one of its atmosphere presets (the light of missions and cutscenes) is
//! up, another camera than the game's is on, the game is paused or in its
//! map, or a script has the weather or the clock, nor for half a minute
//! after. When a mission begins, the weather is given back and the clock
//! has its own pace. A weather or a pace that is not as it was left here is
//! somebody else's and is let alone. What a script or a scene lays over the
//! weather chosen (a blend of its own, a freeze, a change that passes) takes
//! nothing of it away, and is waited for: the type stays the forced one, and
//! nobody else would take it back. What cannot be told: a mission that asks
//! for the very type chosen, within one look or while it is still coming, and
//! an activity whose script neither sets the flag nor asks for a weather,
//! which looks like free roam (the options' texts say so). An online session
//! cannot be: the layer answers as a console that is offline
//! (`modules::xnetworking`).
//!
//! **Saves** (+0x2880cb0) have the clock, the date, the season and the
//! schedule's offsets. The forced weather, a change under way and the
//! clock's factor are not in them, so nothing has to be taken back before a
//! save. The hour and the date the clock has reached are, as ever: each
//! return to an hour that is past moves the date on by a day.
//!
//! Before anything is placed every address is compared with the operand of
//! an instruction of the title that uses it, and what is called with its
//! first bytes ([`checks`]); one difference, or another build, places
//! nothing. Nothing of this was seen in the game yet (`docs/weather.md`).
//!
//! Credits. Where a type's record has its rain, and the flag and the presets
//! that say a mission or a cutscene is on, are from the rain fix of VODKA
//! v0.7.4 for this build (`apps/larp/src/rain.rs`, GPL-3.0-or-later; there
//! after kGierek's rebase of Enlil's rain fix and KetcappDev's Larp
//! Universal Rain Fix, MIT), as is taking the scripts' lock on this thread;
//! the hook's place is the weather fix's (see `crate::weather`). Read again
//! in the title's code here; the calls and the clock are Cognac's.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use larp_core::i18n;
use larp_loader::callhook::{self, Regs};

use crate::weather::{RETAIL_BUILD, WEATHER_UPDATE, WEATHER_UPDATE_PROLOGUE, copy};

/// How often the hook looks while nothing moves.
const POLL: Duration = Duration::from_secs(3);
/// How long nobody else may have held the weather (or the clock) before it
/// is touched: between two parts of a mission its flag can be down.
const SETTLE: Duration = Duration::from_secs(30);
/// The title's change to the weather chosen, in seconds.
const CHANGE_SECONDS: f32 = 15.0;
/// Asks for a weather the title did not take, before it is left.
const MOST_ASKS: u8 = 3;
/// Lines of the log a run, so that a script that keeps taking the weather
/// back does not fill it.
const MOST_LINES: u32 = 200;
/// A choice that has waited so long for the same gets a line that says for
/// what: in the game one sees only that nothing comes.
const TELL_AFTER: Duration = Duration::from_secs(60);

/// Minutes of a day.
const DAY: u32 = 24 * 60;
/// Real milliseconds a game minute takes where no script says otherwise: at
/// a session's start, and what the scripts' reset sets (+0x3cdefe0).
const TITLE_MINUTE_MS: u32 = 5000;
/// The same once the clock is at the hour chosen: a real minute.
const HELD_MS: u32 = 60_000;
/// The same for `cycle`: a day in 24 minutes, at every hour alike.
const CYCLE_MS: u32 = 1000;
/// The clock being run on: at most so many game minutes a second, ...
const FASTEST: f32 = 120.0;
/// ... reached from the title's own pace in so many seconds, ...
const RAMP: f32 = 1.5;
/// ... each second at most the minutes left divided by this, ...
const EASE: f32 = 0.7;
/// ... not slower than this near the end, ...
const SLOWEST: f32 = 2.0;
/// ... and at most so many game seconds a frame, those the clock goes by
/// itself with them, times the first factor of the pace: the title takes more
/// than 150 for a jump.
const MOST_A_FRAME: f32 = 120.0;
/// A frame counts for no longer than this, so that a stall is no jump.
const LONGEST_FRAME: Duration = Duration::from_millis(50);
/// No game minute for so long on the way: the clock does not go, and the way
/// is given up.
const MOST_STILL: Duration = Duration::from_secs(10);
/// An hour that is chosen while it is on is kept if it has this many game
/// minutes to go, else the clock goes round to its beginning.
const ROOM: u32 = 60;

/// `set_weather(name hash, now, keep, over time, seconds, flags, reset)`,
/// the body of the script native at +0x3e920d0.
const SET_WEATHER: usize = 0x3e9_50f0;
/// `clear_kept_weather()`, the body of the script native at +0x3e83470: if
/// a type is forced, on to [`BACK_TO_SCHEDULE`] with it.
const RELEASE: usize = 0x3eb_8510;
/// `weather_type_index(name hash) -> index`, -1 none: through the title's
/// other names for types, then its table. Only reads.
const TYPE_INDEX: usize = 0x1cd_5210;
/// The timed change's start, and the way back to the schedule.
const START_CHANGE: usize = 0x237_0eb0;
const BACK_TO_SCHEDULE: usize = 0x237_0c10;
/// The real milliseconds a game minute takes now, the timer the clock goes
/// by, and whether a script has paused it.
const PACE_NOW: usize = 0x103_44a0;
const TIMER_READ: usize = 0x5f_2ef0;
const PAUSED_READ: usize = 0x301_3890;

/// The lock every script native takes, and the one the title's animated
/// scenes take to change the weather; their take and release. A lock nobody
/// has reads [`LOCK_FREE`]: no owner, nobody waiting.
const SCRIPT_LOCK: usize = 0xaad_44e0;
const WEATHER_LOCK: usize = 0xab4_5e60;
const LOCK: usize = 0x4b40;
const UNLOCK: usize = 0x4d9_dab0;
const LOCK_FREE: u64 = 0xffff_ffff_0000_0000;

/// The weather types: their count and the pointer to their records. In a
/// record, the pointer to the type's values; in those, the rain and the fog.
const TYPE_COUNT: usize = 0xab4_5e80;
const TYPES: usize = 0xab4_5eb8;
const TYPE_BYTES: usize = 0x38;
const TYPE_VALUES: usize = 0x28;
const VALUES_RAIN: usize = 0x18;
const VALUES_FOG: usize = 0x20;
const MOST_TYPES: u32 = 4096;

/// The type a timed change goes to, -1 none; a byte: it is kept afterwards.
const OVER_TYPE: usize = 0xab4_61b0;
const OVER_KEPT: usize = 0xab4_61c5;
/// A byte: a preset's weather is on its way back to the schedule.
const HANDING_BACK: usize = 0xab4_61c6;
/// The type a script forced, -1 none.
const FORCED_TYPE: usize = 0xab4_61cc;
/// A byte: the weather frozen by a script.
const FROZEN: usize = 0xab4_61d0;
/// The type a scripted change comes from, -1 none.
const SCRIPT_FROM: usize = 0xab4_61e8;
/// A type laid over all of them, -1 none.
const LAID_OVER: usize = 0xab4_6418;

/// A byte: a mission is on (the native at +0x3e90df0 sets it).
const MISSION: usize = 0x9e4_0e38;
/// The atmosphere presets' manager; a `u32` at +4 of it, the presets up.
const PRESETS: usize = 0x856_e340;
const PRESETS_UP: usize = 4;

/// The clock: eight `i32`, the hour and the minute the fifth and sixth.
const CLOCK: usize = 0xab5_cdc0;
const CLOCK_HOUR: usize = CLOCK + 16;
/// The clock's timer in milliseconds, what it read when the minute began,
/// and how many the clock was into the minute at its last update.
const TIMER: usize = 0xabb_ef40;
const MINUTE_BEGAN: usize = 0x7f0_28ec;
const INTO_MINUTE: usize = 0x7f0_28f0;
/// Real milliseconds a game minute takes before the two factors, the factor
/// of the title's day, and the one that is written here.
const MINUTE_MS: usize = 0x7f0_28e4;
const SCALE: usize = 0xab4_9e78;
const FACTOR: usize = 0x7f0_28e0;
/// Bytes a script or a preset holds the clock with: the milliseconds taken
/// without the factors, paused, running until an hour, and there.
const PACE_RAW: usize = 0x7f0_28e8;
const CLOCK_PAUSED: usize = 0x92e_0031;
const UNTIL_ON: usize = 0x856_e490;
const UNTIL_REACHED: usize = 0x7f0_28ea;
/// 1: the title's data has the clock stand still.
const CLOCK_FIXED: usize = 0x7f0_28dc;
/// The game seconds of the clock's last update, of which the title takes
/// more than 150 for a jump ([`MOST_A_FRAME`]); not read here.
const CLOCK_STEP: usize = 0x8d7_a990;

/// The options' values (`crate::settings`): 0 the title's own, else the
/// place in [`Weather::ALL`] or [`Time::ALL`], from 1.
static WEATHER: AtomicU8 = AtomicU8::new(0);
static TIME: AtomicU8 = AtomicU8::new(0);
static BASE: AtomicUsize = AtomicUsize::new(0);
/// How the hook stands: one of the `PLACED_*`.
static PLACED: AtomicU8 = AtomicU8::new(PLACED_NOT_ASKED);
const PLACED_NOT_ASKED: u8 = 0;
const PLACED_YES: u8 = 1;
const PLACED_OTHER_BUILD: u8 = 2;
const PLACED_DIFFERS: u8 = 3;
/// How the two stood at the last look, for the menu: one of the `STANDS_*`.
static WEATHER_STANDS: AtomicU8 = AtomicU8::new(STANDS_WAITS);
static TIME_STANDS: AtomicU8 = AtomicU8::new(STANDS_WAITS);
const STANDS_WAITS: u8 = 0;
const STANDS_MOVES: u8 = 1;
const STANDS_THERE: u8 = 2;
const STANDS_MISSING: u8 = 3;

static STATE: Mutex<State> = Mutex::new(State::new());

/// A weather the player can choose, as the option's choices have them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Weather {
    Clear,
    Rain,
    Thunder,
    Fog,
    Overcast,
}

impl Weather {
    const ALL: [Weather; 5] = [Weather::Clear, Weather::Rain, Weather::Thunder, Weather::Fog, Weather::Overcast];

    fn of(choice: u8) -> Option<Weather> {
        Self::ALL.get(usize::from(choice).checked_sub(1)?).copied()
    }

    /// The names that may stand for it in the title's table, the likeliest
    /// first. Which of them this title has is not known: "rain", "fog" and
    /// "thunder" are in its code by their hash, the other wet ones and
    /// "sunny" in VODKA's list for it, the rest are the names of the
    /// engine's last game.
    fn names(self) -> &'static [&'static str] {
        match self {
            Weather::Clear => &["sunny", "clear", "extrasunny", "highpressure"],
            Weather::Rain => &["rain", "heavyrain", "shower", "drizzle"],
            Weather::Thunder => &["thunderstorm", "thunderlightning", "thunder"],
            Weather::Fog => &["fog", "misty"],
            Weather::Overcast => &["overcast", "overcastdark", "clouds"],
        }
    }

    /// Whether a type with so much rain and fog is what the choice says, by
    /// the title's own measure (+0x245ef0d).
    fn fits(self, rain: f32, fog: f32) -> bool {
        match self {
            Weather::Rain | Weather::Thunder => rain > 0.0,
            Weather::Fog => fog > 0.5,
            Weather::Clear | Weather::Overcast => rain <= 0.0 && fog <= 0.5,
        }
    }
}

/// A time of day the player can choose, as the option's choices have them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Time {
    Morning,
    Day,
    Evening,
    Night,
    Cycle,
}

impl Time {
    const ALL: [Time; 5] = [Time::Morning, Time::Day, Time::Evening, Time::Night, Time::Cycle];

    fn of(choice: u8) -> Option<Time> {
        Self::ALL.get(usize::from(choice).checked_sub(1)?).copied()
    }

    /// Its part of the day; none for the cycle.
    fn part(self) -> Option<Part> {
        let part = |from, at, until| Some(Part { from, at, until });
        match self {
            Time::Morning => part(6 * 60, 7 * 60, 10 * 60),
            Time::Day => part(11 * 60, 12 * 60, 17 * 60),
            Time::Evening => part(18 * 60, 18 * 60 + 30, 21 * 60),
            Time::Night => part(22 * 60, 23 * 60, 5 * 60),
            Time::Cycle => None,
        }
    }

    /// The real milliseconds a game minute takes once the clock is there.
    fn minute_ms(self) -> u32 {
        if self == Time::Cycle { CYCLE_MS } else { HELD_MS }
    }
}

/// A part of the day in minutes since midnight: where it begins, where the
/// clock is taken to, and where it ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Part {
    from: u32,
    at: u32,
    until: u32,
}

impl Part {
    /// The game minutes from `minute` on to where the clock is taken to.
    fn left(&self, minute: u32) -> u32 {
        (self.at + DAY - minute % DAY) % DAY
    }

    /// Whether `minute` is in it, with more than `room` minutes to its end.
    fn has(&self, minute: u32, room: u32) -> bool {
        let since = |at: u32| (at + DAY - self.from) % DAY;
        since(minute % DAY) + room < since(self.until)
    }
}

/// An option's value as [`WEATHER`] and [`TIME`] keep it.
fn choice(value: Option<f64>) -> u8 {
    match value {
        Some(v) if (1.0..=5.0).contains(&v) => v as u8,
        _ => 0,
    }
}

/// The `weather` option's value (`crate::settings`); `None`, and anything
/// that is not one of its choices, the title's own.
pub fn set_weather(value: Option<f64>) {
    WEATHER.store(choice(value), Relaxed);
}

/// The `time_of_day` option's value (`crate::settings`), as [`set_weather`].
pub fn set_time(value: Option<f64>) {
    TIME.store(choice(value), Relaxed);
}

/// Whether a change of the options takes effect while the title runs: the
/// hook is placed at the start only, with one of them chosen.
pub fn placed() -> bool {
    PLACED.load(Relaxed) == PLACED_YES
}

/// The `weather` option's line in the menu; empty with nothing to say.
pub fn weather_status() -> &'static str {
    status_of(PLACED.load(Relaxed), WEATHER.load(Relaxed), WEATHER_STANDS.load(Relaxed))
}

/// The `time_of_day` option's line in the menu; empty with nothing to say.
pub fn time_status() -> &'static str {
    status_of(PLACED.load(Relaxed), TIME.load(Relaxed), TIME_STANDS.load(Relaxed))
}

fn status_of(placed: u8, choice: u8, stands: u8) -> &'static str {
    if choice == 0 {
        return "";
    }
    i18n::text(match (placed, stands) {
        (PLACED_OTHER_BUILD, _) => "status.weather_choice_other_build",
        (PLACED_DIFFERS, _) => "status.weather_choice_differs",
        (PLACED_YES, STANDS_MOVES) => "status.weather_choice_moves",
        (PLACED_YES, STANDS_THERE) => "status.weather_choice_there",
        (PLACED_YES, STANDS_MISSING) => "status.weather_choice_missing",
        (PLACED_YES, _) => "status.weather_choice_waits",
        // From the next start on: the menu says so itself.
        _ => return "",
    })
}

/// Gets ready on the image (BLAKE3 `blake3_hex`, `size` bytes at `base`)
/// when a weather or a time is chosen and the image is the retail build with
/// every checked byte as expected; hooks the weather update unless the
/// weather fix has (`hooked`: its hook calls [`on_update`]). One line in the
/// log either way; on another build nothing is read or written.
///
/// # Safety
/// `base` is the mapped title image of `size` bytes; no title thread runs
/// yet.
pub unsafe fn install(blake3_hex: &str, base: usize, size: usize, hooked: bool) {
    let wanted = WEATHER.load(Relaxed) != 0 || TIME.load(Relaxed) != 0;
    // SAFETY: the caller's promise.
    PLACED.store(unsafe { place(wanted, blake3_hex, base, size, hooked) }, Relaxed);
}

/// [`install`] with what is chosen given; how the hook stands after (one of
/// the `PLACED_*`).
///
/// # Safety
/// As [`install`].
unsafe fn place(wanted: bool, blake3_hex: &str, base: usize, size: usize, hooked: bool) -> u8 {
    if !wanted {
        tracing::debug!("weather and time of day: the title's own (the weather and time_of_day options), nothing placed");
        return PLACED_NOT_ASKED;
    }
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        tracing::info!("weather and time of day: not for this game build (1.0.2.1 only), nothing placed");
        return PLACED_OTHER_BUILD;
    }
    // SAFETY: the caller's image.
    let placed = unsafe { checks(base, size) }.and_then(|()| {
        // SAFETY: the image of build 1.0.2.1, for the readers [`world`] asks.
        unsafe { crate::vehicle::know_image(base) };
        BASE.store(base, Relaxed);
        if hooked {
            return Ok(());
        }
        // SAFETY: the title's mapped code, its first bytes compared there
        // (whole instructions, position independent); no title thread runs
        // yet.
        unsafe { callhook::hook_entry(base + WEATHER_UPDATE, &WEATHER_UPDATE_PROLOGUE, on_entry) }
            .map_err(|e| format!("the weather update not hooked: {e}"))
    });
    match placed {
        Ok(()) => {
            tracing::info!(
                weather = ?Weather::of(WEATHER.load(Relaxed)),
                time = ?Time::of(TIME.load(Relaxed)),
                "weather and time of day: chosen by the player, for build 1.0.2.1; missions, cutscenes and scripts keep their own"
            );
            PLACED_YES
        }
        Err(why) => {
            tracing::warn!("weather and time of day: left to the title, nothing placed: {why}");
            PLACED_DIFFERS
        }
    }
}

/// An instruction of the title that uses one of the addresses above: where
/// it is, its length, where its 32-bit displacement starts, its first
/// bytes, what the displacement must reach, and what it is.
type Use = (usize, usize, usize, &'static [u8], usize, &'static str);

const USES: [Use; 41] = [
    (0x3e9_212a, 5, 1, &[0xe8], SET_WEATHER, "the set-weather native's call"),
    (0x3e9_510b, 5, 1, &[0xe8], TYPE_INDEX, "the set-weather's type lookup"),
    (0x3e9_5110, 6, 2, &[0x3b, 0x05], TYPE_COUNT, "the set-weather's type count test"),
    (0x3e9_5144, 5, 1, &[0xe8], START_CHANGE, "the set-weather's timed change"),
    (0x237_0ecf, 6, 2, &[0x89, 0x0d], OVER_TYPE, "the timed change's type write"),
    (0x237_0eec, 7, 3, &[0x44, 0x88, 0x05], OVER_KEPT, "the timed change's kept write"),
    (0x237_1c21, 7, 2, &[0x80, 0x3d], HANDING_BACK, "the timed change's way back test"),
    (0x3e8_348a, 5, 1, &[0xe8], RELEASE, "the clear-weather native's call"),
    (RELEASE, 6, 2, &[0x8b, 0x0d], FORCED_TYPE, "the clear-weather's forced type read"),
    (0x3eb_851c, 5, 1, &[0xe9], BACK_TO_SCHEDULE, "the clear-weather's way back"),
    (0x1cd_5238, 6, 2, &[0x8b, 0x15], TYPE_COUNT, "the type lookup's count read"),
    (0x1cd_5248, 7, 3, &[0x4c, 0x8b, 0x0d], TYPES, "the type lookup's table read"),
    (0x237_0f62, 7, 2, &[0x80, 0x3d], FROZEN, "the update's frozen test"),
    (0x237_0976, 6, 2, &[0x8b, 0x05], SCRIPT_FROM, "the scripted change read"),
    (0x237_1079, 6, 2, &[0x8b, 0x05], LAID_OVER, "the update's laid-over type read"),
    (0x3e9_20df, 7, 3, &[0x48, 0x8d, 0x3d], SCRIPT_LOCK, "the scripts' lock"),
    (0x3e9_20e9, 5, 1, &[0xe8], LOCK, "the lock call"),
    (0x3e9_2138, 5, 1, &[0xe9], UNLOCK, "the unlock jump"),
    (0x4c3_9b00, 7, 3, &[0x48, 0x8d, 0x0d], WEATHER_LOCK, "the weather lock"),
    (0x3e9_5de8, 6, 2, &[0x88, 0x0d], MISSION, "the mission flag's write"),
    (0x334_5fe5, 7, 3, &[0x48, 0x8b, 0x05], PRESETS, "the presets' manager read"),
    (0x151_20d0, 7, 3, &[0x48, 0x8d, 0x0d], CLOCK, "the clock's update"),
    (0x151_20cb, 5, 1, &[0xe8], TIMER_READ, "the clock's timer call"),
    (TIMER_READ, 6, 2, &[0x8b, 0x05], TIMER, "the timer's read"),
    (0x151_2178, 6, 2, &[0x8b, 0x2d], MINUTE_BEGAN, "the minute's beginning read"),
    (0x151_21e2, 6, 2, &[0x89, 0x2d], MINUTE_BEGAN, "the minute's beginning write"),
    (0x151_2153, 6, 2, &[0x2b, 0x35], INTO_MINUTE, "the standing clock's milliseconds read"),
    (0x151_21f7, 6, 2, &[0x89, 0x05], INTO_MINUTE, "the clock's milliseconds write"),
    (0x151_20fd, 5, 1, &[0xe8], PACE_NOW, "the clock's pace call"),
    (PACE_NOW, 7, 2, &[0x80, 0x3d], PACE_RAW, "the pace's raw test"),
    (0x103_44a7, 6, 2, &[0x8b, 0x05], MINUTE_MS, "the pace's milliseconds read"),
    (0x103_44af, 8, 4, &[0xc5, 0xfa, 0x10, 0x05], SCALE, "the pace's first factor"),
    (0x103_44bd, 8, 4, &[0xc5, 0xfa, 0x59, 0x05], FACTOR, "the pace's second factor"),
    (0x301_3704, 10, 2, &[0xc7, 0x05], FACTOR, "the factor's first value"),
    (0x301_36fa, 10, 2, &[0xc7, 0x05], MINUTE_MS, "the milliseconds' first value"),
    (0x151_2138, 5, 1, &[0xe8], PAUSED_READ, "the clock's pause test"),
    (PAUSED_READ, 6, 2, &[0x8a, 0x05], CLOCK_PAUSED, "the clock's pause read"),
    (0x151_2141, 7, 2, &[0x83, 0x3d], CLOCK_FIXED, "the clock's standing test"),
    (0x151_2186, 7, 2, &[0x80, 0x3d], UNTIL_ON, "the clock's until test"),
    (0x151_214a, 7, 2, &[0x80, 0x3d], UNTIL_REACHED, "the clock's until reached test"),
    (0x356_5e20, 6, 2, &[0x8b, 0x05], CLOCK_STEP, "the time jump's test"),
];

/// Bytes of the title that say what is called, with which arguments, and
/// how what is written is read.
const BYTES: [(usize, &[u8], &str); 15] = [
    // push rsi ; push rdi ; push rbp ; push rbx ; sub rsp, 0x28 ; mov ebp, ecx.
    (SET_WEATHER, &[0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28, 0x89, 0xcd], "the set-weather's entry"),
    // mov edi, r9d (over time) ; mov ebx, r8d (keep) ; mov esi, edx (now).
    (0x3e9_50fc, &[0x44, 0x89, 0xcf, 0x44, 0x89, 0xc3, 0x89, 0xd6], "the set-weather's arguments"),
    // vmovss xmm1, [rsp+0x70] ; mov bpl, [rsp+0x80].
    (0x3e9_5118, &[0xc5, 0xfa, 0x10, 0x4c, 0x24, 0x70], "the set-weather's seconds"),
    (0x3e9_5122, &[0x40, 0x8a, 0xac, 0x24, 0x80, 0x00, 0x00, 0x00], "the set-weather's last argument"),
    // mov r8b, 1: the timed change is kept.
    (0x3e9_5141, &[0x41, 0xb0, 0x01], "the set-weather's kept change"),
    // test ecx, ecx ; js (nothing to do) ; mov dl, 1.
    (0x3eb_8516, &[0x85, 0xc9, 0x78, 0x07, 0xb2, 0x01], "the clear-weather's test"),
    (TYPE_INDEX, &[0x8b, 0x05, 0xbe, 0x0c, 0xe7, 0x08, 0x48, 0x85, 0xc0], "the type lookup's entry"),
    // mov r15, rcx ; ... ; dec dword [r15+4]: a preset fewer.
    (0x334_6010, &[0x49, 0x89, 0xcf], "the presets' removal"),
    (0x334_630c, &[0x41, 0xff, 0x4f, PRESETS_UP as u8], "the presets' count"),
    // The factor starts at 1.0, a minute at 5000 ms, and is reset to them.
    (0x301_370a, &[0x00, 0x00, 0x80, 0x3f], "the factor's first value"),
    (0x301_3700, &[0x88, 0x13, 0x00, 0x00], "the milliseconds' first value"),
    (0x3cd_efe0, &[0xb9, 0x88, 0x13, 0x00, 0x00], "the milliseconds' reset"),
    // vdivss xmm0, xmm2, xmm0 ; vcvttss2si eax, xmm0.
    (0x103_44cd, &[0xc5, 0xea, 0x5e, 0xc0, 0xc5, 0xfa, 0x2c, 0xc0], "the pace's division"),
    // mov eax, esi (timer) ; sub eax, ebp (minute's beginning) ; cmp eax, edi (pace).
    (0x151_217e, &[0x89, 0xf0, 0x29, 0xe8, 0x39, 0xf8], "the clock's milliseconds test"),
    // The same after a minute was added, with add ebp, edi between.
    (0x151_21ed, &[0x89, 0xf0, 0x29, 0xe8, 0x01, 0xfd, 0x39, 0xf8], "the clock's next minute"),
];

/// Every address above, checked against the instructions of the title that
/// use it, and what is called and written against its bytes.
///
/// # Safety
/// `size` bytes are mapped and readable at `base`.
unsafe fn checks(base: usize, size: usize) -> Result<(), String> {
    let bytes = |at: usize, len: usize| -> Option<&[u8]> {
        // SAFETY: inside the mapped image (checked against its size).
        (at.checked_add(len)? <= size).then(|| unsafe { std::slice::from_raw_parts((base + at) as *const u8, len) })
    };
    for (at, len, disp, op, want, what) in USES {
        let got = bytes(at, len).filter(|b| b.starts_with(op)).map(|b| {
            let d = i32::from_le_bytes([b[disp], b[disp + 1], b[disp + 2], b[disp + 3]]);
            (at as i64 + len as i64 + i64::from(d)) as usize
        });
        if got != Some(want) {
            return Err(format!("{what} at title+{at:#x} does not reach title+{want:#x} ({got:x?})"));
        }
    }
    for (at, expected, what) in BYTES {
        if bytes(at, expected.len()) != Some(expected) {
            return Err(format!("{what} at title+{at:#x} is not as expected"));
        }
    }
    Ok(())
}

/// The title's hash of a name (Jenkins' one-at-a-time of its lower case).
const fn name_hash(name: &str) -> u32 {
    let bytes = name.as_bytes();
    let (mut h, mut i) = (0u32, 0);
    while i < bytes.len() {
        h = h.wrapping_add(bytes[i].to_ascii_lowercase() as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// A weather type of the title's.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kind {
    index: i32,
    name: &'static str,
    rain: f32,
    fog: f32,
}

/// Why there is no type for a weather.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoKind {
    /// The title has no table yet, or not just now.
    NotNow,
    /// The table has none of the names.
    Missing,
}

/// The type of the title's that stands for `weather`: the first of its names
/// the title finds with the rain and fog the choice says, else the first it
/// finds. `index_of` is the title's lookup, `types` its table of `count`
/// records, `read` copies its memory.
fn find(
    weather: Weather,
    count: u32,
    types: usize,
    index_of: &dyn Fn(u32) -> u32,
    read: &dyn Fn(usize, &mut [u8]) -> bool,
) -> Result<Kind, NoKind> {
    if count == 0 || count > MOST_TYPES || types == 0 {
        return Err(NoKind::NotNow);
    }
    let number = |at: usize| {
        let mut raw = [0u8; 4];
        read(at, &mut raw).then(|| f32::from_le_bytes(raw)).ok_or(NoKind::NotNow)
    };
    let mut first = None;
    for &name in weather.names() {
        let index = index_of(name_hash(name));
        if index >= count {
            continue;
        }
        let mut values = [0u8; 8];
        if !read(types.wrapping_add(index as usize * TYPE_BYTES + TYPE_VALUES), &mut values) {
            return Err(NoKind::NotNow);
        }
        let values = u64::from_le_bytes(values) as usize;
        let (rain, fog) = (number(values.wrapping_add(VALUES_RAIN))?, number(values.wrapping_add(VALUES_FOG))?);
        let kind = Kind { index: index as i32, name, rain, fog };
        if weather.fits(rain, fog) {
            return Ok(kind);
        }
        first = first.or(Some(kind));
    }
    first.ok_or(NoKind::Missing)
}

/// Who else may want the weather and the clock for himself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct World {
    /// A mission is on.
    mission: bool,
    /// One of the title's atmosphere presets is up.
    preset: bool,
    /// Not in play (paused, the map, no player), or another camera than the
    /// game's is on: a cutscene, or a vehicle's cinematic view.
    away: bool,
}

impl World {
    fn calm(&self) -> bool {
        *self == World::default()
    }
}

/// Since when nobody else has held something.
#[derive(Debug)]
struct Calm(Option<Instant>);

impl Calm {
    /// One look: whether it has been calm for [`SETTLE`].
    fn look(&mut self, calm: bool, now: Instant) -> bool {
        if !calm {
            self.0 = None;
            return false;
        }
        now.saturating_duration_since(*self.0.get_or_insert(now)) >= SETTLE
    }
}

/// What the title's weather stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sky {
    /// The type a script, or this module, keeps, -1 none.
    forced: i32,
    /// The type a timed change goes to, -1 none, and whether it is kept.
    over: i32,
    kept: bool,
    /// The type a scripted change comes from, -1 none.
    from: i32,
    /// A type laid over all of them, -1 none.
    laid: i32,
    frozen: bool,
    /// A preset's weather is on its way back to the schedule.
    handing: bool,
}

impl Sky {
    /// None of what only scripts and presets do.
    fn plain(&self) -> bool {
        self.from < 0 && self.laid < 0 && !self.frozen && !self.handing
    }

    /// The title's schedule has the weather.
    fn free(&self) -> bool {
        self.plain() && self.forced < 0 && self.over < 0
    }
}

/// A weather asked for here, and the title's type for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Asked {
    weather: Weather,
    kind: i32,
}

/// What of the title's weather was asked for here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mine {
    /// The change to this one. Until its end the one before stays the forced
    /// type, or none is.
    Coming(Asked, Option<Asked>),
    /// The forced type.
    There(Asked),
}

impl Mine {
    /// What is left of it with the title's weather as `sky`. The forced type
    /// is let go of only once it is another or asked for anew, whatever lies
    /// over it until then: nobody else would take it back.
    fn left(self, sky: &Sky) -> Option<Mine> {
        let there = |asked: Asked| (sky.forced == asked.kind).then_some(Mine::There(asked));
        // The type a change will leave as the forced one.
        let to = if sky.kept { sky.over } else { -1 };
        match self {
            Mine::Coming(asked, before) if to == asked.kind => {
                // At its end the title writes the forced type first.
                let before = before.map_or(-1, |b| b.kind);
                (sky.forced == before || sky.forced == asked.kind).then_some(self)
            }
            // At its end, or something else has taken its place.
            Mine::Coming(asked, before) => there(asked).or_else(|| there(before?)),
            Mine::There(asked) if to == asked.kind => None,
            Mine::There(asked) => there(asked),
        }
    }
}

/// What a look at the weather comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Nothing,
    /// Ask for this one.
    Ask(Weather),
    /// Give the weather back to the title's schedule.
    Release,
    /// Somebody else has changed it.
    Lost,
}

#[derive(Debug)]
struct WeatherPlan {
    mine: Option<Mine>,
    /// It was given back, but the title still has its type while it changes
    /// to its own weather.
    back: bool,
    /// Something of somebody else's lay over it at the last look: a script's
    /// blend or freeze, or a change that is not the one asked for here.
    covered: bool,
    calm: Calm,
    /// The choice at the last look, the asks for it the title did not take,
    /// and whether it is to do without it.
    want: Option<Weather>,
    asks: u8,
    without: bool,
}

impl WeatherPlan {
    const fn new() -> Self {
        Self { mine: None, back: false, covered: false, calm: Calm(None), want: None, asks: 0, without: false }
    }

    /// One look: what to do about the weather chosen (`want`).
    fn decide(&mut self, now: Instant, want: Option<Weather>, sky: &Sky, world: &World) -> Step {
        if self.want != want {
            (self.want, self.asks, self.without) = (want, 0, false);
        }
        let want = want.filter(|_| !self.without);
        let had = self.mine;
        self.mine = had.and_then(|mine| mine.left(sky));
        if self.back && (world.mission || self.mine.is_none()) {
            // It is gone, or a mission's from here on: what it asks for
            // itself could be the same type.
            self.let_go();
        } else if had.is_some() && self.mine.is_none() {
            self.let_go();
            return Step::Lost;
        }
        let Some(mine) = self.mine else {
            let calm = self.calm.look(sky.free() && world.calm(), now);
            return want.filter(|_| calm).map_or(Step::Nothing, Step::Ask);
        };
        let coming = matches!(mine, Mine::Coming(..));
        self.covered = !sky.plain() || sky.over >= 0 && !coming;
        let calm = self.calm.look(!self.covered && world.calm(), now);
        // A change under way is let come to its end: there is no way to stop
        // it without a cut. A preset has the sky as long as it is up.
        let Mine::There(asked) = mine else { return Step::Nothing };
        if self.covered || world.preset {
            return Step::Nothing;
        }
        match want.filter(|_| !world.mission) {
            Some(want) if want == asked.weather => {
                self.back = false;
                Step::Nothing
            }
            Some(want) if calm => Step::Ask(want),
            // A mission gets it back at once, in a cutscene too: the later,
            // the likelier the type is one it has asked for itself.
            None if world.mission || world.calm() => Step::Release,
            _ => Step::Nothing,
        }
    }

    /// The title has begun the change that was asked for.
    fn asked(&mut self, asked: Asked) {
        let before = match self.mine {
            Some(Mine::There(before)) => Some(before),
            _ => None,
        };
        self.mine = Some(Mine::Coming(asked, before));
        self.back = false;
        self.asks = 0;
    }

    /// The title was asked to go back to its schedule (in a `mission`), and
    /// the weather is `after`; whether it does. Its type is kept in mind
    /// until it is gone.
    fn given_back(&mut self, after: &Sky, mission: bool) -> bool {
        if after.forced >= 0 && after.over < 0 {
            return false;
        }
        if after.forced < 0 || mission {
            self.let_go();
        } else {
            self.back = true;
        }
        true
    }

    /// The weather is not the one asked for here any more.
    fn let_go(&mut self) {
        self.mine = None;
        self.back = false;
        self.covered = false;
        self.calm = Calm(None);
    }

    /// The weather is the one asked for here, and nothing lies over it.
    fn has_it(&self) -> bool {
        self.mine.is_some() && !self.covered && !self.back
    }

    /// How it stands with the choice, for the menu.
    fn stands(&self) -> u8 {
        match self.mine {
            _ if self.without => STANDS_MISSING,
            Some(Mine::Coming(..)) if self.has_it() => STANDS_MOVES,
            Some(Mine::There(asked)) if self.has_it() && self.want == Some(asked.weather) => STANDS_THERE,
            _ => STANDS_WAITS,
        }
    }
}

/// The title's clock and what its pace is made of.
#[derive(Clone, Copy, Debug)]
struct Pace {
    /// Minutes since midnight; [`DAY`] if the title has no such time.
    minute: u32,
    /// The title's timer in milliseconds, and how many of them the clock is
    /// into the minute.
    timer: u32,
    into: u32,
    /// What a game minute takes before the factors, or without them (`raw`).
    minute_ms: u32,
    raw: bool,
    scale: f32,
    factor: f32,
    /// A script or a preset has the clock, or it stands.
    held: bool,
}

impl Pace {
    /// Whether the numbers are a clock's, so that one can go by them.
    fn makes_sense(&self) -> bool {
        self.minute < DAY && (0.01..=100.0).contains(&self.scale) && self.factor.is_finite() && self.minute_ms != 0
    }

    /// The real milliseconds a game minute takes with `factor`, worked out as
    /// the title does (+0x10344a0): whole ones, and none without a pace.
    fn with(&self, factor: f32) -> u32 {
        let by = self.scale * factor;
        if self.raw {
            self.minute_ms
        } else if by > 0.0 {
            (self.minute_ms as f32 / by) as u32
        } else {
            0
        }
    }

    /// The same at the title's own pace.
    fn own(&self) -> u32 {
        self.with(1.0)
    }

    /// The factor at which a game minute takes `ms`. In the middle between
    /// two whole numbers, for the title rounds down.
    fn factor_for(&self, ms: u32) -> f32 {
        self.minute_ms as f32 / (self.scale * (ms as f32 + 0.5))
    }

    /// The change to `factor`, with which a game minute takes `ms`: the
    /// clock stays as far into the minute as it is.
    fn change(&self, factor: f32, ms: u32) -> Turn {
        let now = u64::from(self.with(self.factor).max(1));
        let into = (u64::from(self.into) * u64::from(ms)).div_ceil(now).min(u64::from(ms));
        Turn::Pace { factor, into: into as u32 }
    }
}

/// What a look at the clock comes to.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Turn {
    Nothing,
    /// The clock gets so many of its milliseconds more.
    On(u32),
    /// Another pace: its factor, and the milliseconds into the minute then.
    Pace { factor: f32, into: u32 },
}

/// The clock on its way to an hour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Way {
    to: Time,
    part: Part,
    began: Instant,
    /// The last look, the game minutes that were left then, and when they
    /// last became fewer.
    seen: Instant,
    left: u32,
    went: Instant,
}

impl Way {
    /// The milliseconds the clock gets at this look.
    fn more(&self, now: Instant, pace: &Pace) -> u32 {
        let own = pace.own();
        if pace.into >= own {
            // What it got last it has not counted: it does not go just now.
            return 0;
        }
        let since = |then: Instant| now.saturating_duration_since(then);
        let frame = since(self.seen).min(LONGEST_FRAME).as_secs_f32();
        let left = self.part.left(pace.minute) as f32 - pace.into as f32 / own as f32;
        // Game minutes a second: the title's own, and what comes to them.
        let start = 1000.0 / own as f32;
        let up = start * (FASTEST / start).powf((since(self.began).as_secs_f32() / RAMP).min(1.0));
        let speed = up.min(FASTEST).min((left / EASE).max(SLOWEST));
        let most = MOST_A_FRAME / (60.0 * pace.scale) - start * frame;
        // Below nothing is nothing (`as`).
        ((speed * frame).min(most).min(left) * own as f32) as u32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// The title's own.
    Own,
    /// On its way to the time chosen.
    Moving(Way),
    /// There: almost standing, or the cycle.
    There(Time),
}

impl Phase {
    /// The beginning of the way to `time`, or the end of it.
    fn towards(time: Time, minute: u32, now: Instant) -> Phase {
        match time.part() {
            Some(part) if !part.has(minute, ROOM) => {
                Phase::Moving(Way { to: time, part, began: now, seen: now, left: part.left(minute), went: now })
            }
            _ => Phase::There(time),
        }
    }

    /// The time it is for, and whether the clock is there.
    fn time(&self) -> Option<(Time, bool)> {
        match *self {
            Phase::Own => None,
            Phase::Moving(way) => Some((way.to, false)),
            Phase::There(time) => Some((time, true)),
        }
    }
}

#[derive(Debug)]
struct TimePlan {
    phase: Phase,
    /// The factor written last, while it is not the title's own.
    wrote: Option<f32>,
    calm: Calm,
}

impl TimePlan {
    const fn new() -> Self {
        Self { phase: Phase::Own, wrote: None, calm: Calm(None) }
    }

    /// One look: what the clock gets for the time chosen (`want`). `busy`:
    /// the weather is changing, or a script's, and nothing is begun just now
    /// (the schedule of the weather goes by the clock).
    fn decide(&mut self, now: Instant, want: Option<Time>, pace: &Pace, world: &World, busy: bool) -> Turn {
        let as_left = pace.factor.to_bits() == self.wrote.unwrap_or(1.0).to_bits();
        if !as_left || !pace.makes_sense() {
            // The title's 1 again (a session begins), or another program's
            // factor, which is let alone; or no clock: then the 1 is put
            // back, in the minute that is on.
            let back = as_left && self.wrote.is_some();
            *self = Self::new();
            return if back { Turn::Pace { factor: 1.0, into: pace.into.min(TITLE_MINUTE_MS - 1) } } else { Turn::Nothing };
        }
        self.phase = self.next(now, want, pace, world, busy);
        match &mut self.phase {
            Phase::There(time) => {
                let ms = time.minute_ms();
                if pace.with(pace.factor) == ms {
                    return Turn::Nothing;
                }
                let factor = pace.factor_for(ms);
                self.wrote = Some(factor);
                pace.change(factor, ms)
            }
            // Back to the title's own pace first.
            _ if self.wrote.take().is_some() => pace.change(1.0, pace.own()),
            Phase::Own => Turn::Nothing,
            Phase::Moving(way) => {
                let more = way.more(now, pace);
                way.seen = now;
                if more == 0 { Turn::Nothing } else { Turn::On(more) }
            }
        }
    }

    /// The phase after the one there is.
    fn next(&mut self, now: Instant, want: Option<Time>, pace: &Pace, world: &World, busy: bool) -> Phase {
        let calm = self.calm.look(world.calm() && !pace.held, now);
        let Some(want) = want.filter(|_| !world.mission && !world.preset && !pace.held) else {
            return Phase::Own;
        };
        let minute = pace.minute;
        match self.phase {
            Phase::There(time) if time == want => {
                if time.part().is_none_or(|part| part.has(minute, 0)) {
                    return self.phase;
                }
                // Its part of the day is over, or the title has set the
                // clock (a night slept through).
            }
            Phase::Moving(way) if way.to == want => {
                let left = way.part.left(minute);
                if left == 0 || left > way.left {
                    // There, or a little past it; else as above.
                    if way.part.has(minute, 0) {
                        return Phase::There(want);
                    }
                } else {
                    let went = if left < way.left { now } else { way.went };
                    if !world.away && now.saturating_duration_since(went) <= MOST_STILL {
                        return Phase::Moving(Way { left, went, ..way });
                    }
                }
            }
            // Nothing yet, or another time was chosen.
            _ if calm && !busy => return Phase::towards(want, minute, now),
            _ => return Phase::Own,
        }
        self.calm = Calm(None);
        Phase::Own
    }

    /// How it stands with the choice (`want`), for the menu.
    fn stands(&self, want: Option<Time>) -> u8 {
        match self.phase.time() {
            Some((time, true)) if want == Some(time) => STANDS_THERE,
            Some((time, false)) if want == Some(time) => STANDS_MOVES,
            _ => STANDS_WAITS,
        }
    }
}

/// What a choice waits for to end: who may want the weather and the clock,
/// the weather, and whether a script or a preset has the clock.
type Why = (World, Sky, bool);

/// Since when a choice has waited for the same, and whether the log has it.
struct Waits(Option<(Why, Instant, bool)>);

impl Waits {
    /// One look: true once for what has kept a choice waiting for
    /// [`TELL_AFTER`].
    fn look(&mut self, why: Option<Why>, now: Instant) -> bool {
        let Some(why) = why else {
            self.0 = None;
            return false;
        };
        if let Some((was, since, told)) = &mut self.0
            && *was == why
        {
            return !*told && now.saturating_duration_since(*since) >= TELL_AFTER && !std::mem::replace(told, true);
        }
        self.0 = Some((why, now, false));
        false
    }
}

struct State {
    next: Option<Instant>,
    weather: WeatherPlan,
    time: TimePlan,
    waits: Waits,
    /// Lines written to the log.
    said: u32,
}

impl State {
    const fn new() -> Self {
        Self { next: None, weather: WeatherPlan::new(), time: TimePlan::new(), waits: Waits(None), said: 0 }
    }

    /// Whether one more line may go to the log.
    fn say(&mut self) -> bool {
        self.said = self.said.saturating_add(1);
        self.said <= MOST_LINES
    }
}

/// A global of the title's image.
///
/// # Safety
/// [`checks`] passed on the image at `base`; `rva` is one of the checked
/// globals, and a `T`.
unsafe fn at<T: Copy>(base: usize, rva: usize) -> T {
    // SAFETY: the caller's promise.
    unsafe { std::ptr::read_volatile((base + rva) as *const T) }
}

/// Writes a global of the title's image.
///
/// # Safety
/// As [`at`]; and the title's code is fine with another value there.
unsafe fn put<T: Copy>(base: usize, rva: usize, value: T) {
    // SAFETY: the caller's promise.
    unsafe { std::ptr::write_volatile((base + rva) as *mut T, value) };
}

unsafe extern "C" fn on_entry(_regs: *mut Regs) {
    // SAFETY: this module's own hook of the weather update's entry.
    unsafe { on_update() };
}

/// At the entry of the title's weather update: true while the weather is
/// the one chosen here, which the weather fix then leaves alone. Not with a
/// script's over it: a freeze left behind is the fix's to end.
///
/// # Safety
/// On the thread of the title's weather update, at its entry.
pub unsafe fn on_update() -> bool {
    if PLACED.load(Relaxed) != PLACED_YES {
        return false;
    }
    // The update's own thread only; a second one would find it taken.
    let Ok(mut state) = STATE.try_lock() else { return false };
    let now = Instant::now();
    if state.next.is_none_or(|next| now >= next) {
        // SAFETY: placed, so the image is checked; the caller's thread.
        unsafe { look(&mut state, BASE.load(Relaxed), now) };
        let moving = matches!(state.time.phase, Phase::Moving(_));
        state.next = Some(if moving { now } else { now + POLL });
    }
    state.weather.has_it()
}

/// One look at the title, and what the choices do about it.
///
/// # Safety
/// As [`on_update`], the hook placed on the image at `base`.
unsafe fn look(state: &mut State, base: usize, now: Instant) {
    let (weather, time) = (Weather::of(WEATHER.load(Relaxed)), Time::of(TIME.load(Relaxed)));
    // SAFETY: the caller's promise.
    let (world, sky, pace) = unsafe { (world(base), sky(base), pace(base)) };

    let step = state.weather.decide(now, weather, &sky, &world);
    // SAFETY: the caller's promise.
    let sky = unsafe { take(state, base, step, sky, world.mission) };
    let weather_stands = state.weather.stands();
    WEATHER_STANDS.store(weather_stands, Relaxed);

    let busy = if state.weather.has_it() { sky.over >= 0 } else { !sky.free() };
    let was = state.time.phase.time();
    let turn = state.time.decide(now, time, &pace, &world, busy);
    // SAFETY: the caller's promise; `turn` is for this `pace`.
    unsafe { give(base, &pace, turn) };
    let time_stands = state.time.stands(time);
    TIME_STANDS.store(time_stands, Relaxed);
    let is = state.time.phase.time();
    if was != is && state.say() {
        let (hour, minute) = (pace.minute / 60, pace.minute % 60);
        match is {
            None => tracing::info!("time of day: at {hour:02}:{minute:02} the clock has the title's own pace again"),
            Some((time, false)) => tracing::info!(?time, "time of day: the clock runs on from {hour:02}:{minute:02}"),
            Some((time, true)) => tracing::info!(
                ?time,
                "time of day: at {hour:02}:{minute:02}; a game minute takes {} ms from here (the title's own: {} ms)",
                time.minute_ms(),
                pace.own()
            ),
        }
    }

    let waits = weather.is_some() && weather_stands == STANDS_WAITS || time.is_some() && time_stands == STANDS_WAITS;
    if state.waits.look(waits.then_some((world, sky, pace.held)), now) && state.say() {
        tracing::info!(
            ?weather,
            ?time,
            "weather and time of day: a choice has been waiting for a minute; it begins once half a minute has passed with \
             none of this true, no type but -1 or the one chosen here and the clock not held: {world:?}, {sky:?}, {pace:?}"
        );
    }
}

/// Does `turn` to the title's clock, which was as `pace` has it.
///
/// Should the clock's update run on another thread just now, after all: each
/// write is one aligned word that the update takes by itself, and the worst
/// between two of them is a clock some minutes further on.
///
/// # Safety
/// As [`look`].
unsafe fn give(base: usize, pace: &Pace, turn: Turn) {
    match turn {
        Turn::Nothing => {}
        // SAFETY: the checked global, which the clock's update alone reads:
        // it takes the timer minus this for the milliseconds into the
        // minute, and adds a minute as often as they are enough for one.
        Turn::On(ms) => unsafe { put(base, MINUTE_BEGAN, pace.timer.wrapping_sub(pace.into).wrapping_sub(ms)) },
        Turn::Pace { factor, into } => {
            // To a slower pace the factor comes first, to a quicker one
            // last: many milliseconds of the slow pace would be many minutes
            // of the quick one.
            let slower = into >= pace.into;
            // SAFETY: the checked globals: the factor, which the title sets
            // at the start of a session and reads for the pace alone, and
            // the two that say how far into the minute the clock is, set
            // together as the title does when the time is set (+0x1ab9b20).
            unsafe {
                if slower {
                    put(base, FACTOR, factor);
                }
                put(base, MINUTE_BEGAN, pace.timer.wrapping_sub(into));
                put(base, INTO_MINUTE, into);
                if !slower {
                    put(base, FACTOR, factor);
                }
            }
        }
    }
}

/// Does `step` about the weather, which was as `before` has it (in a
/// `mission`); the weather after.
///
/// # Safety
/// As [`look`].
unsafe fn take(state: &mut State, base: usize, step: Step, before: Sky, mission: bool) -> Sky {
    match step {
        Step::Nothing => before,
        Step::Lost => {
            if state.say() {
                tracing::info!(
                    forced = before.forced,
                    over = before.over,
                    "weather: a mission, a script or the title has changed it; left alone until it is free again"
                );
            }
            before
        }
        Step::Release => {
            // SAFETY: the title's own function (its bytes checked), under
            // its callers' locks, on the thread of its weather update.
            let done = unsafe {
                locked(base, || {
                    let release: unsafe extern "system" fn() = std::mem::transmute(base + RELEASE);
                    release();
                })
            };
            if !done {
                return before;
            }
            // SAFETY: the caller's promise.
            let after = unsafe { sky(base) };
            // If the title did not take it, again at the next look.
            if state.weather.given_back(&after, mission) && state.say() {
                tracing::info!("weather: given back to the title's schedule");
            }
            after
        }
        // SAFETY: the caller's promise.
        Step::Ask(weather) => unsafe { ask(state, base, weather, before) },
    }
}

/// Asks the title for `weather`; the weather after.
///
/// # Safety
/// As [`look`].
unsafe fn ask(state: &mut State, base: usize, weather: Weather, before: Sky) -> Sky {
    // SAFETY: checked globals; the title's lookup (its bytes checked) only
    // reads its table.
    let found = unsafe {
        let index_of: unsafe extern "system" fn(u32) -> u32 = std::mem::transmute(base + TYPE_INDEX);
        find(weather, at(base, TYPE_COUNT), at(base, TYPES), &|hash| index_of(hash), &copy)
    };
    let kind = match found {
        Ok(kind) => kind,
        Err(NoKind::NotNow) => return before,
        Err(NoKind::Missing) => {
            state.weather.without = true;
            tracing::warn!(?weather, "weather: the title has no type by any of the names {:?}; its own stays", weather.names());
            return before;
        }
    };
    // SAFETY: the title's own function (its bytes and the places of its
    // arguments checked), with arguments a script can give it, under its
    // callers' locks, on the thread of its weather update.
    let done = unsafe {
        locked(base, || {
            let set: unsafe extern "system" fn(u32, u8, u8, u8, f32, u8, u8) = std::mem::transmute(base + SET_WEATHER);
            // Not now, kept, over time; no flags, nothing reset.
            set(name_hash(kind.name), 0, 1, 1, CHANGE_SECONDS, 0, 0);
        })
    };
    if !done {
        return before;
    }
    // SAFETY: the caller's promise.
    let after = unsafe { sky(base) };
    if after.over == kind.index && after.kept && after.forced == before.forced {
        state.weather.asked(Asked { weather, kind: kind.index });
        if state.say() {
            let Kind { index, name, rain, fog } = kind;
            tracing::info!(
                ?weather,
                "weather: changing to the title's `{name}` (type {index}, rain {rain:.2}, fog {fog:.2}) over {CHANGE_SECONDS} seconds"
            );
        }
    } else {
        state.weather.asks += 1;
        if state.weather.asks >= MOST_ASKS {
            state.weather.without = true;
            tracing::warn!(?weather, "weather: the title did not take `{}` (type {}); its own stays", kind.name, kind.index);
        }
    }
    after
}

/// # Safety
/// As [`look`].
unsafe fn sky(base: usize) -> Sky {
    // At the end of a change the title writes the forced type, then that no
    // change is on: read the other way round, the type is never missed.
    // SAFETY: checked globals of the image.
    unsafe {
        Sky {
            over: at(base, OVER_TYPE),
            kept: at::<u8>(base, OVER_KEPT) != 0,
            forced: at(base, FORCED_TYPE),
            from: at(base, SCRIPT_FROM),
            laid: at(base, LAID_OVER),
            frozen: at::<u8>(base, FROZEN) != 0,
            handing: at::<u8>(base, HANDING_BACK) != 0,
        }
    }
}

/// # Safety
/// As [`look`].
unsafe fn world(base: usize) -> World {
    // SAFETY: checked globals of the image.
    let (mission, presets) = unsafe { (at::<u8>(base, MISSION) != 0, at::<usize>(base, PRESETS)) };
    let mut up = [0u8; 4];
    World {
        mission,
        // A manager that cannot be read is taken for one with a preset up.
        preset: presets != 0 && (!copy(presets.wrapping_add(PRESETS_UP), &mut up) || up != [0; 4]),
        away: !crate::vehicle::playing() || crate::vehicle::is_cinematic_camera_active(),
    }
}

/// # Safety
/// As [`look`].
unsafe fn pace(base: usize) -> Pace {
    // SAFETY: checked globals of the image.
    unsafe {
        let set = |rva: usize| at::<u8>(base, rva) != 0;
        let (hour, minute) = (at::<u32>(base, CLOCK_HOUR), at::<u32>(base, CLOCK_HOUR + 4));
        let timer = at::<u32>(base, TIMER);
        let (minute_ms, raw) = (at::<u32>(base, MINUTE_MS), set(PACE_RAW));
        Pace {
            minute: if hour < 24 && minute < 60 { hour * 60 + minute } else { DAY },
            timer,
            into: timer.wrapping_sub(at(base, MINUTE_BEGAN)),
            minute_ms,
            raw,
            scale: at(base, SCALE),
            factor: at(base, FACTOR),
            held: minute_ms != TITLE_MINUTE_MS
                || raw
                || set(CLOCK_PAUSED)
                || set(UNTIL_ON)
                || set(UNTIL_REACHED)
                || at::<u32>(base, CLOCK_FIXED) == 1,
        }
    }
}

/// Runs `inside` with the title's two locks held, the scripts' first; false,
/// and nothing run, while a script has the first: this thread does not wait
/// for one.
///
/// # Safety
/// [`checks`] passed on the image at `base`; on a title thread.
unsafe fn locked(base: usize, inside: impl FnOnce()) -> bool {
    // SAFETY: the checked lock.
    if unsafe { at::<u64>(base, SCRIPT_LOCK) } != LOCK_FREE {
        return false;
    }
    // SAFETY: the title's lock and unlock (checked), as its natives and its
    // animated scenes use them. Only natives take the first (and the start
    // of the title), and none runs under the second, so nobody can have
    // them the other way round.
    unsafe {
        let lock: unsafe extern "system" fn(usize) = std::mem::transmute(base + LOCK);
        let unlock: unsafe extern "system" fn(usize) = std::mem::transmute(base + UNLOCK);
        lock(base + SCRIPT_LOCK);
        lock(base + WEATHER_LOCK);
        inside();
        unlock(base + WEATHER_LOCK);
        unlock(base + SCRIPT_LOCK);
    }
    true
}

#[cfg(test)]
mod tests;
