//! Scripted gamepad input, `COGNAC_INPUT_SCRIPT=<path>`: timed steps that
//! press host pad slot 0's buttons, sticks and triggers, for runs nobody
//! plays. Slot 0 is then always connected: the script's state on top of the
//! host pad there (buttons added, a stick or trigger the script sets taking
//! its value), or the script's alone with none there. A script of `set`
//! steps alone touches no pad: slot 0 stays the host's, connected or not,
//! so a run played with the keyboard and mouse keeps its input as it is.
//! The steps run in the poll thread, so a reading is made per change of the
//! merged state.
//!
//! One step a line, `#` starts a comment:
//!
//! ```text
//! <when> <what>
//! <when>: <seconds>s since the process started | f<frame> (frames begun)
//! <what>: press <button> [<ms>]   down, held <ms> (150), up
//!         down <button> | up <button>
//!         stick <l|r> <x> <y>     -1 to 1, up positive; held until the
//!                                 next; 0 0 hands it back to the host
//!         trigger <l|r> <v>       0 to 1; 0 hands it back to the host
//!         set <key> <value>       a settings.ini option takes the value
//!                                 as a change in the F10 menu gives it
//!                                 (written to the file; at once, at the
//!                                 title's frame reset or at the next
//!                                 start, as the option says), for
//!                                 measuring what an option costs in one run
//!         monitor <key> <value>   the performance monitor (F9): a key of its
//!                                 settings file, `show 1|0`, `preset <name>`
//!                                 or `act <name>` (`act reset_statistics`)
//! ```
//!
//! Buttons: A, B, X, Y, MENU, VIEW, UP, DOWN, LEFT, RIGHT, LEFT_SHOULDER,
//! RIGHT_SHOULDER, LEFT_STICK, RIGHT_STICK (any case). Each step happens
//! once, at the first poll at or after its moment; steps due at the same
//! poll happen in file order. A bad line refuses the whole script.
//!
//! `COGNAC_INPUT_LIVE=<path>`: steps taken while the run goes, from the lines
//! appended to that file after the start (what it held before is not
//! played), for finding the steps a script needs without a start per try.
//! A line there is a `<what>` alone, done at once, or `+<seconds>s <what>`,
//! done that long after the line is read. A bad line is skipped and said.

use std::fmt;
use std::time::{Duration, Instant};

use super::{
    A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, Source, UP, VIEW, X, Y,
};

const BUTTONS: [(&str, u32); 14] = [
    ("A", A),
    ("B", B),
    ("X", X),
    ("Y", Y),
    ("MENU", MENU),
    ("VIEW", VIEW),
    ("UP", UP),
    ("DOWN", DOWN),
    ("LEFT", LEFT),
    ("RIGHT", RIGHT),
    ("LEFT_SHOULDER", LEFT_SHOULDER),
    ("RIGHT_SHOULDER", RIGHT_SHOULDER),
    ("LEFT_STICK", LEFT_STICK),
    ("RIGHT_STICK", RIGHT_STICK),
];

const PRESS: Duration = Duration::from_millis(150);

#[derive(Clone, Copy, Debug, PartialEq)]
enum When {
    Seconds(Duration),
    Frame(u64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Press(u32, Duration),
    Down(u32),
    Up(u32),
    /// Left (0) or right (1), x, y.
    Stick(usize, f32, f32),
    Trigger(usize, f32),
    /// A settings.ini option (its index in the catalog) and its choice
    /// (`None` the title's own).
    Set(usize, Option<usize>),
    /// The performance monitor: a field of its settings and its value, or
    /// `act` and an action's name (`larp_gpu::overlay::monitor::command`).
    Monitor([u8; 24], [u8; 24]),
}

/// A word of a script, kept in place (a step is copied about).
fn word(text: &str) -> Result<[u8; 24], String> {
    let mut out = [0; 24];
    out.get_mut(..text.len()).ok_or("a word is too long")?.copy_from_slice(text.as_bytes());
    Ok(out)
}

fn said(word: &[u8; 24]) -> &str {
    std::str::from_utf8(word).unwrap_or("?").trim_end_matches('\0')
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Step {
    when: When,
    what: What,
}

fn button_name(bit: u32) -> &'static str {
    BUTTONS.iter().find(|b| b.1 == bit).map_or("?", |b| b.0)
}

fn side_name(side: usize) -> &'static str {
    if side == 0 { "l" } else { "r" }
}

impl fmt::Display for What {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            What::Press(b, held) => write!(f, "press {} {} ms", button_name(b), held.as_millis()),
            What::Down(b) => write!(f, "down {}", button_name(b)),
            What::Up(b) => write!(f, "up {}", button_name(b)),
            What::Stick(s, x, y) => write!(f, "stick {} {x} {y}", side_name(s)),
            What::Trigger(s, v) => write!(f, "trigger {} {v}", side_name(s)),
            What::Set(o, pick) => {
                let (key, value) = crate::settings::script_setting_text(o, pick);
                write!(f, "set {key} {value}")
            }
            What::Monitor(ref key, ref value) => write!(f, "monitor {} {}", said(key), said(value)),
        }
    }
}

fn when(word: &str) -> Result<When, String> {
    if let Some(frame) = word.strip_prefix('f') {
        frame
            .parse()
            .map(When::Frame)
            .map_err(|_| format!("bad frame `{word}`"))
    } else if let Some(seconds) = word.strip_suffix('s') {
        seconds
            .parse::<f64>()
            .ok()
            .filter(|s| *s >= 0.0)
            .and_then(|s| Duration::try_from_secs_f64(s).ok())
            .map(When::Seconds)
            .ok_or_else(|| format!("bad time `{word}`"))
    } else {
        Err(format!("`{word}` is no time (`<seconds>s` or `f<frame>`)"))
    }
}

fn button(word: &str) -> Result<u32, String> {
    BUTTONS
        .iter()
        .find(|b| b.0.eq_ignore_ascii_case(word))
        .map(|b| b.1)
        .ok_or_else(|| format!("unknown button `{word}`"))
}

fn side(word: &str) -> Result<usize, String> {
    match word {
        "l" | "L" => Ok(0),
        "r" | "R" => Ok(1),
        _ => Err(format!("`{word}` is neither l nor r")),
    }
}

fn level(word: &str, low: f32) -> Result<f32, String> {
    word.parse::<f32>()
        .ok()
        .filter(|v| (low..=1.0).contains(v))
        .ok_or_else(|| format!("`{word}` is not a number from {low} to 1"))
}

fn what(words: &[&str]) -> Result<What, String> {
    Ok(match words {
        ["press", b] => What::Press(button(b)?, PRESS),
        ["press", b, ms] => {
            let ms = ms
                .parse::<u64>()
                .ok()
                .filter(|&ms| ms > 0)
                .ok_or_else(|| format!("`{ms}` is no hold in milliseconds"))?;
            What::Press(button(b)?, Duration::from_millis(ms))
        }
        ["down", b] => What::Down(button(b)?),
        ["up", b] => What::Up(button(b)?),
        ["stick", s, x, y] => What::Stick(side(s)?, level(x, -1.0)?, level(y, -1.0)?),
        ["trigger", s, v] => What::Trigger(side(s)?, level(v, 0.0)?),
        ["set", key, value] => {
            let (o, pick) = crate::settings::script_setting(key, value)?;
            What::Set(o, pick)
        }
        ["monitor", key, value] => What::Monitor(word(key)?, word(value)?),
        _ => return Err("not a step (press, down, up, stick, trigger, set, monitor)".into()),
    })
}

/// The steps of a script, or the first bad line (from 1) and what is wrong.
/// A UTF-8 byte order mark before the first line is skipped.
fn parse(text: &str) -> Result<Vec<Step>, (usize, String)> {
    let mut steps = Vec::new();
    for (i, line) in text.trim_start_matches('\u{FEFF}').lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default();
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some((first, rest)) = words.split_first() else {
            continue;
        };
        let step = when(first).and_then(|when| what(rest).map(|what| Step { when, what }));
        steps.push(step.map_err(|e| (i + 1, e))?);
    }
    Ok(steps)
}

#[cfg(test)]
mod parse_tests {
    use super::{What, When, X, parse};
    use std::time::Duration;

    /// PowerShell 5's `-Encoding UTF8` and Notepad's "UTF-8 with BOM" start the file
    /// with a byte order mark; the first step is still read.
    #[test]
    fn a_byte_order_mark_does_not_refuse_the_script() {
        let steps = parse("\u{FEFF}1s press X\r\nf10 down X\r\n").expect("the script is read");
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].when, When::Seconds(Duration::from_secs(1)));
        assert_eq!(steps[0].what, What::Press(X, Duration::from_millis(150)));
        assert_eq!(steps[1].when, When::Frame(10));
        // A bad line is still named by its number.
        assert_eq!(parse("\u{FEFF}1s press X\nnope\n").unwrap_err().0, 2);
    }

    /// `set <key> <value>`: a settings.ini option by its key and one of its
    /// values (`default` the title's own); an unknown key or value refuses.
    #[test]
    fn a_set_step_names_an_option_and_its_value() {
        let steps = parse("2s set motion_blur off\n3s set motion_blur default\n").expect("read");
        assert_eq!(super::what(&["monitor", "mode", "mini"]).unwrap().to_string(), "monitor mode mini");
        let What::Set(o, Some(off)) = steps[0].what else { panic!("{:?}", steps[0].what) };
        assert_eq!(crate::settings::script_setting_text(o, Some(off)), ("motion_blur", "off"));
        assert_eq!(steps[1].what, What::Set(o, None));
        assert_eq!(steps[1].what.to_string(), "set motion_blur default");
        assert_eq!(parse("1s set no_such_option on\n").unwrap_err().0, 1);
        assert_eq!(parse("1s set motion_blur sideways\n").unwrap_err().0, 1);
    }
}

/// A line of the live file (`COGNAC_INPUT_LIVE`): how long after it is read
/// its step happens, and the step; `None` for a blank or comment line.
fn live_step(line: &str) -> Result<Option<(Duration, What)>, String> {
    let line = line.trim_start_matches('\u{FEFF}').split('#').next().unwrap_or_default();
    let words: Vec<&str> = line.split_whitespace().collect();
    let Some((first, rest)) = words.split_first() else {
        return Ok(None);
    };
    match first.strip_prefix('+') {
        Some(after) => match when(after)? {
            When::Seconds(after) => Ok(Some((after, what(rest)?))),
            When::Frame(_) => Err(format!("`{first}` is no delay (`+<seconds>s`)")),
        },
        None => Ok(Some((Duration::ZERO, what(&words)?))),
    }
}

/// How often the live file is looked at.
const LIVE_LOOK: Duration = Duration::from_millis(50);

/// The file steps are taken from while the run goes (`COGNAC_INPUT_LIVE`).
struct Live {
    path: std::path::PathBuf,
    /// The bytes of the file already taken.
    taken: u64,
    /// When the file was last looked at.
    looked: Instant,
}

impl Live {
    /// The file at `path`, what it holds now being left out.
    fn after_what_is_there(path: std::path::PathBuf, now: Instant) -> Live {
        let taken = std::fs::metadata(&path).map_or(0, |m| m.len());
        Live { path, taken, looked: now }
    }

    /// The whole lines appended since the last look, if it is time to look:
    /// a line still being written is left for a later look.
    fn appended(&mut self, now: Instant) -> Option<String> {
        use std::io::{Read, Seek, SeekFrom};
        if now.saturating_duration_since(self.looked) < LIVE_LOOK {
            return None;
        }
        self.looked = now;
        let len = std::fs::metadata(&self.path).ok()?.len();
        if len < self.taken {
            // (written anew: from its start)
            self.taken = 0;
        }
        if len == self.taken {
            return None;
        }
        let mut file = std::fs::File::open(&self.path).ok()?;
        file.seek(SeekFrom::Start(self.taken)).ok()?;
        let mut bytes = Vec::new();
        file.take(len - self.taken).read_to_end(&mut bytes).ok()?;
        let end = bytes.iter().rposition(|&b| b == b'\n')?;
        self.taken += end as u64 + 1;
        Some(String::from_utf8_lossy(&bytes[..=end]).into_owned())
    }
}

/// The host's input with the script's pad on host slot 0.
struct Scripted {
    host: Box<dyn Source>,
    started: Instant,
    /// Steps still to happen, in file order.
    pending: Vec<Step>,
    buttons: u32,
    /// A press's release: when, and the button.
    releases: Vec<(Instant, u32)>,
    sticks: [Option<(f32, f32)>; 2],
    triggers: [Option<f32>; 2],
    /// Steps taken while the run goes, if asked for.
    live: Option<Live>,
    /// Whether the script plays on the pad: a step of the file that is not
    /// a `set`, or a live file, whose lines may be any.
    pads: bool,
}

/// Whether `steps` (with a live file or not) play on pad slot 0.
fn plays_pad(steps: &[Step], live: bool) -> bool {
    live || steps.iter().any(|s| !matches!(s.what, What::Set(..) | What::Monitor(..)))
}

impl Scripted {
    /// The steps appended to the live file since the last look join the
    /// pending ones, due from now.
    fn take_live(&mut self, now: Instant) {
        let Some(text) = self.live.as_mut().and_then(|live| live.appended(now)) else {
            return;
        };
        let elapsed = now.saturating_duration_since(self.started);
        for line in text.lines() {
            match live_step(line) {
                Ok(Some((after, what))) => self.pending.push(Step { when: When::Seconds(elapsed + after), what }),
                Ok(None) => {}
                Err(e) => tracing::warn!(line, "input script: live line skipped: {e}"),
            }
        }
    }

    /// Brings the script up to now: releases first, so a press made in this
    /// poll is seen down by at least one reading.
    fn advance(&mut self) {
        let now = Instant::now();
        self.take_live(now);
        let buttons = &mut self.buttons;
        self.releases.retain(|&(at, bit)| {
            let due = at <= now;
            if due {
                *buttons &= !bit;
            }
            !due
        });
        if self.pending.is_empty() {
            return;
        }
        let elapsed = now.saturating_duration_since(self.started);
        let frame = larp_gpu::frame::current();
        let due = |s: &Step| match s.when {
            When::Seconds(at) => elapsed >= at,
            When::Frame(at) => frame >= at,
        };
        let (due, left): (Vec<Step>, Vec<Step>) =
            std::mem::take(&mut self.pending).into_iter().partition(due);
        self.pending = left;
        for step in due {
            // A setting is given while the settings are free; held (the
            // menu's own input), it is tried again at the next poll.
            if let What::Set(o, pick) = step.what {
                if crate::settings::set_from_script(o, pick) {
                    tracing::info!(
                        "input script: frame {frame}, {:.1} s: {}",
                        elapsed.as_secs_f64(),
                        step.what
                    );
                } else {
                    self.pending.insert(0, step);
                }
                continue;
            }
            tracing::debug!(
                "input script: frame {frame}, {:.1} s: {}",
                elapsed.as_secs_f64(),
                step.what
            );
            // A button's latest step decides when it goes up: a release an
            // earlier press left pending is dropped.
            match step.what {
                What::Press(bit, held) => {
                    self.buttons |= bit;
                    self.releases.retain(|&(_, b)| b != bit);
                    self.releases.push((now + held, bit));
                }
                What::Down(bit) => {
                    self.buttons |= bit;
                    self.releases.retain(|&(_, b)| b != bit);
                }
                What::Up(bit) => {
                    self.buttons &= !bit;
                    self.releases.retain(|&(_, b)| b != bit);
                }
                What::Stick(s, x, y) => self.sticks[s] = (x != 0.0 || y != 0.0).then_some((x, y)),
                What::Trigger(s, v) => self.triggers[s] = (v != 0.0).then_some(v),
                What::Monitor(ref key, ref value) => {
                    if larp_gpu::overlay::monitor::command(said(key), said(value)) {
                        tracing::info!("input script: frame {frame}, {:.1} s: {}", elapsed.as_secs_f64(), step.what);
                    } else {
                        tracing::warn!("input script: nothing of the monitor's: {}", step.what);
                    }
                }
                What::Set(..) => {}
            }
        }
    }

    /// The host pad with the script's state on top.
    fn over(&self, pad: PadState) -> PadState {
        let [(left_x, left_y), (right_x, right_y)] = [
            self.sticks[0].unwrap_or((pad.left_x, pad.left_y)),
            self.sticks[1].unwrap_or((pad.right_x, pad.right_y)),
        ];
        PadState {
            buttons: pad.buttons | self.buttons,
            left_trigger: self.triggers[0].unwrap_or(pad.left_trigger),
            right_trigger: self.triggers[1].unwrap_or(pad.right_trigger),
            left_x,
            left_y,
            right_x,
            right_y,
        }
    }
}

impl Source for Scripted {
    fn pad(&mut self, slot: usize) -> Option<PadState> {
        let host = self.host.pad(slot);
        if slot != 0 {
            return host;
        }
        self.advance();
        if !self.pads {
            return host;
        }
        Some(self.over(host.unwrap_or_default()))
    }
    fn keys(&mut self) -> Vec<super::KeyState> {
        self.host.keys()
    }
    fn rumbler(&self) -> super::Rumbler {
        self.host.rumbler()
    }
}

/// When the process was created; the script's seconds count from it.
fn process_start() -> Instant {
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: our own process and four valid out pointers.
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    };
    let now = Instant::now();
    // FILETIME: 100 ns units since 1601, 11,644,473,600 s before 1970.
    let created = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    let created = Duration::from_nanos(created.saturating_mul(100));
    let since_1601 = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        + Duration::from_secs(11_644_473_600);
    let start = since_1601
        .checked_sub(created)
        .filter(|_| ok != 0 && created != Duration::ZERO)
        .and_then(|age| now.checked_sub(age));
    match start {
        Some(start) => start,
        None => {
            tracing::warn!("input script: no process start time; seconds count from now");
            now
        }
    }
}

/// The steps of the script `COGNAC_INPUT_SCRIPT` names; none when it is
/// unset, unreadable or has a bad line.
fn script_steps() -> Option<Vec<Step>> {
    let path = std::env::var_os("COGNAC_INPUT_SCRIPT").filter(|p| !p.is_empty())?;
    let path = std::path::PathBuf::from(path);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) => {
            tracing::warn!(path = %path.display(), %e, "input script: not read, none is played");
            return None;
        }
    };
    match parse(&text) {
        Ok(steps) => {
            tracing::info!(
                path = %path.display(),
                steps = steps.len(),
                "input script: read"
            );
            Some(steps)
        }
        Err((line, e)) => {
            tracing::warn!(path = %path.display(), line, "input script: refused, none is played: {e}");
            None
        }
    }
}

/// The host's input, with the script `COGNAC_INPUT_SCRIPT` names played on
/// slot 0, and the steps appended to the file `COGNAC_INPUT_LIVE` names while
/// the run goes; the host's alone with neither.
pub(super) fn wrap(host: Box<dyn Source>) -> Box<dyn Source> {
    let steps = script_steps();
    let live = std::env::var_os("COGNAC_INPUT_LIVE").filter(|p| !p.is_empty()).map(std::path::PathBuf::from);
    if steps.is_none() && live.is_none() {
        return host;
    }
    let pads = plays_pad(steps.as_deref().unwrap_or_default(), live.is_some());
    if pads {
        tracing::info!("input script: played on pad slot 0, which is connected from now on");
    } else {
        tracing::info!("input script: settings steps alone; the pads stay the host's");
    }
    let started = process_start();
    tracing::info!(
        process_age_s = format_args!("{:.1}", started.elapsed().as_secs_f64()),
        "input script: its seconds count from the start of the process"
    );
    let live = live.map(|path| {
        tracing::info!(
            path = %path.display(),
            "input script: steps are taken as lines are appended to this file; pad slot 0 is connected from now on"
        );
        Live::after_what_is_there(path, Instant::now())
    });
    Box::new(Scripted {
        host,
        started,
        pending: steps.unwrap_or_default(),
        buttons: 0,
        releases: Vec::new(),
        sticks: [None; 2],
        triggers: [None; 2],
        live,
        pads,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoPad;

    impl Source for NoPad {
        fn pad(&mut self, _: usize) -> Option<PadState> {
            None
        }
        fn keys(&mut self) -> Vec<super::super::KeyState> {
            Vec::new()
        }
        fn rumbler(&self) -> super::super::Rumbler {
            Box::new(|_, _, _| {})
        }
    }

    fn scripted(text: &str) -> Scripted {
        let pending = parse(text).unwrap();
        Scripted {
            host: Box::new(NoPad),
            started: Instant::now(),
            pads: plays_pad(&pending, false),
            pending,
            buttons: 0,
            releases: Vec::new(),
            sticks: [None; 2],
            triggers: [None; 2],
            live: None,
        }
    }

    #[test]
    fn a_script_of_settings_alone_leaves_slot_0_the_hosts() {
        let mut s = scripted("0s set rt_dynamic_shadows off\n5s set rt_dynamic_shadows on\n");
        assert!(!s.pads);
        // No host pad there, and none is made up: keyboard and mouse stay
        // the input.
        assert_eq!(s.pad(0), None);
        // A pad step anywhere connects it.
        let mut p = scripted("0s set rt_dynamic_shadows off\n1s press A\n");
        assert!(p.pads);
        assert!(p.pad(0).is_some());
        // A live file may hold pad steps.
        assert!(plays_pad(&parse("0s set rt_dynamic_shadows off").unwrap(), true));
    }

    #[test]
    fn a_live_line_is_a_step_now_or_after_a_delay() {
        assert_eq!(live_step("press A"), Ok(Some((Duration::ZERO, What::Press(A, PRESS)))));
        assert_eq!(
            live_step("+1.5s trigger r 1  # full throttle"),
            Ok(Some((Duration::from_millis(1500), What::Trigger(1, 1.0))))
        );
        assert_eq!(live_step("   # nothing"), Ok(None));
        assert_eq!(live_step(""), Ok(None));
        // A script's own moments are not delays, and a bad step is refused.
        assert!(live_step("+f10 press A").is_err());
        assert!(live_step("2s press A").is_err());
        assert!(live_step("press NOPE").is_err());
    }

    #[test]
    fn live_steps_are_the_lines_appended_after_the_start() {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("larp-live-{}-{:?}.txt", std::process::id(), std::thread::current().id()));
        std::fs::write(&path, "down A\n").unwrap();
        let wait = LIVE_LOOK + Duration::from_millis(5);
        let mut s = scripted("");
        s.live = Some(Live::after_what_is_there(path.clone(), Instant::now()));
        // What the file held before the start is not played.
        std::thread::sleep(wait);
        s.take_live(Instant::now());
        s.advance();
        assert_eq!(s.buttons, 0);
        // A whole line appended is taken at the next look; the line still
        // being written waits for its end.
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b"down B\nnope\ndown X").unwrap();
        file.flush().unwrap();
        std::thread::sleep(wait);
        s.take_live(Instant::now());
        assert_eq!(s.pending.len(), 1, "the bad line is skipped, the unfinished one waits");
        // (due at once: at the next poll)
        s.live = None;
        s.advance();
        assert_eq!(s.buttons, B);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_held_button_outlasts_an_earlier_press_of_it() {
        // `down` holds the button until an `up`: the release a `press` of the
        // same button left pending must not let it go.
        let mut s = scripted("0s press A 1\n0s down A\n");
        s.advance();
        std::thread::sleep(Duration::from_millis(20));
        s.advance();
        assert_eq!(s.buttons & A, A);

        // A second press holds the button for its own time from when it is made.
        let mut s = scripted("0s press B 1\n0s press B 10000\n");
        s.advance();
        std::thread::sleep(Duration::from_millis(20));
        s.advance();
        assert_eq!(s.buttons & B, B);
    }
}
