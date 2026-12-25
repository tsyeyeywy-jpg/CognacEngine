//! A city profile of the launcher's taken while the title runs (the
//! option `city_profile`, `larp_gpu::cardmem::CITY`): every option of the
//! file the launcher starts that profile with (`tools\presets`), the cap,
//! the render scale, the rays and frame generation among them. What stood
//! before the first one is kept, and `default` puts it back.
use std::path::PathBuf;
use std::sync::Mutex;

use larp_game::settings::When;
use larp_gpu::cardmem::CITY;

use super::{Pick, State, city_frames, file, menu, parse};

/// The player's own, whatever the profile: how the picture is seen, not what
/// it costs.
const PERSONAL: [&str; 7] = ["first_person", "motion_blur", "film_grain", "vignette", "gamma", "exposure", "reflex"];

/// The options as they were before the first profile taken in this run.
static BEFORE: Mutex<Vec<(usize, Pick)>> = Mutex::new(Vec::new());

fn preset(key: &str) -> Option<PathBuf> {
    let package = std::env::current_exe().ok()?.parent()?.parent()?.to_owned();
    Some(package.join("tools").join("presets").join(format!("settings-{key}.ini")))
}

/// The option was changed to `which`: the others follow.
pub(super) fn take(s: &mut State, which: Option<usize>) {
    let Some(city) = which.and_then(|i| CITY.get(i)) else {
        let before = std::mem::take(&mut *BEFORE.lock().unwrap_or_else(|e| e.into_inner()));
        put(s, &before, false);
        if city_frames::enabled() {
            // The launcher's settings keep the profile taken last: said, not guessed at.
            s.menu.note = Some(city_frames::kept_profile().to_owned());
        }
        return;
    };
    let read = preset(city.key).map(|path| (std::fs::read_to_string(&path), path));
    match read {
        Some((Ok(text), _)) => {
            put(s, &picks(s, &text), true);
            if city_frames::enabled() && !city_frames::keep_profile(city.key, &text) {
                s.menu.note = Some(city_frames::not_saved().to_owned());
            }
        }
        Some((Err(e), path)) => {
            tracing::warn!("settings: {}: {e}, only the profile's frame time is taken", path.display());
            s.menu.note = Some(format!("{}: {e}", path.display()));
        }
        None => {}
    }
}

/// What the options file `text` sets, of the options the menu may change in
/// this run.
fn picks(s: &State, text: &str) -> Vec<(usize, Pick)> {
    let file = file::File::parse(text);
    let mut found = Vec::new();
    for e in file.entries().filter(|e| !PERSONAL.contains(&e.key)) {
        let Some(i) = s.opts.iter().position(|o| o.def.key == e.key) else { continue };
        let o = &s.opts[i];
        if o.env.is_some() || matches!(o.when(s.live), When::Start(_)) {
            continue;
        }
        if let Some(pick) = parse(o.def, e.value) {
            found.push((i, pick));
        }
    }
    found
}

/// Changes the options to `picks`; `first`: what stood is kept, unless a
/// profile taken before has kept it.
fn put(s: &mut State, picks: &[(usize, Pick)], first: bool) {
    if first {
        let mut before = BEFORE.lock().unwrap_or_else(|e| e.into_inner());
        remember(&mut before, picks, |i| s.opts[i].wanted);
    }
    let scale = |s: &State| s.opts.iter().find(|o| o.def.key == "upscaler_mode").and_then(|o| o.wanted);
    let was = scale(s);
    for &(i, pick) in picks {
        menu::change_unsaved(s, i, pick);
    }
    menu::save_all(s);
    if scale(s) != was {
        // A new render scale has the title make its renderer again at once.
        // The options that need the same wait their turn: two so close left
        // the first one's targets on the card.
        super::resets().given = Some(std::time::Instant::now());
    }
}

/// Adds to `before` what the options `changed` stand at in `now`, but for
/// those it has already: the first profile's is what the player had.
fn remember(before: &mut Vec<(usize, Pick)>, changed: &[(usize, Pick)], now: impl Fn(usize) -> Pick) {
    for &(i, _) in changed {
        if !before.iter().any(|b| b.0 == i) {
            before.push((i, now(i)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Opt, SETTINGS, Steps, adjusted_with, menu::Menu};

    const FILES: [&str; 6] = [
        include_str!("../../../../package/tools/presets/settings-city-stable-20.ini"),
        include_str!("../../../../package/tools/presets/settings-city-quality.ini"),
        include_str!("../../../../package/tools/presets/settings-city-performance.ini"),
        include_str!("../../../../package/tools/presets/settings-city-smooth-40.ini"),
        include_str!("../../../../package/tools/presets/settings-city-smooth-60.ini"),
        include_str!("../../../../package/tools/presets/settings-city-stable-25.ini"),
    ];

    fn state() -> State {
        State {
            path: PathBuf::new(),
            file: file::File::parse(""),
            opts: SETTINGS
                .iter()
                .map(|def| Opt { def, wanted: None, running: None, queued: None, title: None, env: None })
                .collect(),
            menu: Menu::default(),
            manager: None,
            live: true,
            applied: true,
        }
    }

    /// The option's places are the list's, and each file is one the title
    /// takes whole: every key an option, every value one of its choices.
    #[test]
    fn every_line_of_the_files_is_an_option_and_a_value() {
        let def = SETTINGS.iter().find(|s| s.key == "city_profile").expect("the option");
        assert_eq!(def.choices.len(), CITY.len());
        for (i, (city, text)) in CITY.iter().zip(FILES).enumerate() {
            assert_eq!((def.choices[i].text, def.choices[i].value), (city.key, i as f64));
            let read = file::File::parse(text);
            let mut seen = Vec::new();
            for e in read.entries() {
                let def = SETTINGS.iter().find(|s| s.key == e.key).unwrap_or_else(|| panic!("{}: {}", city.key, e.key));
                assert!(matches!(parse(def, e.value), Some(Some(_))), "{}: {} = {}", city.key, e.key, e.value);
                assert!(!seen.contains(&e.key), "{}: {} twice", city.key, e.key);
                seen.push(e.key);
            }
            let value = |key: &str| read.entries().find(|e| e.key == key).map(|e| e.value);
            // The cap is the pace the profile is held to, or above it.
            let cap: f64 = value("frame_rate").expect("a cap").parse().expect("a number");
            assert!(1000.0 / cap <= f64::from(city.frame_ms), "{}", city.key);
            assert_eq!(value("texture_quality"), Some("high"), "{}", city.key);
            assert_eq!(value("texture_level_bias"), Some("0"), "{}", city.key);
        }
    }

    #[test]
    fn a_profile_leaves_what_is_the_players_own_and_what_the_run_fixes() {
        let mut s = state();
        let keys = |s: &State| picks(s, FILES[0]).into_iter().map(|(i, _)| s.opts[i].def.key).collect::<Vec<_>>();
        let all = keys(&s);
        // (The render scale too, where DLSS or FSR is there: not in a test.)
        for key in ["frame_rate", "ray_tracing", "frame_generation", "small_cull_threshold"] {
            assert!(all.contains(&key), "{key}");
        }
        assert!(PERSONAL.iter().all(|key| !all.contains(key)));
        // Filtering is made at the title's start.
        assert!(!all.contains(&"anisotropy"));
        let cap = s.opts.iter().position(|o| o.def.key == "frame_rate").expect("the cap");
        s.opts[cap].env = Some(("60".to_owned(), 60.0));
        assert!(!keys(&s).contains(&"frame_rate"));
    }

    #[test]
    fn what_stood_before_the_first_profile_is_what_comes_back() {
        let mut before = Vec::new();
        remember(&mut before, &[(3, Some(1)), (5, Some(0))], |i| (i == 3).then_some(7));
        remember(&mut before, &[(5, Some(2)), (9, None)], |_| Some(4));
        assert_eq!(before, [(3, Some(7)), (5, None), (9, Some(4))]);
    }

    /// Each step draws no more than the one before, the title's own choices
    /// above the console's are left, and what the player sees first (water,
    /// light, rays, the sun's and lamps' shadows, people, cars) has no step.
    #[test]
    fn the_steps_only_ever_lighten_and_leave_the_picture_its_light() {
        for level in 0..=4 {
            for count in [1.0, 2.0, 4.0, 8.0] {
                assert_eq!(super::super::step_for_city("ssro_sample_count", count, level), count);
            }
        }
        const TAKEN: [&str; 16] = [
            "small_cull_threshold", "object_detail_distance", "grass_lod", "lens_flares_screen_res_div_exponent",
            "shadow_grass_shadows", "shadow_alpha_shadow_quality", "shadow_particle_shadows",
            "shadow_alpha_tinted_shadows", "tessellation", "volumetrics_quality", "pom_quality", "imposter_quality",
            "alpha_transmission", "tree_quality", "decal_quality", "particle_quality",
        ];
        let mut stepped = Vec::new();
        for text in &FILES[..5] {
            let s = state();
            for (i, pick) in picks(&s, text) {
                let def = s.opts[i].def;
                let o = Opt { def, wanted: pick, running: pick, queued: None, title: None, env: None };
                let at = |level| adjusted_with(&o, level, true, Steps::City);
                assert_eq!(at(0), o.written(), "{}", def.key);
                for level in 1..=4 {
                    let (was, now) = (at(level - 1), at(level));
                    if was == now {
                        continue;
                    }
                    assert!(TAKEN.contains(&def.key), "{} at {level}", def.key);
                    // No renderer made again in the middle of a drive.
                    assert!(matches!(def.when, When::Now), "{} resets", def.key);
                    // More left out, or less drawn.
                    let more = matches!(def.key, "small_cull_threshold" | "lens_flares_screen_res_div_exponent");
                    assert!(if more { now > was } else { now < was }, "{} at {level}", def.key);
                    stepped.push(def.key);
                }
            }
        }
        for key in TAKEN {
            assert!(stepped.contains(&key), "{key} has a step no profile reaches");
        }
    }

    /// City Stable 25: the same of its eight steps, and each changes little:
    /// no distance by more than a tenth, no more than four options at once.
    #[test]
    fn the_fine_steps_lighten_a_little_at_a_time() {
        const LEFT: [&str; 17] = [
            "ssro_sample_count", "directional_shadow_quality", "local_shadow_quality", "shadow_soft_shadows",
            "lighting_quality", "global_illumination_quality", "reflection_quality", "water_reflection_ssr",
            "water_surface_wave_sim_quality", "texture_quality", "texture_streaming_quality", "people_texture_limit",
            "water_reflection_res_x", "water_reflection_res_y", "tree_quality", "decal_quality", "vehicle_hd_count",
        ];
        let city = CITY.iter().position(|c| c.fine()).expect("the profile of small steps");
        let s = state();
        let picks = picks(&s, FILES[city]);
        for key in LEFT {
            assert!(picks.iter().any(|&(i, _)| s.opts[i].def.key == key), "{key} is not in the file");
        }
        let mut changed = vec![0; usize::from(CITY[city].steps) + 1];
        let mut last = Vec::new();
        for (i, pick) in picks {
            let def = s.opts[i].def;
            let o = Opt { def, wanted: pick, running: pick, queued: None, title: None, env: None };
            let at = |level| adjusted_with(&o, level, true, Steps::Fine { short: false }).unwrap();
            let base = o.written().unwrap();
            assert_eq!(at(0), base, "{}", def.key);
            for level in 1..=CITY[city].steps {
                let (was, now) = (at(level - 1), at(level));
                if was == now {
                    continue;
                }
                assert!(!LEFT.contains(&def.key), "{} at {level}", def.key);
                assert!(matches!(def.when, When::Now), "{} resets", def.key);
                let more = matches!(def.key, "small_cull_threshold" | "lens_flares_screen_res_div_exponent");
                assert!(if more { now > was } else { now < was }, "{} at {level}", def.key);
                if matches!(def.key, "object_detail_distance" | "grass_lod") {
                    assert!((was - now) / base < 0.11, "{} at {level}: {was} to {now}", def.key);
                }
                changed[usize::from(level)] += 1;
            }
            last.push((def.key, at(CITY[city].steps)));
            // Memory: the far textures alone, at any step.
            for level in [0, 8] {
                let short = adjusted_with(&o, level, true, Steps::Fine { short: true }).unwrap();
                assert_eq!(short != at(level), def.key == "texture_distance_all", "{}", def.key);
            }
        }
        // (The third has the shadows of grass and glass, the two distances and the cull size.)
        assert!(changed[1..].iter().all(|n| (1..=6).contains(n)), "{changed:?}");
        let last = |key: &str| last.iter().find(|l| l.0 == key).map(|l| l.1).unwrap();
        assert!(last("object_detail_distance") >= 0.6 && last("grass_lod") >= 0.45 && last("small_cull_threshold") <= 4.0);
    }
}
