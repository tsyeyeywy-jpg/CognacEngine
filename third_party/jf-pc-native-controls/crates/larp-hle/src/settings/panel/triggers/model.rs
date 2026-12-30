//! A trigger of the trigger box: how its key, the wheel and the mouse become the trigger's depth.
//! Percent in the setup (what the box shows and saves), 0 to 1 out.

/// How the key works the trigger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// The wheel sets the depth, the key holds it there.
    Pin,
    /// Held, it climbs to the top of the range; let go, it falls to the bottom.
    Ramp,
    /// Held, the mouse up and down is the depth, kept between presses.
    Depth,
    /// Held, it taps between the bottom and the top of the range.
    Pulse,
}

impl Mode {
    pub(crate) const ALL: [Mode; 4] = [Mode::Pin, Mode::Ramp, Mode::Depth, Mode::Pulse];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Mode::Pin => "Pin",
            Mode::Ramp => "Ramp",
            Mode::Depth => "Depth",
            Mode::Pulse => "Pulse",
        }
    }

    pub(crate) fn parse(word: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.name().eq_ignore_ascii_case(word.trim()))
    }
}

/// What the player set for one trigger.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Setup {
    /// The box works this trigger (its key is the box's while it is open).
    pub on: bool,
    pub key: Option<u8>,
    /// The range, percent: the trigger never leaves it.
    pub min: u8,
    pub max: u8,
    /// Pin's depth, percent, inside the range.
    pub pin: u8,
    pub mode: Mode,
    /// A press turns it on and the next one off, in place of holding.
    pub latch: bool,
    /// Ramp: percent a second.
    pub speed: u16,
    /// Pulse: taps a second.
    pub rate: u8,
    /// Depth: mouse counts from the bottom of the range to its top.
    pub reach: u16,
}

pub(crate) const SPEEDS: (u16, u16) = (10, 500);
pub(crate) const RATES: (u8, u8) = (1, 20);
pub(crate) const REACHES: (u16, u16) = (50, 1000);

impl Setup {
    pub(crate) fn new(key: u8) -> Setup {
        Setup { on: true, key: Some(key), min: 0, max: 100, pin: 50, mode: Mode::Pin, latch: false, speed: 100, rate: 6, reach: 200 }
    }

    /// The range's bottom moved to `to`; the top and the pin keep to it.
    pub(crate) fn set_min(&mut self, to: i32) {
        self.min = to.clamp(0, 100) as u8;
        self.max = self.max.max(self.min);
        self.pin = self.pin.clamp(self.min, self.max);
    }

    pub(crate) fn set_max(&mut self, to: i32) {
        self.max = to.clamp(0, 100) as u8;
        self.min = self.min.min(self.max);
        self.pin = self.pin.clamp(self.min, self.max);
    }

    pub(crate) fn set_pin(&mut self, to: i32) {
        self.pin = to.clamp(i32::from(self.min), i32::from(self.max)) as u8;
    }

    /// The mode's own number a wheel notch at a time: Pin's depth, Ramp's speed, Pulse's rate, Depth's reach.
    pub(crate) fn nudge(&mut self, notches: i32, big: bool) {
        match self.mode {
            Mode::Pin => self.set_pin(i32::from(self.pin) + notches * if big { 5 } else { 1 }),
            Mode::Ramp => self.speed = (i32::from(self.speed) + notches * if big { 50 } else { 10 }).clamp(SPEEDS.0.into(), SPEEDS.1.into()) as u16,
            Mode::Pulse => self.rate = (i32::from(self.rate) + notches).clamp(RATES.0.into(), RATES.1.into()) as u8,
            Mode::Depth => self.reach = (i32::from(self.reach) + notches * if big { 100 } else { 25 }).clamp(REACHES.0.into(), REACHES.1.into()) as u16,
        }
    }

    /// The other trigger's settings, with this one's own key and box.
    pub(crate) fn mirrored(&self, other: &Setup) -> Setup {
        Setup { on: self.on, key: self.key, ..other.clone() }
    }

    /// The mode's number as the box shows it.
    pub(crate) fn number(&self) -> String {
        match self.mode {
            Mode::Pin => "Step 1% (Shift 5%)".to_owned(),
            Mode::Ramp => format!("Speed {}% / s", self.speed),
            Mode::Pulse => format!("Rate {} / s", self.rate),
            Mode::Depth => format!("Reach {}", self.reach),
        }
    }

    /// What the mode does, short.
    pub(crate) fn hint(&self) -> &'static str {
        match (self.mode, self.latch) {
            (Mode::Pin, false) => "hold to pin",
            (Mode::Pin, true) => "click to pin",
            (Mode::Ramp, false) => "hold to climb",
            (Mode::Ramp, true) => "click to climb",
            (Mode::Depth, false) => "hold + move",
            (Mode::Depth, true) => "click, then move",
            (Mode::Pulse, false) => "hold to tap",
            (Mode::Pulse, true) => "click to tap",
        }
    }

    pub(crate) fn lo(&self) -> f32 {
        f32::from(self.min) / 100.0
    }

    pub(crate) fn hi(&self) -> f32 {
        f32::from(self.max.max(self.min)) / 100.0
    }
}

/// A trigger as it runs.
#[derive(Clone, Debug, Default)]
pub(crate) struct Run {
    /// Ramp's and Depth's depth, 0 to 1.
    value: f32,
    latched: bool,
    was: bool,
    /// Pulse: where in a tap, 0 to 1.
    phase: f32,
}

impl Run {
    /// A step of `dt` seconds with the key `held` and the mouse moved `dy` counts (down positive):
    /// the depth, 0 to 1, inside the range.
    pub(crate) fn step(&mut self, s: &Setup, held: bool, dy: f32, dt: f32) -> f32 {
        let (lo, hi) = (s.lo(), s.hi());
        let pressed = held && !self.was;
        self.was = held;
        if !s.latch {
            self.latched = false;
        } else if pressed {
            self.latched = !self.latched;
        }
        let active = if s.latch { self.latched } else { held };
        self.value = self.value.clamp(lo, hi);
        let out = match s.mode {
            Mode::Pin if active => f32::from(s.pin) / 100.0,
            Mode::Ramp => {
                let by = f32::from(s.speed) / 100.0 * dt;
                self.value = (self.value + if active { by } else { -by }).clamp(lo, hi);
                self.value
            }
            Mode::Depth if active => {
                self.value = (self.value - dy / f32::from(s.reach.max(1)) * (hi - lo).max(0.01)).clamp(lo, hi);
                self.value
            }
            Mode::Pulse if active => {
                let was = self.phase;
                self.phase = (self.phase + dt * f32::from(s.rate)).fract();
                // The first frame of a press is a tap's start.
                if was < 0.5 { hi } else { lo }
            }
            _ => {
                self.phase = 0.0;
                lo
            }
        };
        out.clamp(lo, hi)
    }

    /// The box was closed: nothing is held, nothing latched.
    pub(crate) fn reset(&mut self) {
        (self.latched, self.was, self.phase) = (false, false, 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    #[test]
    fn pin_holds_the_pin_while_held_and_the_bottom_of_the_range_when_let_go() {
        let mut s = Setup::new(1);
        (s.min, s.max, s.pin) = (22, 38, 30);
        let mut r = Run::default();
        assert_eq!(r.step(&s, false, 0.0, DT), 0.22);
        assert_eq!(r.step(&s, true, 0.0, DT), 0.30);
        assert_eq!(r.step(&s, false, 0.0, DT), 0.22);
    }

    #[test]
    fn latch_turns_on_with_one_press_and_off_with_the_next() {
        let mut s = Setup::new(1);
        (s.latch, s.pin) = (true, 60);
        let mut r = Run::default();
        assert_eq!(r.step(&s, true, 0.0, DT), 0.6);
        assert_eq!(r.step(&s, false, 0.0, DT), 0.6);
        assert_eq!(r.step(&s, true, 0.0, DT), 0.0);
        assert_eq!(r.step(&s, false, 0.0, DT), 0.0);
    }

    #[test]
    fn ramp_climbs_at_its_speed_and_stops_at_the_top() {
        let mut s = Setup::new(1);
        (s.mode, s.speed, s.max) = (Mode::Ramp, 100, 80);
        let mut r = Run::default();
        let half = (0..30).map(|_| r.step(&s, true, 0.0, DT)).last().unwrap();
        assert!((half - 0.5).abs() < 0.01, "{half}");
        let top = (0..60).map(|_| r.step(&s, true, 0.0, DT)).last().unwrap();
        assert_eq!(top, 0.8);
        let down = (0..60).map(|_| r.step(&s, false, 0.0, DT)).last().unwrap();
        assert_eq!(down, 0.0);
    }

    #[test]
    fn depth_follows_the_mouse_up_and_is_kept_between_presses() {
        let mut s = Setup::new(1);
        (s.mode, s.reach) = (Mode::Depth, 200);
        let mut r = Run::default();
        assert_eq!(r.step(&s, false, -500.0, DT), 0.0, "not held: the mouse does nothing");
        assert!((r.step(&s, true, -100.0, DT) - 0.5).abs() < 1e-6);
        assert_eq!(r.step(&s, false, 0.0, DT), 0.0);
        assert!((r.step(&s, true, 0.0, DT) - 0.5).abs() < 1e-6, "kept");
        assert_eq!(r.step(&s, true, -1000.0, DT), 1.0, "no further than the top");
    }

    #[test]
    fn pulse_taps_between_the_bottom_and_the_top_at_its_rate() {
        let mut s = Setup::new(1);
        (s.mode, s.rate, s.min, s.max) = (Mode::Pulse, 6, 10, 90);
        let mut r = Run::default();
        let second: Vec<f32> = (0..60).map(|_| r.step(&s, true, 0.0, DT)).collect();
        let taps = second.windows(2).filter(|w| w[0] == 0.1 && w[1] == 0.9).count() + 1;
        assert_eq!(second[0], 0.9);
        assert_eq!(taps, 6);
        assert_eq!(r.step(&s, false, 0.0, DT), 0.1);
    }

    #[test]
    fn the_range_keeps_the_pin_and_its_ends_in_order() {
        let mut s = Setup::new(1);
        s.set_pin(70);
        s.set_max(40);
        assert_eq!((s.min, s.max, s.pin), (0, 40, 40));
        s.set_min(60);
        assert_eq!((s.min, s.max, s.pin), (60, 60, 60));
        s.nudge(-3, false);
        assert_eq!(s.pin, 60, "the pin stays in the range");
    }

    #[test]
    fn a_mirror_keeps_its_own_key_and_box() {
        let a = Setup { mode: Mode::Ramp, min: 20, ..Setup::new(1) };
        let b = Setup { on: false, ..Setup::new(2) };
        let m = b.mirrored(&a);
        assert_eq!((m.on, m.key, m.mode, m.min), (false, Some(2), Mode::Ramp, 20));
    }
}
