use super::*;

const MS: Duration = Duration::from_millis(1);
const S: Duration = Duration::from_secs(1);

/// The title's clock as its update has it (+0x15120b0, +0x10344a0), which
/// must not go back.
#[derive(Clone)]
struct Title {
    timer: u32,
    began: u32,
    into: u32,
    minute_ms: u32,
    scale: f32,
    factor: f32,
    /// Minutes since some midnight, and the seconds of the minute.
    minutes: u32,
    seconds: u32,
    paused: bool,
}

impl Title {
    fn at(hour: u32, minute: u32) -> Title {
        // Near the timer's end, so that it goes round in the tests.
        let timer = u32::MAX - 20_000;
        Title {
            timer,
            began: timer - 1234,
            into: 1234,
            minute_ms: 5000,
            scale: 1.0,
            factor: 1.0,
            minutes: hour * 60 + minute,
            seconds: 14,
            paused: false,
        }
    }

    /// With this factor of the title's day, and so far into the minute.
    fn with(mut self, scale: f32, into: u32) -> Title {
        self.scale = scale;
        self.began = self.timer.wrapping_sub(into);
        self.into = into;
        self.seconds = (into as f32 * 60.0 / self.now() as f32) as u32;
        self
    }

    fn pace(&self) -> Pace {
        Pace {
            minute: self.minutes % DAY,
            timer: self.timer,
            into: self.timer.wrapping_sub(self.began),
            minute_ms: self.minute_ms,
            raw: false,
            scale: self.scale,
            factor: self.factor,
            held: self.minute_ms != 5000 || self.paused,
        }
    }

    /// The real milliseconds a game minute takes now.
    fn now(&self) -> u32 {
        self.pace().with(self.factor)
    }

    fn take(&mut self, turn: Turn) {
        match turn {
            Turn::Nothing => {}
            Turn::On(ms) => self.began = self.began.wrapping_sub(ms),
            Turn::Pace { factor, into } => {
                self.factor = factor;
                self.began = self.timer.wrapping_sub(into);
                self.into = into;
            }
        }
    }

    /// The clock's update `ms` later; the game seconds it has gone on.
    fn update(&mut self, ms: u32) -> u32 {
        self.timer = self.timer.wrapping_add(ms);
        if self.paused {
            self.began = self.timer.wrapping_sub(self.into);
            return 0;
        }
        let pace = self.now();
        assert_ne!(pace, 0);
        let before = self.minutes * 60 + self.seconds;
        while self.timer.wrapping_sub(self.began) >= pace {
            self.minutes += 1;
            self.began = self.began.wrapping_add(pace);
        }
        self.into = self.timer.wrapping_sub(self.began);
        self.seconds = (self.into as f32 * 60.0 / pace as f32) as u32;
        let after = self.minutes * 60 + self.seconds;
        assert!(after >= before, "the clock went back from {before} to {after} s");
        after - before
    }
}

const PLAY: World = World { mission: false, preset: false, away: false };
const MISSION_ON: World = World { mission: true, ..PLAY };
const PRESET_UP: World = World { preset: true, ..PLAY };
const AWAY: World = World { away: true, ..PLAY };

/// A plan that has found everything calm for long enough, and the time then.
fn calm_plan(title: &Title) -> (TimePlan, Instant) {
    let mut plan = TimePlan::new();
    let start = Instant::now();
    assert_eq!(plan.decide(start, None, &title.pace(), &PLAY, false), Turn::Nothing);
    (plan, start + SETTLE)
}

/// What the hook does each frame of `frame` ms, for `length`: a look at every
/// frame while the clock moves, else every [`POLL`]; after each frame, `seen`
/// gets the plan, the clock and the game seconds of the frame.
fn run(
    (plan, title, now): (&mut TimePlan, &mut Title, &mut Instant),
    want: Option<Time>,
    frame: u32,
    length: Duration,
    mut seen: impl FnMut(&TimePlan, &Title, u32) -> bool,
) {
    let (end, mut next) = (*now + length, *now);
    while *now < end {
        if *now >= next {
            let turn = plan.decide(*now, want, &title.pace(), &PLAY, false);
            title.take(turn);
            next = if matches!(plan.phase, Phase::Moving(_)) { *now } else { *now + POLL };
        }
        let step = title.update(frame);
        *now += MS * frame;
        if !seen(plan, title, step) {
            return;
        }
    }
}

#[test]
fn an_options_value_is_one_of_its_choices_or_nothing() {
    for (value, kept) in [(None, 0), (Some(-1.0), 0), (Some(0.0), 0), (Some(6.0), 0), (Some(f64::NAN), 0), (Some(1.0), 1), (Some(5.0), 5)] {
        assert_eq!(choice(value), kept, "{value:?}");
    }
    assert_eq!((Weather::of(0), Weather::of(1), Weather::of(5), Weather::of(6)), (None, Some(Weather::Clear), Some(Weather::Overcast), None));
    assert_eq!((Time::of(0), Time::of(1), Time::of(5), Time::of(6)), (None, Some(Time::Morning), Some(Time::Cycle), None));
}

#[test]
fn the_parts_of_the_day_hold_their_hour_and_leave_the_others_alone() {
    let parts: Vec<Part> = Time::ALL.iter().filter_map(|t| t.part()).collect();
    assert_eq!(parts.len(), 4);
    for (i, part) in parts.iter().enumerate() {
        assert!(part.has(part.at, ROOM) && part.has(part.from, ROOM) && !part.has(part.until, 0), "{part:?}");
        assert!(part.has((part.until + DAY - 1) % DAY, 0) && !part.has((part.until + DAY - 1) % DAY, ROOM), "{part:?}");
        assert_eq!((part.left(part.at), part.left((part.at + 1) % DAY), part.left(part.at - 1)), (0, DAY - 1, 1));
        for minute in 0..DAY {
            let others = parts.iter().enumerate().filter(|(j, p)| *j != i && p.has(minute, 0)).count();
            assert!(!part.has(minute, 0) || others == 0, "{minute} is in two parts");
        }
    }
    // The night goes past midnight.
    let night = Time::Night.part().unwrap();
    assert!(night.has(0, ROOM) && night.has(4 * 60 + 59, 0) && !night.has(12 * 60, 0));
}

#[test]
fn a_minute_takes_what_it_is_to_take_at_every_hour_of_the_titles_day() {
    let mut pace = Title::at(12, 0).pace();
    for scale in [0.1f32, 0.37, 0.5, 1.0, 1.3, 2.0, 3.7, 12.0] {
        pace.scale = scale;
        for ms in (1..=HELD_MS).step_by(7).chain([HELD_MS, CYCLE_MS]) {
            assert_eq!(pace.with(pace.factor_for(ms)), ms, "scale {scale}");
        }
    }
    // As the title: the milliseconds themselves without the factors, and no
    // pace at all at a factor of nothing.
    assert_eq!((pace.with(0.0), pace.with(-1.0)), (0, 0));
    pace.raw = true;
    assert_eq!(pace.with(0.0), 5000);
}

#[test]
fn the_clocks_seconds_stay_where_they_are_when_the_pace_changes() {
    for scale in [0.5f32, 1.0, 1.3] {
        for into in (0..3840).step_by(13) {
            let mut title = Title::at(12, 0).with(scale, into);
            let before = title.clone();
            for ms in [HELD_MS, CYCLE_MS, title.now()] {
                let pace = title.pace();
                let factor = if ms == before.now() { 1.0 } else { pace.factor_for(ms) };
                title.take(pace.change(factor, ms));
                assert_eq!(title.now(), ms);
                // `update` says itself that it does not go back.
                title.update(0);
                assert!(title.minutes * 60 + title.seconds - before.minutes * 60 - before.seconds <= 1, "{into} ms, to {ms}");
            }
        }
    }
}

#[test]
fn the_clock_runs_on_to_the_hour_and_then_almost_stands() {
    for time in [Time::Morning, Time::Day, Time::Evening, Time::Night] {
        let part = time.part().unwrap();
        for start in (0..DAY).step_by(37) {
            for (frame, scale) in [(4, 1.0f32), (17, 1.0), (17, 2.5), (17, 0.6), (33, 1.0), (40, 2.5), (33, 6.0), (70, 1.0)] {
                let what = format!("{time:?} from {start}, {frame} ms a frame, scale {scale}");
                let mut title = Title::at(start / 60, start % 60).with(scale, 700);
                let own = 1000.0 / title.now() as f32;
                let (mut plan, mut now) = calm_plan(&title);
                let (began, from) = (now, title.minutes);
                let inside = part.has(start, ROOM);
                run((&mut plan, &mut title, &mut now), Some(time), frame, S * 300, |plan, title, step| {
                    // Never a jump by the title's own measure (+0x3565e20).
                    assert!(step as f32 * scale <= 150.0, "{what}: {step} game seconds in one frame");
                    // The title's pace is let be on the way.
                    let there = plan.phase == Phase::There(time);
                    assert!(there || title.factor == 1.0, "{what}");
                    !there
                });
                assert_eq!(plan.phase, Phase::There(time), "{what}");
                assert!(part.has(title.minutes % DAY, ROOM), "{what}: at {}", title.minutes % DAY);
                let took = now - began;
                if inside {
                    assert!(took <= MS * 2 * frame && title.minutes <= from + 1, "{what}");
                } else {
                    assert!(title.minutes - from <= part.left(start) + 1, "{what}: {} minutes", title.minutes - from);
                    // As quick as the two limits let it, but for some seconds
                    // of its gentle beginning and end.
                    let most = FASTEST.min(MOST_A_FRAME / (60.0 * scale) * 1000.0 / frame as f32 - own);
                    assert!(took.as_secs_f32() <= part.left(start) as f32 / most + 8.0, "{what}: {took:?}");
                }
                // Then a game minute takes a real one.
                assert_eq!(title.now(), HELD_MS, "{what}");
                let minutes = title.minutes;
                run((&mut plan, &mut title, &mut now), Some(time), frame, S * 120, |_, _, _| true);
                assert!((1..=3).contains(&(title.minutes - minutes)), "{what}: {}", title.minutes - minutes);
            }
        }
    }
}

#[test]
fn the_way_begins_and_ends_gently() {
    let mut title = Title::at(8, 0);
    let (mut plan, mut now) = calm_plan(&title);
    let mut steps = Vec::new();
    run((&mut plan, &mut title, &mut now), Some(Time::Evening), 17, S * 60, |plan, _, step| {
        steps.push(step);
        matches!(plan.phase, Phase::Moving(_))
    });
    let most = *steps.iter().max().unwrap();
    assert!((100..=125).contains(&most), "{most}");
    // Nothing to see in the first and the last tenth of a second, and no
    // frame much quicker than the one before.
    assert!(steps[..6].iter().all(|s| *s <= 2) && steps[steps.len() - 6..].iter().all(|s| *s <= 4), "{steps:?}");
    assert!(steps.windows(2).all(|s| s[1] <= s[0] + s[0] / 4 + 3), "{steps:?}");
}

#[test]
fn a_stall_on_the_way_is_no_jump() {
    // From eleven o'clock round to the next morning.
    let mut title = Title::at(11, 0).with(2.5, 0);
    let (mut plan, mut now) = calm_plan(&title);
    let mut frames = 0;
    while plan.phase != Phase::There(Time::Morning) {
        let turn = plan.decide(now, Some(Time::Morning), &title.pace(), &PLAY, false);
        title.take(turn);
        let frame = if frames % 20 == 19 { 200 } else { 16 };
        let step = title.update(frame);
        assert!(step as f32 * title.scale <= 150.0, "{step} game seconds in one frame");
        now += MS * frame;
        frames += 1;
        assert!(frames < 20_000);
    }
    assert!((DAY + 7 * 60..DAY + 7 * 60 + 3).contains(&title.minutes), "{}", title.minutes);
}

#[test]
fn the_cycle_takes_a_day_in_twenty_four_minutes() {
    let mut title = Title::at(22, 50);
    let (mut plan, mut now) = calm_plan(&title);
    let from = title.minutes;
    run((&mut plan, &mut title, &mut now), Some(Time::Cycle), 17, S * 24 * 60, |_, _, step| {
        assert!(step <= 60);
        true
    });
    assert!((DAY - 3..=DAY + 3).contains(&(title.minutes - from)), "{}", title.minutes - from);
    assert_eq!(title.now(), CYCLE_MS);
}

#[test]
fn the_hour_is_held_at_whatever_pace_the_titles_day_has() {
    let mut title = Title::at(12, 0);
    let (mut plan, mut now) = calm_plan(&title);
    run((&mut plan, &mut title, &mut now), Some(Time::Day), 17, S * 10, |_, _, _| true);
    title.scale = 2.5;
    assert_eq!(title.now(), 24_000);
    run((&mut plan, &mut title, &mut now), Some(Time::Day), 17, S * 10, |_, _, _| true);
    assert_eq!((title.now(), plan.phase), (HELD_MS, Phase::There(Time::Day)));
}

#[test]
fn when_its_part_of_the_day_is_over_the_clock_goes_round() {
    let mut title = Title::at(16, 59);
    let (mut plan, mut now) = calm_plan(&title);
    plan.phase = Phase::There(Time::Day);
    let mut round = false;
    run((&mut plan, &mut title, &mut now), Some(Time::Day), 17, S * 240, |plan, _, _| {
        round |= matches!(plan.phase, Phase::Moving(_));
        true
    });
    assert!(round);
    assert_eq!((plan.phase, title.minutes / DAY), (Phase::There(Time::Day), 1));
    assert!((12 * 60..12 * 60 + 5).contains(&(title.minutes % DAY)));
}

#[test]
fn a_mission_a_preset_and_a_script_get_the_titles_own_pace_back() {
    for (world, script) in [(MISSION_ON, false), (PRESET_UP, false), (PLAY, true)] {
        let mut title = Title::at(19, 0);
        let (mut plan, mut now) = calm_plan(&title);
        run((&mut plan, &mut title, &mut now), Some(Time::Evening), 17, S * 50, |_, _, _| true);
        assert_eq!(title.now(), HELD_MS);
        title.paused = script;
        title.update(17);
        let minutes = title.minutes;
        let turn = plan.decide(now, Some(Time::Evening), &title.pace(), &world, false);
        title.take(turn);
        assert_eq!((title.factor, plan.phase, plan.wrote), (1.0, Phase::Own, None));
        title.update(17);
        title.paused = false;
        title.update(17);
        assert!(title.minutes <= minutes + 1, "{world:?}: the slow minute was counted as many");
        // Nothing more while it lasts, nor for half a minute after.
        title.paused = script;
        assert_eq!(plan.decide(now + S * 60, Some(Time::Evening), &title.pace(), &world, false), Turn::Nothing);
        title.paused = false;
        now += S * 70;
        assert_eq!(plan.decide(now, Some(Time::Evening), &title.pace(), &PLAY, false), Turn::Nothing);
        assert_eq!(plan.decide(now + SETTLE - MS, Some(Time::Evening), &title.pace(), &PLAY, false), Turn::Nothing);
        assert!(matches!(plan.decide(now + SETTLE, Some(Time::Evening), &title.pace(), &PLAY, false), Turn::Pace { .. }));
    }
}

#[test]
fn on_the_way_anything_else_lets_the_clock_be_at_once() {
    for (world, want) in [(MISSION_ON, Some(Time::Night)), (PRESET_UP, Some(Time::Night)), (AWAY, Some(Time::Night)), (PLAY, None)] {
        let mut title = Title::at(9, 0);
        let (mut plan, mut now) = calm_plan(&title);
        run((&mut plan, &mut title, &mut now), Some(Time::Night), 17, S * 3, |_, _, _| true);
        assert!(matches!(plan.phase, Phase::Moving(_)));
        assert_eq!(plan.decide(now, want, &title.pace(), &world, false), Turn::Nothing);
        assert_eq!((plan.phase, title.factor), (Phase::Own, 1.0));
        // The clock just goes on, at the title's pace.
        let minutes = title.minutes;
        for _ in 0..600 {
            title.update(17);
        }
        assert!(title.minutes - minutes <= 3 + 2, "{}", title.minutes - minutes);
    }
}

#[test]
fn another_time_is_gone_to_from_the_one_there_is() {
    let mut title = Title::at(12, 0);
    let (mut plan, mut now) = calm_plan(&title);
    run((&mut plan, &mut title, &mut now), Some(Time::Day), 17, S * 40, |_, _, _| true);
    assert_eq!(title.now(), HELD_MS);
    // Not while the weather is changing; what is held is let go meanwhile.
    let turn = plan.decide(now, Some(Time::Night), &title.pace(), &PLAY, true);
    title.take(turn);
    assert_eq!((plan.phase, title.factor), (Phase::Own, 1.0));
    run((&mut plan, &mut title, &mut now), Some(Time::Night), 17, S * 20, |_, _, _| true);
    assert_eq!((plan.phase, title.now()), (Phase::There(Time::Night), HELD_MS));
    // From one that is held to the cycle at once, and to nothing.
    let turn = plan.decide(now, Some(Time::Cycle), &title.pace(), &PLAY, false);
    title.take(turn);
    assert_eq!(title.now(), CYCLE_MS);
    let turn = plan.decide(now, None, &title.pace(), &PLAY, false);
    title.take(turn);
    assert_eq!((title.factor, plan.phase), (1.0, Phase::Own));
}

#[test]
fn a_changing_weather_does_not_let_go_of_an_hour_that_is_there() {
    let title = Title::at(12, 0);
    let (mut plan, now) = calm_plan(&title);
    assert_eq!(plan.decide(now, Some(Time::Day), &title.pace(), &PLAY, true), Turn::Nothing);
    assert_eq!(plan.phase, Phase::Own);
    assert!(matches!(plan.decide(now, Some(Time::Day), &title.pace(), &PLAY, false), Turn::Pace { .. }));
    let mut held = title.pace();
    held.factor = plan.wrote.unwrap();
    assert_eq!(plan.decide(now, Some(Time::Day), &held, &PLAY, true), Turn::Nothing);
    assert_eq!(plan.phase, Phase::There(Time::Day));
}

#[test]
fn a_session_that_begins_and_another_programs_factor_are_let_alone() {
    let mut title = Title::at(19, 0);
    let (mut plan, mut now) = calm_plan(&title);
    run((&mut plan, &mut title, &mut now), Some(Time::Evening), 17, S * 10, |_, _, _| true);
    // The title sets its 1 when a session starts.
    let mut title = Title::at(8, 0);
    assert_eq!(plan.decide(now, Some(Time::Evening), &title.pace(), &PLAY, false), Turn::Nothing);
    assert_eq!((plan.phase, plan.wrote), (Phase::Own, None));
    assert_eq!(plan.decide(now + MS, Some(Time::Evening), &title.pace(), &PLAY, false), Turn::Nothing);
    // Half a minute of calm later it goes on as ever.
    plan.decide(now + MS + SETTLE, Some(Time::Evening), &title.pace(), &PLAY, false);
    assert!(matches!(plan.phase, Phase::Moving(_)));
    // Somebody else's factor is never written over.
    title.factor = 0.25;
    for later in 0..100 {
        assert_eq!(plan.decide(now + later * SETTLE, Some(Time::Evening), &title.pace(), &PLAY, false), Turn::Nothing);
        assert_eq!((plan.phase, plan.wrote), (Phase::Own, None));
    }
}

#[test]
fn without_a_clock_nothing_is_begun_and_what_was_written_is_taken_back() {
    let title = Title::at(19, 0);
    let (mut plan, now) = calm_plan(&title);
    let breaks: [fn(&mut Pace); 5] = [
        |p| p.minute = DAY,
        |p| p.scale = 0.0,
        |p| p.scale = f32::NAN,
        |p| p.scale = 1.0e9,
        |p| p.minute_ms = 0,
    ];
    for break_it in breaks {
        let mut pace = title.pace();
        break_it(&mut pace);
        assert_eq!(plan.decide(now, Some(Time::Cycle), &pace, &PLAY, false), Turn::Nothing);
        assert_eq!(plan.phase, Phase::Own);
        (plan.wrote, plan.phase, pace.factor) = (Some(0.5), Phase::There(Time::Cycle), 0.5);
        assert!(matches!(plan.decide(now, Some(Time::Cycle), &pace, &PLAY, false), Turn::Pace { factor: 1.0, into } if into < 5000));
        assert_eq!((plan.wrote, plan.phase), (None, Phase::Own));
    }
}

#[test]
fn a_clock_that_does_not_go_is_not_given_more_and_more() {
    let mut title = Title::at(9, 0);
    let (mut plan, mut now) = calm_plan(&title);
    run((&mut plan, &mut title, &mut now), Some(Time::Night), 17, S * 3, |_, _, _| true);
    // The title's clock is not updated any more, the hook goes on.
    let began = now;
    while matches!(plan.phase, Phase::Moving(_)) {
        let turn = plan.decide(now, Some(Time::Night), &title.pace(), &PLAY, false);
        title.take(turn);
        now += MS * 17;
        assert!(now - began < MOST_STILL + S);
    }
    assert_eq!((plan.phase, title.factor), (Phase::Own, 1.0));
    let minutes = title.minutes;
    title.update(17);
    assert!(title.minutes - minutes <= 3, "{} minutes at once", title.minutes - minutes);
}

#[test]
fn nothing_is_begun_before_half_a_minute_of_play() {
    let (title, mut plan, start) = (Title::at(9, 0), TimePlan::new(), Instant::now());
    for (at, world) in [(0, AWAY), (10, PLAY), (39, PLAY), (40, AWAY), (41, PLAY), (70, PLAY)] {
        assert_eq!(plan.decide(start + S * at, Some(Time::Night), &title.pace(), &world, false), Turn::Nothing, "{at} s");
        assert_eq!(plan.phase, Phase::Own);
    }
    plan.decide(start + S * 71, Some(Time::Night), &title.pace(), &PLAY, false);
    assert!(matches!(plan.phase, Phase::Moving(_)));
}

#[test]
fn what_keeps_a_choice_waiting_is_told_once_after_a_minute() {
    let (mut waits, now) = (Waits(None), Instant::now());
    let mission = (MISSION_ON, FREE, false);
    let script = (PLAY, Sky { forced: 3, ..FREE }, false);
    let mut at = |s: u32, why| waits.look(why, now + S * s);
    assert!(!at(0, Some(mission)) && !at(59, Some(mission)));
    assert!(at(60, Some(mission)) && !at(63, Some(mission)) && !at(500, Some(mission)));
    // Something else in the way: a minute from there.
    assert!(!at(503, Some(script)) && !at(562, Some(script)) && at(563, Some(script)));
    // Nothing waits any more, then something does again.
    assert!(!at(566, None) && !at(569, Some(script)) && at(629, Some(script)));
}

/// Missions, presets, cutscenes, scripts that pause, slow or set the clock, new
/// sessions, stalls and the player at random, against the title's arithmetic:
/// nothing is written while somebody else has the clock but its own pace, no
/// frame is a jump, and once all is quiet the clock is at the hour chosen and
/// almost stands, or with none chosen has the title's own pace.
#[test]
fn whatever_the_others_do_the_clock_is_at_the_chosen_hour_or_the_titles_in_the_end() {
    const RUNS: u32 = 100;
    const FRAMES: u32 = 60_000;
    const QUIET_FROM: u32 = 54_000;
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    let (mut ways, mut arrivals, mut let_go) = (0, 0, 0);
    for run in 0..RUNS {
        let mut title = Title::at(random.below(24), random.below(60));
        let (mut plan, mut now, mut next) = (TimePlan::new(), Instant::now(), None);
        let (mut want, mut world, mut busy, mut until) = (None, PLAY, false, 0);
        for frame in 0..FRAMES {
            let event = if frame >= QUIET_FROM || random.below(1000) != 0 { u32::MAX } else { random.below(12) };
            if (4..=9).contains(&event) {
                // For up to twenty seconds.
                until = frame + 1 + random.below(500);
            }
            match event {
                0..=3 => want = Time::of(random.below(6) as u8),
                4 => world.mission = true,
                5 => world.preset = true,
                6 => world.away = true,
                7 => busy = true,
                8 => title.paused = true,
                9 => title.minute_ms = 20_000,
                10 | 11 => {
                    // A script sets the time, or a session begins.
                    (title.minutes, title.began, title.into) = (random.below(9 * DAY), title.timer, 0);
                    if event == 11 {
                        (title.factor, title.minute_ms, title.paused) = (1.0, 5000, false);
                    }
                }
                _ => {}
            }
            let over = frame == until;
            if over {
                (world, busy, title.paused, title.minute_ms) = (PLAY, false, false, 5000);
            }
            // The title's day has quicker and slower hours.
            title.scale = [1.0, 1.3, 0.7, 2.0][(title.minutes / 360 % 4) as usize];
            title.seconds = (title.into as f32 * 60.0 / title.now() as f32) as u32;

            if next.is_none_or(|next| now >= next) {
                let (pace, before) = (title.pace(), plan.phase);
                let turn = plan.decide(now, want, &pace, &world, busy);
                title.take(turn);
                let at = format!("run {run} frame {frame}: {world:?} {want:?} {pace:?} {turn:?} {plan:?}");
                if matches!(turn, Turn::On(_)) {
                    assert!(world.calm() && !pace.held && want.is_some(), "{at}");
                }
                if world.mission || world.preset || pace.held || want.is_none() {
                    assert!(plan.phase == Phase::Own && title.factor == 1.0, "{at}");
                }
                let moves = matches!(plan.phase, Phase::Moving(_));
                ways += u32::from(moves && !matches!(before, Phase::Moving(_)));
                arrivals += u32::from(matches!((before, plan.phase), (Phase::Moving(_), Phase::There(_))));
                let_go += u32::from(before != Phase::Own && plan.phase == Phase::Own);
                next = Some(if moves { now } else { now + POLL });
            }
            let ms = if random.below(200) == 0 { 300 } else { 40 };
            let step = title.update(ms);
            // After a slower pace of a script's the minute that is on is more.
            assert!(over || step as f32 * title.scale <= 150.0, "run {run} frame {frame}: {step} s, {plan:?}");
            now += MS * ms;
        }
        let turn = plan.decide(now, want, &title.pace(), &PLAY, false);
        title.take(turn);
        match want {
            None => assert!(plan.phase == Phase::Own && title.factor == 1.0, "run {run}: {plan:?}"),
            Some(time) => {
                assert_eq!((plan.phase, title.now()), (Phase::There(time), time.minute_ms()), "run {run}: {:?}", title.pace());
                assert!(time.part().is_none_or(|part| part.has(title.minutes % DAY, 0)), "run {run}: {:?}", title.pace());
            }
        }
    }
    // All of it did happen.
    let counts = format!("{ways} {arrivals} {let_go}");
    assert!(ways > 3 * RUNS && arrivals > 2 * RUNS && let_go > 3 * RUNS, "{counts}");
    println!("{counts}");
}

const FREE: Sky = Sky { forced: -1, over: -1, kept: false, from: -1, laid: -1, frozen: false, handing: false };
const RAIN: i32 = 5;
const FOG: i32 = 7;

/// As [`ask`] leaves the plan and the title when the title took it.
fn asked(plan: &mut WeatherPlan, sky: &mut Sky, weather: Weather, kind: i32) {
    plan.asked(Asked { weather, kind });
    (sky.over, sky.kept) = (kind, true);
}

/// As the title ends a timed change whose weather is kept.
fn changed(sky: &mut Sky) {
    (sky.forced, sky.over) = (sky.over, -1);
}

/// A plan whose rain the title has come to, and the time then.
fn raining() -> (WeatherPlan, Sky, Instant) {
    let (mut plan, mut sky, now) = (WeatherPlan::new(), FREE, Instant::now());
    assert_eq!(plan.decide(now, Some(Weather::Rain), &sky, &PLAY), Step::Nothing);
    assert_eq!(plan.decide(now + SETTLE, Some(Weather::Rain), &sky, &PLAY), Step::Ask(Weather::Rain));
    asked(&mut plan, &mut sky, Weather::Rain, RAIN);
    assert_eq!(plan.stands(), STANDS_MOVES);
    assert_eq!(plan.decide(now + SETTLE + POLL, Some(Weather::Rain), &sky, &PLAY), Step::Nothing);
    changed(&mut sky);
    assert_eq!(plan.decide(now + 2 * SETTLE, Some(Weather::Rain), &sky, &PLAY), Step::Nothing);
    assert!(plan.has_it() && plan.stands() == STANDS_THERE);
    (plan, sky, now + 2 * SETTLE)
}

#[test]
fn a_weather_is_asked_for_after_half_a_minute_of_calm_and_once() {
    raining();
    // Not while somebody else has the weather, nor right after.
    let held = [
        Sky { forced: 3, ..FREE },
        Sky { over: 3, ..FREE },
        Sky { from: 3, ..FREE },
        Sky { laid: 3, ..FREE },
        Sky { frozen: true, ..FREE },
        Sky { handing: true, ..FREE },
    ];
    for (sky, world) in held.into_iter().map(|s| (s, PLAY)).chain([MISSION_ON, PRESET_UP, AWAY].map(|w| (FREE, w))) {
        let (mut plan, now) = (WeatherPlan::new(), Instant::now());
        for at in 0..100 {
            assert_eq!(plan.decide(now + at * POLL, Some(Weather::Rain), &sky, &world), Step::Nothing, "{sky:?} {world:?}");
        }
        let free = now + 100 * POLL;
        assert_eq!(plan.decide(free, Some(Weather::Rain), &FREE, &PLAY), Step::Nothing);
        assert_eq!(plan.decide(free + SETTLE - MS, Some(Weather::Rain), &FREE, &PLAY), Step::Nothing);
        assert_eq!(plan.stands(), STANDS_WAITS);
        assert_eq!(plan.decide(free + SETTLE, Some(Weather::Rain), &FREE, &PLAY), Step::Ask(Weather::Rain));
    }
}

#[test]
fn with_nothing_chosen_nothing_is_asked_for() {
    let (mut plan, now) = (WeatherPlan::new(), Instant::now());
    for at in 0..100 {
        for sky in [FREE, Sky { forced: 3, ..FREE }, Sky { over: 3, ..FREE }] {
            assert_eq!(plan.decide(now + at * POLL, None, &sky, &PLAY), Step::Nothing);
        }
    }
}

#[test]
fn a_mission_and_the_default_give_the_weather_back_after_the_change() {
    let mission_scene = World { away: true, ..MISSION_ON };
    for (want, world) in [(Some(Weather::Rain), MISSION_ON), (Some(Weather::Rain), mission_scene), (None, PLAY)] {
        let (mut plan, sky, now) = raining();
        assert_eq!(plan.decide(now, want, &sky, &world), Step::Release);
        // The scripts' lock was taken, or the title did nothing: asked again
        // at the next look.
        assert_eq!(plan.decide(now + POLL, want, &sky, &world), Step::Release);
        assert!(!plan.given_back(&sky, world.mission));
        assert_eq!(plan.decide(now + 2 * POLL, want, &sky, &world), Step::Release);
        // The schedule has it: gone at once.
        assert!(plan.given_back(&FREE, world.mission));
        assert_eq!(plan.mine, None);
        assert_eq!(plan.decide(now + 3 * POLL, want, &FREE, &world), Step::Nothing);
        assert_eq!(plan.stands(), STANDS_WAITS);
    }
    // In a cutscene that is no mission's the default waits for its end.
    let (mut plan, sky, now) = raining();
    assert_eq!(plan.decide(now, None, &sky, &AWAY), Step::Nothing);
    assert_eq!(plan.decide(now + POLL, None, &sky, &PLAY), Step::Release);
    // While the change is under way it is let come to its end.
    let (mut plan, mut sky, now) = (WeatherPlan::new(), FREE, Instant::now());
    asked(&mut plan, &mut sky, Weather::Rain, RAIN);
    assert_eq!(plan.decide(now, Some(Weather::Rain), &sky, &MISSION_ON), Step::Nothing);
    changed(&mut sky);
    assert_eq!(plan.decide(now, Some(Weather::Rain), &sky, &MISSION_ON), Step::Release);
}

/// Where the schedule does not have the weather the title changes to another
/// one, and the type that was asked for stays the forced one until then.
#[test]
fn a_weather_given_back_is_kept_in_mind_until_it_is_gone() {
    let on_its_way = Sky { over: 2, kept: false, forced: RAIN, ..FREE };
    let given_back = |world: &World| {
        let (mut plan, sky, now) = raining();
        assert_eq!(plan.decide(now, None, &sky, world), Step::Release);
        assert!(plan.given_back(&on_its_way, world.mission) && !plan.has_it());
        (plan, sky, now)
    };
    // Then it is gone, which is nobody else's doing.
    let (mut plan, _, now) = given_back(&PLAY);
    assert_eq!(plan.decide(now + POLL, None, &on_its_way, &PLAY), Step::Nothing);
    assert_eq!(plan.decide(now + 2 * POLL, None, &FREE, &PLAY), Step::Nothing);
    assert_eq!(plan.mine, None);
    // Something has ended that change, and the rain is still there: given
    // back again, or kept, if it was chosen again.
    for (want, step, stands) in [(None, Step::Release, STANDS_WAITS), (Some(Weather::Rain), Step::Nothing, STANDS_THERE)] {
        let (mut plan, sky, now) = given_back(&PLAY);
        assert_eq!(plan.decide(now + POLL, want, &on_its_way, &PLAY), Step::Nothing);
        assert_eq!(plan.stands(), STANDS_WAITS);
        assert_eq!(plan.decide(now + 2 * POLL, want, &sky, &PLAY), step);
        assert_eq!(plan.stands(), stands);
    }
    // A mission gets it back once: after that the rain may be its own.
    let (mut plan, sky, now) = given_back(&MISSION_ON);
    for at in 1..50 {
        assert_eq!(plan.decide(now + at * POLL, None, &sky, &MISSION_ON), Step::Nothing);
    }
    let (mut plan, sky, now) = given_back(&PLAY);
    for at in 1..50 {
        assert_eq!(plan.decide(now + at * POLL, None, &sky, &MISSION_ON), Step::Nothing);
    }
}

#[test]
fn a_weather_somebody_else_has_changed_is_let_alone() {
    let others = [
        Sky { forced: 9, ..FREE },
        Sky { forced: -1, ..FREE },
        // The same type, asked for anew.
        Sky { forced: RAIN, over: RAIN, kept: true, ..FREE },
        Sky { over: RAIN, kept: true, ..FREE },
        Sky { forced: 9, frozen: true, ..FREE },
    ];
    for other in others {
        for (want, world) in [(Some(Weather::Rain), PLAY), (Some(Weather::Fog), PLAY), (None, PLAY), (Some(Weather::Rain), MISSION_ON)] {
            let (mut plan, _, now) = raining();
            assert_eq!(plan.decide(now, want, &other, &world), Step::Lost, "{other:?}");
            assert_eq!(plan.mine, None);
            // Never given back or asked for while it is another's.
            for at in 1..50 {
                let step = plan.decide(now + at * POLL, want, &other, &world);
                assert!(step == Step::Nothing || other.free() && world.calm(), "{other:?}: {step:?}");
            }
        }
    }
    // While ours is still coming, too.
    for other in [FREE, Sky { over: 9, kept: true, ..FREE }, Sky { over: 9, kept: false, ..FREE }, Sky { forced: 9, ..FREE }] {
        let (mut plan, mut sky, now) = (WeatherPlan::new(), FREE, Instant::now());
        asked(&mut plan, &mut sky, Weather::Rain, RAIN);
        assert_eq!(plan.decide(now, Some(Weather::Rain), &sky, &PLAY), Step::Nothing);
        assert_eq!(plan.decide(now + POLL, Some(Weather::Rain), &other, &PLAY), Step::Lost, "{other:?}");
    }
    // At the end of a change the forced type is written before the rest.
    let (mut plan, mut sky, now) = (WeatherPlan::new(), FREE, Instant::now());
    asked(&mut plan, &mut sky, Weather::Rain, RAIN);
    assert_eq!(plan.decide(now, Some(Weather::Rain), &Sky { forced: RAIN, ..sky }, &PLAY), Step::Nothing);
    changed(&mut sky);
    assert_eq!(plan.decide(now + POLL, Some(Weather::Rain), &sky, &PLAY), Step::Nothing);
    assert_eq!(plan.stands(), STANDS_THERE);
}

/// A script's blend or freeze, a scene's passing change, another's change that
/// is not there yet, a preset's way back over the weather chosen: nothing is
/// done while it is there, and the weather is not forgotten, or nobody would
/// ever take it back.
#[test]
fn what_is_laid_over_the_weather_is_waited_for() {
    let over_it = [
        Sky { forced: RAIN, from: 2, ..FREE },
        Sky { forced: RAIN, laid: 2, ..FREE },
        Sky { forced: RAIN, frozen: true, ..FREE },
        Sky { forced: RAIN, handing: true, ..FREE },
        Sky { forced: RAIN, over: 9, kept: false, ..FREE },
        Sky { forced: RAIN, over: 9, kept: true, ..FREE },
    ];
    for covered in over_it {
        for (want, world, then) in [
            (Some(Weather::Rain), PLAY, Step::Nothing),
            // Half a minute after it.
            (Some(Weather::Fog), PLAY, Step::Nothing),
            (None, PLAY, Step::Release),
            (Some(Weather::Rain), MISSION_ON, Step::Release),
        ] {
            let (mut plan, sky, now) = raining();
            for at in 0..50 {
                assert_eq!(plan.decide(now + at * POLL, want, &covered, &world), Step::Nothing, "{covered:?}");
                // The weather fix may end a freeze that was left behind.
                assert!(!plan.has_it() && plan.mine.is_some());
                assert_eq!(plan.stands(), STANDS_WAITS);
            }
            assert_eq!(plan.decide(now + 50 * POLL, want, &sky, &world), then, "{covered:?}");
            assert!(plan.has_it());
            if want == Some(Weather::Fog) {
                assert_eq!(plan.decide(now + 50 * POLL + SETTLE, want, &sky, &world), Step::Ask(Weather::Fog));
            }
        }
        // It ends through the title's way back, which takes the weather with
        // it: half a minute later it is asked for again.
        let (mut plan, _, now) = raining();
        assert_eq!(plan.decide(now, Some(Weather::Rain), &covered, &PLAY), Step::Nothing);
        assert_eq!(plan.decide(now + POLL, Some(Weather::Rain), &FREE, &PLAY), Step::Lost);
        assert_eq!(plan.decide(now + 2 * POLL, Some(Weather::Rain), &FREE, &PLAY), Step::Nothing);
        assert_eq!(plan.decide(now + 2 * POLL + SETTLE, Some(Weather::Rain), &FREE, &PLAY), Step::Ask(Weather::Rain));
    }
}

#[test]
fn another_weather_is_asked_for_from_the_one_there_is() {
    let (mut plan, mut sky, now) = raining();
    assert_eq!(plan.decide(now, Some(Weather::Fog), &sky, &PLAY), Step::Ask(Weather::Fog));
    // Not in a cutscene, nor right after: the rain is kept through it.
    let (then, now) = (now + POLL, now + POLL + SETTLE);
    assert_eq!(plan.decide(then - MS, Some(Weather::Fog), &sky, &AWAY), Step::Nothing);
    assert_eq!(plan.decide(then, Some(Weather::Fog), &sky, &PLAY), Step::Nothing);
    assert_eq!(plan.stands(), STANDS_WAITS);
    assert_eq!(plan.decide(now, Some(Weather::Fog), &sky, &PLAY), Step::Ask(Weather::Fog));
    asked(&mut plan, &mut sky, Weather::Fog, FOG);
    assert_eq!((sky.forced, sky.over), (RAIN, FOG));
    assert_eq!(plan.decide(now + POLL, Some(Weather::Fog), &sky, &PLAY), Step::Nothing);
    assert_eq!(plan.stands(), STANDS_MOVES);
    changed(&mut sky);
    assert_eq!(plan.decide(now + 2 * POLL, Some(Weather::Fog), &sky, &PLAY), Step::Nothing);
    assert_eq!(plan.stands(), STANDS_THERE);
    // From there on rain is another's, though it was chosen before.
    assert_eq!(plan.decide(now + 3 * POLL, Some(Weather::Fog), &Sky { forced: RAIN, ..FREE }, &PLAY), Step::Lost);
}

/// A scene's passing change takes the place of the one from rain to fog: the
/// rain is there again, and ours to change; a fog that comes now is not.
#[test]
fn a_change_that_something_has_ended_leaves_the_weather_before_it() {
    let (mut plan, mut sky, now) = raining();
    let (rain, scene) = (sky, Sky { over: 9, kept: false, ..sky });
    assert_eq!(plan.decide(now, Some(Weather::Fog), &sky, &PLAY), Step::Ask(Weather::Fog));
    asked(&mut plan, &mut sky, Weather::Fog, FOG);
    assert_eq!(plan.decide(now + POLL, Some(Weather::Fog), &scene, &PLAY), Step::Nothing);
    assert_eq!(plan.decide(now + 2 * POLL, Some(Weather::Fog), &rain, &PLAY), Step::Nothing);
    assert_eq!(plan.mine, Some(Mine::There(Asked { weather: Weather::Rain, kind: RAIN })));
    assert_eq!(plan.decide(now + 2 * POLL + SETTLE, Some(Weather::Fog), &rain, &PLAY), Step::Ask(Weather::Fog));
    // A script's change to fog, and the fog then.
    let now = now + 3 * POLL + SETTLE;
    assert_eq!(plan.decide(now, None, &Sky { over: FOG, kept: true, ..rain }, &AWAY), Step::Nothing);
    assert!(!plan.has_it());
    assert_eq!(plan.decide(now + POLL, None, &Sky { forced: FOG, ..FREE }, &PLAY), Step::Lost);
}

/// The title's weather by its own rules, a look at a time, with the truth
/// about whose the types are.
struct TitleSky {
    sky: Sky,
    /// Looks until the change under way ends.
    left: u32,
    /// Whether the plan asked for the forced type, and for the one the change
    /// goes to.
    ours: bool,
    coming: bool,
    /// The types the season has.
    season: Vec<i32>,
}

impl TitleSky {
    /// +0x2370eb0.
    fn start(&mut self, to: i32, kept: bool, looks: u32, ours: bool) {
        (self.sky.over, self.sky.kept, self.left, self.coming) = (to, kept, looks, ours);
    }

    /// +0x2370c10: free where the season has the type `to`; else, if asked
    /// to, over to one it has, and else nothing.
    fn hand_off(&mut self, to: i32, else_another: bool) {
        (self.sky.from, self.sky.handing) = (-1, false);
        if self.season.contains(&to) {
            (self.sky, self.ours) = (FREE, false);
        } else if else_another {
            self.start(self.season[0], false, 15, false);
        }
    }

    /// +0x3eb8510.
    fn give_back(&mut self) {
        if self.sky.forced >= 0 {
            self.hand_off(self.sky.forced, true);
        }
    }

    /// +0x2371b40, for the time of one look.
    fn go_on(&mut self) {
        self.left = self.left.saturating_sub(1);
        if self.sky.over < 0 || self.left > 0 {
            return;
        }
        let to = self.sky.over;
        if self.sky.kept {
            (self.sky.from, self.sky.forced, self.ours) = (-1, to, self.coming);
        } else {
            self.hand_off(to, false);
        }
        self.sky.over = -1;
        if std::mem::take(&mut self.sky.handing) {
            self.start(self.season[0], false, 3, false);
        }
    }

    /// Somebody else has the weather, or a change of somebody else's is on.
    fn anothers(&self) -> bool {
        let Sky { forced, over, .. } = self.sky;
        !self.sky.plain() || forced >= 0 && !self.ours || over >= 0 && !self.coming
    }
}

struct Random(u64);

impl Random {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 33) as u32 % n
    }
}

/// Scripts, scenes, presets, missions and the player at random, against the
/// title's rules: at every look nothing is asked for or given back that is not
/// the plan's to touch, and once all is quiet the weather is the one chosen,
/// or with none chosen the title's, with nothing left behind.
#[test]
fn whatever_the_others_do_the_weather_is_the_chosen_one_or_the_titles_in_the_end() {
    const RUNS: u32 = 600;
    const LOOKS: u32 = 700;
    const QUIET_FROM: u32 = 500;
    let kind = |weather| match weather {
        Weather::Clear => 1,
        Weather::Fog => FOG,
        _ => RAIN,
    };
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let (mut asks, mut releases, mut lost, mut covered, mut left_behind) = (0, 0, 0, 0, 0);
    for run in 0..RUNS {
        // A scene's weather the season does not have leaves the forced type.
        // Where that takes the place of the title's way back within a mission,
        // the type stays: whose it is cannot be told there any more. So there
        // are such scenes in one half of the runs, missions in the other.
        let missions = run % 2 == 0;
        let mut season = vec![0];
        season.extend([1, 2, RAIN, FOG, 9].into_iter().filter(|_| random.below(2) == 0));
        let mut title = TitleSky { sky: FREE, left: 0, ours: false, coming: false, season };
        let (mut plan, start) = (WeatherPlan::new(), Instant::now());
        let (mut want, mut script, mut disturbed) = (None, None, 0);
        let (mut mission, mut preset, mut away) = (0u32, 0u32, 0u32);
        for look in 1..=LOOKS {
            let lively = look < QUIET_FROM;
            if lively && random.below(40) == 0 {
                want = [None, Some(Weather::Clear), Some(Weather::Rain), Some(Weather::Fog)][random.below(4) as usize];
            }
            let mut on = |left: &mut u32, may: bool| {
                let was = *left;
                *left = left.saturating_sub(1);
                if was == 0 && lively && may && random.below(60) == 0 {
                    *left = 5 + random.below(40);
                }
                was == 1
            };
            on(&mut mission, missions);
            on(&mut away, true);
            if on(&mut preset, true) && title.sky.forced >= 0 {
                // +0x3346330: the presets' end.
                if look % 2 == 0 {
                    (title.sky, title.ours) = (FREE, false);
                } else {
                    let (forced, ours) = (title.sky.forced, title.ours);
                    title.start(forced, true, 1, ours);
                    title.sky.handing = true;
                }
            }
            script = match script {
                Some((what, 0)) => {
                    match what {
                        0 => title.sky.frozen = false,
                        1 if look % 2 == 0 => title.sky.from = -1,
                        1 => title.hand_off(2, false),
                        _ => title.give_back(),
                    }
                    None
                }
                Some((what, left)) => Some((what, left - 1)),
                None if !lively || random.below(30) != 0 => None,
                None => match random.below(4) {
                    0 => {
                        title.sky.frozen = true;
                        Some((0, 5 + random.below(20)))
                    }
                    1 => {
                        title.sky.from = 2;
                        Some((1, 5 + random.below(20)))
                    }
                    2 => {
                        // The type chosen too, but not over the change to it.
                        let to = [9, RAIN, FOG][random.below(3) as usize];
                        let to = if title.sky.over < 0 && title.sky.plain() { to } else { 9 };
                        // The same type within one look cannot be told.
                        let looks = if to == 9 { 1 } else { 2 } + random.below(6);
                        title.start(to, true, looks, false);
                        Some((2, 10 + random.below(20)))
                    }
                    _ => {
                        let to = if missions { title.season[0] } else { [2, 9][random.below(2) as usize] };
                        title.start(to, false, 2 + random.below(6), false);
                        None
                    }
                },
            };
            title.go_on();

            let world = World { mission: mission > 0, preset: preset > 0, away: away > 0 };
            if !world.calm() || title.anothers() {
                disturbed = look;
            }
            let at = format!("run {run} look {look}: {:?} {world:?}, {want:?}, {plan:?}", title.sky);
            match plan.decide(start + look * POLL, want, &title.sky, &world) {
                Step::Nothing => {}
                Step::Lost => {
                    lost += 1;
                    assert!(title.anothers() || title.sky.free(), "{at}");
                }
                Step::Ask(weather) => {
                    asks += 1;
                    assert!(want == Some(weather) && title.sky.over < 0 && look - disturbed >= 10, "{at}");
                    title.start(kind(weather), true, 5, true);
                    plan.asked(Asked { weather, kind: kind(weather) });
                }
                Step::Release => {
                    releases += 1;
                    assert!(want.is_none() || world.mission, "{at}");
                    assert!(title.ours && title.sky.over < 0 && title.sky.plain() && !world.preset, "{at}");
                    title.give_back();
                    assert!(plan.given_back(&title.sky, world.mission), "{at}");
                }
            }
            covered += u32::from(plan.covered);
        }
        if title.sky.forced >= 0 && !title.ours {
            // A script's, left on for good by such a scene as well, or by the
            // script itself: not the plan's to touch (`crate::weather`).
            assert!(plan.mine.is_none() && plan.stands() == STANDS_WAITS, "run {run}: {:?} {plan:?}", title.sky);
            left_behind += 1;
            continue;
        }
        match want {
            None => assert!(title.sky.free(), "run {run}: {:?} {plan:?}", title.sky),
            Some(weather) => {
                assert!(title.ours && title.sky == Sky { forced: kind(weather), kept: title.sky.kept, ..FREE }, "run {run}: {:?}", title.sky);
                assert_eq!(plan.stands(), STANDS_THERE, "run {run}");
            }
        }
    }
    // All of it did happen, and the last is the exception.
    let counts = format!("{asks} {releases} {lost} {covered} {left_behind}");
    assert!(asks > 2 * RUNS && releases > RUNS / 2 && lost > RUNS / 2 && covered > RUNS && left_behind < RUNS / 50, "{counts}");
    println!("{counts}");
}

#[test]
fn while_a_preset_is_up_the_title_has_the_sky_to_itself() {
    let (mut plan, sky, now) = raining();
    for want in [Some(Weather::Rain), Some(Weather::Fog), None] {
        assert_eq!(plan.decide(now, want, &sky, &PRESET_UP), Step::Nothing);
    }
    assert_eq!(plan.decide(now, None, &sky, &PLAY), Step::Release);
}

#[test]
fn a_weather_the_title_does_not_have_is_not_asked_for_again() {
    let (mut plan, sky, now) = raining();
    assert_eq!(plan.decide(now, Some(Weather::Fog), &sky, &PLAY), Step::Ask(Weather::Fog));
    plan.without = true;
    assert_eq!(plan.stands(), STANDS_MISSING);
    // The title's own comes back instead of the one before.
    assert_eq!(plan.decide(now + POLL, Some(Weather::Fog), &sky, &PLAY), Step::Release);
    plan.let_go();
    for at in 2..50 {
        assert_eq!(plan.decide(now + at * POLL, Some(Weather::Fog), &FREE, &PLAY), Step::Nothing);
    }
    // Another choice is.
    assert_eq!(plan.decide(now + 50 * POLL, Some(Weather::Rain), &FREE, &PLAY), Step::Ask(Weather::Rain));
    assert!(!plan.without);
}

/// A table of types in memory as the title has it: for each its name's hash,
/// rain and fog.
fn table(types: &[(&str, f32, f32)]) -> (Vec<u8>, usize) {
    const VALUES: usize = 0x40;
    let mut memory = vec![0u8; types.len() * (TYPE_BYTES + VALUES)];
    let base = memory.as_ptr() as usize;
    for (i, (name, rain, fog)) in types.iter().enumerate() {
        let (record, values) = (i * TYPE_BYTES, types.len() * TYPE_BYTES + i * VALUES);
        memory[record..][..4].copy_from_slice(&name_hash(name).to_le_bytes());
        memory[record + TYPE_VALUES..][..8].copy_from_slice(&((base + values) as u64).to_le_bytes());
        memory[values + VALUES_RAIN..][..4].copy_from_slice(&rain.to_le_bytes());
        memory[values + VALUES_FOG..][..4].copy_from_slice(&fog.to_le_bytes());
    }
    (memory, base)
}

fn found(weather: Weather, types: &[(&str, f32, f32)]) -> Result<(i32, &'static str), NoKind> {
    let (memory, base) = table(types);
    let index_of = |hash: u32| types.iter().position(|t| name_hash(t.0) == hash).map_or(u32::MAX, |i| i as u32);
    let read = |at: usize, out: &mut [u8]| {
        let from = at.wrapping_sub(base);
        memory.get(from..from.wrapping_add(out.len())).map(|b| out.copy_from_slice(b)).is_some()
    };
    find(weather, types.len() as u32, base, &index_of, &read).map(|k| (k.index, k.name))
}

#[test]
fn a_type_is_found_by_its_name_and_by_what_it_does() {
    let types = [
        ("extrasunny", 0.0, 0.0),
        ("clear", 0.0, 0.1),
        ("overcast", 0.0, 0.2),
        ("rain", 0.6, 0.0),
        ("thunder", 0.0, 0.0),
        ("thunderlightning", 1.0, 0.0),
        ("fog", 0.0, 0.9),
    ];
    assert_eq!(found(Weather::Clear, &types), Ok((1, "clear")));
    assert_eq!(found(Weather::Overcast, &types), Ok((2, "overcast")));
    assert_eq!(found(Weather::Rain, &types), Ok((3, "rain")));
    assert_eq!(found(Weather::Fog, &types), Ok((6, "fog")));
    // This title's "thunder" is dry: the wet one is taken where there is one.
    assert_eq!(found(Weather::Thunder, &types), Ok((5, "thunderlightning")));
    assert_eq!(found(Weather::Thunder, &types[..5]), Ok((4, "thunder")));
    // None of the names; no table; a table that is not one.
    assert_eq!(found(Weather::Fog, &types[..5]), Err(NoKind::Missing));
    assert_eq!(found(Weather::Fog, &[]), Err(NoKind::NotNow));
    let never = |_: usize, _: &mut [u8]| false;
    assert_eq!(find(Weather::Fog, 3, 0x1000, &|_| 1, &never), Err(NoKind::NotNow));
    assert_eq!(find(Weather::Fog, MOST_TYPES + 1, 0x1000, &|_| 1, &never), Err(NoKind::NotNow));
    assert_eq!(find(Weather::Fog, 3, 0, &|_| 1, &never), Err(NoKind::NotNow));
    assert_eq!(find(Weather::Fog, 3, usize::MAX - 8, &|_| 2, &never), Err(NoKind::NotNow));
}

#[test]
fn the_names_hash_to_what_the_title_has_them_as() {
    for (name, hash) in [
        // In the title's code.
        ("rain", 0x54a6_9840),
        ("fog", 0xd61b_de01),
        ("thunder", 0xb677_829f),
        // In VODKA's list for this title.
        ("heavyrain", 0x7d71_0bf6),
        ("shower", 0xe726_79d5),
        ("drizzle", 0x995c_7f44),
        ("thunderstorm", 0x7c1c_4a13),
        ("thunderlightning", 0x606d_fa69),
        ("sunny", 0x614a_1f91),
    ] {
        assert_eq!(name_hash(name), hash, "{name}");
        assert!(Weather::ALL.iter().any(|w| w.names().contains(&name)), "{name}");
    }
    assert_eq!(name_hash("RaIn"), name_hash("rain"));
    for (i, weather) in Weather::ALL.iter().enumerate() {
        for other in &Weather::ALL[i + 1..] {
            assert!(weather.names().iter().all(|n| !other.names().contains(n)), "{weather:?} and {other:?}");
        }
    }
}

#[test]
fn other_bytes_are_left_alone() {
    // Zeroes where the title's code would be: the first check fails, and an
    // image too small to hold the code is not read past its end.
    let image = vec![0u8; 0x4c4_0000];
    // SAFETY: the vector's bytes.
    unsafe {
        assert!(checks(image.as_ptr() as usize, image.len()).is_err());
        assert!(checks(image.as_ptr() as usize, 16).is_err());
    }
    // Nothing chosen, or another build: nothing read, nothing placed.
    // SAFETY: nothing is read with nothing chosen or for another build's hash.
    unsafe {
        assert_eq!(place(false, RETAIL_BUILD, 0, 0, true), PLACED_NOT_ASKED);
        assert_eq!(place(false, RETAIL_BUILD, 0, 0, false), PLACED_NOT_ASKED);
        assert_eq!(place(true, "00", 0, 0, true), PLACED_OTHER_BUILD);
        // The retail build's hash over other bytes: the checks say no.
        assert_eq!(place(true, RETAIL_BUILD, image.as_ptr() as usize, image.len(), true), PLACED_DIFFERS);
    }
    assert_eq!(BASE.load(Relaxed), 0);
    // The hook of the weather fix finds nothing to do, and reads nothing.
    // SAFETY: nothing is placed.
    assert!(!unsafe { on_update() });
}

#[test]
fn the_menu_says_how_the_choice_stands() {
    assert_eq!(status_of(PLACED_YES, 0, STANDS_THERE), "");
    assert_eq!(status_of(PLACED_NOT_ASKED, 1, STANDS_WAITS), "");
    let said = [
        (PLACED_OTHER_BUILD, STANDS_WAITS, "status.weather_choice_other_build"),
        (PLACED_DIFFERS, STANDS_WAITS, "status.weather_choice_differs"),
        (PLACED_YES, STANDS_WAITS, "status.weather_choice_waits"),
        (PLACED_YES, STANDS_MOVES, "status.weather_choice_moves"),
        (PLACED_YES, STANDS_THERE, "status.weather_choice_there"),
        (PLACED_YES, STANDS_MISSING, "status.weather_choice_missing"),
    ];
    for (placed, stands, key) in said {
        assert!(i18n::lookup(key).is_some(), "no text for {key}");
        assert_eq!(status_of(placed, 2, stands), i18n::text(key));
    }
}

/// The options' choices are this module's, in its order.
#[test]
fn the_choices_are_the_ones_the_settings_name() {
    use larp_game::settings::SETTINGS;
    let choices = |key: &str| {
        let setting = SETTINGS.iter().find(|s| s.key == key).expect("no such option");
        setting.choices.iter().map(|c| (c.text.to_owned(), choice(Some(c.value)))).collect::<Vec<_>>()
    };
    let named = |name: String, i: usize| (name.to_lowercase(), i as u8 + 1);
    let weathers: Vec<_> = Weather::ALL.iter().enumerate().map(|(i, w)| named(format!("{w:?}"), i)).collect();
    let times: Vec<_> = Time::ALL.iter().enumerate().map(|(i, t)| named(format!("{t:?}"), i)).collect();
    assert_eq!(choices("weather"), weathers);
    assert_eq!(choices("time_of_day"), times);
}

/// A stale table fails here, not at install: the sites are distinct, each
/// displacement lies inside its instruction after its first bytes, and every
/// address that is read, written or called is one a use reaches.
#[test]
fn the_checked_sites_are_consistent() {
    let mut sites: Vec<usize> = USES.iter().map(|u| u.0).collect();
    for &(at, len, disp, op, want, what) in &USES {
        assert!(disp >= op.len() && disp + 4 <= len, "{what}");
        assert!(at != 0 && want != 0, "{what}");
    }
    sites.sort_unstable();
    sites.dedup();
    assert_eq!(sites.len(), USES.len(), "two uses at one place");
    for address in [
        SET_WEATHER, RELEASE, TYPE_INDEX, LOCK, UNLOCK, SCRIPT_LOCK, WEATHER_LOCK, TYPE_COUNT, TYPES, OVER_TYPE, OVER_KEPT,
        HANDING_BACK, FORCED_TYPE, FROZEN, SCRIPT_FROM, LAID_OVER, MISSION, PRESETS, CLOCK, TIMER, MINUTE_BEGAN, INTO_MINUTE,
        MINUTE_MS, SCALE, FACTOR, PACE_RAW, CLOCK_PAUSED, UNTIL_ON, UNTIL_REACHED, CLOCK_FIXED,
    ] {
        assert!(USES.iter().any(|u| u.4 == address), "title+{address:#x} is used unchecked");
    }
    for called in [SET_WEATHER, TYPE_INDEX] {
        assert!(BYTES.iter().any(|b| b.0 == called), "title+{called:#x} is called unchecked");
    }
}

/// The title's program as it is mapped, from the file that
/// `COGNAC_TITLE_EXE` names.
fn title_image() -> (Vec<u8>, larp_pe::ImageInfo) {
    let path = std::env::var_os("COGNAC_TITLE_EXE").expect("COGNAC_TITLE_EXE names the title's program");
    let file = std::fs::read(path).unwrap();
    assert!(blake3::hash(&file).to_hex().eq_ignore_ascii_case(RETAIL_BUILD), "not build 1.0.2.1");
    let info = larp_pe::ImageInfo::parse(&file).unwrap();
    let mut image = vec![0u8; info.size_of_image as usize];
    for s in &info.sections {
        let len = s.file_size.min(s.virtual_size) as usize;
        image[s.rva as usize..][..len].copy_from_slice(&file[s.file_offset as usize..][..len]);
    }
    (image, info)
}

#[test]
#[ignore = "needs the title's program outside the repository: COGNAC_TITLE_EXE"]
fn the_title_is_as_the_checks_have_it() {
    let (image, info) = title_image();
    // SAFETY: the vector's bytes.
    unsafe { checks(image.as_ptr() as usize, image.len()) }.unwrap();
    assert!(image[WEATHER_UPDATE..].starts_with(&WEATHER_UPDATE_PROLOGUE));

    // What is written of the clock's nobody else goes by: every place in the
    // code that could be an instruction's displacement to it lies in one of
    // the clock's own functions.
    let clock = [
        0x103_44a0..0x103_44e0, // the pace
        0x151_20b0..0x151_223b, // the update
        0x1ab_9b20..0x1ab_9bdb, // set the time
        0x301_36e0..0x301_382e, // the start of a session
        0x301_38d0..0x301_3906, // set the milliseconds of a minute
        0x301_3930..0x301_39d2, // add to the time
    ];
    let mut reached = [0usize; 3];
    const EXECUTE: u32 = 0x2000_0000;
    for section in info.sections.iter().filter(|s| s.characteristics & EXECUTE != 0) {
        let from = section.rva as usize;
        let code = &image[from..from + section.virtual_size.min(section.file_size) as usize];
        for (i, b) in code.windows(6).enumerate() {
            // An operand by its distance from the next instruction, which
            // begins after the operation's own number, if it has one.
            let [op, operand, d @ ..] = [b[0], b[1], b[2], b[3], b[4], b[5]];
            if operand & 0xc7 != 5 {
                continue;
            }
            let numbers: &[i64] = match op {
                0x69 | 0x81 | 0xc7 => &[2, 4],
                0x6b | 0x80 | 0x83 | 0xc0 | 0xc1 | 0xc6 => &[1],
                0xf7 => &[0, 2, 4],
                _ => &[0, 1],
            };
            let at = from + i + 2;
            let next = (at + 4) as i64 + i64::from(i32::from_le_bytes(d));
            for (n, global) in [FACTOR, MINUTE_BEGAN, INTO_MINUTE].into_iter().enumerate() {
                if numbers.contains(&(global as i64 - next)) {
                    assert!(clock.iter().any(|f| f.contains(&at)), "title+{at:#x} reaches title+{global:#x}");
                    reached[n] += 1;
                }
            }
        }
    }
    // The factor: one read and one write; the two others at least that.
    assert_eq!(reached[0], 2);
    assert!(reached[1] >= 2 && reached[2] >= 2, "{reached:?}");
}
