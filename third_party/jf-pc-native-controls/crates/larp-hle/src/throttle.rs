//! The gas by the mouse wheel (`apps/native-mod` `native_throttle`): its settings (`bindings.ini`), and what its bar
//! shows. The bar is painted in `settings::panel::throttle`.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The bar's size, 1 being the usual. How far right of the middle it is, in widths of a 16:9 screen this high, and how
/// far down the screen. How solid it is at its most.
pub const SIZES: (f32, f32) = (0.5, 2.0);
pub const PLACES: (f32, f32) = (-0.45, 0.45);
pub const HEIGHTS: (f32, f32) = (0.1, 0.9);
pub const OPACITIES: (f32, f32) = (0.1, 1.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// `ThrottleWheel`: the wheel works the gas while driving.
    pub on: bool,
    /// `ThrottleRemember`: back in the vehicle driven last, its limit is kept; any other begins with `start`.
    pub remember: bool,
    /// `ThrottleStart`, 0 to 1.
    pub start: f32,
    /// `ThrottleMinBrake`, 0 to 1: the brake key is never less than this, however low the limit.
    pub min_brake: f32,
    /// `ThrottleBarSize`.
    pub size: f32,
    /// `ThrottleBarPlace`.
    pub place: f32,
    /// `ThrottleBarHeight`.
    pub height: f32,
    /// `ThrottleBarOpacity`.
    pub opacity: f32,
}

impl Settings {
    pub const DEFAULT: Self = Self { on: false, remember: true, start: 0.85, min_brake: 0.9, size: 1.0, place: 0.0, height: 0.8, opacity: 0.9 };
}

impl Default for Settings {
    fn default() -> Self {
        Self::DEFAULT
    }
}

static NOW: Mutex<Settings> = Mutex::new(Settings::DEFAULT);

pub(crate) fn set(settings: Settings) {
    let was = std::mem::replace(&mut *NOW.lock().unwrap_or_else(|e| e.into_inner()), settings);
    // A look at what was changed.
    if (Settings { on: was.on, remember: was.remember, start: was.start, min_brake: was.min_brake, ..settings }) != was {
        touch();
    }
}

pub fn settings() -> Settings {
    *NOW.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the bar shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    /// In percent.
    pub limit: u8,
    /// The speed held; `None`: cruise is off.
    pub cruise: Option<u8>,
}

/// Since when the number flashes ([`flash`]).
static FLASH: Mutex<Option<Instant>> = Mutex::new(None);
/// One of its blinks, on and off, and how many there are.
const BLINK: Duration = Duration::from_millis(320);
const BLINKS: u32 = 4;

/// The number flashes a few times: the gas key is held and the limit is why nothing moves.
pub fn flash() {
    *FLASH.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    touch();
}

/// The number is in its warning colour now.
pub(crate) fn lit() -> bool {
    FLASH.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|since| lit_at(since.elapsed()))
}

fn lit_at(shown: Duration) -> bool {
    shown < BLINK * BLINKS && shown.as_millis() % BLINK.as_millis() < BLINK.as_millis() / 2
}

static BAR: Mutex<(Option<Bar>, Option<Instant>)> = Mutex::new((None, None));

/// How long it shows after the last change, and how long it takes to go.
const SHOWS: Duration = Duration::from_millis(2500);
const FADES: Duration = Duration::from_millis(500);

/// `None`: not driving, or nothing is to be over the picture. `look`: it shows, changed or not. It does not by itself
/// after a `None`.
pub fn show(bar: Option<Bar>, look: bool) {
    let mut now = BAR.lock().unwrap_or_else(|e| e.into_inner());
    *now = (bar, shows_since(*now, bar, look, Instant::now()));
}

fn shows_since((was, since): (Option<Bar>, Option<Instant>), bar: Option<Bar>, look: bool, now: Instant) -> Option<Instant> {
    match (was, bar) {
        (Some(was), Some(bar)) if was != bar => Some(now),
        (_, Some(_)) if look => Some(now),
        (Some(_), None) => None,
        _ => since,
    }
}

fn touch() {
    BAR.lock().unwrap_or_else(|e| e.into_inner()).1 = Some(Instant::now());
}

/// The bar and how solid it is now; `None`: nothing to see.
pub(crate) fn bar() -> Option<(Bar, f32)> {
    let (bar, since) = *BAR.lock().unwrap_or_else(|e| e.into_inner());
    let bar = bar?;
    let s = settings();
    let solid = s.opacity * solid(since.map_or(SHOWS + FADES, |s| s.elapsed()));
    (solid > 0.0).then_some((bar, solid))
}

fn solid(shown: Duration) -> f32 {
    1.0 - (shown.saturating_sub(SHOWS).as_secs_f32() / FADES.as_secs_f32()).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_shows_by_a_change_and_not_by_coming_back() {
        let bar = |limit| Some(Bar { limit, cruise: None });
        let now = Instant::now();
        assert_eq!(shows_since((None, None), bar(75), false, now), None, "a drive or a view that begins");
        assert_eq!(shows_since((None, None), bar(75), true, now), Some(now));
        assert_eq!(shows_since((bar(75), None), bar(80), false, now), Some(now));
        assert_eq!(shows_since((bar(75), Some(now)), bar(75), false, now + SHOWS), Some(now), "it goes on fading");
        assert_eq!(shows_since((bar(75), Some(now)), None, true, now), None);
    }

    #[test]
    fn the_flash_is_a_few_blinks() {
        assert!(lit_at(Duration::ZERO) && !lit_at(BLINK * 3 / 4) && lit_at(BLINK));
        assert!(!lit_at(BLINK * BLINKS));
        assert!(BLINK * BLINKS < SHOWS);
    }

    #[test]
    fn it_fades_out() {
        assert_eq!(solid(Duration::ZERO), 1.0);
        assert_eq!(solid(SHOWS), 1.0);
        assert!(solid(SHOWS + FADES / 2) < 1.0);
        assert_eq!(solid(SHOWS + FADES), 0.0);
        assert_eq!(solid(SHOWS + FADES * 9), 0.0);
    }
}
