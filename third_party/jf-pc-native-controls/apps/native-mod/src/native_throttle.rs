//! The speed by the mouse wheel: a key is all or nothing, and the title reads how far the trigger is down.
//!
//! Two things, each in percent of the vehicle's top speed. The limit is how fast the keys go, and what a faster vehicle
//! is braked down to; the wheel moves it. Cruise is a speed the vehicle holds by itself: the wheel turned up with the
//! middle button held starts it at the speed there is, and the wheel then moves that one until it is off. With no speed
//! known a percentage is how deep the trigger is.

use std::time::{Duration, Instant};

/// Its keys' lines in the bindings file.
pub const LINES: [&str; 5] = ["LIMITERUP", "LIMITERDOWN", "LIMITERCRUISE", "LIMITERCRUISETOGGLE", "LIMITERRESET"];
/// The places in [`LINES`].
pub const UP: usize = 0;
pub const DOWN: usize = 1;
pub const CRUISE: usize = 2;
pub const TOGGLE: usize = 3;
pub const RESET: usize = 4;

/// Which way a notch of the wheel goes, `vk` being the wheel's key for it. 0: it is not the limiter's.
pub fn turns(keys: &[Vec<u32>; LINES.len()], vk: u32) -> i32 {
    i32::from(keys[UP].contains(&vk)) - i32::from(keys[DOWN].contains(&vk))
}

/// A key held in place of the wheel: a notch at once, and after a moment more of them.
#[derive(Debug)]
pub struct Repeat(Option<Instant>);

impl Repeat {
    const FIRST: Duration = Duration::from_millis(400);
    const NEXT: Duration = Duration::from_millis(100);

    pub const fn new() -> Self {
        Repeat(None)
    }

    pub fn step(&mut self, down: bool, now: Instant) -> bool {
        let wait = match self.0 {
            _ if !down => {
                self.0 = None;
                return false;
            }
            None => Self::FIRST,
            Some(due) if now >= due => Self::NEXT,
            Some(_) => return false,
        };
        self.0 = Some(now + wait);
        true
    }
}

/// What a notch of the wheel moves, in percent.
const STEP: u8 = 5;
/// Cruise scrolled off: the rest of that scroll is not the limit's, until the wheel has rested this long.
const REST: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Throttle {
    /// In percent.
    pub limit: u8,
    /// In percent; `None`: off.
    pub cruise: Option<u8>,
    /// The last notch that was nobody's ([`REST`]).
    spent: Option<Instant>,
    /// It brakes down to a speed ([`Throttle::brakes`]).
    braking: bool,
}

/// What goes to the vehicle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Out {
    /// The gas is this deep, whatever its key's own source would say. `None`: the key's own.
    pub gas: Option<f32>,
    /// The brake is this deep, beside its key's own. 0: not held.
    pub brake: f32,
    /// The brake key's own says nothing: `brake` is all of it.
    pub own_brake_off: bool,
}

/// What the vehicle does and is told, for [`Throttle::out`].
#[derive(Clone, Copy, Debug)]
pub struct Now {
    pub gas: bool,
    pub brake: bool,
    /// Both digital driving keys are held for a burnout, in ordinary road-vehicle gameplay.
    pub keyboard_burnout: bool,
    /// Forwards, in metres a second; `None`: not known.
    pub speed: Option<f32>,
    /// The vehicle's top speed.
    pub top: f32,
    /// Known not to run.
    pub engine_off: bool,
    /// The least the brake key does on a vehicle that rolls forwards, 0 to 1.
    pub min_brake: f32,
}

/// The top speed of a vehicle that does not tell.
pub const USUAL_TOP: f32 = 45.0;
/// The top speed backwards is this much of it.
const BACKWARDS: f32 = 0.3;
/// Slower than this it as good as stands: the brake is its reverse from here on.
const STANDS: f32 = 1.0;
/// This much too fast is let be: a brake that comes and goes with every bump is worse.
const LET_BE: f32 = 0.7;
/// Too fast by the first the brake comes on, by the second it is let go again, and it is never deeper than the third.
/// The limit is braked down to.
const LIMIT_BRAKES: (f32, f32, f32) = (2.5, LET_BE, 0.8);
/// Cruise coasts, as a car's does, and brakes softly when it is way off.
const CRUISE_BRAKES: (f32, f32, f32) = (8.0, 4.0, 0.3);

/// Whatever [`Now::min_brake`] is, the brake key is never less than this.
const LEAST_BRAKE: f32 = 0.05;

/// How deep the pedal is to get to a speed: `depth` and never more, or the wheels spin at a low percentage. Less once
/// it is faster.
fn drive(depth: f32, missing: f32) -> f32 {
    (depth + missing * 0.3).clamp(0.0, depth)
}

/// How deep the other pedal is to lose what is too fast. 0: it is not.
fn slow(over: f32) -> f32 {
    if over <= LET_BE { 0.0 } else { (0.15 + (over - LET_BE) * 0.08).min(0.8) }
}

fn up(level: u8) -> u8 {
    (level / STEP * STEP + STEP).min(100)
}

fn down(level: u8) -> u8 {
    (level.div_ceil(STEP) * STEP).saturating_sub(STEP)
}

impl Throttle {
    pub const fn new(limit: u8) -> Self {
        Throttle { limit: if limit > 100 { 100 } else { limit }, cruise: None, spent: None, braking: false }
    }

    /// One notch of the wheel: cruise's while it is on, else the limit's. Below 0 cruise is off.
    pub fn notch(&mut self, upwards: bool, now: Instant) {
        if self.spent.is_some_and(|t| now.saturating_duration_since(t) < REST) {
            self.spent = Some(now);
            return;
        }
        self.spent = None;
        if self.cruise == Some(0) && !upwards {
            (self.cruise, self.spent) = (None, Some(now));
            return;
        }
        let level = self.cruise.as_mut().unwrap_or(&mut self.limit);
        *level = if upwards { up(*level) } else { down(*level) };
    }

    /// Cruise begins with the speed there is, and with a little from rest.
    pub fn cruise_at(&mut self, speed: f32, top: f32) {
        let steps = (speed / top * 100.0 / f32::from(STEP)).round().clamp(1.0, 20.0) as u8;
        (self.cruise, self.spent) = (Some(steps * STEP), None);
    }

    /// The brake key ends cruise; the limit is what it was.
    pub fn keys(&mut self, brake: bool) -> bool {
        brake && self.cruise.take().is_some()
    }

    /// How deep the brake is for a vehicle this much too fast.
    fn brakes(&mut self, over: f32) -> f32 {
        let (on, off, most) = if self.cruise.is_some() { CRUISE_BRAKES } else { LIMIT_BRAKES };
        self.braking = over > if self.braking { off } else { on };
        if self.braking { slow(over).min(most) } else { 0.0 }
    }

    pub fn out(&mut self, now: Now) -> Out {
        // A key starts the engine, and only pressed far enough. It moves nothing before it runs, so it is whole.
        if now.engine_off && (now.gas || now.brake) && now.speed.is_none_or(|s| s.abs() < STANDS) {
            return Out::default();
        }
        // At a standstill the brake is also reverse. A partial gas trigger against a whole
        // brake key can make the car alternate between wheelspin and reverse. Let the title
        // handle the deliberate two-key burnout just like the unlimited keyboard input.
        // Never override the zero limit, or bypass the limiter at a known driving speed.
        if self.cruise.is_none() && now.keyboard_burnout && now.gas && now.brake
            && now.speed.is_none_or(|s| s.abs() < STANDS)
        {
            self.braking = false;
            return if self.limit == 0 {
                Out { gas: Some(0.0), own_brake_off: true, ..Out::default() }
            } else {
                Out::default()
            };
        }
        // The gas key adds to cruise, up to the limit.
        let level = match self.cruise {
            Some(cruise) if now.gas => cruise.max(self.limit),
            Some(cruise) => cruise,
            None if self.limit == 100 => return Out::default(),
            None => self.limit,
        };
        let gas = now.gas || self.cruise.is_some();
        let depth = f32::from(level) / 100.0;
        let (forth, back) = (depth * now.top, depth * now.top * BACKWARDS);
        let Some(speed) = now.speed else {
            return Out { gas: Some(if gas { depth } else { 0.0 }), ..Out::default() };
        };
        if self.cruise.is_some() && now.gas && level == 100 {
            return Out { gas: Some(1.0), ..Out::default() };
        }
        if now.brake && !gas && speed < STANDS {
            // Backing up: the gas is its brake.
            return Out { gas: Some(slow(-speed - back)), brake: drive(depth, back + speed), own_brake_off: true };
        }
        let gas = match gas {
            false => 0.0,
            // Rolling back the key is the brake.
            true if now.gas && speed < -STANDS => 1.0,
            true => drive(depth, forth - speed),
        };
        // The brake of a vehicle that stands backs it up.
        let brakes = if speed > STANDS * 1.5 { self.brakes(speed - forth) } else { 0.0 };
        // The brake key goes as deep as the gas key does, but a low limit still has to stop in time (issue #70).
        let key = now.brake && speed >= STANDS;
        Out { gas: Some(gas), brake: if key { brakes.max(depth).max(now.min_brake).max(LEAST_BRAKE) } else { brakes }, own_brake_off: key }
    }
}

/// The middle button while driving, which is the phone's too: turned with it down the wheel is cruise's, let go without
/// it is a click for the phone, and held on it is the WAINK app's. So the game sees the press only once that is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Middle {
    Idle,
    /// Pressed, since then: not known yet.
    Waits(Instant),
    /// Cruise had this press, until it is let go.
    Cruise,
    /// The game's, until it is let go.
    Held,
    /// A click, told late, since then.
    Click(Instant),
}

/// What the game sees of the button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Sees {
    /// The button as it is.
    Itself,
    Up,
    Down,
}

impl Middle {
    /// Held this long with the wheel at rest, it is no longer waited for.
    const WAITS: Duration = Duration::from_millis(350);
    /// How long a click told late is down.
    const CLICK: Duration = Duration::from_millis(80);

    /// `down`: the button itself; `ours`: the wheel is the gas's now; `turned`: it turned since the last frame.
    pub fn step(&mut self, down: bool, ours: bool, turned: bool, now: Instant) -> Sees {
        *self = match *self {
            Middle::Idle if down && ours && turned => Middle::Cruise,
            Middle::Idle if down && ours => Middle::Waits(now),
            Middle::Idle if down => Middle::Held,
            Middle::Waits(_) if !ours || (down && turned) => Middle::Cruise,
            Middle::Waits(_) if !down => Middle::Click(now),
            Middle::Waits(since) if now.saturating_duration_since(since) >= Self::WAITS => Middle::Held,
            Middle::Click(since) if now.saturating_duration_since(since) >= Self::CLICK => Middle::Idle,
            Middle::Cruise | Middle::Held if !down => Middle::Idle,
            as_it_was => as_it_was,
        };
        match self {
            // Up from the first frame of a press on: the keys are read before this.
            Middle::Idle if ours => Sees::Up,
            Middle::Idle => Sees::Itself,
            Middle::Waits(_) | Middle::Cruise => Sees::Up,
            Middle::Held | Middle::Click(_) => Sees::Down,
        }
    }
}

/// The gas key at a limit of 0, for someone who does not see why nothing moves.
#[derive(Debug, Default)]
pub struct Stuck {
    /// The gas key is down, since then, and it was told for this press.
    held: Option<(Instant, bool)>,
    /// The press before.
    last: Option<Instant>,
}

/// What a [`Stuck::step`] asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tell {
    Nothing,
    /// The bar shows.
    Show,
    /// And its number flashes.
    Flash,
}

impl Stuck {
    /// Pressed again within this long, or held for so long, it is meant to go.
    const AGAIN: Duration = Duration::from_secs(2);
    const LONG: Duration = Duration::from_millis(900);

    pub const fn new() -> Self {
        Stuck { held: None, last: None }
    }

    /// `nothing`: the limit is 0 and the vehicle stands.
    pub fn step(&mut self, nothing: bool, gas: bool, now: Instant) -> Tell {
        if !nothing {
            *self = Stuck::new();
            return Tell::Nothing;
        }
        if !gas {
            self.held = None;
            return Tell::Nothing;
        }
        match self.held {
            None => {
                let again = self.last.replace(now).is_some_and(|l| now.saturating_duration_since(l) < Self::AGAIN);
                self.held = Some((now, again));
                if again { Tell::Flash } else { Tell::Show }
            }
            Some((since, false)) if now.saturating_duration_since(since) >= Self::LONG => {
                self.held = Some((since, true));
                Tell::Flash
            }
            Some(_) => Tell::Nothing,
        }
    }
}

/// The speed by where the vehicle was a moment ago.
#[derive(Debug)]
pub struct Meter {
    handle: u32,
    /// Where it was, across tiles: `at` of the first one and what it moved since.
    was: std::collections::VecDeque<(Instant, [f32; 3])>,
    /// The last `at`, as told.
    told: [f32; 3],
}

impl Meter {
    /// The least and most time a speed is taken over.
    const LEAST: Duration = Duration::from_millis(50);
    const MOST: Duration = Duration::from_millis(120);
    /// The title tells a place within a tile this wide (`0x144e40a00`): at its edge x or y starts over at the other.
    const TILE: f32 = 32.0;

    pub const fn new() -> Self {
        Meter { handle: 0, was: std::collections::VecDeque::new(), told: [0.0; 3] }
    }

    /// Forwards, in metres a second. `None`: just got in, or it was put somewhere else.
    pub fn step(&mut self, handle: u32, at: [f32; 3], forward: [f32; 3], now: Instant) -> Option<f32> {
        if handle != self.handle || self.was.back().is_some_and(|w| now.saturating_duration_since(w.0) > Duration::from_millis(400)) {
            *self = Meter { handle, ..Meter::new() };
        }
        let place = match self.was.back() {
            None => at,
            Some(&(_, last)) => std::array::from_fn(|n| {
                let by = at[n] - self.told[n];
                last[n] + if n < 2 { by - (by / Self::TILE).round() * Self::TILE } else { by }
            }),
        };
        self.told = at;
        self.was.push_back((now, place));
        // One stays that is older than the most.
        while self.was.get(1).is_some_and(|w| now.saturating_duration_since(w.0) >= Self::MOST) {
            self.was.pop_front();
        }
        let (then, from) = *self.was.front()?;
        let time = now.saturating_duration_since(then);
        if time < Self::LEAST {
            return None;
        }
        let moved: [f32; 3] = std::array::from_fn(|n| place[n] - from[n]);
        let long = moved.iter().map(|c| c * c).sum::<f32>().sqrt();
        if long / time.as_secs_f32() > 200.0 {
            *self = Meter { handle, ..Meter::new() };
            return None;
        }
        Some(moved.iter().zip(forward).map(|(m, f)| m * f).sum::<f32>() / time.as_secs_f32())
    }

}

/// Out of the vehicle this long, it was left (the seat is unknown for a moment at some changes).
const LEFT: Duration = Duration::from_millis(500);

/// Getting in and out: the limit is the last vehicle's, and any other starts over.
#[derive(Debug)]
pub struct Drive {
    pub throttle: Throttle,
    /// The vehicle the limit is of.
    vehicle: Option<u32>,
    /// Driving, as far as known.
    driving: bool,
    /// Since when it does not look like it.
    out: Option<Instant>,
}

/// What a [`Drive::step`] changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    None,
    GotIn,
    GotOut,
}

impl Drive {
    pub const fn new() -> Self {
        Drive { throttle: Throttle::new(100), vehicle: None, driving: false, out: None }
    }

    /// `driving`: `None` where it cannot be told (a menu, the map). `vehicle`: which, once known. `start`: the limit of
    /// another vehicle than the last one, and of every one unless `remember`.
    pub fn step(&mut self, driving: Option<bool>, vehicle: Option<u32>, remember: bool, start: u8, now: Instant) -> Change {
        match driving {
            None => {
                self.out = None;
                // Nothing drives on behind a menu.
                self.throttle.cruise = None;
            }
            Some(true) => {
                self.out = None;
                let got_in = !std::mem::replace(&mut self.driving, true);
                let other = vehicle.is_some() && self.vehicle != vehicle;
                if other {
                    self.vehicle = vehicle;
                }
                if other || (got_in && !remember) {
                    self.throttle = Throttle::new(start);
                }
                if other || got_in {
                    return Change::GotIn;
                }
            }
            Some(false) if self.driving => {
                if now.saturating_duration_since(*self.out.get_or_insert(now)) >= LEFT {
                    (self.driving, self.out) = (false, None);
                    self.throttle.cruise = None;
                    return Change::GotOut;
                }
            }
            Some(false) => {}
        }
        Change::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// With no speed known.
    fn told(t: &Throttle, gas: bool) -> Out {
        { *t }.out(Now { gas, brake: false, keyboard_burnout: false, speed: None, top: 50.0, engine_off: false, min_brake: 0.0 })
    }

    fn at_speed(t: &Throttle, gas: bool, brake: bool, speed: f32) -> Out {
        { *t }.out(Now { gas, brake, keyboard_burnout: false, speed: Some(speed), top: 50.0, engine_off: false, min_brake: 0.0 })
    }

    #[test]
    fn the_wheel_is_the_limiters_only_by_its_lines() {
        let mut keys: [Vec<u32>; LINES.len()] = std::array::from_fn(|_| Vec::new());
        assert_eq!((turns(&keys, 10), turns(&keys, 11)), (0, 0));
        (keys[UP], keys[DOWN]) = (vec![10, 0x21], vec![11]);
        assert_eq!((turns(&keys, 10), turns(&keys, 11)), (1, -1));
        (keys[UP], keys[DOWN]) = (vec![11], vec![0x22]);
        assert_eq!((turns(&keys, 10), turns(&keys, 11)), (0, 1), "the other way round");
    }

    #[test]
    fn a_key_held_goes_on_after_a_moment() {
        let start = Instant::now();
        let mut key = Repeat::new();
        let at: Vec<u32> = (0..80).filter(|&n| key.step(true, start + n * 10 * MS)).collect();
        assert_eq!(at, [0, 40, 50, 60, 70]);
        assert!(!key.step(false, start + 800 * MS) && key.step(true, start + 810 * MS), "a new press");
    }

    fn turn(t: &mut Throttle, notches: i32, now: Instant) {
        (0..notches.abs()).for_each(|_| t.notch(notches > 0, now));
    }

    fn cruise(level: u8, limit: u8) -> Throttle {
        Throttle { cruise: Some(level), ..Throttle::new(limit) }
    }

    #[test]
    fn the_wheel_moves_the_limit_and_stops_at_its_ends() {
        let now = Instant::now();
        let mut t = Throttle::new(100);
        assert_eq!(told(&t, true), Out::default(), "whole: the key is its own");
        turn(&mut t, -10, now);
        assert_eq!((t.limit, told(&t, true).gas, told(&t, false).gas), (50, Some(0.5), Some(0.0)));
        turn(&mut t, 30, now);
        assert_eq!(t, Throttle::new(100), "no cruise past its end");
        turn(&mut t, -40, now);
        assert_eq!(t, Throttle::new(0));
        turn(&mut t, 1, now);
        assert_eq!(t, Throttle::new(5), "the first notch up counts");
        for (upwards, to) in [(true, 55), (false, 50)] {
            let mut odd = Throttle::new(52);
            odd.notch(upwards, now);
            assert_eq!(odd.limit, to);
        }
    }

    #[test]
    fn cruise_has_the_wheel_while_it_is_on_and_leaves_the_limit() {
        let mut now = Instant::now();
        let mut t = Throttle::new(85);
        t.cruise_at(31.0, 50.0);
        assert_eq!((t.limit, t.cruise), (85, Some(60)));
        turn(&mut t, 2, now);
        assert_eq!((t.limit, t.cruise), (85, Some(70)));
        turn(&mut t, -40, now);
        assert_eq!((t.limit, t.cruise), (85, None), "the rest of the scroll is nobody's");
        now += REST;
        turn(&mut t, -1, now);
        assert_eq!(t.limit, 80);
        t.cruise_at(0.0, 50.0);
        assert_eq!(t.cruise, Some(5), "from rest it moves");
        assert!(!t.keys(false) && t.keys(true));
        assert_eq!((t.limit, t.cruise), (80, None));
        assert!(!t.keys(true), "the limit stays through braking");
    }

    #[test]
    fn cruise_holds_its_speed_and_the_gas_key_adds_up_to_the_limit() {
        let t = cruise(60, 85);
        assert_eq!(at_speed(&t, false, false, 20.0).gas, Some(0.6), "never deeper than its percentage");
        let fast = at_speed(&t, false, false, 40.0);
        assert!(fast.gas == Some(0.0) && fast.brake > 0.0 && fast.brake <= 0.3, "way off, and softly");
        assert_eq!(at_speed(&t, true, false, 35.0).gas, Some(0.85));
        assert_eq!(at_speed(&cruise(60, 20), true, false, 20.0).gas, Some(0.6), "never less for the key");
        assert_eq!(at_speed(&cruise(60, 100), true, false, 60.0), Out { gas: Some(1.0), ..Out::default() });
    }

    #[test]
    fn cruise_coasts_and_the_brake_does_not_flicker() {
        let brake = |t: &mut Throttle, speed| t.out(Now { gas: false, brake: false, keyboard_burnout: false, speed: Some(speed), top: 50.0, engine_off: false, min_brake: 0.0 }).brake;
        // 60% of 50 is 30.
        let mut t = cruise(60, 85);
        for speed in [31.0, 29.0, 34.0, 37.9] {
            assert_eq!(brake(&mut t, speed), 0.0, "{speed}");
        }
        assert!(brake(&mut t, 38.5) > 0.0);
        assert!(brake(&mut t, 36.0) > 0.0, "once on it stays on for a while");
        assert_eq!(brake(&mut t, 33.9), 0.0);
        assert_eq!(brake(&mut t, 36.0), 0.0);
        let mut t = Throttle::new(60);
        assert_eq!(brake(&mut t, 32.0), 0.0, "held at the limit");
        assert!(brake(&mut t, 33.0) > 0.0 && brake(&mut t, 31.0) > 0.0, "down to it");
        assert_eq!(brake(&mut t, 30.5), 0.0);
        assert_eq!(brake(&mut t, 32.0), 0.0);
    }

    #[test]
    fn a_vehicle_keeps_its_limit_until_another_one() {
        let mut now = Instant::now();
        let mut d = Drive::new();
        let go = |d: &mut Drive, now: &mut Instant, car: u32, remember| {
            d.step(Some(false), None, remember, 85, *now);
            *now += LEFT;
            d.step(Some(false), None, remember, 85, *now);
            // Which one is known a moment later.
            assert_eq!(d.step(Some(true), None, remember, 85, *now), Change::GotIn);
            d.step(Some(true), Some(car), remember, 85, *now);
            d.throttle.limit
        };
        assert_eq!(go(&mut d, &mut now, 1, true), 85, "the first");
        d.throttle = cruise(60, 35);
        assert_eq!(go(&mut d, &mut now, 1, true), 35, "the same again");
        assert_eq!(d.throttle.cruise, None);
        assert_eq!(go(&mut d, &mut now, 2, true), 85, "another");
        d.throttle.limit = 20;
        assert_eq!(go(&mut d, &mut now, 1, true), 85, "the old one is forgotten");
        d.throttle.limit = 20;
        assert_eq!(go(&mut d, &mut now, 1, false), 85, "not remembered");
    }

    #[test]
    fn a_moments_doubt_and_a_menu_are_no_new_drive() {
        let now = Instant::now();
        let mut d = Drive::new();
        d.step(Some(true), Some(1), false, 85, now);
        d.throttle = cruise(50, 70);
        assert_eq!(d.step(Some(false), None, false, 85, now), Change::None);
        assert_eq!(d.step(Some(true), Some(1), false, 85, now), Change::None);
        assert_eq!(d.throttle, cruise(50, 70));
        d.step(None, None, false, 85, now);
        assert_eq!(d.step(Some(true), Some(1), false, 85, now), Change::None);
        assert_eq!(d.throttle, Throttle::new(70), "nothing drives on behind a menu");
    }

    #[test]
    fn the_middle_button_is_cruise_a_click_or_a_hold() {
        let start = Instant::now();
        let mut m = Middle::Idle;
        assert_eq!(m.step(false, true, false, start), Sees::Up, "no press gets past it");
        // Turned while held: the game never sees it.
        assert_eq!(m.step(true, true, false, start), Sees::Up);
        assert_eq!(m.step(true, true, true, start + 200 * MS), Sees::Up);
        assert_eq!(m, Middle::Cruise);
        assert_eq!(m.step(true, true, false, start + 5000 * MS), Sees::Up);
        assert_eq!(m.step(true, false, false, start + 5001 * MS), Sees::Up, "nor in a menu that opened");
        assert_eq!(m.step(false, true, false, start + 5002 * MS), Sees::Up);
        // Let go at once: a click, also once the phone has the wheel.
        let start = start + 6000 * MS;
        m.step(true, true, false, start);
        assert_eq!(m.step(false, true, false, start + 100 * MS), Sees::Down);
        assert_eq!(m.step(false, false, false, start + 150 * MS), Sees::Down);
        assert_eq!(m.step(false, false, false, start + 180 * MS), Sees::Itself);
        // Held: the WAINK app's until it is let go.
        let start = start + 1000 * MS;
        m.step(true, true, false, start);
        assert_eq!(m.step(true, true, false, start + 349 * MS), Sees::Up);
        assert_eq!(m.step(true, true, false, start + 350 * MS), Sees::Down);
        assert_eq!(m.step(true, true, true, start + 400 * MS), Sees::Down);
        assert_eq!(m.step(false, true, false, start + 900 * MS), Sees::Up);
        // Held from before: not ours.
        let mut m = Middle::Idle;
        assert_eq!(m.step(true, false, false, start), Sees::Down);
        assert_eq!(m.step(true, true, true, start), Sees::Down);
    }

    #[test]
    fn a_lower_limit_brakes_down_to_it_and_no_further() {
        // 5% of 50 is 2.5.
        let t = Throttle::new(5);
        for gas in [true, false] {
            let out = at_speed(&t, gas, false, 40.0);
            assert_eq!((out.gas, out.brake), (Some(0.0), 0.8), "gas {gas}");
        }
        assert_eq!(at_speed(&t, true, false, 2.6).brake, 0.0);
        assert_eq!(at_speed(&t, true, false, 0.0).gas, Some(0.05), "never deeper than the limit");
        let stop = Throttle::new(0);
        assert!(at_speed(&stop, true, false, 10.0).brake > 0.5);
        assert_eq!(at_speed(&stop, true, false, 1.2), Out { gas: Some(0.0), ..Out::default() }, "it stops, it does not back up");
        assert_eq!(at_speed(&Throttle::new(100), true, false, 60.0), Out::default());
    }

    #[test]
    fn the_brake_key_brakes_and_backs_up_by_the_limit() {
        for (level, speed, deep) in [(20, 10.0, 0.2), (20, 5.0, 0.2), (60, 30.0, 0.6), (0, 2.0, LEAST_BRAKE)] {
            for gas in [false, true] {
                let out = at_speed(&Throttle::new(level), gas, true, speed);
                assert!(out.own_brake_off && out.brake == deep, "{level}% at {speed}: {out:?}");
            }
        }
        assert_eq!(at_speed(&Throttle::new(20), false, true, 40.0).brake, 0.8, "too fast, it brakes down to the limit as ever");
        assert_eq!(at_speed(&Throttle::new(100), false, true, 40.0), Out::default(), "no limit: the key's own");
        let t = Throttle::new(5);
        let from_rest = at_speed(&t, false, true, 0.0);
        assert!(from_rest.own_brake_off && from_rest.brake == 0.05, "{from_rest:?}");
        // 5% backwards is 0.75.
        let fast = at_speed(&t, false, true, -8.0);
        assert!(fast.own_brake_off && fast.brake == 0.0 && fast.gas.unwrap() > 0.3, "{fast:?}");
        assert_eq!(at_speed(&Throttle::new(0), false, true, 0.0).brake, 0.0);
        assert!(!at_speed(&t, true, true, 0.0).own_brake_off, "both keys: wheels spin on the spot");
    }

    #[test]
    fn the_brake_key_is_never_less_than_its_least_but_backs_up_by_the_limit() {
        let brake = |level, speed, min_brake| Throttle::new(level).out(Now { gas: false, brake: true, keyboard_burnout: false, speed: Some(speed), top: 50.0, engine_off: false, min_brake });
        for (level, least, deep) in [(0, 0.5, 0.5), (40, 0.5, 0.5), (60, 0.5, 0.6), (40, 1.0, 1.0), (40, 0.0, 0.4)] {
            assert_eq!(brake(level, 2.0, least).brake, deep, "{level}%, at least {least}");
        }
        assert_eq!(brake(20, 0.0, 1.0).brake, 0.2, "it stands: this is reverse");
        assert_eq!(brake(0, 0.0, 1.0).brake, 0.0);
    }

    #[test]
    fn digital_burnout_uses_the_titles_own_keys_at_every_positive_limit() {
        for level in (5..=100).step_by(5) {
            let mut t = Throttle::new(level);
            for speed in [Some(0.0), Some(-0.5), Some(0.5), None] {
                let now = Now { gas: true, brake: true, keyboard_burnout: true, speed, top: 50.0, engine_off: false, min_brake: 0.0 };
                assert_eq!(t.out(now), Out::default(), "{level}% at {speed:?}");
            }
            // Releasing either key immediately restores the limiter, without changing its setting.
            if level < 100 {
                let out = t.out(Now { gas: true, brake: false, keyboard_burnout: false, speed: Some(0.0), top: 50.0, engine_off: false, min_brake: 0.0 });
                assert_eq!(out.gas, Some(f32::from(level) / 100.0));
                let out = t.out(Now { gas: false, brake: true, keyboard_burnout: false, speed: Some(0.0), top: 50.0, engine_off: false, min_brake: 0.0 });
                assert!(out.own_brake_off);
                assert_eq!(out.brake, f32::from(level) / 100.0);
            }
            assert_eq!(t.limit, level);
        }
    }

    #[test]
    fn burnout_never_overrides_zero_or_a_known_moving_vehicle() {
        let mut t = Throttle::new(0);
        for speed in [Some(0.0), Some(-0.5), None] {
            let now = Now { gas: true, brake: true, keyboard_burnout: true, speed, top: 50.0, engine_off: false, min_brake: 0.0 };
            assert_eq!(t.out(now), Out { gas: Some(0.0), own_brake_off: true, ..Out::default() });
        }
        for level in [5, 25, 50, 60, 65, 95] {
            for speed in [Some(-2.0), Some(1.0), Some(20.0), Some(55.0)] {
                let now = Now { gas: true, brake: true, keyboard_burnout: true, speed, top: 50.0, engine_off: false, min_brake: 0.0 };
                assert_eq!(Throttle::new(level).out(now), Throttle::new(level).out(Now { keyboard_burnout: false, ..now }));
            }
            let now = Now { gas: true, brake: true, keyboard_burnout: false, speed: Some(0.0), top: 50.0, engine_off: false, min_brake: 0.0 };
            // A real controller brake or an analog keyboard must follow the existing path.
            assert_eq!(Throttle::new(level).out(now).gas, Some(f32::from(level) / 100.0));
        }
    }

    #[test]
    fn no_section_presses_deeper_than_its_percentage() {
        for level in (0..100).step_by(5) {
            for speed in -30..70 {
                let (most, speed) = (f32::from(level) / 100.0, speed as f32);
                assert!(at_speed(&cruise(level, 100), false, false, speed).gas.unwrap() <= most);
                if speed >= -STANDS {
                    assert!(at_speed(&Throttle::new(level), true, false, speed).gas.unwrap() <= most);
                }
                if speed < STANDS {
                    assert!(at_speed(&Throttle::new(level), false, true, speed).brake <= most || level == 0);
                }
            }
        }
    }

    #[test]
    fn the_engine_starts_at_any_limit() {
        let off = |mut t: Throttle, gas, brake, speed| t.out(Now { gas, brake, keyboard_burnout: false, speed, top: 50.0, engine_off: true, min_brake: 0.0 });
        for level in [0, 5, 50] {
            let t = Throttle::new(level);
            for speed in [None, Some(0.0)] {
                assert_eq!(off(t, true, false, speed), Out::default(), "the key is its own, whole");
                assert_eq!(off(t, false, true, speed), Out::default());
            }
            assert_eq!(off(t, false, false, Some(0.0)).gas, Some(0.0));
            assert_ne!(off(t, true, false, Some(20.0)), Out::default(), "rolling on, the limit is kept");
        }
        assert_eq!(at_speed(&Throttle::new(0), true, false, 0.0).gas, Some(0.0), "it runs: still 0");
    }

    #[test]
    fn a_gas_key_that_does_nothing_is_told() {
        let mut now = Instant::now();
        let mut s = Stuck::new();
        let after = |now: &mut Instant, ms| {
            *now += Duration::from_millis(ms);
            *now
        };
        assert_eq!(s.step(true, true, now), Tell::Show);
        assert_eq!(s.step(true, true, after(&mut now, 100)), Tell::Nothing);
        assert_eq!(s.step(true, false, after(&mut now, 100)), Tell::Nothing);
        assert_eq!(s.step(true, true, after(&mut now, 100)), Tell::Flash, "again");
        assert_eq!(s.step(true, true, after(&mut now, 2000)), Tell::Nothing, "once a press");
        s.step(true, false, after(&mut now, 10));
        assert_eq!(s.step(true, true, after(&mut now, 5000)), Tell::Show, "much later is no mashing");
        assert_eq!(s.step(true, true, after(&mut now, 900)), Tell::Flash, "held");
        assert_eq!(s.step(false, true, after(&mut now, 10)), Tell::Nothing);
    }

    #[test]
    fn the_next_tile_is_no_jump() {
        let (mut m, start) = (Meter::new(), Instant::now());
        // 36 m/s across x and y, 60 frames a second, for 10 s: a tile about every second.
        for frame in 0..600u32 {
            let time = frame as f32 / 60.0;
            let along = time * 36.0 * std::f32::consts::FRAC_1_SQRT_2;
            let within = |v: f32| v - (v / 32.0).round() * 32.0;
            let now = start + Duration::from_secs_f32(time);
            let way = std::f32::consts::FRAC_1_SQRT_2;
            let speed = m.step(1, [within(along), within(-along + 7.0), 3.0], [way, -way, 0.0], now);
            if frame > 5 {
                assert!((speed.unwrap() - 36.0).abs() < 0.2, "frame {frame}: {speed:?}");
            }
        }
    }

    #[test]
    fn the_meter_reads_both_ways_and_starts_over_elsewhere() {
        let mut m = Meter::new();
        let start = Instant::now();
        let mut now = start;
        let mut y = 0.0;
        let mut go = |m: &mut Meter, handle, by: f32| {
            now += Duration::from_millis(10);
            y += by;
            (m.step(handle, [5.0, y, 1.0], [0.0, 1.0, 0.0], now), now)
        };
        assert_eq!(go(&mut m, 1, 0.0).0, None);
        for _ in 0..30 {
            go(&mut m, 1, 0.2);
        }
        let (speed, _) = go(&mut m, 1, 0.2);
        assert!((speed.unwrap() - 20.0).abs() < 0.1, "{speed:?}");
        for _ in 0..30 {
            go(&mut m, 1, -0.05);
        }
        assert!((go(&mut m, 1, -0.05).0.unwrap() + 5.0).abs() < 0.1);
        assert_eq!(go(&mut m, 2, 0.0).0, None, "another vehicle");
        let mut m = Meter::new();
        m.step(1, [0.0; 3], [0.0, 1.0, 0.0], start);
        assert_eq!(m.step(1, [0.0, 0.0, 300.0], [0.0, 1.0, 0.0], start + Duration::from_millis(60)), None, "put elsewhere");
    }
}
