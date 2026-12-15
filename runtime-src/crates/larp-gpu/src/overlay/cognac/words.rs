//! The sentences on what limits the frame rate and what is short, in the
//! layer's language: the F9 panel's rows and the settings menu's.

use std::time::{Duration, Instant};

use larp_core::i18n::{display_width, format, text};

use super::limit::{Limit, Missing, Said, Verdict};
use super::notice::{HeldUp, Memory};

/// The columns a row of the panel has for its label and its value together.
const COLUMNS: usize = 54;

pub(super) fn state(limit: Limit) -> &'static str {
    text(match limit {
        Limit::Gpu => "f9.limit.gpu",
        Limit::Cpu => "f9.limit.cpu",
        Limit::Pipelines => "f9.limit.pipelines",
        Limit::Streaming => "f9.limit.streaming",
        Limit::Memory => "f9.limit.memory",
        Limit::Cap => "f9.limit.cap",
        Limit::Mixed => "f9.limit.mixed",
        Limit::NotEnough(_) => "f9.limit.little",
    })
}

/// The figures a verdict rests on.
pub(super) fn why(v: &Verdict) -> String {
    let (ms, share) = (format!("{:.1}", v.ms), format!("{:.0}", v.share));
    let key = match v.limit {
        Limit::Gpu | Limit::Cpu | Limit::Mixed => {
            // The card's clock has answered in each of the three.
            let busy = format!("{:.0}", v.busy.unwrap_or(0.0));
            return format("f9.why.card", &[&ms, &share, &busy]);
        }
        Limit::Cap => {
            let fps = format!("{:.0}", 1e6 / v.pace_us.max(1) as f32);
            return format("f9.why.cap", &[&fps, &ms]);
        }
        // Over the budget, with no burst of page faults to show for it.
        Limit::Memory if v.share == 0.0 => "f9.why.budget",
        Limit::Memory => "f9.why.memory",
        Limit::Pipelines => "f9.why.pipelines",
        Limit::Streaming => "f9.why.streaming",
        Limit::NotEnough(Missing::Frames) => "f9.why.frames",
        Limit::NotEnough(Missing::CardClock) => "f9.why.clock",
        Limit::NotEnough(Missing::FenceWaits) => "f9.why.fence",
    };
    format(key, &[&ms, &share])
}

fn gib(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / (1u64 << 30) as f64)
}

/// The card's memory in use, the system's budget and what is left of it.
fn card_memory(memory: &Memory) -> String {
    memory.card.map_or_else(
        || text("f9.no_data").to_owned(),
        |[used, budget]| format("f9.vram.figures", &[&gib(used), &gib(budget), &gib(budget.saturating_sub(used))]),
    )
}

/// The PC's memory available, and what is left to commit.
pub(super) fn pc_memory(memory: &Memory) -> String {
    memory.pc.map_or_else(
        || text("f9.no_data").to_owned(),
        |[available, commit]| format("f9.ram.figures", &[&gib(available), &gib(commit)]),
    )
}

/// The frames a wait for a pipeline held up, or, where there were none, the
/// pipelines `making` in the background.
pub(super) fn pipelines(held_up: &HeldUp, making: u64) -> String {
    if held_up.frames == 0 {
        format("f9.pipelines.background", &[&making])
    } else {
        format("f9.pipelines.waited", &[&held_up.frames, &held_up.longest_us.div_ceil(1000)])
    }
}

/// The label of [`Reflex`]'s row: a name, the same in every language.
pub(super) const REFLEX: &str = "NVIDIA Reflex";

/// How NVIDIA Reflex stands, as far as `crate::reflex` gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Reflex {
    Off,
    /// The driver took the mode, and frames are presented with their numbers.
    /// How long it holds the game's tick back is not given: the log has that
    /// ("Reflex: N sleeps before a game tick").
    On,
    /// Asked for and not on, with the settings menu's reason.
    Asked(String),
}

impl Reflex {
    /// From `status`, why the mode asked for does not stand (empty where it
    /// does, and off is one), and the number of the frame being presented
    /// with it, 0 where the driver has it off.
    fn of(status: String, presenting: u64) -> Reflex {
        match (status.is_empty(), presenting) {
            (false, _) => Reflex::Asked(status),
            (true, 0) => Reflex::Off,
            (true, _) => Reflex::On,
        }
    }

    pub(super) fn now() -> Reflex {
        Reflex::of(crate::reflex::status(), crate::reflex::presenting())
    }

    /// The row's value, in the menu's words for on and off. A reason too long
    /// for the row is cut: the menu has the whole of it.
    pub(super) fn said(&self) -> String {
        match self {
            Reflex::Off => text("menu.choice.off").to_owned(),
            Reflex::On => text("menu.choice.on").to_owned(),
            Reflex::Asked(why) => cut(why, COLUMNS - REFLEX.len() - 2),
        }
    }
}

/// `s` in `columns` at most, its end left out where it is longer.
fn cut(s: &str, columns: usize) -> String {
    if display_width(s) <= columns {
        return s.to_owned();
    }
    let mut out = String::new();
    for c in s.chars() {
        if display_width(&out) + display_width(c.encode_utf8(&mut [0; 4])) + 1 > columns {
            break;
        }
        out.push(c);
    }
    out.truncate(out.trim_end().len());
    out + "…"
}

/// The time of day `ago` before `now` (hours, minutes and seconds).
fn time_of_day([h, m, s]: [u16; 3], ago: Duration) -> String {
    const DAY: u64 = 86_400;
    let now = u64::from(h) * 3600 + u64::from(m) * 60 + u64::from(s);
    let then = (now + DAY - ago.as_secs() % DAY) % DAY;
    format!("{:02}:{:02}:{:02}", then / 3600, then / 60 % 60, then % 60)
}

/// The PC's time of day at `at`.
fn clock(at: Instant) -> String {
    let mut now = windows_sys::Win32::Foundation::SYSTEMTIME::default();
    // SAFETY: a plain query into a structure of ours.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut now) };
    time_of_day([now.wHour, now.wMinute, now.wSecond], at.elapsed())
}

/// What the settings menu says of it all (`crate::overlay::perf`): the state
/// last `said`, the figures it rests on and since when it stands, and what
/// lasts. `shown`: the panel shows, and the state is the current one.
pub(super) fn diagnosis(said: Option<Said>, shown: bool, held_up: &HeldUp, memory: &Memory) -> crate::overlay::perf::Diagnosis {
    let mut notices = Vec::new();
    if let Some(since) = memory.card_short {
        notices.push(format("f9.notice.vram", &[&card_memory(memory), &clock(since)]));
    }
    if let Some(since) = memory.pc_short {
        notices.push(format("f9.notice.ram", &[&pc_memory(memory), &clock(since)]));
    }
    if let Some(last) = held_up.last {
        notices.push(format("f9.notice.pipelines", &[&held_up.frames, &held_up.longest_us.div_ceil(1000), &clock(last)]));
    }
    let (state_now, about) = match said {
        None => (text("f9.limit.little"), text("f9.hidden").to_owned()),
        Some(Said { verdict, since, .. }) if shown => {
            (state(verdict.limit), format("f9.since", &[&why(&verdict), &clock(since)]))
        }
        // The panel was closed on it: what it was, and when.
        Some(Said { verdict, at, .. }) => (state(verdict.limit), format("f9.then", &[&why(&verdict), &clock(at)])),
    };
    crate::overlay::perf::Diagnosis { state: state_now.to_owned(), about, notices }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every language's text of `key`, with `args` in place of `{0}` on.
    fn in_every_language(key: &str, args: &[&str]) -> Vec<(String, String)> {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../locales");
        let mut out = Vec::new();
        for entry in std::fs::read_dir(folder).expect("the locales' folder") {
            let path = entry.expect("an entry").path();
            let json = std::fs::read_to_string(&path).expect("a locale");
            let start = format!("\"{key}\": \"");
            let line = json.lines().find_map(|l| l.trim_start().strip_prefix(&start));
            let line = line.unwrap_or_else(|| panic!("{key} is not in {}", path.display()));
            let mut said = line.trim_end_matches([',', '"']).to_owned();
            for (i, arg) in args.iter().enumerate() {
                said = said.replace(&format!("{{{i}}}"), arg);
            }
            out.push((path.file_stem().expect("a name").to_string_lossy().into_owned(), said));
        }
        assert_eq!(out.len(), 11, "every language");
        out.sort();
        out
    }

    /// Each row of the panel fits its width in every language, with the
    /// widest figures it can have.
    #[test]
    fn the_rows_fit_the_panel_in_every_language() {
        const LIMITS: [&str; 8] = ["gpu", "cpu", "pipelines", "streaming", "memory", "cap", "mixed", "little"];
        const WHYS: [(&str, &[&str]); 9] = [
            ("card", &["999.9", "100", "100"]),
            ("pipelines", &["999.9", "100"]),
            ("streaming", &["999.9", "100"]),
            ("memory", &["999.9", "100"]),
            ("budget", &[]),
            ("cap", &["240", "99.9"]),
            ("frames", &[]),
            ("clock", &[]),
            ("fence", &[]),
        ];
        let mut rows: Vec<(String, String, &[&str])> =
            LIMITS.iter().map(|l| ("f9.limit.row".to_owned(), format!("f9.limit.{l}"), &[][..])).collect();
        rows.extend(WHYS.iter().map(|&(w, args)| ("f9.why.row".to_owned(), format!("f9.why.{w}"), args)));
        for (label, value, args) in [
            ("f9.ram.row", "f9.ram.figures", &["127.9", "255.9"][..]),
            ("f9.pipelines.row", "f9.pipelines.background", &["9999"][..]),
            ("f9.pipelines.row", "f9.pipelines.waited", &["9999", "99999"][..]),
            ("f9.ram.row", "f9.no_data", &[][..]),
        ] {
            rows.push((label.to_owned(), value.to_owned(), args));
        }
        for (label, value, args) in rows {
            for ((language, label), (_, value)) in
                in_every_language(&label, &[]).into_iter().zip(in_every_language(&value, args))
            {
                let wide = display_width(&label) + 2 + display_width(&value);
                assert!(wide <= COLUMNS, "{language}: {wide} columns: {label}  {value}");
                assert!(!value.contains('{'), "{language}: {value}");
            }
        }
        for (language, title) in in_every_language("f9.limit.title", &[]) {
            assert!(display_width(&title) <= 48, "{language}: {title}");
        }
    }

    /// The title's clock stands between two words of the panel's first line.
    #[test]
    fn the_games_clock_fits_the_first_line_in_every_language() {
        const BETWEEN: usize = 39;
        const WEATHER: [&str; 11] = [
            "clear", "cloudy", "overcast", "haze", "fog", "drizzle", "rain", "heavy_rain", "thunderstorm", "tropical_storm", "hurricane",
        ];
        let mut said = in_every_language("f9.clock.none", &[]);
        said.extend(in_every_language("f9.clock", &["14:35"]));
        for weather in WEATHER {
            let words = in_every_language(&format!("f9.weather.{weather}"), &[]);
            for ((language, line), (_, word)) in in_every_language("f9.clock.weather", &["14:35"]).into_iter().zip(words) {
                said.push((language, line.replace("{1}", &word)));
            }
        }
        for (language, line) in said {
            assert!(line.contains("14:35") || !line.contains('{'), "{language}: {line}");
            assert!(display_width(&line) <= BETWEEN, "{language}: {} columns: {line}", display_width(&line));
        }
    }

    /// The lines of `text` in the classic menu, `columns` wide, broken as its
    /// own `wrap` breaks them: between words, and a word longer than a line
    /// anywhere.
    fn lines(text: &str, columns: usize) -> usize {
        let (mut lines, mut at) = (1, 0);
        for word in text.split_whitespace() {
            let wide = display_width(word);
            let gap = usize::from(at > 0);
            if at + gap + wide <= columns {
                at += gap + wide;
            } else if wide <= columns {
                (lines, at) = (lines + 1, wide);
            } else {
                at += gap;
                for c in word.chars() {
                    let one = display_width(c.encode_utf8(&mut [0; 4]));
                    if at + one > columns {
                        (lines, at) = (lines + 1, 0);
                    }
                    at += one;
                }
            }
        }
        lines
    }

    /// The classic menu gives the state's figures two lines of 74 columns and
    /// each notice one (`larp_hle::settings::menu`).
    #[test]
    fn the_menus_sentences_fit_its_lines_in_every_language() {
        const MENU: usize = 74;
        let whys = in_every_language("f9.why.card", &["999.9", "100", "100"]);
        for key in ["f9.since", "f9.then"] {
            for (language, why) in &whys {
                let said = in_every_language(key, &[why, "23:59:59"]);
                let (_, said) = said.iter().find(|(l, _)| l == language).expect("the same languages");
                assert!(lines(said, MENU) <= 2, "{language}: {said}");
            }
        }
        for (language, said) in in_every_language("f9.hidden", &[]) {
            assert!(lines(&said, MENU) <= 2, "{language}: {said}");
            assert!(said.contains("F9"), "{language}: {said}");
        }
        let card = in_every_language("f9.vram.figures", &["23.9", "24.0", "23.9"]);
        let pc = in_every_language("f9.ram.figures", &["127.9", "255.9"]);
        for (key, figures) in [("f9.notice.vram", &card), ("f9.notice.ram", &pc)] {
            for (language, figures) in figures {
                let said = in_every_language(key, &[figures, "23:59:59"]);
                let (_, said) = said.iter().find(|(l, _)| l == language).expect("the same languages");
                assert!(display_width(said) <= MENU, "{language}: {} columns: {said}", display_width(said));
            }
        }
        for (language, said) in in_every_language("f9.notice.pipelines", &["9999", "99999", "23:59:59"]) {
            assert!(display_width(&said) <= MENU, "{language}: {} columns: {said}", display_width(&said));
        }
        // The row's label beside its value, which has the room up to the edge.
        for (language, label) in in_every_language("f9.menu.label", &[]) {
            assert!(display_width(&label) <= 31, "{language}: {label}");
        }
        for limit in ["gpu", "cpu", "pipelines", "streaming", "memory", "cap", "mixed", "little"] {
            for (language, state) in in_every_language(&format!("f9.limit.{limit}"), &[]) {
                assert!(display_width(&state) <= 41, "{language}: {} columns: {state}", display_width(&state));
            }
        }
    }

    fn verdict(limit: Limit) -> Verdict {
        Verdict { limit, share: 36.4, ms: 21.34, busy: Some(99.6), pace_us: 8_333 }
    }

    #[test]
    fn a_state_is_said_with_the_figures_it_rests_on() {
        assert_eq!(why(&verdict(Limit::Gpu)), "GPU wait 21.3 ms (36%), GPU busy 100%");
        assert_eq!(why(&verdict(Limit::Mixed)), "GPU wait 21.3 ms (36%), GPU busy 100%");
        assert_eq!(why(&verdict(Limit::Cap)), "limit 120 FPS, 21.3 ms a frame to spare");
        assert_eq!(why(&verdict(Limit::Pipelines)), "waits of 21.3 ms a frame (36%)");
        assert_eq!(why(&verdict(Limit::Memory)), "page-fault bursts, 21.3 ms a frame (36%)");
        let over = Verdict { share: 0.0, ms: 0.0, ..verdict(Limit::Memory) };
        assert_eq!(why(&over), "video memory in use is over its budget");
        assert_eq!(why(&verdict(Limit::NotEnough(Missing::Frames))), "under 30 frames so far");
        assert_eq!(state(Limit::NotEnough(Missing::CardClock)), "not enough data");
    }

    #[test]
    fn memory_is_said_in_gib_or_not_at_all() {
        let memory = Memory { card: Some([8 << 30, 11 << 30]), pc: Some([10 << 30, 21 << 30]), ..Memory::default() };
        assert_eq!(card_memory(&memory), "8.0 of 11.0 GiB, 3.0 free");
        assert_eq!(pc_memory(&memory), "10.0 GiB free, 21.0 with the page file");
        // Over the budget nothing is left of it.
        assert_eq!(card_memory(&Memory { card: Some([12 << 30, 11 << 30]), ..memory }), "12.0 of 11.0 GiB, 0.0 free");
        assert_eq!(card_memory(&Memory::default()), "no data");
        assert_eq!(pc_memory(&Memory::default()), "no data");
    }

    #[test]
    fn background_pipelines_are_told_from_frames_that_waited() {
        assert_eq!(pipelines(&HeldUp::default(), 13), "13 in the background, no frame waited");
        let h = HeldUp { frames: 3, longest_us: 244_100, last: None };
        assert_eq!(pipelines(&h, 13), "frames that waited: 3, up to 245 ms");
    }

    #[test]
    fn reflex_is_off_on_or_asked_for_with_the_reason() {
        assert_eq!(Reflex::of(String::new(), 0), Reflex::Off);
        assert_eq!(Reflex::of(String::new(), 4711), Reflex::On);
        assert_eq!((Reflex::Off.said(), Reflex::On.said()), ("off".to_owned(), "on".to_owned()));
        let refused = Reflex::of("The driver refused the mode.".to_owned(), 0);
        assert_eq!(refused.said(), "The driver refused the mode.");
        // Another mode is asked for while one stands: not yet the driver's.
        let next = Reflex::of("Given to the driver at the title's next frame.".to_owned(), 4711);
        assert!(matches!(next, Reflex::Asked(_)));
        let long = Reflex::Asked("Not there: no nvapi64.dll: the card's driver is not NVIDIA's.".to_owned());
        assert_eq!(long.said(), "Not there: no nvapi64.dll: the card's…");
        assert!(REFLEX.len() + 2 + display_width(&long.said()) <= COLUMNS);
    }

    #[test]
    fn a_text_is_cut_by_columns_not_by_bytes() {
        assert_eq!(cut("Драйвер", 7), "Драйвер");
        assert_eq!(cut("Драйвер отклонил", 8), "Драйвер…");
        // Two columns a character.
        assert_eq!(cut("驱动拒绝了此模式", 9), "驱动拒绝…");
        assert_eq!(cut("abc", 0), "…");
    }

    #[test]
    fn a_time_past_is_said_by_the_clock() {
        let ago = Duration::from_secs;
        assert_eq!(time_of_day([14, 2, 11], ago(0)), "14:02:11");
        assert_eq!(time_of_day([14, 2, 11], ago(131)), "14:00:00");
        // Yesterday, and days ago.
        assert_eq!(time_of_day([0, 0, 5], ago(10)), "23:59:55");
        assert_eq!(time_of_day([0, 0, 5], ago(2 * 86_400 + 10)), "23:59:55");
    }

    #[test]
    fn the_menu_has_the_state_its_figures_its_time_and_what_lasts() {
        let now = Instant::now();
        let said = Some(Said { verdict: verdict(Limit::Gpu), since: now, at: now });
        let memory = Memory { card: Some([11 << 30, 11 << 30]), card_short: Some(now), ..Memory::default() };
        let d = diagnosis(said, true, &HeldUp { frames: 3, longest_us: 245_000, last: Some(now) }, &memory);
        assert_eq!(d.state, "graphics card (GPU)");
        assert!(d.about.starts_with("GPU wait 21.3 ms (36%), GPU busy 100%; since "), "{}", d.about);
        assert_eq!(d.notices.len(), 2, "{:?}", d.notices);
        assert!(d.notices[0].contains("11.0 of 11.0 GiB, 0.0 free"), "{:?}", d.notices);
        assert!(d.notices[1].contains("3") && d.notices[1].contains("245 ms"), "{:?}", d.notices);
        // The panel closed on it, and never opened.
        let d = diagnosis(said, false, &HeldUp::default(), &Memory::default());
        assert!(d.about.contains("F9") && d.notices.is_empty(), "{}", d.about);
        let d = diagnosis(None, false, &HeldUp::default(), &Memory::default());
        assert_eq!(d.state, "not enough data");
        assert!(d.about.contains("F9"), "{}", d.about);
    }
}
