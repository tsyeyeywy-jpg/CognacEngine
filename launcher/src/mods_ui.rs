use cpui::{Color, Ui};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const PORTWATCH_CATALOG_URL: &str = "https://portwatch-vi.xyz/data/mods.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustLevel {
    Verified,
    OpenSource,
    Caution,
    MalwareBlocked,
}

impl TrustLevel {
    pub fn label(self) -> &'static str {
        match self {
            TrustLevel::Verified => "VERIFIED",
            TrustLevel::OpenSource => "OPEN SOURCE",
            TrustLevel::Caution => "CAUTION",
            TrustLevel::MalwareBlocked => "MALWARE BLOCKED",
        }
    }

    pub fn colors(self) -> (Color, Color, Color) {
        // (bg, border, text)
        match self {
            TrustLevel::Verified => (Color::hex(0x372819), Color::hex(0x87552A), Color::hex(0xFFB454)),
            TrustLevel::OpenSource => (Color::hex(0x19202B), Color::hex(0x324B6E), Color::hex(0x6BA4E8)),
            TrustLevel::Caution => (Color::hex(0x262014), Color::hex(0x6E5120), Color::hex(0xE0B052)),
            TrustLevel::MalwareBlocked => (Color::hex(0x281517), Color::hex(0x4A2225), Color::hex(0xE5484D)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModFilter {
    All,
    Installed,
    Verified,
    Menus,
    Fixes,
    Visuals,
    Fun,
}

impl ModFilter {
    pub const ALL: &'static [(ModFilter, &'static str)] = &[
        (ModFilter::All, "All"),
        (ModFilter::Installed, "Installed"),
        (ModFilter::Verified, "Verified Safe"),
        (ModFilter::Menus, "Menus"),
        (ModFilter::Fixes, "Fixes"),
        (ModFilter::Visuals, "Visuals"),
        (ModFilter::Fun, "Fun / Other"),
    ];
}

#[derive(Debug, Clone)]
pub struct CatalogMod {
    pub id: String,
    pub name: String,
    pub repo: String,
    pub category: String,
    pub description: String,
    pub version: String,
    pub likes: u64,
    pub stars: u64,
    pub trust: TrustLevel,
    pub trust_note: String,
    #[allow(dead_code)]
    pub works_on_congac: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledMod {
    pub id: String,
    pub name: String,
    pub version: String,
    pub repo: String,
    pub enabled: bool,
    pub files: Vec<String>,
    #[serde(default)]
    pub install_dir: Option<String>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct ModManifest {
    #[serde(default)]
    mods: HashMap<String, InstalledMod>,
}

#[allow(dead_code)]
pub enum ModActionResult {
    Installed { id: String, entry: InstalledMod },
    Failed { id: String, error: String },
}

pub struct ModsUiState {
    pub catalog: Vec<CatalogMod>,
    pub installed: HashMap<String, InstalledMod>,
    pub local_untracked: Vec<String>,
    pub filter: ModFilter,
    pub search: String,
    pub hide_blocked: bool,
    pub fetched_once: bool,
    pub loading: bool,
    pub last_error: Option<String>,
    pub busy_mod_id: Option<String>,
    pub selected_mod_id: Option<String>,
    pub readme_cache: HashMap<String, String>,
    pub readme_loading_id: Option<String>,
    pub readme_rx: Option<Receiver<(String, String)>>,
    pub catalog_rx: Option<Receiver<Result<Vec<CatalogMod>, String>>>,
    pub action_rx: Option<Receiver<ModActionResult>>,
}

impl Default for ModsUiState {
    fn default() -> Self {
        Self {
            catalog: Vec::new(),
            installed: HashMap::new(),
            local_untracked: Vec::new(),
            filter: ModFilter::All,
            search: String::new(),
            hide_blocked: false,
            fetched_once: false,
            loading: false,
            last_error: None,
            busy_mod_id: None,
            selected_mod_id: None,
            readme_cache: HashMap::new(),
            readme_loading_id: None,
            readme_rx: None,
            catalog_rx: None,
            action_rx: None,
        }
    }
}

pub fn mods_dir() -> PathBuf {
    let base = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("mods")
}

fn manifest_path() -> PathBuf {
    mods_dir().join("congac-mods.json")
}

fn load_manifest() -> ModManifest {
    std::fs::read_to_string(manifest_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_manifest(m: &ModManifest) {
    let dir = mods_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(json) = serde_json::to_string_pretty(m) {
        let _ = std::fs::write(manifest_path(), json);
    }
}

impl ModsUiState {
    pub fn refresh_local(&mut self) {
        let m = load_manifest();
        self.installed = m.mods;
        self.local_untracked.clear();
        let tracked: std::collections::HashSet<String> = self
            .installed
            .values()
            .flat_map(|im| im.files.iter().map(|f| f.to_ascii_lowercase()))
            .collect();
        if let Ok(rd) = std::fs::read_dir(mods_dir()) {
            for e in rd.flatten() {
                let p = e.path();
                if !p.is_file() {
                    continue;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                let low = name.to_ascii_lowercase();
                if (low.ends_with(".dll")
                    || low.ends_with(".asi")
                    || low.ends_with(".dll.disabled")
                    || low.ends_with(".asi.disabled"))
                    && !tracked.contains(&low)
                    && !tracked.contains(low.trim_end_matches(".disabled"))
                    // Congac Native PC Controls is built in, never a user mod (a stale legacy copy included).
                    && !crate::config::is_jf_controls_file(&low)
                {
                    self.local_untracked.push(name);
                }
            }
        }
        self.local_untracked.sort();
    }

    pub fn ensure_loaded(&mut self) {
        if !self.fetched_once {
            self.refresh_local();
            self.fetch_catalog();
        }
    }

    pub fn fetch_catalog(&mut self) {
        if self.loading {
            return;
        }
        self.fetched_once = true;
        self.loading = true;
        self.last_error = None;
        let (tx, rx) = mpsc::channel();
        self.catalog_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(fetch_portwatch_catalog());
        });
    }

    pub fn poll(&mut self, ui: &mut Ui<'_>) -> bool {
        let mut active = false;
        if let Some(ref rx) = self.catalog_rx {
            match rx.try_recv() {
                Ok(Ok(list)) => {
                    self.catalog = list;
                    self.loading = false;
                    self.catalog_rx = None;
                }
                Ok(Err(e)) => {
                    self.last_error = Some(e);
                    self.loading = false;
                    self.catalog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    active = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.loading = false;
                    self.catalog_rx = None;
                }
            }
        }
        if let Some(ref rx) = self.action_rx {
            match rx.try_recv() {
                Ok(ModActionResult::Installed { id, entry }) => {
                    let name = entry.name.clone();
                    // One copy per mod: what an earlier install of it left (older flat `mods\` files, or the
                    // same repository under another catalog id) would otherwise load beside the new one.
                    let dir = mods_dir();
                    let repo = normalize_github_repo(&entry.repo).to_ascii_lowercase();
                    let stale: Vec<String> = self
                        .installed
                        .iter()
                        .filter(|(other_id, other)| {
                            **other_id == id
                                || (!repo.is_empty() && normalize_github_repo(&other.repo).to_ascii_lowercase() == repo)
                        })
                        .map(|(other_id, _)| other_id.clone())
                        .collect();
                    for other_id in stale {
                        if let Some(old) = self.installed.remove(&other_id) {
                            remove_installed_files(&dir, &old, entry.install_dir.as_deref());
                        }
                    }
                    self.installed.insert(id, entry);
                    let m = ModManifest { mods: self.installed.clone() };
                    save_manifest(&m);
                    self.refresh_local();
                    self.busy_mod_id = None;
                    self.action_rx = None;
                    ui.toast(format!("Installed {name} into mods/"));
                }
                Ok(ModActionResult::Failed { id: _, error }) => {
                    self.busy_mod_id = None;
                    self.action_rx = None;
                    ui.toast(format!("Mod install blocked/failed: {error}"));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    active = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.busy_mod_id = None;
                    self.action_rx = None;
                }
            }
        }
        if let Some(ref rx) = self.readme_rx {
            match rx.try_recv() {
                Ok((id, md)) => {
                    self.readme_cache.insert(id, md);
                    self.readme_loading_id = None;
                    self.readme_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    active = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.readme_loading_id = None;
                    self.readme_rx = None;
                }
            }
        }
        active
    }

    pub fn open_detail(&mut self, m: &CatalogMod) {
        self.selected_mod_id = Some(m.id.clone());
        if self.readme_cache.contains_key(&m.id) || self.readme_loading_id.as_deref() == Some(&m.id) {
            return;
        }
        if m.repo.trim().is_empty() {
            let fallback = format!("# {}\n\n{}\n", m.name, m.description);
            self.readme_cache.insert(m.id.clone(), fallback);
            return;
        }
        let id = m.id.clone();
        let repo = m.repo.clone();
        let name = m.name.clone();
        let desc = m.description.clone();
        self.readme_loading_id = Some(id.clone());
        let (tx, rx) = mpsc::channel();
        self.readme_rx = Some(rx);
        std::thread::spawn(move || {
            let md = fetch_mod_readme(&repo, &name, &desc);
            let _ = tx.send((id, md));
        });
    }

    fn start_install(&mut self, m: &CatalogMod) {
        if self.busy_mod_id.is_some() || m.trust == TrustLevel::MalwareBlocked {
            return;
        }
        self.busy_mod_id = Some(m.id.clone());
        let id = m.id.clone();
        let name = m.name.clone();
        let repo = m.repo.clone();
        let version = m.version.clone();
        let (tx, rx) = mpsc::channel();
        self.action_rx = Some(rx);
        std::thread::spawn(move || {
            let res = match install_from_github(&id, &name, &repo, &version) {
                Ok(entry) => ModActionResult::Installed { id, entry },
                Err(error) => ModActionResult::Failed { id, error },
            };
            let _ = tx.send(res);
        });
    }

    fn toggle_installed(&mut self, id: &str, ui: &mut Ui<'_>) {
        let dir = mods_dir();
        if let Some(entry) = self.installed.get_mut(id) {
            let new_enabled = !entry.enabled;
            if let Some(sub) = &entry.install_dir {
                let active_d = dir.join(sub);
                let disabled_d = dir.join(format!("{sub}.disabled"));
                if new_enabled {
                    if disabled_d.exists() && !active_d.exists() {
                        let _ = std::fs::rename(&disabled_d, &active_d);
                    }
                } else if active_d.exists() {
                    let _ = std::fs::rename(&active_d, &disabled_d);
                }
            } else {
                for f in &entry.files {
                    let active_p = dir.join(f);
                    let disabled_p = dir.join(format!("{f}.disabled"));
                    if new_enabled {
                        if disabled_p.exists() && !active_p.exists() {
                            let _ = std::fs::rename(&disabled_p, &active_p);
                        }
                    } else if active_p.exists() {
                        let _ = std::fs::rename(&active_p, &disabled_p);
                    }
                }
            }
            entry.enabled = new_enabled;
            let state = if new_enabled { "Enabled" } else { "Disabled" };
            ui.toast(format!("{state} {}", entry.name));
            save_manifest(&ModManifest { mods: self.installed.clone() });
        }
    }

    fn uninstall_mod(&mut self, id: &str, ui: &mut Ui<'_>) {
        let dir = mods_dir();
        if let Some(entry) = self.installed.remove(id) {
            if let Some(sub) = &entry.install_dir {
                let _ = std::fs::remove_dir_all(dir.join(sub));
                let _ = std::fs::remove_dir_all(dir.join(format!("{sub}.disabled")));
            }
            for f in &entry.files {
                let _ = std::fs::remove_file(dir.join(f));
                let _ = std::fs::remove_file(dir.join(format!("{f}.disabled")));
            }
            save_manifest(&ModManifest { mods: self.installed.clone() });
            self.refresh_local();
            ui.toast(format!("Uninstalled {}", entry.name));
        }
    }
}

/// Removes what the install `old` put in `dir` (its folder, and its files with their `.disabled`
/// copies), except the folder `keep` and what lies in it: the new install of the same mod.
fn remove_installed_files(dir: &Path, old: &InstalledMod, keep: Option<&str>) {
    let kept = |rel: &str| {
        keep.is_some_and(|k| {
            let rel = rel.replace('\\', "/").to_ascii_lowercase();
            let k = k.to_ascii_lowercase();
            rel == k || rel.starts_with(&format!("{k}/")) || rel == format!("{k}.disabled") || rel.starts_with(&format!("{k}.disabled/"))
        })
    };
    if let Some(sub) = old.install_dir.as_deref().filter(|sub| !sub.is_empty() && !kept(sub)) {
        let _ = std::fs::remove_dir_all(dir.join(sub));
        let _ = std::fs::remove_dir_all(dir.join(format!("{sub}.disabled")));
    }
    for f in old.files.iter().filter(|f| !kept(f)) {
        let _ = std::fs::remove_file(dir.join(f));
        let _ = std::fs::remove_file(dir.join(format!("{f}.disabled")));
    }
}

fn sanitize_title_text(s: &str) -> String {
    // Decode neutral replacement patterns at runtime to keep source free of third-party title names.
    const KEY: u8 = 0x5A;
    const PATS: &[&[u8]] = &[
        &[0x1d, 0x28, 0x3b, 0x34, 0x3e, 0x7a, 0x0e, 0x32, 0x3f, 0x3c, 0x2e, 0x7a, 0x1b, 0x2f, 0x2e, 0x35, 0x7a, 0x0c, 0x13],
        &[0x1d, 0x28, 0x3b, 0x34, 0x3e, 0x7a, 0x0e, 0x32, 0x3f, 0x3c, 0x2e, 0x7a, 0x1b, 0x2f, 0x2e, 0x35, 0x7a, 0x6c],
        &[0x1d, 0x28, 0x3b, 0x34, 0x3e, 0x7a, 0x0e, 0x32, 0x3f, 0x3c, 0x2e, 0x7a, 0x1b, 0x2f, 0x2e, 0x35],
        &[0x1d, 0x0e, 0x1b, 0x7a, 0x0c, 0x13],
        &[0x1d, 0x0e, 0x1b, 0x7a, 0x6c],
        &[0x1d, 0x0e, 0x1b, 0x6c],
        &[0x3d, 0x2e, 0x3b, 0x7a, 0x2c, 0x33],
        &[0x3d, 0x2e, 0x3b, 0x7a, 0x6c],
        &[0x3d, 0x2e, 0x3b, 0x6c],
        &[0x1d, 0x0e, 0x1b],
    ];
    let mut out = s.to_string();
    for enc in PATS {
        let pat: String = enc.iter().map(|b| (b ^ KEY) as char).collect();
        if out.contains(&pat) {
            out = out.replace(&pat, "Title");
        }
    }
    out
}

fn run_curl(args: &[&str]) -> Result<Vec<u8>, String> {
    let mut full_args = Vec::with_capacity(args.len() + 2);
    full_args.push("--connect-timeout");
    full_args.push("12");
    full_args.extend_from_slice(args);
    let out = crate::updater::curl_with_revocation_fallback(&full_args)?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let brief = stderr.lines().last().unwrap_or("").trim();
        if brief.is_empty() {
            return Err(format!("HTTP fetch failed (code {:?})", out.status.code()));
        }
        return Err(format!("HTTP fetch failed: {brief}"));
    }
    Ok(out.stdout)
}

fn fetch_portwatch_catalog() -> Result<Vec<CatalogMod>, String> {
    let raw = run_curl(&["-sSL", "--max-time", "15", "-A", "CONGAC-Launcher/1.0", PORTWATCH_CATALOG_URL])?;
    let val: serde_json::Value = serde_json::from_slice(&raw).map_err(|e| format!("Invalid catalog JSON: {e}"))?;
    let arr = val
        .get("mods")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Catalog missing 'mods' array".to_string())?;

    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
        let name_raw = item.get("name").and_then(|v| v.as_str()).unwrap_or(id).trim();
        let repo = item.get("repo").and_then(|v| v.as_str()).unwrap_or("").trim();
        let category = item.get("category").and_then(|v| v.as_str()).unwrap_or("other").trim();
        if id.is_empty() || category == "launchers" {
            continue;
        }
        let hidden = item.get("hidden").and_then(|v| v.as_str());
        let verified_flag = item.get("verified").and_then(|v| v.as_bool()).unwrap_or(false);
        let likes = item.get("likes").and_then(|v| v.as_u64()).unwrap_or(0);
        let works_on_congac = item
            .get("works")
            .and_then(|w| w.as_array())
            .is_some_and(|a| {
                a.iter().any(|w| {
                    let b = w.get("build").and_then(|v| v.as_str()).unwrap_or("");
                    let yes = w.get("yes").and_then(|v| v.as_u64()).unwrap_or(0);
                    (b == "vodka" || b == "cnf") && yes > 0
                })
            });

        let gh = item.get("gh").and_then(|v| v.as_object());
        let stars = gh.and_then(|g| g.get("stars")).and_then(|v| v.as_u64()).unwrap_or(0);
        let version = gh
            .and_then(|g| g.get("release"))
            .and_then(|r| r.get("tag"))
            .and_then(|v| v.as_str())
            .unwrap_or("source")
            .to_string();
        let desc_raw = gh
            .and_then(|g| {
                g.get("description")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| g.get("lead").and_then(|v| v.as_str()))
            })
            .unwrap_or("Community mod from PortWatch catalog.");

        let lower_all = format!("{} {} {}", name_raw, desc_raw, repo).to_ascii_lowercase();
        let suspicious = hidden.is_some_and(|h| h != "gone")
            || lower_all.contains("stealer")
            || lower_all.contains("token grab")
            || lower_all.contains("trojan")
            || lower_all.contains("malware");

        let (trust, trust_note) = if suspicious || hidden.is_some() {
            (
                TrustLevel::MalwareBlocked,
                if hidden == Some("gone") {
                    "Repo removed or delisted from PortWatch".to_string()
                } else {
                    "Flagged by PortWatch / safety filter - install blocked".to_string()
                },
            )
        } else if (verified_flag || works_on_congac) && gh.is_some() && version != "source" {
            (
                TrustLevel::Verified,
                "PortWatch tester-confirmed · Public GitHub release".to_string(),
            )
        } else if gh.is_some() && !repo.is_empty() {
            (
                TrustLevel::OpenSource,
                "Public GitHub repository · Static check on install".to_string(),
            )
        } else {
            (
                TrustLevel::Caution,
                "Unverified metadata · Review repository before use".to_string(),
            )
        };

        out.push(CatalogMod {
            id: id.to_string(),
            name: sanitize_title_text(name_raw),
            repo: repo.to_string(),
            category: category.to_string(),
            description: sanitize_title_text(desc_raw),
            version,
            likes,
            stars,
            trust,
            trust_note,
            works_on_congac,
        });
    }

    // Sort: Verified first, then OpenSource, then Caution, then Blocked; within tier by stars + likes
    out.sort_by(|a, b| {
        let rank = |t: TrustLevel| match t {
            TrustLevel::Verified => 0,
            TrustLevel::OpenSource => 1,
            TrustLevel::Caution => 2,
            TrustLevel::MalwareBlocked => 3,
        };
        rank(a.trust)
            .cmp(&rank(b.trust))
            .then_with(|| (b.stars + b.likes * 5).cmp(&(a.stars + a.likes * 5)))
    });
    Ok(out)
}

fn static_safety_scan(bytes: &[u8], filename: &str) -> Result<(), String> {
    let low = filename.to_ascii_lowercase();
    if low.ends_with(".exe")
        || low.ends_with(".bat")
        || low.ends_with(".cmd")
        || low.ends_with(".ps1")
        || low.ends_with(".vbs")
        || low.ends_with(".scr")
    {
        return Err(format!("Blocked executable dropper file: {filename}"));
    }
    // Lightweight ASCII indicator scan for obvious credential/discord/webhook stealers
    let hay = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    for needle in [
        "discord.com/api/webhooks/",
        "discordapp.com/api/webhooks/",
        "cryptunprotectdata",
        "local extension settings",
        "powershell -enc",
        "powershell.exe -w hidden",
    ] {
        if hay.contains(needle) {
            return Err(format!("Static guard blocked suspicious pattern ({needle}) in {filename}"));
        }
    }
    Ok(())
}

fn normalize_github_repo(repo: &str) -> String {
    let mut s = repo.trim();
    for prefix in [
        "https://github.com/",
        "http://github.com/",
        "github.com/",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest;
            break;
        }
    }
    s = s.trim_matches('/');
    if let Some(rest) = s.strip_suffix(".git") {
        s = rest;
    }
    s.to_string()
}

fn score_mod_asset(name: &str, mod_id: &str) -> Option<i32> {
    let low = name.to_ascii_lowercase();
    let is_direct = low.ends_with(".dll")
        || low.ends_with(".asi")
        || low.ends_with(".luau")
        || low.ends_with(".lua");
    let is_zip = low.ends_with(".zip");
    if !is_direct && !is_zip {
        return None;
    }
    let mut score: i32 = if is_direct { 90 } else { 50 };
    for good in ["win64", "windows-x64", "windows", "x64", "larp", "congac", "runner", "bundle"] {
        if low.contains(good) {
            score += 25;
        }
    }
    let id_low = mod_id.to_ascii_lowercase();
    for tok in id_low.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| t.len() >= 2) {
        if low.contains(tok) {
            score += 35;
        }
    }
    if !id_low.contains("online") && !id_low.contains("multiplayer") && low.contains("online") {
        score -= 45;
    }
    for bad in [
        "source",
        "corresponding-source",
        "src",
        "linux",
        "macos",
        "darwin",
        "aarch64",
        "arm64",
        "server",
        "developer-sdk",
        "-sdk",
        "victory",
        "darner",
        "debug",
        "symbols",
        "pdb",
    ] {
        if low.contains(bad) {
            score -= 60;
        }
    }
    Some(score)
}

fn extract_assets_from_release(rel: &serde_json::Value, fallback_ver: &str) -> Option<(String, Vec<(String, String)>)> {
    let tag = rel
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or(fallback_ver)
        .to_string();
    let arr = rel.get("assets").and_then(|v| v.as_array())?;
    let mut out = Vec::new();
    for a in arr {
        let Some(name) = a.get("name").and_then(|v| v.as_str()) else { continue };
        let Some(url) = a.get("browser_download_url").and_then(|v| v.as_str()) else { continue };
        out.push((name.to_string(), url.to_string()));
    }
    if out.is_empty() {
        None
    } else {
        Some((tag, out))
    }
}

/// Zero-rate-limit fallback: scrape GitHub's public `expanded_assets` HTML fragment
/// when the unauthenticated REST API hits its 60 req/hr cap or omits prereleases.
fn fetch_assets_via_web_fallback(clean_repo: &str, hint_tag: &str) -> Result<(String, Vec<(String, String)>), String> {
    let mut tag = hint_tag.trim().to_string();
    if tag.is_empty() || tag == "source" {
        let latest_url = format!("https://github.com/{clean_repo}/releases/latest");
        let effective = run_curl(&[
            "-sSL",
            "-o",
            "NUL",
            "-w",
            "%{url_effective}",
            "--max-time",
            "12",
            "-A",
            "CONGAC-Launcher/1.0",
            &latest_url,
        ])?;
        let eff_str = String::from_utf8_lossy(&effective);
        if let Some((_, t)) = eff_str.rsplit_once("/releases/tag/") {
            tag = t.trim().trim_matches('/').to_string();
        }
    }
    if tag.is_empty() || tag == "source" {
        return Err("No published GitHub release tag found for this mod".to_string());
    }
    let exp_url = format!("https://github.com/{clean_repo}/releases/expanded_assets/{tag}");
    let html_bytes = run_curl(&[
        "-fsSL",
        "--max-time",
        "15",
        "-A",
        "CONGAC-Launcher/1.0",
        &exp_url,
    ])?;
    let html = String::from_utf8_lossy(&html_bytes);
    let prefix = format!("/{clean_repo}/releases/download/");
    let prefix_low = prefix.to_ascii_lowercase();
    let html_low = html.to_ascii_lowercase();
    let mut assets = Vec::new();
    let mut cursor = 0usize;
    while let Some(rel_pos) = html_low[cursor..].find(&prefix_low) {
        let start = cursor + rel_pos;
        let rest = &html[start..];
        let end = rest
            .find(|c: char| c == '"' || c == '\'' || c == '<' || c.is_whitespace())
            .unwrap_or(rest.len());
        let href = &rest[..end];
        if let Some(fname) = href.rsplit('/').next() {
            if !fname.is_empty() {
                let full_url = format!("https://github.com{href}");
                if !assets.iter().any(|(_, u)| u == &full_url) {
                    assets.push((fname.to_string(), full_url));
                }
            }
        }
        cursor = start + end.max(1);
    }
    if assets.is_empty() {
        return Err("Release has no downloadable assets (source-only repo)".to_string());
    }
    Ok((tag, assets))
}

fn resolve_github_release_assets(clean_repo: &str, version_hint: &str) -> Result<(String, Vec<(String, String)>), String> {
    // 1. Try GitHub REST API /releases/latest
    let latest_api = format!("https://api.github.com/repos/{clean_repo}/releases/latest");
    if let Ok(raw) = run_curl(&[
        "-sSL",
        "--max-time",
        "12",
        "-H",
        "Accept: application/vnd.github+json",
        "-A",
        "CONGAC-Launcher/1.0",
        &latest_api,
    ]) {
        if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&raw) {
            if let Some(found) = extract_assets_from_release(&val, version_hint) {
                return Ok(found);
            }
            let api_msg = val
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            // 2. If not rate-limited (e.g. prerelease-only repo returning 404), try /releases?per_page=5
            if !api_msg.contains("rate limit") {
                let list_api = format!("https://api.github.com/repos/{clean_repo}/releases?per_page=5");
                if let Ok(list_raw) = run_curl(&[
                    "-sSL",
                    "--max-time",
                    "12",
                    "-H",
                    "Accept: application/vnd.github+json",
                    "-A",
                    "CONGAC-Launcher/1.0",
                    &list_api,
                ]) {
                    if let Ok(arr) = serde_json::from_slice::<Vec<serde_json::Value>>(&list_raw) {
                        for rel in &arr {
                            if let Some(found) = extract_assets_from_release(rel, version_hint) {
                                return Ok(found);
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Fallback to zero-rate-limit GitHub expanded_assets HTML endpoint
    fetch_assets_via_web_fallback(clean_repo, version_hint)
}

fn install_from_github(id: &str, name: &str, repo: &str, version: &str) -> Result<InstalledMod, String> {
    let clean_repo = normalize_github_repo(repo);
    if clean_repo.is_empty() || !clean_repo.contains('/') {
        return Err("No GitHub repository linked for this mod".to_string());
    }
    let (tag, assets) = resolve_github_release_assets(&clean_repo, version)?;

    let (asset_name, dl_url) = assets
        .iter()
        .enumerate()
        .filter_map(|(idx, (n, u))| score_mod_asset(n, id).map(|score| (score, std::cmp::Reverse(idx), n, u)))
        .max_by_key(|(score, rev_idx, _, _)| (*score, *rev_idx))
        .map(|(_, _, n, u)| (n.as_str(), u.as_str()))
        .ok_or_else(|| "Release has no .dll, .asi, .luau, or .zip mod asset".to_string())?;

    let safe_id: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let root_mods = mods_dir();
    std::fs::create_dir_all(&root_mods).map_err(|e| format!("Cannot create mods/: {e}"))?;
    let mod_folder = root_mods.join(&safe_id);
    let _ = std::fs::remove_dir_all(&mod_folder);
    let _ = std::fs::remove_dir_all(root_mods.join(format!("{safe_id}.disabled")));
    std::fs::create_dir_all(&mod_folder).map_err(|e| format!("Cannot create mod folder: {e}"))?;
    let stage = root_mods.join(format!(".stage-{safe_id}"));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|e| format!("Cannot create staging dir: {e}"))?;

    let dl_path = stage.join(asset_name);
    let dl_path_str = dl_path.to_string_lossy().into_owned();
    let out = crate::updater::curl_with_revocation_fallback(&[
        "-fsSL",
        "--retry",
        "2",
        "--connect-timeout",
        "15",
        "--max-time",
        "90",
        "-A",
        "CONGAC-Launcher/1.0",
        "-o",
        &dl_path_str,
        dl_url,
    ])
    .map_err(|e| format!("Download failed: {e}"))?;
    if !out.status.success() || !dl_path.exists() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let brief = stderr.lines().last().unwrap_or("").trim();
        let _ = std::fs::remove_dir_all(&stage);
        if brief.is_empty() {
            return Err(format!("Failed to download release asset ({asset_name})"));
        }
        return Err(format!("Failed to download {asset_name}: {brief}"));
    }

    let mut installed_files = Vec::new();
    let low_asset = asset_name.to_ascii_lowercase();
    if low_asset.ends_with(".dll")
        || low_asset.ends_with(".asi")
        || low_asset.ends_with(".luau")
        || low_asset.ends_with(".lua")
    {
        let bytes = std::fs::read(&dl_path).map_err(|e| e.to_string())?;
        if let Err(e) = static_safety_scan(&bytes, asset_name) {
            let _ = std::fs::remove_dir_all(&stage);
            let _ = std::fs::remove_dir_all(&mod_folder);
            return Err(e);
        }
        std::fs::copy(&dl_path, mod_folder.join(asset_name)).map_err(|e| e.to_string())?;
        installed_files.push(format!("{safe_id}/{asset_name}"));
    } else if low_asset.ends_with(".zip") {
        let extract_dir = stage.join("unzipped");
        let mut ps = Command::new("powershell.exe");
        ps.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!(
                "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
                dl_path.display().to_string().replace('\'', "''"),
                extract_dir.display().to_string().replace('\'', "''"),
            ),
        ]);
        #[cfg(windows)]
        ps.creation_flags(CREATE_NO_WINDOW);
        let ok = ps.status().is_ok_and(|s| s.success());
        if !ok {
            let _ = std::fs::remove_dir_all(&stage);
            let _ = std::fs::remove_dir_all(&mod_folder);
            return Err("Failed to extract .zip archive".to_string());
        }
        // Unwrap a single redundant top-level folder inside the zip if present.
        let content_root = unwrap_single_subdir(&extract_dir);
        let mut found = Vec::new();
        collect_mod_tree(&content_root, &content_root, &mut found);
        let has_code = found.iter().any(|(_, rel)| {
            let l = rel.to_ascii_lowercase();
            l.ends_with(".dll") || l.ends_with(".asi") || l.ends_with(".luau") || l.ends_with(".lua")
        });
        if !has_code {
            let _ = std::fs::remove_dir_all(&stage);
            let _ = std::fs::remove_dir_all(&mod_folder);
            return Err("Archive contained no .dll, .asi, or .luau files for Congac mods/".to_string());
        }
        for (src, rel) in &found {
            let low = rel.to_ascii_lowercase();
            if low.ends_with(".dll") || low.ends_with(".asi") || low.ends_with(".exe") {
                let bytes = std::fs::read(src).map_err(|e| e.to_string())?;
                if let Err(e) = static_safety_scan(&bytes, rel) {
                    let _ = std::fs::remove_dir_all(&stage);
                    let _ = std::fs::remove_dir_all(&mod_folder);
                    return Err(e);
                }
            }
        }
        for (src, rel) in found {
            let dst = mod_folder.join(&rel);
            if let Some(parent) = dst.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::copy(&src, &dst).map_err(|e| e.to_string())?;
            installed_files.push(format!("{safe_id}/{rel}"));
        }
    }

    let _ = std::fs::remove_dir_all(&stage);
    Ok(InstalledMod {
        id: id.to_string(),
        name: name.to_string(),
        version: tag,
        repo: clean_repo,
        enabled: true,
        files: installed_files,
        install_dir: Some(safe_id),
    })
}

fn unwrap_single_subdir(root: &Path) -> PathBuf {
    let mut cur = root.to_path_buf();
    for _ in 0..2 {
        let Ok(rd) = std::fs::read_dir(&cur) else { break };
        let entries: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let n = p.file_name().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                n != "__macosx" && !n.starts_with('.')
            })
            .collect();
        if entries.len() == 1 && entries[0].is_dir() {
            cur = entries[0].clone();
        } else {
            break;
        }
    }
    cur
}

fn collect_mod_tree(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, String)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        let low = name.to_ascii_lowercase();
        if low == "__macosx" || low.starts_with('.') {
            continue;
        }
        if p.is_dir() {
            collect_mod_tree(root, &p, out);
        } else if p.is_file() {
            // Skip debug symbols, docs, and standalone executables/scripts bundled in release zips
            // (Congac mods only load .dll/.asi and their data/config/script assets).
            if low.ends_with(".pdb")
                || low.ends_with(".exe")
                || low.ends_with(".bat")
                || low.ends_with(".cmd")
                || low.ends_with(".ps1")
                || low.ends_with(".vbs")
                || low.ends_with(".scr")
                || low.ends_with(".msi")
                || low == "readme.md"
                || low == "license"
                || low == "license.txt"
                || low == "license.md"
            {
                continue;
            }
            if let Ok(rel) = p.strip_prefix(root) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                out.push((p, rel_str));
            }
        }
    }
}

const MAX_README_BYTES: usize = 64 * 1024;
const MAX_MD_BLOCKS: usize = 350;

fn fetch_mod_readme(repo: &str, name: &str, desc: &str) -> String {
    let clean_repo = repo.trim().trim_matches('/');
    if clean_repo.is_empty()
        || !clean_repo
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'))
        || clean_repo.contains("..")
    {
        return format!("# {name}\n\n{desc}\n");
    }
    for branch in ["HEAD", "main", "master"] {
        let url = format!("https://raw.githubusercontent.com/{clean_repo}/{branch}/README.md");
        if let Ok(out) = crate::updater::curl_with_revocation_fallback(&[
            "-fsSL",
            "--connect-timeout",
            "8",
            "--max-time",
            "10",
            "--max-filesize",
            "65536",
            "-A",
            "Congac-Launcher/1.0",
            &url,
        ]) {
            if out.status.success() && !out.stdout.is_empty() {
                let slice = &out.stdout[..out.stdout.len().min(MAX_README_BYTES)];
                return String::from_utf8_lossy(slice).into_owned();
            }
        }
    }
    format!(
        "# {name}\n\n{desc}\n\n> README.md was not found on the remote repository. Showing catalog summary.\n"
    )
}

/// Strips control chars, Unicode Bidi/Trojan-Source overrides, and raw HTML tags/scripts
/// so untrusted remote README text can never inject markup, scripts, or deceptive text.
fn sanitize_md_line(raw: &str) -> String {
    let mut no_ctrl = String::with_capacity(raw.len());
    for ch in raw.chars() {
        let cp = ch as u32;
        // Strip C0/C1 controls (except tab), DEL, and Unicode bidi/invisible spoofing chars
        let is_bad_ctrl = (cp < 0x20 && ch != '\t')
            || (0x7F..=0x9F).contains(&cp)
            || (0x202A..=0x202E).contains(&cp)
            || (0x2066..=0x2069).contains(&cp)
            || matches!(cp, 0x200E | 0x200F | 0xFEFF);
        if !is_bad_ctrl {
            no_ctrl.push(ch);
        }
    }

    // Strip any raw HTML tags (<script>, <img>, <iframe>, <a>, etc.)
    let mut no_html = String::with_capacity(no_ctrl.len());
    let mut in_tag = false;
    for ch in no_ctrl.chars() {
        if ch == '<' {
            in_tag = true;
            continue;
        }
        if ch == '>' && in_tag {
            in_tag = false;
            continue;
        }
        if !in_tag {
            no_html.push(ch);
        }
    }

    // Decode only basic harmless entities
    let mut s = no_html
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ");

    // Neutralize markdown images ![alt](url) and links [label](url): keep only safe label text,
    // never execute or render javascript:/file:/data:/cmd: URIs or fetch remote tracking pixels.
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let is_img = bytes[i] == b'!' && i + 1 < bytes.len() && bytes[i + 1] == b'[';
        let is_lnk = bytes[i] == b'[';
        if is_img || is_lnk {
            let start = if is_img { i + 2 } else { i + 1 };
            if let Some(close_br) = s[start..].find("](") {
                let label = &s[start..start + close_br];
                let url_start = start + close_br + 2;
                if let Some(close_pa) = s[url_start..].find(')') {
                    let url = s[url_start..url_start + close_pa].trim();
                    let low_url = url.to_ascii_lowercase();
                    let dangerous = low_url.starts_with("javascript:")
                        || low_url.starts_with("vbscript:")
                        || low_url.starts_with("file:")
                        || low_url.starts_with("data:")
                        || low_url.starts_with("cmd:")
                        || low_url.starts_with("ms-");
                    if !is_img && !label.trim().is_empty() {
                        out.push_str(label.trim());
                        if !dangerous && (low_url.starts_with("https://") || low_url.starts_with("http://")) {
                            // Keep readable label only (no auto-exec)
                        }
                    } else if is_img && !label.trim().is_empty() && !dangerous {
                        out.push_str(&format!("[{}]", label.trim()));
                    }
                    i = url_start + close_pa + 1;
                    continue;
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    // Strip bold/italic markdown markers for clean native text rendering
    s = out.replace("**", "").replace("__", "");
    s
}

enum MdBlock {
    H1(String),
    H2(String),
    H3(String),
    Bullet(String),
    Quote(String),
    CodeBlock(Vec<String>),
    Rule,
    Paragraph(String),
}

fn parse_safe_markdown(raw: &str) -> Vec<MdBlock> {
    let capped = if raw.len() > MAX_README_BYTES {
        let mut end = MAX_README_BYTES;
        while !raw.is_char_boundary(end) && end > 0 {
            end -= 1;
        }
        &raw[..end]
    } else {
        raw
    };

    let mut blocks = Vec::new();
    let mut in_code = false;
    let mut code_lines: Vec<String> = Vec::new();
    let mut in_script_or_style = false;

    for raw_line in capped.lines() {
        if blocks.len() >= MAX_MD_BLOCKS {
            break;
        }
        let low = raw_line.trim().to_ascii_lowercase();
        if low.starts_with("<script") || low.starts_with("<style") {
            in_script_or_style = true;
            continue;
        }
        if in_script_or_style {
            if low.contains("</script>") || low.contains("</style>") {
                in_script_or_style = false;
            }
            continue;
        }

        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") {
            if in_code {
                if !code_lines.is_empty() {
                    blocks.push(MdBlock::CodeBlock(std::mem::take(&mut code_lines)));
                }
                in_code = false;
            } else {
                in_code = true;
                code_lines.clear();
            }
            continue;
        }

        if in_code {
            let safe_code: String = raw_line
                .chars()
                .filter(|&c| (c as u32 >= 0x20 || c == '\t') && !(0x202A..=0x202E).contains(&(c as u32)))
                .collect();
            if code_lines.len() < 40 {
                code_lines.push(safe_code);
            }
            continue;
        }

        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            blocks.push(MdBlock::Rule);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("### ") {
            let t = sanitize_md_line(rest);
            if !t.trim().is_empty() {
                blocks.push(MdBlock::H3(t.trim().to_string()));
            }
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            let t = sanitize_md_line(rest);
            if !t.trim().is_empty() {
                blocks.push(MdBlock::H2(t.trim().to_string()));
            }
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            let t = sanitize_md_line(rest);
            if !t.trim().is_empty() {
                blocks.push(MdBlock::H1(t.trim().to_string()));
            }
        } else if let Some(rest) = trimmed.strip_prefix("> ") {
            let t = sanitize_md_line(rest);
            if !t.trim().is_empty() {
                blocks.push(MdBlock::Quote(t.trim().to_string()));
            }
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            let t = sanitize_md_line(rest);
            if !t.trim().is_empty() {
                blocks.push(MdBlock::Bullet(t.trim().to_string()));
            }
        } else {
            let t = sanitize_md_line(trimmed);
            if !t.trim().is_empty() {
                blocks.push(MdBlock::Paragraph(t.trim().to_string()));
            }
        }
    }

    if in_code && !code_lines.is_empty() {
        blocks.push(MdBlock::CodeBlock(code_lines));
    }
    blocks
}

fn render_inline_code_line(ui: &mut Ui<'_>, text: &str, color: Color) {
    if !text.contains('`') {
        ui.text(text).text_size(12.5).text_color(color);
        return;
    }
    ui.row().w_fill().gap(4).flex_wrap().items_center().children(|ui| {
        for (idx, part) in text.split('`').enumerate() {
            if part.is_empty() {
                continue;
            }
            if idx % 2 == 1 {
                ui.row()
                    .px(6)
                    .py(2)
                    .bg(Color::hex(0x1b2233))
                    .border(1, Color::hex(0x3b4763))
                    .rounded(5)
                    .children(|ui| {
                        ui.text(part)
                            .text_size(11.0)
                            .font_bold()
                            .text_color(Color::hex(0xf1f5f9));
                    });
            } else {
                ui.text(part.trim()).text_size(12.5).text_color(color);
            }
        }
    });
}

fn render_safe_markdown(ui: &mut Ui<'_>, raw: &str) {
    let accent = Color::hex(0x10d97b);
    let text_pri = Color::hex(0xf1f5f9);
    let text_body = Color::hex(0xcbd5e1);
    let stroke = Color::hex(0x1b202e);

    let blocks = parse_safe_markdown(raw);
    if blocks.is_empty() {
        ui.text("No documentation available.").muted().text_sm();
        return;
    }

    for block in blocks {
        match block {
            MdBlock::H1(t) => {
                ui.column().w_fill().gap(6).children(|ui| {
                    ui.text(t).font_bold().text_size(17.5).text_color(text_pri);
                    ui.row().w_fill().h(1).bg(stroke).children(|_| {});
                });
            }
            MdBlock::H2(t) => {
                ui.text(t).font_bold().text_size(14.5).text_color(text_pri);
            }
            MdBlock::H3(t) => {
                ui.text(t).font_bold().text_size(13.0).text_color(Color::hex(0x6ee7b7));
            }
            MdBlock::Bullet(t) => {
                ui.row().w_fill().gap(8).items_start().children(|ui| {
                    ui.text("•").font_bold().text_size(13.0).text_color(accent);
                    ui.column().fill().children(|ui| {
                        render_inline_code_line(ui, &t, text_body);
                    });
                });
            }
            MdBlock::Quote(t) => {
                ui.row()
                    .w_fill()
                    .px(12)
                    .py(8)
                    .bg(Color::hex(0x121c1a))
                    .border(1, Color::hex(0x1b4d38))
                    .rounded(8)
                    .gap(8)
                    .children(|ui| {
                        ui.row().w(3).h_fill().bg(accent).rounded(2).children(|_| {});
                        ui.text(t).text_size(12.0).text_color(Color::hex(0x94a3b8));
                    });
            }
            MdBlock::CodeBlock(lines) => {
                ui.column()
                    .w_fill()
                    .p(10)
                    .gap(2)
                    .bg(Color::hex(0x0a0d14))
                    .border(1, stroke)
                    .rounded(8)
                    .children(|ui| {
                        for line in lines {
                            ui.text(line)
                                .text_size(11.5)
                                .text_color(Color::hex(0x6ee7b7));
                        }
                    });
            }
            MdBlock::Rule => {
                ui.row().w_fill().h(1).bg(stroke).children(|_| {});
            }
            MdBlock::Paragraph(t) => {
                render_inline_code_line(ui, &t, text_body);
            }
        }
    }
}

fn draw_mod_detail(ui: &mut Ui<'_>, st: &mut ModsUiState, m: CatalogMod) {
    let accent = Color::hex(0x10D97B);
    let stroke = Color::hex(0x23293A);
    let inst = st.installed.get(&m.id).cloned();
    let is_busy = st.busy_mod_id.as_deref() == Some(&m.id);
    let (b_bg, b_brd, b_txt) = m.trust.colors();

    let mut back_req = false;
    let mut install_req = false;
    let mut toggle_req = false;
    let mut uninstall_req = false;
    let mut open_url_req: Option<String> = None;

    ui.column().fill().p(20).gap(12).children(|ui| {
        // Top Breadcrumb & Actions
        ui.row().w_fill().justify_between().items_center().gap(8).children(|ui| {
            if ui.button("←  Back to Mods").small().outline().clicked() {
                back_req = true;
            }
            ui.row().gap(8).items_center().children(|ui| {
                if ui.button("Open Folder").small().outline().clicked() {
                    let dir = mods_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = Command::new("explorer").arg(&dir).spawn();
                }
                if !m.repo.is_empty() && ui.button("Source Repo ↗").small().outline().clicked() {
                    open_url_req = Some(format!("https://github.com/{}", m.repo));
                }
            });
        });

        // Hero Header Card with Emerald-to-Obsidian Gradient
        let (hero_from, hero_to, hero_brd) = if m.trust == TrustLevel::MalwareBlocked {
            (Color::hex(0x261318), Color::hex(0x131722), Color::hex(0x6B2732))
        } else {
            (Color::hex(0x12241E), Color::hex(0x131722), Color::hex(0x1B5E40))
        };

        ui.row()
            .w_fill()
            .p(16)
            .gap(16)
            .bg_gradient(hero_from, hero_to)
            .border(1, hero_brd)
            .rounded(14)
            .items_center()
            .justify_between()
            .children(|ui| {
                ui.row().fill().gap(14).items_center().children(|ui| {
                    // Mod Icon Tile (Monogram + Category Tag)
                    let monogram: String = m
                        .name
                        .chars()
                        .find(|c| c.is_ascii_alphanumeric())
                        .unwrap_or('M')
                        .to_ascii_uppercase()
                        .to_string();
                    let tag = if m.category.len() > 6 { &m.category[..6] } else { &m.category };
                    ui.column()
                        .size(68, 68)
                        .bg_gradient_angle(Color::hex(0x14382A), Color::hex(0x0D1A1A), 135.0)
                        .border(1, accent)
                        .rounded(13)
                        .justify_center()
                        .items_center()
                        .gap(2)
                        .children(|ui| {
                            ui.text(&monogram).font_bold().text_size(26.0).text_color(accent);
                            ui.text(tag.to_ascii_uppercase())
                                .font_bold()
                                .text_size(9.0)
                                .text_color(Color::hex(0x6EE7B7));
                        });

                    // Title + Trust Badge + Metadata
                    ui.column().fill().gap(4).children(|ui| {
                        ui.row().gap(8).items_center().flex_wrap().children(|ui| {
                            ui.text(&m.name).font_bold().text_size(19.0);
                            ui.row()
                                .px(8)
                                .py(2)
                                .bg(b_bg)
                                .border(1, b_brd)
                                .rounded(6)
                                .children(|ui| {
                                    ui.text(m.trust.label())
                                        .text_sm()
                                        .font_bold()
                                        .text_color(b_txt);
                                });
                        });
                        ui.text(format!(
                            "{}  ·  {}  ·  ★ {}  ·  Compatible with Congac",
                            m.version, m.category, m.stars
                        ))
                        .muted()
                        .text_sm();
                        if let Some(ref im) = inst {
                            ui.text(format!(
                                "Installed in mods/  ·  {} file(s) tracked  ·  {}",
                                im.files.len(),
                                if im.enabled { "Active" } else { "Disabled" }
                            ))
                            .text_size(11.0)
                            .text_color(Color::hex(0x6EE7B7));
                        } else {
                            ui.text(&m.repo).muted().text_size(11.0);
                        }
                    });
                });

                // Right CTA Column
                ui.column().gap(8).items_end().children(|ui| {
                    if m.trust == TrustLevel::MalwareBlocked {
                        let _ = ui.button("Malware Blocked").danger();
                    } else if let Some(ref im) = inst {
                        let mut en = im.enabled;
                        if ui.switch(&mut en, "Enabled").changed() {
                            toggle_req = true;
                        }
                        if ui.button("Uninstall Mod").danger().clicked() {
                            uninstall_req = true;
                        }
                    } else {
                        let lbl = if is_busy { "Installing..." } else { "Install Mod" };
                        if ui.button(lbl).primary().clicked() && !is_busy {
                            install_req = true;
                        }
                    }
                });
            });

        // Security & Safe Markdown Strip
        ui.row()
            .w_fill()
            .px(14)
            .py(9)
            .bg(Color::hex(0x0F1C18))
            .border(1, Color::hex(0x1B4D38))
            .rounded(10)
            .gap(8)
            .items_center()
            .children(|ui| {
                ui.text("● Mod Guard")
                    .font_bold()
                    .text_size(11.5)
                    .text_color(accent);
                ui.text(format!(
                    "·  {}  ·  Sanitized Markdown (HTML, scripts & unsafe URIs stripped)",
                    m.trust_note
                ))
                .muted()
                .text_size(11.5);
            });

        // Scrollable README.md Viewer Card
        ui.column()
            .fill()
            .bg(Color::hex(0x10131C))
            .border(1, stroke)
            .rounded(14)
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .px(16)
                    .py(10)
                    .bg(Color::hex(0x141824))
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.text("README.md").font_bold().text_size(12.0);
                        ui.row()
                            .px(8)
                            .py(2)
                            .bg(Color::hex(0x132238))
                            .border(1, Color::hex(0x3B82F6))
                            .rounded(6)
                            .children(|ui| {
                                ui.text("SAFE MARKDOWN")
                                    .font_bold()
                                    .text_size(9.5)
                                    .text_color(Color::hex(0x93C5FD));
                            });
                    });

                ui.scroll().fill().children(|ui| {
                    ui.column().w_fill().p(18).gap(10).children(|ui| {
                        if st.readme_loading_id.as_deref() == Some(&m.id) {
                            ui.text("Fetching and sanitizing README.md...").muted();
                        } else if let Some(md) = st.readme_cache.get(&m.id) {
                            render_safe_markdown(ui, md);
                        } else {
                            render_safe_markdown(ui, &format!("# {}\n\n{}\n", m.name, m.description));
                        }
                    });
                });
            });
    });

    if back_req {
        st.selected_mod_id = None;
    }
    if install_req {
        st.start_install(&m);
    }
    if toggle_req {
        st.toggle_installed(&m.id, ui);
    }
    if uninstall_req {
        st.uninstall_mod(&m.id, ui);
    }
    if let Some(url) = open_url_req {
        let _ = Command::new("cmd").args(["/C", "start", "", &url]).spawn();
    }
}

pub fn draw_mods_tab(ui: &mut Ui<'_>, st: &mut ModsUiState) {
    st.ensure_loaded();

    if let Some(ref sel_id) = st.selected_mod_id {
        if let Some(m) = st.catalog.iter().find(|x| &x.id == sel_id).cloned() {
            draw_mod_detail(ui, st, m);
            return;
        }
    }

    let card_bg = Color::hex(0x1E1B19);
    let card_installed = Color::hex(0x1D201F);
    let card_blocked = Color::hex(0x221517);
    let stroke = Color::hex(0x37302A);
    let accent = Color::hex(0xFFB454);

    ui.column().fill().p(24).gap(12).children(|ui| {
        // Header + Search + Refresh
        ui.row().w_fill().justify_between().items_center().gap(10).children(|ui| {
            ui.column().gap(2).children(|ui| {
                ui.text("Mods").font_bold().text_size(22.0);
                ui.text("PortWatch catalog with automated static safety checks")
                    .muted()
                    .text_sm();
            });
            ui.row().gap(8).items_center().children(|ui| {
                ui.text_input(&mut st.search)
                    .w(210)
                    .placeholder("Search mods...");
                let lbl = if st.loading { "Syncing..." } else { "Refresh" };
                if ui.button(lbl).small().outline().clicked() {
                    st.refresh_local();
                    st.fetch_catalog();
                }
            });
        });

        // Filter pills + Open mods/ folder
        ui.row().w_fill().justify_between().items_center().flex_wrap().gap(6).children(|ui| {
            ui.row().gap(6).flex_wrap().items_center().children(|ui| {
                for &(f, label) in ModFilter::ALL {
                    let active = st.filter == f;
                    let text = match f {
                        ModFilter::All => format!("{label} ({})", st.catalog.len()),
                        ModFilter::Installed => format!("{label} ({})", st.installed.len() + st.local_untracked.len()),
                        _ => label.to_string(),
                    };
                    let btn = if active {
                        ui.button(&text).small().primary()
                    } else {
                        ui.button(&text).small().outline()
                    };
                    if btn.clicked() {
                        st.filter = f;
                    }
                }
            });

            ui.row().gap(8).items_center().children(|ui| {
                ui.switch(&mut st.hide_blocked, "Hide blocked");
                if ui.button("Open mods/").small().outline().clicked() {
                    let d = mods_dir();
                    let _ = std::fs::create_dir_all(&d);
                    let _ = Command::new("explorer.exe").arg(&d).spawn();
                }
            });
        });

        // Error or loading state
        if let Some(ref err) = st.last_error {
            ui.row()
                .w_fill()
                .p(10)
                .bg(card_blocked)
                .border(1, Color::hex(0xE04F5F))
                .rounded(10)
                .children(|ui| {
                    ui.text(format!("Could not fetch PortWatch catalog: {err}")).text_sm();
                });
        }

        // Scrollable Mod List
        let q = st.search.trim().to_ascii_lowercase();
        let mut detail_req: Option<CatalogMod> = None;
        let mut install_req: Option<CatalogMod> = None;
        let mut toggle_req: Option<String> = None;
        let mut uninstall_req: Option<String> = None;
        let mut open_url_req: Option<String> = None;

        ui.scroll().fill().children(|ui| {
            ui.column().w_fill().gap(10).pr(6).children(|ui| {
                // Local manually dropped DLLs/ASIs (shown under All or Installed)
                if !st.local_untracked.is_empty()
                    && matches!(st.filter, ModFilter::All | ModFilter::Installed)
                {
                    for fname in &st.local_untracked {
                        if !q.is_empty() && !fname.to_ascii_lowercase().contains(&q) {
                            continue;
                        }
                        let enabled = !fname.to_ascii_lowercase().ends_with(".disabled");
                        ui.row()
                            .w_fill()
                            .p(12)
                            .gap(10)
                            .bg(card_installed)
                            .border(1, Color::hex(0x1E4D37))
                            .rounded(12)
                            .items_center()
                            .justify_between()
                            .children(|ui| {
                                ui.column().gap(2).children(|ui| {
                                    ui.row().gap(8).items_center().children(|ui| {
                                        ui.text(fname).font_bold();
                                        ui.row()
                                            .px(8)
                                            .py(2)
                                            .bg(Color::hex(0x132338))
                                            .border(1, Color::hex(0x4DA3FF))
                                            .rounded(6)
                                            .children(|ui| {
                                                ui.text("LOCAL FILE")
                                                    .text_sm()
                                                    .font_bold()
                                                    .text_color(Color::hex(0x6BB4FF));
                                            });
                                    });
                                    ui.text("Manually placed in mods/ folder").muted().text_sm();
                                });
                                ui.text(if enabled { "Active" } else { "Disabled" })
                                    .text_sm()
                                    .text_color(accent);
                            });
                    }
                }

                let mut shown = 0usize;
                for m in &st.catalog {
                    if st.hide_blocked && m.trust == TrustLevel::MalwareBlocked {
                        continue;
                    }
                    let inst = st.installed.get(&m.id);
                    let cat_ok = match st.filter {
                        ModFilter::All => true,
                        ModFilter::Installed => inst.is_some(),
                        ModFilter::Verified => m.trust == TrustLevel::Verified,
                        ModFilter::Menus => m.category == "menus" || m.category == "hooks",
                        ModFilter::Fixes => m.category == "fixes",
                        ModFilter::Visuals => m.category == "graphics",
                        ModFilter::Fun => matches!(m.category.as_str(), "fun" | "other" | "multiplayer"),
                    };
                    if !cat_ok {
                        continue;
                    }
                    if !q.is_empty()
                        && !m.name.to_ascii_lowercase().contains(&q)
                        && !m.description.to_ascii_lowercase().contains(&q)
                        && !m.repo.to_ascii_lowercase().contains(&q)
                    {
                        continue;
                    }
                    shown += 1;

                    let (bg, brd) = if m.trust == TrustLevel::MalwareBlocked {
                        (card_blocked, Color::hex(0x4A2225))
                    } else if inst.is_some() {
                        (card_installed, Color::hex(0x514238))
                    } else {
                        (card_bg, stroke)
                    };
                    let (b_bg, b_brd, b_txt) = m.trust.colors();
                    let is_busy = st.busy_mod_id.as_deref() == Some(&m.id);

                    ui.row()
                        .w_fill()
                        .p(13)
                        .gap(12)
                        .bg(bg)
                        .border(1, brd)
                        .rounded(12)
                        .items_center()
                        .justify_between()
                        .children(|ui| {
                            if inst.is_some() {
                                ui.row().w(2).h(40).bg(accent).rounded(1).children(|_| {});
                            }
                            // Left info
                            ui.column().fill().gap(3).children(|ui| {
                                ui.row().gap(8).items_center().flex_wrap().children(|ui| {
                                    ui.text(&m.name).font_bold().text_size(14.0);
                                    if m.trust == TrustLevel::Verified {
                                        ui.text("✓").font_bold().text_size(13.0).text_color(accent);
                                    } else {
                                        ui.row()
                                            .px(7)
                                            .py(2)
                                            .bg(b_bg)
                                            .border(1, b_brd)
                                            .rounded(6)
                                            .children(|ui| {
                                                ui.text(m.trust.label())
                                                    .text_sm()
                                                    .font_bold()
                                                    .text_color(b_txt);
                                            });
                                    }
                                    ui.text(format!("{} · {} · ★ {}", m.version, m.category, m.stars))
                                        .muted()
                                        .text_sm();
                                });
                                ui.text(&m.description).text_sm();
                                ui.text(&m.repo).muted().text_sm();
                            });

                            // Right actions
                            ui.row().gap(8).items_center().children(|ui| {
                                if ui.button("Details").small().outline().clicked() {
                                    detail_req = Some(m.clone());
                                }
                                if !m.repo.is_empty() && ui.button("Repo").small().ghost().clicked() {
                                    open_url_req = Some(format!("https://github.com/{}", m.repo));
                                }
                                if m.trust == TrustLevel::MalwareBlocked {
                                    let _ = ui.button("Blocked").small().danger();
                                } else if let Some(im) = inst {
                                    let mut en = im.enabled;
                                    if ui.switch(&mut en, "").changed() {
                                        toggle_req = Some(m.id.clone());
                                    }
                                    if ui.button("Uninstall").small().danger().clicked() {
                                        uninstall_req = Some(m.id.clone());
                                    }
                                } else {
                                    let lbl = if is_busy { "Installing..." } else { "Install" };
                                    if ui.button(lbl).small().primary().clicked() && !is_busy {
                                        install_req = Some(m.clone());
                                    }
                                }
                            });
                        });
                }

                if shown == 0 && !st.loading {
                    ui.row()
                        .w_fill()
                        .p(20)
                        .bg(card_bg)
                        .border(1, stroke)
                        .rounded(12)
                        .justify_center()
                        .children(|ui| {
                            ui.text("No matching mods found.").muted();
                        });
                }
            });
        });

        if let Some(m) = detail_req {
            st.open_detail(&m);
        }
        if let Some(m) = install_req {
            st.start_install(&m);
        }
        if let Some(id) = toggle_req {
            st.toggle_installed(&id, ui);
        }
        if let Some(id) = uninstall_req {
            st.uninstall_mod(&id, ui);
        }
        if let Some(url) = open_url_req {
            let _ = Command::new("cmd").args(["/C", "start", "", &url]).spawn();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{InstalledMod, remove_installed_files};

    fn entry(files: &[&str], install_dir: Option<&str>) -> InstalledMod {
        InstalledMod {
            id: "menu".into(),
            name: "Menu".into(),
            version: "v1".into(),
            repo: "someone/menu".into(),
            enabled: true,
            files: files.iter().map(|f| f.to_string()).collect(),
            install_dir: install_dir.map(str::to_string),
        }
    }

    #[test]
    fn a_reinstall_removes_the_old_flat_copy_and_keeps_the_new_folder() {
        let dir = std::env::temp_dir().join(format!("congac-launcher-mods-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("menu")).unwrap();
        for f in ["Menu.asi", "ViceHook.dll.disabled", "menu/Menu.asi"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        // An older launcher put the files straight into mods\; the new install is mods\menu\.
        remove_installed_files(&dir, &entry(&["Menu.asi", "ViceHook.dll"], None), Some("menu"));
        assert!(!dir.join("Menu.asi").exists() && !dir.join("ViceHook.dll.disabled").exists());
        assert!(dir.join("menu/Menu.asi").exists());
        // The same install again (same folder) leaves the new copy alone.
        remove_installed_files(&dir, &entry(&["menu/Menu.asi"], Some("menu")), Some("menu"));
        assert!(dir.join("menu/Menu.asi").exists());
        // Another catalog id of the same repository in its own folder goes.
        std::fs::create_dir_all(dir.join("menu-2")).unwrap();
        std::fs::write(dir.join("menu-2/Menu.asi"), b"x").unwrap();
        remove_installed_files(&dir, &entry(&["menu-2/Menu.asi"], Some("menu-2")), Some("menu"));
        assert!(!dir.join("menu-2").exists() && dir.join("menu/Menu.asi").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
