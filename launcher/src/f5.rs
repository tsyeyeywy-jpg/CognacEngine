//! OptiScaler-F5 (janblade/OptiScaler-F5-DLSSNR-Multipass): OptiScaler with DLSS 5 Neural Rendering and a menu of its own, for GeForce RTX.
//!
//! Off unless the player switches it on. For a start with it, OptiScaler goes beside `congac-native.exe` as `dxgi.dll`, with its forwarder and the
//! Neural Rendering library the player has installed. A start without it takes them away again. What is there and is not ours is never touched: then
//! the game does not start with the switch on, and says which file it is.
//!
//! How it is set up (which file goes where, what its settings say) is after Tequila 2.0's `optiscaler_xefg.rs` (GPL-3.0). Here it makes no frames in
//! between, and the picture still goes through DLSS and Ray Reconstruction as the engine asks for them.

use crate::config::{LauncherConfig, resolve_path};
use crate::runner::RtxGen;
use std::{
    fs,
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
};

const PROXY: &str = "dxgi.dll";
const FORWARDER: &str = "nvngx.dll_dlssnr.dll";
const MODEL: &str = "nvngx_dlssnr.dll";
const SETTINGS: &str = "OptiScaler.ini";
/// Where the player's settings wait while the switch is off.
const SAVED: &str = "OptiScaler.saved.ini";
const MARKER: &str = ".congac-optiscaler-f5.txt";
const HEADER: &str = "# CONGAC-OPTISCALER-F5 v1";
/// Everything that is ever written into the game program's folder but the marker and the saved settings.
const PLACED: [&str; 4] = [PROXY, FORWARDER, MODEL, SETTINGS];

/// What its first start has: on, and before the upscaler, as its guide says to begin. From then on its own menu decides.
const FIRST: &str = "[DlssNr]\nEnabled=true\nRunBeforeSR=true\n";

/// What each start has, whatever its menu saved: the engine's own way through DLSS and Ray Reconstruction, and no frames made in between.
fn always(dlss: &str) -> String {
    format!(
        "[Upscalers]\nDx12Upscaler=dlss\nRRUpscaler=dlssd\n[DLSS]\nEnabled=true\n[FrameGen]\nEnabled=false\nFGInput=nofg\nFGOutput=nofg\n\
         [Spoofing]\nDxgi=false\n[Libraries]\nNvngxDlssPath={dlss}\nNvngxFeaturePath={dlss}\n"
    )
}

/// The Neural Rendering component that goes with it: NVIDIA's signed library runs on RTX 50, the other one on the cards before.
pub fn model_for(card: RtxGen) -> Option<&'static str> {
    match card {
        RtxGen::None => None,
        RtxGen::Rtx20 | RtxGen::Rtx30 | RtxGen::Rtx40 => Some("open_nr"),
        _ => Some("nr"),
    }
}

/// Puts the files there for a start with the switch on, and takes them away for one without. True: this start has OptiScaler-F5.
pub fn sync(cfg: &LauncherConfig, native: &Path) -> Result<bool, String> {
    let model = cfg.selected_rtx.and_then(model_for).filter(|_| cfg.optiscaler_f5);
    let Some(model) = model else {
        clear(native)?;
        return Ok(false);
    };
    let from = resolve_path(&crate::components::get("f5").folder);
    let model = resolve_path(&crate::components::get(model).folder).join(MODEL);
    place(&from, &model, &resolve_path(&cfg.dlss_path), native).map(|()| true)
}

fn place(from: &Path, model: &Path, dlss: &Path, native: &Path) -> Result<(), String> {
    let sources = [(from.join("OptiScaler.dll"), PROXY), (from.join(FORWARDER), FORWARDER), (model.to_owned(), MODEL)];
    if let Some((lacks, _)) = sources.iter().find(|(path, _)| !path.is_file()) {
        return Err(format!("OptiScaler-F5 is switched on, but {} is not there. Install it in Components, or switch OptiScaler-F5 off.", lacks.display()));
    }
    let owned = owned(native).map_err(|e| said(MARKER, &e))?;
    // (Settings a player left there count as the player's too: another OptiScaler would be theirs.)
    if let Some(other) = PLACED.iter().find(|name| native.join(name).exists() && !owned.iter().any(|o| o == *name)) {
        return Err(format!("OptiScaler-F5 needs the place of native\\{other}, and this one was not put there by the launcher. Move it away, or switch OptiScaler-F5 off."));
    }
    // Before the files: whatever stops in between, the next start knows them as ours.
    write(&native.join(MARKER), format!("{HEADER}\r\n{}\r\n", PLACED.join("\r\n")).as_bytes()).map_err(|e| said(MARKER, &e))?;
    for (source, name) in &sources {
        put(source, &native.join(name)).map_err(|e| said(name, &e))?;
    }
    settings(native, dlss).map_err(|e| said(SETTINGS, &e))
}

/// Takes away what [`sync`] put there, and nothing else. The player's settings for OptiScaler-F5 wait for the next time.
pub fn clear(native: &Path) -> Result<(), String> {
    let owned = owned(native).map_err(|e| said(MARKER, &e))?;
    if owned.is_empty() {
        return Ok(());
    }
    for name in &owned {
        let path = native.join(name);
        let gone = if name == SETTINGS && path.is_file() { fs::rename(&path, native.join(SAVED)) } else { fs::remove_file(&path) };
        match gone {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(said(name, &e)),
            _ => {}
        }
    }
    fs::remove_file(native.join(MARKER)).map_err(|e| said(MARKER, &e))
}

fn said(name: &str, error: &io::Error) -> String {
    format!("OptiScaler-F5: native\\{name}: {error}")
}

/// The files there that are ours. Only names this module writes count, whatever the marker says.
fn owned(native: &Path) -> io::Result<Vec<String>> {
    let text = match fs::read_to_string(native.join(MARKER)) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut lines = text.lines().map(str::trim);
    if lines.next() != Some(HEADER) {
        return Ok(Vec::new());
    }
    Ok(lines.filter(|line| PLACED.contains(line)).map(str::to_owned).collect())
}

/// One with the same size and time is taken to be the file: the model has hundreds of MB, and the components were checked before the start.
fn put(from: &Path, to: &Path) -> io::Result<()> {
    let about = |path: &Path| fs::metadata(path).and_then(|m| Ok((m.len(), m.modified()?)));
    let wanted = about(from)?;
    if about(to).is_ok_and(|there| there == wanted) {
        return Ok(());
    }
    let part = beside(to);
    let _ = fs::remove_file(&part);
    // (Windows keeps the time with a copy.)
    fs::copy(from, &part)?;
    fs::rename(&part, to).inspect_err(|_| _ = fs::remove_file(&part))
}

fn write(to: &Path, bytes: &[u8]) -> io::Result<()> {
    let part = beside(to);
    let mut file = fs::File::create(&part)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&part, to).inspect_err(|_| _ = fs::remove_file(&part))
}

fn beside(to: &Path) -> PathBuf {
    let mut name = to.file_name().unwrap_or_default().to_owned();
    name.push(".congac-part");
    to.with_file_name(name)
}

fn settings(native: &Path, dlss: &Path) -> io::Result<()> {
    let (path, saved) = (native.join(SETTINGS), native.join(SAVED));
    if !path.exists() && saved.is_file() {
        fs::rename(&saved, &path)?;
    }
    // (A character for each byte: a path in the PC's own code page is not UTF-8, and stays as it is.)
    let current: String = match fs::read(&path) {
        Ok(bytes) => bytes.into_iter().map(char::from).collect(),
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    // Not a text (a write cut short): OptiScaler could not read it either.
    let current = if current.contains('\0') { String::new() } else { current };
    let asked = entries(&current).any(|(at, key, _)| at.eq_ignore_ascii_case("DlssNr") && key.eq_ignore_ascii_case("Enabled"));
    let mut new = if asked { current.clone() } else { merged(&current, FIRST) };
    new = merged(&new, &always(&from_native(native, dlss)));
    if new != current {
        // (OptiScaler reads bytes. What is not in the PC's old letters can only be in the path: that one is written as UTF-8.)
        let bytes = new.chars().flat_map(|c| u8::try_from(c).map_or_else(|_| c.to_string().into_bytes(), |b| vec![b])).collect::<Vec<_>>();
        write(&path, &bytes)?;
    }
    Ok(())
}

/// The DLSS folder as seen from the game program's: no letters of a user's name in it where both are in the launcher's folder.
fn from_native(native: &Path, dlss: &Path) -> String {
    match native.parent().and_then(|root| dlss.strip_prefix(root).ok()) {
        Some(rest) => Path::new("..").join(rest).display().to_string(),
        None => dlss.display().to_string(),
    }
}

fn section(line: &str) -> Option<&str> {
    line.trim().strip_prefix('[')?.split_once(']').map(|(name, _)| name.trim())
}

fn entry(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    if line.starts_with([';', '#', '[']) { None } else { line.split_once('=').map(|(key, value)| (key.trim(), value.trim())) }
}

fn entries(text: &str) -> impl Iterator<Item = (&str, &str, &str)> {
    let mut at = "";
    text.lines().filter_map(move |line| {
        if let Some(name) = section(line) {
            at = name;
        }
        entry(line).map(|(key, value)| (at, key, value))
    })
}

/// `current` with the entries of `ours`: one that differs is replaced where it stands, one that is missing goes to the head of its section, a section
/// that is missing to the end. The rest stays.
fn merged(current: &str, ours: &str) -> String {
    let mut lines: Vec<String> = current.lines().map(str::to_owned).collect();
    for (at, key, value) in entries(ours) {
        let (mut here, mut head, mut found) = ("".to_owned(), None, false);
        for (i, line) in lines.iter_mut().enumerate() {
            if let Some(name) = section(line) {
                here = name.to_owned();
                if here.eq_ignore_ascii_case(at) && head.is_none() {
                    head = Some(i + 1);
                }
            } else if here.eq_ignore_ascii_case(at) && entry(line).is_some_and(|(name, _)| name.eq_ignore_ascii_case(key)) {
                *line = format!("{key}={value}");
                found = true;
            }
        }
        if found {
            continue;
        }
        let head = head.unwrap_or_else(|| {
            lines.push(format!("[{at}]"));
            lines.len()
        });
        // (Behind those put there before, so that they keep their order.)
        let behind = lines[head..].iter().take_while(|line| entry(line).is_some()).count();
        lines.insert(head + behind, format!("{key}={value}"));
    }
    lines.join("\r\n") + "\r\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(&self.0);
        }
    }
    fn folder(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("congac-f5-{}-{name}", std::process::id()));
        _ = fs::remove_dir_all(&path);
        for part in ["native", "f5", "model", "sdk/dlss"] {
            fs::create_dir_all(path.join(part)).unwrap();
        }
        fs::write(path.join("f5/OptiScaler.dll"), b"optiscaler").unwrap();
        fs::write(path.join("f5").join(FORWARDER), b"forwarder").unwrap();
        fs::write(path.join("model").join(MODEL), b"model").unwrap();
        Folder(path)
    }
    fn placed(at: &Path) -> Result<(), String> {
        place(&at.join("f5"), &at.join("model").join(MODEL), &at.join("sdk/dlss"), &at.join("native"))
    }
    fn value(text: &str, at: &str, key: &str) -> Option<String> {
        entries(text).find(|(s, k, _)| *s == at && *k == key).map(|(.., v)| v.to_owned())
    }

    #[test]
    fn it_comes_with_its_settings_and_goes_without_a_trace_but_them() {
        let at = folder("whole");
        let native = at.0.join("native");
        fs::write(native.join("congac-native.exe"), b"game").unwrap();
        placed(&at.0).unwrap();
        assert_eq!([PROXY, FORWARDER, MODEL].map(|n| fs::read(native.join(n)).unwrap()), [b"optiscaler".to_vec(), b"forwarder".to_vec(), b"model".to_vec()]);
        let text = fs::read_to_string(native.join(SETTINGS)).unwrap();
        let is = |s, k| value(&text, s, k).unwrap();
        assert_eq!([is("DlssNr", "Enabled"), is("FrameGen", "Enabled"), is("FrameGen", "FGInput"), is("Upscalers", "RRUpscaler")], ["true", "false", "nofg", "dlssd"]);
        assert_eq!(is("Libraries", "NvngxDlssPath"), Path::new("..").join("sdk").join("dlss").display().to_string());
        // What its menu saved stays, over a start without it as well. Frames in between do not come back with it.
        let menu = merged(&text, "[DlssNr]\nEnabled=false\nPasses=2\n[FrameGen]\nEnabled=true\n");
        fs::write(native.join(SETTINGS), &menu).unwrap();
        clear(&native).unwrap();
        let mut left = fs::read_dir(&native).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>();
        left.sort();
        assert_eq!(left, [SAVED, "congac-native.exe"]);
        clear(&native).unwrap();
        placed(&at.0).unwrap();
        let text = fs::read_to_string(native.join(SETTINGS)).unwrap();
        assert_eq!([value(&text, "DlssNr", "Enabled"), value(&text, "DlssNr", "Passes"), value(&text, "FrameGen", "Enabled")].map(Option::unwrap), ["false", "2", "false"]);
        placed(&at.0).unwrap();
        assert_eq!(fs::read_to_string(native.join(SETTINGS)).unwrap(), text);
    }

    #[test]
    fn a_file_of_the_players_is_never_touched() {
        let at = folder("players");
        let native = at.0.join("native");
        fs::write(native.join(PROXY), b"reshade").unwrap();
        assert!(placed(&at.0).unwrap_err().contains(PROXY));
        clear(&native).unwrap();
        assert_eq!(fs::read(native.join(PROXY)).unwrap(), b"reshade");
        assert!(!native.join(MODEL).exists() && !native.join(MARKER).exists());
        // A marker that names something else takes nothing away.
        fs::write(native.join(MARKER), format!("{HEADER}\r\ncongac_native.dll\r\n..\\x\r\n")).unwrap();
        assert!(owned(&native).unwrap().is_empty());
    }

    #[test]
    fn without_a_model_for_the_card_it_says_so() {
        let at = folder("lacks");
        fs::remove_file(at.0.join("model").join(MODEL)).unwrap();
        assert!(placed(&at.0).unwrap_err().contains(MODEL));
        assert!(!at.0.join("native").join(PROXY).exists());
        assert_eq!([RtxGen::None, RtxGen::Rtx30].map(model_for), [None, Some("open_nr")]);
    }

    #[test]
    fn settings_are_merged_where_they_stand() {
        let text = merged("; mine\r\n[A]\r\nx=1\r\ny=2\r\n\r\n[B]\r\nz=3\r\n", "[A]\ny=5\nw=6\n[C]\nq=7\n");
        assert_eq!(text, "; mine\r\n[A]\r\nx=1\r\ny=5\r\nw=6\r\n\r\n[B]\r\nz=3\r\n[C]\r\nq=7\r\n");
    }
}
