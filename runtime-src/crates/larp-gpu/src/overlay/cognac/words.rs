//! The sentences on what limits the frame rate, in the layer's language.

use larp_core::i18n::{format, text};

use super::limit::{Limit, Missing, Verdict};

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

#[cfg(test)]
mod tests {
    use super::*;
    use larp_core::i18n::display_width;

    /// The columns a row of the panel has for its label and value together.
    const COLUMNS: usize = 54;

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
}
