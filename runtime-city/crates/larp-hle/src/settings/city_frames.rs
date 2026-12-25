//! City settings are shared with the launcher. Never load a provider from
//! the render thread. Changes needing new swap-chain proxies go through launch.ps1.
use super::extra::Start;
use larp_gpu::{dlssfg, framewarp, slfg};
use serde_json::Value;
use std::{
    env, fs, io,
    path::PathBuf,
    sync::{Mutex, OnceLock},
};

pub(super) fn enabled() -> bool {
    env::var("COGNAC_CITY_FRAMES").as_deref() == Ok("1")
        && env::var("COGNAC_SAFE_MODE").as_deref() != Ok("1")
}

fn tr(ru: &'static str, en: &'static str) -> &'static str {
    if larp_core::i18n::language().starts_with("ru") {
        ru
    } else {
        en
    }
}

pub(super) fn label(key: &str) -> Option<&'static str> {
    Some(match key {
        "city_fg" => tr("Генерация кадров", "Frame Generation"),
        "city_gen" => tr("Генератор", "Frame generator"),
        "city_mfg" => "MFG Unlocker · RTX 30",
        "city_warp" => "Reflex 2 Frame Warp",
        "city_reach" => tr("Предел Frame Warp", "Frame Warp limit"),
        _ => return None,
    })
}

pub(super) fn help(key: &str) -> Option<String> {
    let text = match key {
        "city_fg" => tr(
            "2×–6×. При низком FPS начните с 2×. Множитель меняется сразу для работающего генератора.",
            "2×–6×. Start at 2× for low base FPS. A running generator takes multiplier changes live.",
        ),
        "city_gen" => tr(
            "Авто: FSR 2×, MVFG 3×–6×. DLSS зависит от видеокарты и Streamline.",
            "Auto uses FSR at 2× and MVFG at 3×–6×. DLSS depends on GPU and Streamline support.",
        ),
        "city_mfg" => tr(
            "Сторонний мод для RTX 30. Включает DLSS и Streamline, отключает Frame Warp. Установите комплект в Компонентах и перезапустите через лаунчер.",
            "Third-party RTX 30 mod. Selects DLSS and Streamline and disables Frame Warp. Install via Components and restart via launcher.",
        ),
        "city_warp" => tr(
            "Коррекция поворота камеры. Включает DLSS, отключает генерацию. Нужна проверенная библиотека из Компонентов.",
            "Late camera correction. Selects DLSS and disables generation. Requires the verified library from Components.",
        ),
        "city_reach" => tr(
            "Начните с 1,9°. Уменьшите при искажении краёв.",
            "Start at 1.9°. Reduce if edges distort.",
        ),
        _ => return None,
    };
    let status = if matches!(key, "city_warp" | "city_reach") {
        framewarp::status()
    } else {
        dlssfg::status()
    };
    Some(if status.is_empty() {
        text.to_owned()
    } else {
        format!("{status}  {text}")
    })
}

fn path() -> io::Result<PathBuf> {
    Ok(env::current_exe()?
        .parent()
        .and_then(|p| p.parent())
        .ok_or(io::ErrorKind::NotFound)?
        .join("cognac-settings.json"))
}

fn read() -> io::Result<Value> {
    let raw = fs::read_to_string(path()?)?;
    let data: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
    if !data.is_object() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(data)
}

static DISPLAY: OnceLock<Mutex<Value>> = OnceLock::new();

fn display() -> std::sync::MutexGuard<'static, Value> {
    DISPLAY
        .get_or_init(|| Mutex::new(read().unwrap_or_default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

pub(super) fn current(row: &Start) -> usize {
    let (field, default) = match row.key {
        "city_fg" => ("fg", "off"),
        "city_gen" => ("fg_gen", "auto"),
        "city_mfg" => ("mfg_unlocker", "0"),
        "city_warp" => ("frame_warp", "0"),
        _ => ("frame_warp_deg", "1.9"),
    };
    let data = display();
    let value = data[field].as_str().unwrap_or(default);
    row.values.iter().position(|v| v.0 == value).unwrap_or(0)
}

fn update(c: &mut Value, key: &str, value: &str) {
    match key {
        "city_reach" => {
            c["frame_warp_deg"] = value.into();
            return;
        }
        "city_warp" => {
            c["frame_warp"] = value.into();
            if value == "0" {
                return;
            }
            c["upscaler"] = "dlss".into();
            c["fg"] = "off".into();
            c["fg_gen"] = "auto".into();
        }
        "city_mfg" => {
            c["mfg_unlocker"] = value.into();
            if value == "1" {
                c["upscaler"] = "dlss".into();
                c["fg_gen"] = "dlss".into();
                if c["fg"].is_null() || c["fg"] == "off" {
                    c["fg"] = "2x".into();
                }
            } else if c["fg_gen"] == "dlss" {
                c["fg"] = "off".into();
                c["fg_gen"] = "auto".into();
            }
        }
        "city_gen" => {
            c["fg_gen"] = value.into();
            if value == "fsr" && c["fg"] != "off" {
                c["fg"] = "2x".into();
            }
        }
        "city_fg" => {
            c["fg"] = value.into();
            if !matches!(value, "off" | "2x") && c["fg_gen"] == "fsr" {
                c["fg_gen"] = "mvfg".into();
            }
        }
        _ => return,
    }
    if c["fg"] == "off" || c["fg_gen"] != "dlss" {
        c["mfg_unlocker"] = "0".into();
    }
    if c["fg"] != "off" {
        c["frame_warp"] = "0".into();
        if c["upscaler"] == "off" {
            c["upscaler"] = "fsr".into();
        }
    }
}

/// The launcher's settings of a city profile, from its options file: the
/// same values as its own list sets (`backend/runtimes.py`).
fn update_profile(c: &mut Value, key: &str, preset: &str) {
    for (name, value) in [
        ("profile", key), ("console", "series-x"), ("output", "2560x1440"), ("upscaler", "dlss"),
        ("neural", "0"), ("pacing", "1"), ("mips", "1024"), ("texture_detail", "0"), ("reflex", "boost"),
        ("fg_gen", "auto"), ("mfg_unlocker", "0"),
    ] {
        c[name] = value.into();
    }
    // The clean DLSS model, unless the fast one was picked in the menu ([`keep_model`]).
    c["preset"] = if c["dlss_model"] == "K" { "K" } else { "M" }.into();
    for e in super::file::File::parse(preset).entries() {
        let (name, value) = match (e.key, e.value) {
            ("frame_rate", v) => ("cap", v),
            ("upscaler_mode", "0.6") => ("scale", "0.60"),
            ("upscaler_mode", "quality") => ("scale", "0.667"),
            ("upscaler_mode", "performance") => ("scale", "0.5"),
            ("upscaler_sharpening", v) => ("sharp", v),
            ("frame_generation", v) => ("fg", v),
            ("anisotropy", v) => ("af", v),
            _ => continue,
        };
        c[name] = value.into();
    }
    if c["fg"] != "off" {
        c["frame_warp"] = "0".into();
    }
}

/// Keeps a city profile taken in the menu for the next start through the
/// launcher. `false`: not written.
pub(super) fn keep_profile(key: &str, preset: &str) -> bool {
    match persist(|c| update_profile(c, key, preset)) {
        Ok(c) => *display() = c,
        Err(e) => {
            tracing::warn!("cognac-settings.json not written: {e}");
            return false;
        }
    }
    true
}

/// Keeps the DLSS model picked in the menu for the next start through the
/// launcher; none: the city profiles' own, M. `dlss_model` says that it was
/// picked: a K in `preset` alone may be an older profile's.
pub(super) fn keep_model(model: Option<&str>) {
    if !path().is_ok_and(|p| p.is_file()) {
        return;
    }
    match persist(|c| set_model(c, model)) {
        Ok(c) => *display() = c,
        Err(e) => tracing::warn!("cognac-settings.json not written: {e}"),
    }
}

fn set_model(c: &mut Value, model: Option<&str>) {
    c["preset"] = model.unwrap_or("M").into();
    c["dlss_model"] = model.unwrap_or("").into();
}

pub(super) fn not_saved() -> &'static str {
    tr(
        "Профиль включён до выхода из игры: cognac-settings.json не записан.",
        "The profile is on until you leave the game: cognac-settings.json was not written.",
    )
}

pub(super) fn kept_profile() -> &'static str {
    tr(
        "Настройки до профиля возвращены. Следующий запуск из лаунчера: последний выбранный профиль.",
        "Set back to what it was before the profile. The next start from the launcher uses the profile chosen last.",
    )
}

fn persist(change: impl FnOnce(&mut Value)) -> io::Result<Value> {
    let mut data = read()?;
    change(&mut data);
    let file = path()?;
    let temp = file.with_extension(format!("{}.tmp", std::process::id()));
    use std::io::Write;
    let mut out = fs::File::create_new(&temp)?;
    let result = (|| {
        out.write_all(&serde_json::to_vec_pretty(&data)?)?;
        out.sync_all()?;
        drop(out);
        fs::rename(&temp, file)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result?;
    Ok(data)
}

pub(super) fn live(key: &str) -> bool {
    match key {
        "city_warp" => framewarp::latewarp_dll_path().is_some() && !slfg::live(),
        "city_fg" => {
            let c = display();
            (c["fg_gen"] == "dlss") == slfg::live()
                && (c["mfg_unlocker"] == "1") == larp_gpu::mfg::external_loaded()
                && env::var("COGNAC_UPSCALER").as_deref() != Ok("off")
        }
        _ => false,
    }
}

pub(super) fn change(key: &str, value: &str) -> String {
    let saved = tr(
        "Сохранено. Перезапустите игру через лаунчер.",
        "Saved. Restart the game via the launcher.",
    );
    let live = tr("Применено", "Applied");
    if !enabled() {
        return tr("Недоступно", "Unavailable").into();
    }
    if key == "city_mfg" && value == "1" {
        let installed = path()
            .ok()
            .and_then(|p| {
                p.parent().map(|dir| {
                    [
                        "bin/mfg/MFGUnlocker.dll",
                        "bin/streamline/sl.interposer.dll",
                        "bin/streamline/sl.dlss_g.dll",
                    ]
                    .iter()
                    .all(|file| dir.join(file).is_file())
                })
            })
            .unwrap_or(false);
        if !installed {
            return tr(
                "Установите MFG Unlocker и Streamline в Компонентах.",
                "Install MFG Unlocker and Streamline in Components.",
            )
            .into();
        }
    }
    let Ok(c) = persist(|c| update(c, key, value)) else {
        return tr(
            "Ошибка записи cognac-settings.json",
            "Could not save cognac-settings.json",
        )
        .into();
    };
    *display() = c.clone();
    if key == "city_reach" {
        if let Ok(deg) = value.parse() {
            framewarp::adjust_reach(deg);
        }
        return live.into();
    }
    if key == "city_warp" && value == "1" {
        dlssfg::ask(0);
    }
    if key == "city_warp" && framewarp::toggle_verified(value == "1") {
        return live.into();
    }
    if key == "city_fg" || (key == "city_gen" && c["fg"] != "off") {
        let value = c["fg"].as_str().unwrap_or("off");
        let count = match value {
            "2x" => 1,
            "3x" => 2,
            "4x" => 3,
            "5x" => 4,
            "6x" => 5,
            _ => 0,
        };
        let generator = match c["fg_gen"].as_str() {
            Some("dlss") => 1,
            Some("mvfg") => 3,
            Some("fsr") => 2,
            _ if count > 1 => 3,
            _ => 2,
        };
        if count == 0 {
            dlssfg::ask(0);
            return live.into();
        }
        if self::live("city_fg") {
            if framewarp::active() {
                framewarp::toggle_verified(false);
            }
            dlssfg::ask_generator(Some(generator));
            dlssfg::ask(count);
            return live.into();
        }
    }
    saved.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn exclusive_modes_preserve_unrelated_fields() {
        let mut c = json!({"fg":"off","frame_warp":"1","profile":"custom"});
        update(&mut c, "city_mfg", "1");
        assert_eq!(c["fg"], "2x");
        assert_eq!(c["fg_gen"], "dlss");
        assert_eq!(c["frame_warp"], "0");
        for v in ["3x", "4x", "5x", "6x"] {
            update(&mut c, "city_fg", v);
            assert_eq!(c["fg"], v);
            assert_eq!(c["mfg_unlocker"], "1");
        }
        update(&mut c, "city_warp", "1");
        assert_eq!(c["fg"], "off");
        assert_eq!(c["mfg_unlocker"], "0");
        assert_eq!(c["profile"], "custom");
        update(&mut c, "city_reach", "2.3");
        assert_eq!(c["frame_warp_deg"], "2.3");
    }

    #[test]
    fn a_city_profile_is_kept_whole_and_leaves_the_rest() {
        let mut c = json!({"profile":"console","console":"ps5-pro","controls":"pad","mods":"0","frame_warp":"1","cap":"60","fg":"off"});
        update_profile(&mut c, "city-smooth-60", "[picture]\nframe_rate = 20\nupscaler_mode = performance ; half\nupscaler_sharpening = 0.4\nframe_generation = 3x\nanisotropy = 16x\n");
        for (key, value) in [
            ("profile", "city-smooth-60"), ("console", "series-x"), ("cap", "20"), ("scale", "0.5"), ("sharp", "0.4"),
            ("fg", "3x"), ("fg_gen", "auto"), ("af", "16x"), ("frame_warp", "0"), ("controls", "pad"), ("mods", "0"),
        ] {
            assert_eq!(c[key], value, "{key}");
        }
        assert_eq!(c["preset"], "M", "the profiles' own");
        for (picked, keeps) in [(Some("K"), "K"), (Some("M"), "M"), (None, "M")] {
            set_model(&mut c, picked);
            assert_eq!(c["preset"], keeps);
            update_profile(&mut c, "city-stable-25", "");
            assert_eq!(c["preset"], keeps);
        }
    }

    #[test]
    fn fsr_only_generates_one_frame() {
        let mut c = json!({"fg":"2x","fg_gen":"fsr"});
        update(&mut c, "city_fg", "6x");
        assert_eq!(c["fg_gen"], "mvfg");
        update(&mut c, "city_gen", "fsr");
        assert_eq!(c["fg"], "2x");
        update(&mut c, "city_fg", "off");
        assert_eq!(c["mfg_unlocker"], "0");
    }
}
