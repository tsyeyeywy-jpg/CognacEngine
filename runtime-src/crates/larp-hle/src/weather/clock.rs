//! The title's time of day and weather for the performance panels, build
//! 1.0.2.1 only: the settings' `game_clock` row.
//!
//! The thread that paints a panel asks for the line ([`text`]). The title's
//! memory is looked at once a second at most ([`EVERY`]), never by a thread
//! that draws frames, and with the row off not at all. It is copied through
//! the kernel ([`super::copy`]), where a page that is gone is no fault, and
//! nothing is written. The weather fix need not be on.
//!
//! The clock is the one the fix goes by, and its address is checked the same
//! way, against the instruction of the title's that reads it. On another
//! build the line says that there is no data.
//!
//! The weather is the type the title's weather update last blended. Where
//! those numbers lie, how a type leads to the hash of its name and the wet
//! types' names are from the rain fix of VODKA v0.7.4 for this same build
//! (`apps/larp/src/rain.rs`, GPL-3.0-or-later; there after kGierek's rebase
//! of Enlil's rain fix and KetcappDev's Larp Universal Rain Fix, MIT). They
//! are not compared with the title's code here. What stands in for that: a
//! weather is said only if the hash found is that of a name in [`NAMES`],
//! which a wrong place would not hold by chance; else the line has the time
//! alone. A cutscene with an atmosphere of its own can look different from
//! the weather said.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use larp_core::i18n;

use super::{CLOCK, Clock, FORCED_TYPE, RETAIL_BUILD, USES, clock_valid, copy, reaches, u32_at};

/// The time between two looks at the title's memory.
const EVERY: Duration = Duration::from_secs(1);

/// The weather types: their count, and the pointer to their records.
const TYPE_COUNT: usize = 0xab4_5e80;
const TYPES: usize = 0xab4_5eb8;
/// The type the weather comes from, the one it goes to (-1 none), and how
/// far the second has come in, 0 to 1 (an `f32`).
const BLENDED: usize = 0xab4_6190;
/// A type set over the schedule, -1 none.
const SET_OVER: usize = 0xab4_6418;
const TYPE_BYTES: usize = 0x38;
/// In a record, the pointer to the kind of weather it is one of, which starts
/// with its name's hash. The first [`KINDS`] types are kinds themselves: no
/// pointer, and their own records start with the hash.
const TYPE_KIND: usize = 0x30;
const KINDS: usize = 17;
const MOST_TYPES: usize = 512;

/// The title's names for weather and the panel's words for them. The wet
/// ones, from "drizzle" on, are known to be the title's (VODKA's list). The
/// dry ones are what the engine's earlier games called theirs, with a few
/// likely ones more: nobody has seen yet which of them this title has. One it
/// has not is never met, and one met that is not here is named in the log by
/// its hash.
const NAMES: [(&str, &str); 26] = [
    ("clear", "f9.weather.clear"),
    ("sunny", "f9.weather.clear"),
    ("extrasunny", "f9.weather.clear"),
    ("clouds", "f9.weather.cloudy"),
    ("cloudy", "f9.weather.cloudy"),
    ("partlycloudy", "f9.weather.cloudy"),
    ("mostlycloudy", "f9.weather.cloudy"),
    ("overcast", "f9.weather.overcast"),
    ("overcastdark", "f9.weather.overcast"),
    ("haze", "f9.weather.haze"),
    ("hazy", "f9.weather.haze"),
    ("smog", "f9.weather.haze"),
    ("fog", "f9.weather.fog"),
    ("foggy", "f9.weather.fog"),
    ("misty", "f9.weather.fog"),
    ("drizzle", "f9.weather.drizzle"),
    ("rain", "f9.weather.rain"),
    ("shower", "f9.weather.rain"),
    ("showers", "f9.weather.rain"),
    ("heavyrain", "f9.weather.heavy_rain"),
    ("heavyshower", "f9.weather.heavy_rain"),
    ("thunder", "f9.weather.thunderstorm"),
    ("thunderlightning", "f9.weather.thunderstorm"),
    ("thunderstorm", "f9.weather.thunderstorm"),
    ("tropicalstorm", "f9.weather.tropical_storm"),
    ("hurricane", "f9.weather.hurricane"),
];

/// Hashes with no word for them that the log names in a run, at most.
const MOST_UNNAMED: usize = 32;

/// The row's value (`crate::settings`).
static ON: AtomicBool = AtomicBool::new(false);
/// Where the image lies, 0 while it is not known to be the build of these
/// offsets.
static BASE: AtomicUsize = AtomicUsize::new(0);
static LAST: Mutex<Last> = Mutex::new(Last::new());

/// Shows the line in the panels, or takes it away: at once.
pub fn set(on: bool) {
    if on {
        larp_gpu::overlay::perf::game_clock_from(text);
    }
    ON.store(on, Relaxed);
}

/// The panels' line; `None` with the row off.
pub fn text() -> Option<String> {
    if !ON.load(Relaxed) {
        return None;
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let seen = last.look(BASE.load(Relaxed), Instant::now(), &copy);
    if let Some(hash) = last.unnamed() {
        tracing::info!("game clock: the weather's name has the hash {hash:#010x}, for which there is no word here: the time alone is shown");
    }
    Some(line(seen))
}

/// The row's line in the menu: why the panels have no data, where they never
/// will. The time is not said there: the menu is made anew at a key only, and
/// a clock that stands still is a wrong one.
pub fn status() -> String {
    standing(ON.load(Relaxed), BASE.load(Relaxed)).to_owned()
}

fn standing(on: bool, base: usize) -> &'static str {
    if on && base == 0 { i18n::text("f9.clock.other_build") } else { "" }
}

/// Takes the image at `base` (BLAKE3 `blake3_hex`) for [`text`], if it is
/// the build of these offsets.
pub(super) fn place(blake3_hex: &str, base: usize) {
    match known(blake3_hex, base, &copy) {
        Ok(()) => BASE.store(base, Relaxed),
        Err(why) => tracing::debug!("game clock: no data: {why}"),
    }
}

/// Whether the image is the build whose clock is at [`CLOCK`]: its hash, and
/// the instruction that reads it. `read` copies the title's memory.
fn known(blake3_hex: &str, base: usize, read: &impl Fn(usize, &mut [u8]) -> bool) -> Result<(), String> {
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        return Err("not for this game build (1.0.2.1 only)".to_owned());
    }
    let used = USES.iter().find(|used| used.4 == CLOCK).ok_or("no instruction that reads the clock is known")?;
    let mut bytes = vec![0u8; used.1];
    if !read(base + used.0, &mut bytes) || reaches(&bytes, used) != Some(CLOCK) {
        return Err(format!("{} at title+{:#x} does not reach title+{CLOCK:#x}", used.5, used.0));
    }
    Ok(())
}

/// What a look at the title's memory found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    hour: i32,
    minute: i32,
    /// The hash of the weather's name.
    weather: Option<u32>,
}

/// The last look.
struct Last {
    at: Option<Instant>,
    seen: Option<Seen>,
    /// The hashes met that have no word ([`NAMES`]).
    unnamed: Vec<u32>,
}

impl Last {
    const fn new() -> Last {
        Last { at: None, seen: None, unnamed: Vec::new() }
    }

    /// What the title's memory says, looked at anew where the last look is
    /// [`EVERY`] old. (A minute that turns over while it is copied is right
    /// again at the next.)
    fn look(&mut self, base: usize, now: Instant, read: &impl Fn(usize, &mut [u8]) -> bool) -> Option<Seen> {
        if self.at.is_none_or(|at| now.saturating_duration_since(at) >= EVERY) {
            self.at = Some(now);
            self.seen = if base == 0 { None } else { look(base, read) };
        }
        self.seen
    }

    /// The hash of the weather seen, the first time one with no word for it
    /// is.
    fn unnamed(&mut self) -> Option<u32> {
        let hash = self.seen?.weather.filter(|&hash| word(hash).is_none())?;
        if self.unnamed.len() >= MOST_UNNAMED || self.unnamed.contains(&hash) {
            return None;
        }
        self.unnamed.push(hash);
        Some(hash)
    }
}

/// The clock and the weather of the title at `base`; `None` where the clock
/// cannot be read or is no date (yet).
fn look(base: usize, read: &impl Fn(usize, &mut [u8]) -> bool) -> Option<Seen> {
    let mut bytes = [0; size_of::<Clock>()];
    if !read(base + CLOCK, &mut bytes) {
        return None;
    }
    let [weekday, day, month, year, hour, minute, second, ms] = std::array::from_fn(|i| u32_at(&bytes, i * 4) as i32);
    let clock = Clock { weekday, day, month, year, hour, minute, second, ms };
    clock_valid(&clock).then(|| Seen { hour, minute, weather: weather(base, read) })
}

/// The hash of the name of the weather on show; `None` where a step to it
/// finds something else than expected.
fn weather(base: usize, read: &impl Fn(usize, &mut [u8]) -> bool) -> Option<u32> {
    let number = |at: usize| {
        let mut bytes = [0; 4];
        read(at, &mut bytes).then(|| u32::from_le_bytes(bytes))
    };
    let mut blended = [0; 12];
    let mut table = [0; 8];
    if !read(base + BLENDED, &mut blended) || !read(base + TYPES, &mut table) {
        return None;
    }
    let [from, to, part] = std::array::from_fn(|i| u32_at(&blended, i * 4));
    let set = [number(base + SET_OVER)? as i32, number(base + FORCED_TYPE)? as i32];
    let on_show = on_show(set, [from as i32, to as i32], f32::from_bits(part))?;
    let count = number(base + TYPE_COUNT)? as usize;
    if count <= KINDS || count > MOST_TYPES || on_show >= count {
        return None;
    }
    let mut record = [0; TYPE_BYTES];
    let at = usize::try_from(u64::from_le_bytes(table)).ok()?.checked_add(on_show * TYPE_BYTES)?;
    if !read(at, &mut record) {
        return None;
    }
    match u64::from_le_bytes(record[TYPE_KIND..][..8].try_into().ok()?) {
        0 => (on_show < KINDS).then(|| u32_at(&record, 0)),
        kind => number(usize::try_from(kind).ok()?),
    }
}

/// The type on show: one set over the schedule, else one a script forced,
/// else the one of the two blended that has the larger part.
fn on_show([over, forced]: [i32; 2], [from, to]: [i32; 2], part: f32) -> Option<usize> {
    let blended = if to >= 0 && part >= 0.5 { to } else { from };
    [over, forced, blended].into_iter().find(|&n| n >= 0).map(|n| n as usize)
}

/// The title's hash of a name (Jenkins' one-at-a-time of its lower case).
fn name_hash(name: &str) -> u32 {
    let h = name.bytes().fold(0u32, |h, b| {
        let h = h.wrapping_add(b.to_ascii_lowercase().into());
        let h = h.wrapping_add(h << 10);
        h ^ (h >> 6)
    });
    let h = h.wrapping_add(h << 3);
    let h = h ^ (h >> 11);
    h.wrapping_add(h << 15)
}

/// The message with the word for the weather whose name has this hash.
fn word(hash: u32) -> Option<&'static str> {
    NAMES.iter().find(|(name, _)| name_hash(name) == hash).map(|&(_, key)| key)
}

fn line(seen: Option<Seen>) -> String {
    let Some(Seen { hour, minute, weather }) = seen else { return i18n::text("f9.clock.none").to_owned() };
    let time = format!("{hour:02}:{minute:02}");
    match weather.and_then(word) {
        Some(key) => i18n::format("f9.clock.weather", &[&time, &i18n::text(key)]),
        None => i18n::format("f9.clock", &[&time]),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    const AT: usize = 0x1_4000_0000;
    const TABLE: usize = 0x7000;
    const KIND: usize = 0x9000;

    /// The title's memory for the tests: blocks by address; a read outside
    /// one fails, as the kernel's does.
    struct Title(Vec<(usize, Vec<u8>)>);

    impl Title {
        /// 14:35 on 15 May, 20 types, of which the first 17 are kinds. The
        /// weather goes from type 1, "clear", to type 18, of the kind `name`,
        /// which has come in by `part`.
        fn with(name: &str, part: f32) -> Title {
            let words = |of: &[u32]| of.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
            let mut types = vec![0; 20 * TYPE_BYTES];
            types[TYPE_BYTES..][..4].copy_from_slice(&name_hash("clear").to_le_bytes());
            types[18 * TYPE_BYTES + TYPE_KIND..][..8].copy_from_slice(&(KIND as u64).to_le_bytes());
            Title(vec![
                (AT + CLOCK, words(&[3, 15, 4, 2026, 14, 35, 20, 0])),
                (AT + BLENDED, words(&[1, 18, part.to_bits()])),
                (AT + SET_OVER, words(&[u32::MAX])),
                (AT + FORCED_TYPE, words(&[u32::MAX])),
                (AT + TYPE_COUNT, words(&[20])),
                (AT + TYPES, (TABLE as u64).to_le_bytes().to_vec()),
                (TABLE, types),
                (KIND, words(&[name_hash(name)])),
            ])
        }

        fn put(mut self, at: usize, bytes: &[u8]) -> Title {
            let block = self.0.iter_mut().find(|b| (b.0..b.0 + b.1.len()).contains(&at)).expect("a block there");
            block.1[at - block.0..][..bytes.len()].copy_from_slice(bytes);
            self
        }

        fn without(mut self, at: usize) -> Title {
            self.0.retain(|b| b.0 != at);
            self
        }

        fn read(&self, at: usize, out: &mut [u8]) -> bool {
            self.0.iter().any(|(from, bytes)| {
                let Some(src) = at.checked_sub(*from).and_then(|i| bytes.get(i..i + out.len())) else { return false };
                out.copy_from_slice(src);
                true
            })
        }

        fn look(&self) -> Option<Seen> {
            look(AT, &|at, out| self.read(at, out))
        }

        fn weather(&self) -> Option<u32> {
            self.look().expect("the clock is there whatever the weather").weather
        }
    }

    #[test]
    fn the_time_and_the_weather_are_read_where_the_title_has_them() {
        let seen = Title::with("rain", 0.7).look();
        assert_eq!(seen, Some(Seen { hour: 14, minute: 35, weather: Some(name_hash("rain")) }));
        assert_eq!(Title::with("rain", 0.3).weather(), Some(name_hash("clear")), "the rain is still far off");
        // A script's, and one set over both.
        let forced = Title::with("rain", 0.3).put(AT + FORCED_TYPE, &18i32.to_le_bytes());
        assert_eq!(forced.weather(), Some(name_hash("rain")));
        let over = Title::with("rain", 0.7).put(AT + SET_OVER, &1i32.to_le_bytes());
        assert_eq!(over.weather(), Some(name_hash("clear")));
    }

    #[test]
    fn the_weather_on_show_is_the_one_with_the_larger_part() {
        const NONE: [i32; 2] = [-1; 2];
        assert_eq!(on_show(NONE, [3, 5], 0.0), Some(3));
        assert_eq!(on_show(NONE, [3, 5], 0.49), Some(3));
        assert_eq!(on_show(NONE, [3, 5], 0.5), Some(5));
        // Nothing it goes to, or a part that is no number.
        assert_eq!(on_show(NONE, [3, -1], 0.9), Some(3));
        assert_eq!(on_show(NONE, [3, 5], f32::NAN), Some(3));
        assert_eq!(on_show(NONE, NONE, 0.5), None);
        assert_eq!(on_show([-1, 7], [3, 5], 0.0), Some(7));
        assert_eq!(on_show([9, 7], [3, 5], 0.0), Some(9));
    }

    #[test]
    fn anything_else_than_expected_leaves_the_time_alone() {
        let rain = || Title::with("rain", 0.7);
        // A count that is not one of types, and a type past it.
        for count in [0u32, 17, 18, 513, u32::MAX] {
            assert_eq!(rain().put(AT + TYPE_COUNT, &count.to_le_bytes()).weather(), None, "{count} types");
        }
        // No table yet, one that is gone, a kind that is gone, a type of the
        // title's with no kind, and the numbers themselves not there.
        assert_eq!(rain().put(AT + TYPES, &0u64.to_le_bytes()).weather(), None);
        assert_eq!(rain().put(AT + TYPES, &u64::MAX.to_le_bytes()).weather(), None);
        assert_eq!(rain().without(TABLE).weather(), None);
        assert_eq!(rain().without(KIND).weather(), None);
        assert_eq!(rain().put(TABLE + 18 * TYPE_BYTES + TYPE_KIND, &0u64.to_le_bytes()).weather(), None);
        for at in [BLENDED, SET_OVER, FORCED_TYPE, TYPE_COUNT, TYPES] {
            assert_eq!(rain().without(AT + at).weather(), None, "{at:#x}");
        }
    }

    #[test]
    fn a_clock_that_is_no_date_is_no_data() {
        let zeros = Title::with("rain", 0.7).put(AT + CLOCK, &[0; 32]);
        assert_eq!(zeros.look(), None);
        assert_eq!(Title::with("rain", 0.7).put(AT + CLOCK + 16, &24i32.to_le_bytes()).look(), None);
        assert_eq!(Title::with("rain", 0.7).without(AT + CLOCK).look(), None);
        assert_eq!(line(None), i18n::text("f9.clock.none"));
    }

    #[test]
    fn the_line_has_the_time_and_the_weathers_word_if_there_is_one() {
        let at = |hour, minute, weather| line(Some(Seen { hour, minute, weather }));
        let rain = at(14, 35, Some(name_hash("rain")));
        assert_eq!(rain, i18n::format("f9.clock.weather", &[&"14:35", &i18n::text("f9.weather.rain")]));
        let alone = i18n::format("f9.clock", &[&"07:05"]);
        assert_eq!(at(7, 5, None), alone);
        assert_eq!(at(7, 5, Some(0xdead_beef)), alone, "a name nobody knows is not made up");
        for (name, key) in NAMES {
            assert!(i18n::lookup(key).is_some(), "{name}: {key} has no text");
        }
    }

    #[test]
    fn the_names_are_hashed_as_the_title_does() {
        // The wet types' hashes as VODKA's rain fix has them.
        for (name, hash) in [
            ("drizzle", 0x995c_7f44),
            ("rain", 0x54a6_9840),
            ("shower", 0xe726_79d5),
            ("showers", 0x031e_5073),
            ("heavyrain", 0x7d71_0bf6),
            ("heavyshower", 0xe7cb_5783),
            ("thunder", 0xb677_829f),
            ("thunderlightning", 0x606d_fa69),
            ("thunderstorm", 0x7c1c_4a13),
            ("tropicalstorm", 0x6515_d1fa),
            ("hurricane", 0x320d_0951),
        ] {
            assert_eq!(name_hash(name), hash, "{name}");
            assert!(word(hash).is_some(), "{name}");
        }
        // The season sets' are of the same hash.
        assert_eq!(["winter", "spring", "summer", "autumn"].map(name_hash), super::super::SEASON_HASHES);
        // Each name stands once, whatever its word.
        let mut hashes: Vec<u32> = NAMES.iter().map(|(name, _)| name_hash(name)).collect();
        hashes.sort_unstable();
        hashes.dedup();
        assert_eq!(hashes.len(), NAMES.len());
    }

    #[test]
    fn the_titles_memory_is_looked_at_once_a_second() {
        let title = Title::with("rain", 0.7);
        let clocks = Cell::new(0);
        let read = |at: usize, out: &mut [u8]| {
            clocks.set(clocks.get() + u32::from(at == AT + CLOCK));
            title.read(at, out)
        };
        let start = Instant::now();
        let mut last = Last::new();
        // Asked by a panel every quarter of a second, for ten seconds.
        for quarter in 0..40 {
            assert!(last.look(AT, start + Duration::from_millis(250 * quarter), &read).is_some());
        }
        assert_eq!(clocks.get(), 10);
        // An image that is not known is not read.
        assert_eq!(last.look(0, start + Duration::from_secs(60), &read), None);
        assert_eq!(clocks.get(), 10);
    }

    #[test]
    fn a_weather_with_no_word_is_named_in_the_log_once() {
        let mut last = Last::new();
        let start = Instant::now();
        let mut named = Vec::new();
        for (s, name) in ["rain", "meteors", "meteors", "ash", "meteors", "rain"].into_iter().enumerate() {
            let title = Title::with(name, 0.7);
            last.look(AT, start + Duration::from_secs(s as u64), &|at, out| title.read(at, out));
            named.extend(last.unnamed());
        }
        assert_eq!(named, [name_hash("meteors"), name_hash("ash")]);
        // No more than a list's worth in a run.
        for n in 0..1000u32 {
            last.seen = Some(Seen { hour: 0, minute: 0, weather: Some(n) });
            named.extend(last.unnamed());
        }
        assert_eq!(named.len(), MOST_UNNAMED);
    }

    #[test]
    fn the_clock_is_the_retail_builds_alone_and_checked_against_its_reader() {
        let used = USES.iter().find(|used| used.4 == CLOCK).expect("the clock's reader");
        // The instruction, its displacement reaching `to`.
        let code = |to: usize| {
            let mut bytes = vec![0; used.1];
            bytes[..used.3.len()].copy_from_slice(used.3);
            bytes[used.2..][..4].copy_from_slice(&((to - used.0 - used.1) as i32).to_le_bytes());
            Title(vec![(AT + used.0, bytes)])
        };
        let known = |hash, title: &Title| known(hash, AT, &|at, out| title.read(at, out));
        assert_eq!(known(RETAIL_BUILD, &code(CLOCK)), Ok(()));
        assert!(known(RETAIL_BUILD, &code(CLOCK + 4)).is_err());
        assert!(known(RETAIL_BUILD, &Title(Vec::new())).is_err());
        let other = known("00", &code(CLOCK));
        assert!(other.is_err_and(|why| why.contains("not for this game build")));
        // The menu says so where the row is on.
        assert_eq!(standing(true, 0), i18n::text("f9.clock.other_build"));
        assert_eq!((standing(false, 0), standing(true, AT)), ("", ""));
    }
}
