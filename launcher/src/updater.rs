use crate::config::{LauncherConfig, exe_dir, resolve_path};
use cpui::{Color, Font, Rect, Sizing, Ui};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const GITHUB_PROJECT: &str = "tsyeyeywy-jpg/CognacEngine";
pub const GITHUB_RELEASES_URL: &str = "https://github.com/tsyeyeywy-jpg/CognacEngine/releases";
const GITHUB_RELEASES_API: &str = "https://api.github.com/repos/tsyeyeywy-jpg/CognacEngine/releases?per_page=20";
const GITHUB_RELEASES_FEED: &str = "https://github.com/tsyeyeywy-jpg/CognacEngine/releases.atom";
const AGENT: &str = "CONGAC-Launcher/1.0";

pub const LAUNCHER_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const LAUNCHER_REV: &str = "Native";

const BG_CARD: Color = Color::hex(0x1E1B19);
const BG_INPUT: Color = Color::hex(0x28221E);
const BORDER: Color = Color::hex(0x3D332B);
const BORDER_SUB: Color = Color::hex(0x302924);
const TEXT_PRI: Color = Color::hex(0xFCF5EA);
const TEXT_SEC: Color = Color::hex(0xC3B7A9);
const TEXT_MUTED: Color = Color::hex(0x9C9084);
const ACCENT: Color = Color::hex(0xFFB454);
const DANGER: Color = Color::hex(0xE5484D);
const ORANGE_TOP: Color = Color::hex(0xF97316);
const ORANGE_BOT: Color = Color::hex(0xEA580C);
const ORANGE_TEXT: Color = Color::hex(0xFB923C);

#[derive(Debug, Clone)]
pub struct ReleaseAsset {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub tag: String,
    pub name: String,
    pub description: String,
    pub released_at: String,
    pub assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Clone)]
pub struct BinaryVersionInfo {
    pub version_line: String,
    pub size_label: String,
    pub present: bool,
}

impl Default for BinaryVersionInfo {
    fn default() -> Self {
        Self {
            version_line: "Detecting...".to_string(),
            size_label: "-".to_string(),
            present: false,
        }
    }
}

pub enum InstallOutcome {
    ReadyToRestart { script: PathBuf, tag: String },
    Failed(String),
}

pub struct UpdaterState {
    pub checking: bool,
    pub installing: bool,
    pub checked_once: bool,
    pub update_available: bool,
    pub releases: Vec<ReleaseInfo>,
    pub binary_info: BinaryVersionInfo,
    pub status_text: String,
    pub last_error: Option<String>,
    /// What the helper that replaces the files said when the launcher was closed for it, and whether it went wrong.
    pub last_install: Option<(String, bool)>,
    pub check_rx: Option<Receiver<Result<Vec<ReleaseInfo>, String>>>,
    pub binary_rx: Option<Receiver<BinaryVersionInfo>>,
    pub install_rx: Option<Receiver<InstallOutcome>>,
}

impl Default for UpdaterState {
    fn default() -> Self {
        Self {
            checking: false,
            installing: false,
            checked_once: false,
            update_available: false,
            releases: Vec::new(),
            binary_info: BinaryVersionInfo::default(),
            status_text: "Not checked yet".to_string(),
            last_error: None,
            last_install: None,
            check_rx: None,
            binary_rx: None,
            install_rx: None,
        }
    }
}

impl UpdaterState {
    pub fn probe_binary(&mut self, larp_exe: &str) {
        let exe_path = resolve_path(larp_exe);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(detect_binary_version(&exe_path));
        });
        self.binary_rx = Some(rx);
    }

    /// Reads, once, how the last update ended: the helper that did it had no window to say so.
    pub fn look_back(&mut self) {
        let log = exe_dir().join("tmp").join("update.log");
        let Ok(text) = std::fs::read_to_string(&log) else { return };
        let _ = std::fs::rename(&log, log.with_file_name("update-last.log"));
        self.last_install = ended(&text);
    }

    pub fn trigger_check(&mut self) {
        if self.checking {
            return;
        }
        self.checking = true;
        self.last_error = None;
        self.status_text = "Checking GitHub releases...".to_string();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(fetch_github_releases());
        });
        self.check_rx = Some(rx);
    }

    fn install_or_say(&mut self, rel: &ReleaseInfo, cfg: &LauncherConfig, compiles: bool) {
        match may_install(cfg, compiles) {
            Ok(()) => self.trigger_install(rel.clone()),
            Err(why) => self.last_error = Some(why),
        }
    }

    pub fn trigger_install(&mut self, rel: ReleaseInfo) {
        if self.installing {
            return;
        }
        self.last_install = None;
        self.installing = true;
        self.last_error = None;
        self.status_text = format!("Downloading {}...", rel.tag);
        let install_dir = exe_dir();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(download_and_stage_release(&rel, &install_dir));
        });
        self.install_rx = Some(rx);
    }

    pub fn poll(&mut self, ui: &mut Ui) {
        if let Some(ref rx) = self.binary_rx {
            if let Ok(info) = rx.try_recv() {
                self.binary_info = info;
                self.binary_rx = None;
            }
        }
        if let Some(ref rx) = self.check_rx {
            if let Ok(res) = rx.try_recv() {
                self.checking = false;
                self.checked_once = true;
                self.check_rx = None;
                match res {
                    Ok(list) => {
                        self.releases = list;
                        if let Some(latest) = self.releases.first() {
                            self.update_available = available(latest);
                            if self.update_available {
                                self.status_text = format!("Update available: {}", latest.tag);
                            } else {
                                self.status_text = format!("GitHub · {}   |   Up to date", latest.tag);
                            }
                        } else {
                            self.update_available = false;
                            self.status_text = "No newer Congac build".to_string();
                        }
                    }
                    // (What an earlier check found is still there to be had.)
                    Err(e) => {
                        self.last_error = Some(e);
                        self.status_text = match self.releases.first() {
                            Some(known) if self.update_available => format!("Update available: {}", known.tag),
                            _ => "Update check failed".to_string(),
                        };
                    }
                }
            }
        }
        if let Some(ref rx) = self.install_rx {
            if let Ok(outcome) = rx.try_recv() {
                self.installing = false;
                self.install_rx = None;
                match outcome {
                    InstallOutcome::ReadyToRestart { script, tag } => {
                        self.status_text = format!("Applying {tag} and restarting...");
                        ui.toast(format!("Applying Congac {tag} - restarting launcher..."));
                        let mut cmd = Command::new(powershell());
                        // (Windows runs no script files at all unless it is told to. This one was written here a moment ago. What an
                        // administrator has laid down for the PC still comes first.)
                        cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "RemoteSigned", "-File"]).arg(&script)
                            .arg(std::process::id().to_string());
                        #[cfg(windows)]
                        cmd.creation_flags(CREATE_NO_WINDOW);
                        if cmd.spawn().is_ok() {
                            std::process::exit(0);
                        } else {
                            self.last_error = Some("Failed to launch updater helper script".to_string());
                        }
                    }
                    InstallOutcome::Failed(e) => {
                        self.last_error = Some(e.clone());
                        self.status_text = "Install failed".to_string();
                        ui.toast(format!("Update failed: {e}"));
                    }
                }
            }
        }
    }
}

pub fn parse_semver(raw: &str) -> (u64, u64, u64) {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+', ' ']).next().unwrap_or(trimmed);
    let mut parts = core.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

pub fn is_newer_version(remote_tag: &str, current: &str) -> bool {
    parse_semver(remote_tag) > parse_semver(current)
}

fn detect_binary_version(exe_path: &Path) -> BinaryVersionInfo {
    if !exe_path.exists() {
        return BinaryVersionInfo {
            version_line: "Not found (check System > Translator binary)".to_string(),
            size_label: "-".to_string(),
            present: false,
        };
    }
    let size_label = std::fs::metadata(exe_path)
        .map(|m| format!("{:.1} MB", m.len() as f64 / (1024.0 * 1024.0)))
        .unwrap_or_else(|_| "-".to_string());

    let mut cmd = Command::new(exe_path);
    cmd.arg("--version");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let version_line = match cmd.output() {
        Ok(out) if out.status.success() => {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if s.is_empty() {
                "congac.exe (present)".to_string()
            } else {
                s.lines().next().unwrap_or("congac.exe").trim().to_string()
            }
        }
        _ => "congac.exe (present)".to_string(),
    };
    BinaryVersionInfo {
        version_line,
        size_label,
        present: true,
    }
}

/// Returns true only when curl failed specifically due to Windows Schannel
/// being unable to reach a certificate revocation (CRL/OCSP) server.
/// Never matches certificate mismatch, expired cert, or untrusted CA errors.
pub fn is_schannel_revocation_error(code: Option<i32>, stderr: &str) -> bool {
    if code != Some(35) {
        return false;
    }
    let lower = stderr.to_ascii_lowercase();
    lower.contains("revocation")
        || lower.contains("crypt_e_no_revocation_check")
        || lower.contains("crypt_e_revocation_offline")
        || lower.contains("0x80092012")
        || lower.contains("0x80092013")
}

fn powershell() -> PathBuf {
    Path::new(&std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32/WindowsPowerShell/v1.0/powershell.exe")
}

/// The helper's own line about an update, and whether it went wrong.
fn ended(log: &str) -> Option<(String, bool)> {
    let said = log.trim_start_matches('\u{feff}').lines().map(str::trim).find(|line| !line.is_empty())?;
    Some((said.chars().take(400).collect(), !said.starts_with("Updated ")))
}

/// Whether files of this program can be replaced now. Shader preparations nobody waits for any more are ended for it.
fn may_install(cfg: &LauncherConfig, compiles: bool) -> Result<(), String> {
    if compiles {
        return Err("Shaders are being prepared. Cancel that or wait for its end, then update.".into());
    }
    let data = resolve_path(&cfg.data_dir);
    if crate::runner::game_holds_data(&data) {
        return Err("Close the game before installing an update.".into());
    }
    crate::procs::end_leftovers(&resolve_path(r".\native").join("congac-native.exe"), &data).map(|_| ())
}

fn curl() -> Command {
    let mut cmd = Command::new(Path::new(&std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32/curl.exe"));
    cmd.creation_flags(CREATE_NO_WINDOW).arg("-q");
    cmd
}

/// Why a file did not come: one of the words the components know, and what curl said of it.
struct Failed {
    word: &'static str,
    code: Option<i32>,
    said: String,
}

impl Failed {
    fn of(word: &'static str) -> Self {
        Self { word, code: None, said: String::new() }
    }
}

/// Shared package transport. Components require strict TLS even on redirects.
/// A loopback HTTP endpoint is accepted only in the unit test binary.
pub(crate) fn download(url: &str, path: &Path, limit: u64, progress: impl FnMut(u64) -> bool) -> Result<(), String> {
    transfer(url, path, limit, &[], progress).map_err(|e| e.word.into())
}

/// (A slow line may take its time. Less than 1000 bytes a second for 45 seconds are no line any more.)
fn transfer(url: &str, path: &Path, limit: u64, more: &[&str], mut progress: impl FnMut(u64) -> bool) -> Result<(), Failed> {
    use std::io::Read;
    use std::process::Stdio;
    let local = cfg!(test) && url.starts_with("http://127.0.0.1:");
    if !local && !url.starts_with("https://") { return Err(Failed::of("HTTPS")); }
    let protocols = if local { "=http" } else { "=https" };
    let mut child = curl().args(["-fsSL", "--proto", protocols, "--proto-redir", protocols, "--connect-timeout", "12",
        "--max-time", "7200", "--speed-limit", "1000", "--speed-time", "45",
        "--max-filesize", &limit.to_string(), "-A", "Congac-Launcher/1.0"]).args(more).arg("-o").arg(path)
        .arg(url).stderr(Stdio::piped()).spawn().map_err(|_| Failed::of("curl"))?;
    loop {
        if !progress(path.metadata().map_or(0, |m| m.len())) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Failed::of("cancel"));
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                // (A line or two: the pipe never was full.)
                let mut said = Vec::new();
                let _ = child.stderr.take().map(|pipe| pipe.take(4096).read_to_end(&mut said));
                return Err(Failed { word: "network", code: status.code(), said: String::from_utf8_lossy(&said).trim().to_owned() });
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(90)),
            Err(_) => { let _ = child.kill(); let _ = child.wait(); return Err(Failed::of("network")); }
        }
    }
}

/// The package of an update, which its checksum is compared with afterwards: three tries, and where Windows cannot ask whether a certificate was
/// called back, without an answer to that, as with everything else that is asked of GitHub here.
fn download_package(url: &str, path: &Path) -> Result<(), String> {
    let (mut more, mut tries): (&[&str], u64) = (&[], 0);
    loop {
        let Err(e) = transfer(url, path, 8 << 30, more, |_| true) else { return Ok(()) };
        if more.is_empty() && is_schannel_revocation_error(e.code, &e.said) {
            more = &["--ssl-revoke-best-effort"];
            continue;
        }
        tries += 1;
        // (22: GitHub has answered, and it was no.)
        if tries == 3 || e.word != "network" || e.code == Some(22) {
            return Err(in_plain_words(if e.said.is_empty() { e.word } else { &e.said }));
        }
        std::thread::sleep(std::time::Duration::from_secs(3 * tries));
    }
}

/// What a question to GitHub that failed means, by what curl says of it.
fn in_plain_words(said: &str) -> String {
    let brief = said.lines().last().unwrap_or("no answer").trim();
    let has = |some: &[&str]| some.iter().any(|one| brief.contains(one));
    if has(&["error: 403", "error: 429"]) {
        "GitHub takes no more questions from this network address for now. Everybody behind the same VPN or provider shares its limit. Try again in an hour, or get the new version with the GitHub button.".into()
    } else if has(&["(5)", "(6)", "(7)", "(28)", "(35)", "(52)", "(56)", "(60)"]) {
        format!("GitHub cannot be reached. Check the connection, the VPN and the firewall, then press Check now. {brief}")
    } else {
        format!("Could not reach GitHub releases: {brief}")
    }
}

/// Runs curl.exe with strict TLS + revocation checking by default.
/// Falls back to `--ssl-no-revoke` ONLY if Windows Schannel cannot reach the CRL/OCSP server.
pub fn curl_with_revocation_fallback(args: &[&str]) -> Result<std::process::Output, String> {
    let run = |no_revoke: bool| -> Result<std::process::Output, String> {
        let mut cmd = curl();
        if no_revoke {
            cmd.arg("--ssl-no-revoke");
        }
        cmd.args(args);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.output().map_err(|e| format!("curl.exe failed: {e}"))
    };

    let out = run(false)?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        if is_schannel_revocation_error(out.status.code(), &stderr) {
            return run(true);
        }
    }
    Ok(out)
}

fn fetch_github_releases() -> Result<Vec<ReleaseInfo>, String> {
    fetch_feed(LAUNCHER_VERSION)
}

/// The programs' way of asking GitHub has 60 answers an hour for a network address, all its users together (error 403 after that). Its pages have no such
/// limit, and say the same.
fn fetch_feed(installed: &str) -> Result<Vec<ReleaseInfo>, String> {
    let asked = ask(&["-H", "Accept: application/vnd.github+json", GITHUB_RELEASES_API]).and_then(|json| parse_feed(json.as_bytes(), installed));
    asked.or_else(|_| fetch_pages(installed).map_err(|why| in_plain_words(&why)))
}

/// What is at an address. An error: what curl says.
fn ask(args: &[&str]) -> Result<String, String> {
    let mut all = vec!["-fsSL", "--proto", "=https", "--proto-redir", "=https", "--connect-timeout", "10", "--max-time", "20", "-A", AGENT];
    all.extend(args);
    let out = curl_with_revocation_fallback(&all)?;
    if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).into_owned()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()) }
}

/// The tag of a project's newest release: where its page "latest" leads. Drafts and previews are never that.
pub(crate) fn latest_tag(repo: &str) -> Result<String, String> {
    let page = format!("https://github.com/{repo}/releases/latest");
    let out = curl_with_revocation_fallback(&["-sS", "--proto", "=https", "--connect-timeout", "10", "--max-time", "15", "-A", AGENT, "-o", "NUL", "-w", "%{redirect_url}", &page])?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    tag_of(&String::from_utf8_lossy(&out.stdout)).ok_or_else(|| "GitHub names no newest release".into())
}

fn tag_of(page: &str) -> Option<String> {
    let (_, tag) = page.trim().strip_prefix("https://github.com/")?.split_once("/releases/tag/")?;
    sound_tag(tag).then(|| tag.to_owned())
}

fn sound_tag(tag: &str) -> bool {
    !tag.is_empty() && tag.len() <= 64 && !tag.contains("..") && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_+".contains(&b))
}

/// One of ours has a number. (Other projects have words in front of theirs.)
fn numbered_tag(tag: &str) -> bool {
    sound_tag(tag) && tag.starts_with(|c: char| c == 'v' || c == 'V' || c.is_ascii_digit())
}

/// The newest release by GitHub's pages. It goes through the same sieve as the others.
fn fetch_pages(installed: &str) -> Result<Vec<ReleaseInfo>, String> {
    let tag = latest_tag(GITHUB_PROJECT)?;
    // The list of sums names the package, so both are there. (Without one there is nothing to install.)
    let sums = match ask(&[&format!("{GITHUB_RELEASES_URL}/download/{tag}/{SUMS}")]) {
        Err(why) if why.contains("error: 404") => String::new(),
        sums => sums?,
    };
    // (Nobody has to know what is new to install it.)
    let feed = ask(&[GITHUB_RELEASES_FEED]).unwrap_or_default();
    parse_feed(&by_pages(&tag, &sums, &feed), installed)
}

const SUMS: &str = "SHA256SUMS.txt";

fn package_name(tag: &str) -> String {
    format!("Congac-{}-win64-portable.zip", tag.trim_start_matches(['v', 'V']))
}

/// What the pages say, in the form of the other answer ([`parse_feed`]).
fn by_pages(tag: &str, sums: &str, feed: &str) -> Vec<u8> {
    let package = package_name(tag);
    let asset = |name: &str| serde_json::json!({"name": name, "browser_download_url": format!("{GITHUB_RELEASES_URL}/download/{tag}/{name}")});
    let assets = if parse_expected_sha256(sums, &package).is_some() { vec![asset(&package), asset(SUMS)] } else { vec![] };
    let mut release = serde_json::json!({"tag_name": tag, "assets": assets});
    if let Some([name, date, notes]) = noted(feed, tag) {
        release["name"] = name.into();
        release["published_at"] = date.into();
        release["body"] = notes.into();
    }
    serde_json::Value::from(vec![release]).to_string().into_bytes()
}

/// The name, the time and the notes of a release in GitHub's feed (Atom).
fn noted(feed: &str, tag: &str) -> Option<[String; 3]> {
    let link = format!("/releases/tag/{tag}\"");
    let entry = feed.split("<entry>").skip(1).find(|entry| entry.contains(&link))?;
    let part = |name: &str| {
        let (_, rest) = entry.split_once(&format!("<{name}"))?.1.split_once('>')?;
        rest.split_once(&format!("</{name}>")).map(|(text, _)| unescaped(text))
    };
    Some([part("title")?.trim().to_owned(), part("updated")?.trim().to_owned(), plain_notes(&part("content")?)])
}

fn unescaped(text: &str) -> String {
    [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&apos;", "'"), ("&nbsp;", " "), ("&amp;", "&")]
        .iter().fold(text.to_owned(), |text, (from, to)| text.replace(from, to))
}

/// Notes as HTML, in the plain lines this page shows: headings and points as they are written in a release.
fn plain_notes(html: &str) -> String {
    let mut out = String::new();
    let say = |out: &mut String, text: &str| {
        let text = text.replace(['\r', '\n'], " ");
        if !text.trim().is_empty() {
            out.push_str(&text);
        } else if !text.is_empty() && !out.ends_with([' ', '\n']) {
            out.push(' ');
        }
    };
    let mut rest = html;
    while let Some((text, after)) = rest.split_once('<') {
        say(&mut out, text);
        let Some((tag, after)) = after.split_once('>') else { rest = ""; break };
        let ends = tag.starts_with('/');
        let name = tag.trim_start_matches('/').split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or_default().to_ascii_lowercase();
        match name.as_str() {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" if !ends => out.push_str("\n# "),
            "li" if !ends => out.push_str("\n- "),
            // (A paragraph in a point begins on its line.)
            "p" if !ends && out.ends_with("- ") => {}
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" | "p" | "br" | "ul" | "ol" | "div" | "pre" | "tr" | "table" => out.push('\n'),
            _ => {}
        }
        rest = after;
    }
    say(&mut out, rest);
    unescaped(&out).lines().map(str::trim).filter(|line| !matches!(*line, "" | "-" | "#")).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
fn parse_github_releases(json: &[u8]) -> Result<Vec<ReleaseInfo>, String> {
    parse_feed(json, LAUNCHER_VERSION)
}

fn parse_feed(json: &[u8], installed: &str) -> Result<Vec<ReleaseInfo>, String> {
    let arr: Vec<serde_json::Value> =
        serde_json::from_slice(json).map_err(|e| format!("Invalid GitHub JSON: {e}"))?;

    let mut releases = Vec::with_capacity(arr.len());
    for item in arr {
        let tag = item
            .get("tag_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if item["draft"].as_bool().unwrap_or(false) || item["prerelease"].as_bool().unwrap_or(false) || !numbered_tag(&tag) {
            continue;
        }
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(&tag)
            .trim()
            .to_string();
        let description = item
            .get("body")
            .and_then(|v| v.as_str())
            .unwrap_or("No changelog provided.")
            .to_string();
        let released_at = item
            .get("published_at")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .get(..10)
            .unwrap_or("")
            .to_string();

        let mut assets = Vec::new();
        // Never use the API object URL or a source archive as the Windows build.
        if let Some(links) = item["assets"].as_array() {
            let prefix = format!("{GITHUB_RELEASES_URL}/download/{tag}/");
            for link in links {
                let aname = link["name"].as_str().unwrap_or("");
                let aurl = link["browser_download_url"].as_str().unwrap_or("");
                if aname.is_empty() || aname.len() > 160 || aname.starts_with('.') || aname.contains("..")
                    || !aname.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
                    || !aurl.starts_with(&prefix) || aurl[prefix.len()..] != *aname
                {
                    continue;
                }
                assets.push(ReleaseAsset { name: aname.to_string(), url: aurl.to_string() });
            }
        }
        let release = ReleaseInfo {
            tag,
            name,
            description,
            released_at,
            assets,
        };
        if show_release(&release, installed) {
            releases.push(release);
        }
    }
    releases.sort_by_key(|r| std::cmp::Reverse(parse_semver(&r.tag)));
    // The desktop view is for the current stable package, not a history browser.
    releases.truncate(1);
    Ok(releases)
}

fn pick_release_zip(rel: &ReleaseInfo) -> Option<&ReleaseAsset> {
    let name = package_name(&rel.tag);
    rel.assets.iter().find(|a| a.name.eq_ignore_ascii_case(&name))
}

fn show_release(rel: &ReleaseInfo, installed: &str) -> bool {
    let version = rel.tag.strip_prefix(['v', 'V']).unwrap_or(&rel.tag);
    let mut parts = version.split('.');
    if !(0..3).all(|_| parts.next().is_some_and(|n|
        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && n.parse::<u64>().is_ok()))
        || parts.next().is_some() || parse_semver(version) < parse_semver(installed)
    {
        return false;
    }
    pick_release_zip(rel).is_some_and(|a| pick_checksum_asset(rel, &a.name).is_some())
}

fn available(rel: &ReleaseInfo) -> bool {
    show_release(rel, LAUNCHER_VERSION) && is_newer_version(&rel.tag, LAUNCHER_VERSION)
}

fn pick_checksum_asset<'a>(rel: &'a ReleaseInfo, zip_name: &str) -> Option<&'a ReleaseAsset> {
    let exact = format!("{}.sha256", zip_name.to_ascii_lowercase());
    rel.assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase() == exact)
        .or_else(|| {
            rel.assets.iter().find(|a| {
                let n = a.name.to_ascii_lowercase();
                n == "sha256sums.txt" || n == "sha256sums"
            })
        })
}

pub(crate) fn parse_expected_sha256(raw: &str, target_file: &str) -> Option<String> {
    let target_lc = target_file.to_ascii_lowercase();
    let mut bare = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hash_tok) = parts.next() else { continue };
        let clean = hash_tok.trim_start_matches("sha256:").trim_start_matches("SHA256:");
        if clean.len() == 64 && clean.bytes().all(|b| b.is_ascii_hexdigit()) {
            let hex = clean.to_ascii_lowercase();
            if let Some(fname) = parts.next() {
                let fname_lc = fname.trim_start_matches('*').to_ascii_lowercase();
                if fname_lc == target_lc || fname_lc.ends_with(&format!("/{target_lc}")) {
                    return Some(hex);
                }
            } else if raw.lines().filter(|s| !s.trim().is_empty() && !s.trim().starts_with('#')).count() == 1 {
                bare = Some(hex);
            }
        }
    }
    bare
}

/// Pure-Rust streaming FIPS 180-4 SHA-256 over a file (no external dependencies).
pub(crate) fn sha256_file(path: &Path) -> Result<String, String> {
    use std::io::Read;
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let compress = |state: &mut [u32; 8], block: &[u8; 64]| {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in state.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    };

    let mut file = std::fs::File::open(path).map_err(|e| format!("Cannot open file for SHA-256: {e}"))?;
    let mut read_buf = [0u8; 65536];
    let mut tail = [0u8; 64];
    let mut tail_len = 0usize;
    let mut total_bits: u64 = 0;

    loop {
        let n = file.read(&mut read_buf).map_err(|e| format!("Read error during SHA-256: {e}"))?;
        if n == 0 {
            break;
        }
        total_bits = total_bits.wrapping_add((n as u64) * 8);
        let mut off = 0usize;
        if tail_len > 0 {
            let take = (64 - tail_len).min(n);
            tail[tail_len..tail_len + take].copy_from_slice(&read_buf[..take]);
            tail_len += take;
            off += take;
            if tail_len == 64 {
                compress(&mut h, &tail);
                tail_len = 0;
            }
        }
        while off + 64 <= n {
            let blk: &[u8; 64] = read_buf[off..off + 64].try_into().unwrap();
            compress(&mut h, blk);
            off += 64;
        }
        if off < n {
            let rem = n - off;
            tail[..rem].copy_from_slice(&read_buf[off..n]);
            tail_len = rem;
        }
    }

    tail[tail_len] = 0x80;
    tail_len += 1;
    if tail_len > 56 {
        tail[tail_len..64].fill(0);
        compress(&mut h, &tail);
        tail.fill(0);
    } else {
        tail[tail_len..56].fill(0);
    }
    tail[56..64].copy_from_slice(&total_bits.to_be_bytes());
    compress(&mut h, &tail);

    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    Ok(out)
}

fn download_and_stage_release(rel: &ReleaseInfo, install_dir: &Path) -> InstallOutcome {
    let Some(asset) = pick_release_zip(rel) else {
        return InstallOutcome::Failed(format!(
            "Release {} has no downloadable Windows package asset yet",
            rel.tag
        ));
    };

    let Some(checksum_asset) = pick_checksum_asset(rel, &asset.name) else {
        return InstallOutcome::Failed(format!(
            "Release {} is missing a SHA-256 checksum file (.sha256). Aborting update for safety.",
            rel.tag
        ));
    };

    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let stage_root = install_dir.join("tmp").join(format!("congac-update-{}-{stamp}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&stage_root) {
        return InstallOutcome::Failed(format!("Cannot create update staging dir: {e}"));
    }

    // 1. Download expected SHA-256 checksum first
    let sum_out = match curl_with_revocation_fallback(&[
        "-fsSL",
        "--retry",
        "2",
        "--connect-timeout",
        "15",
        "--max-time",
        "30",
        "-A",
        AGENT,
        &checksum_asset.url,
    ]) {
        Ok(o) => o,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&stage_root);
            return InstallOutcome::Failed(format!("Checksum download failed: {e}"));
        }
    };
    if !sum_out.status.success() {
        let why = in_plain_words(&String::from_utf8_lossy(&sum_out.stderr));
        let _ = std::fs::remove_dir_all(&stage_root);
        return InstallOutcome::Failed(format!("The checksum did not come. {why}"));
    }
    let sum_text = String::from_utf8_lossy(&sum_out.stdout);
    let Some(expected_sha256) = parse_expected_sha256(&sum_text, &asset.name) else {
        let _ = std::fs::remove_dir_all(&stage_root);
        return InstallOutcome::Failed("Invalid SHA-256 checksum file format".to_string());
    };

    let dl_name = if asset.name.to_ascii_lowercase().ends_with(".zip")
        || asset.name.to_ascii_lowercase().ends_with(".exe")
    {
        asset.name.clone()
    } else {
        format!("congac-{}.zip", rel.tag)
    };
    let dl_path = stage_root.join(&dl_name);
    if let Err(e) = download_package(&asset.url, &dl_path) {
        let _ = std::fs::remove_dir_all(&stage_root);
        return InstallOutcome::Failed(format!("The package did not come. {e}"));
    }

    // 3. Verify SHA-256 hash before extracting or executing anything
    let actual_sha256 = match sha256_file(&dl_path) {
        Ok(h) => h,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&stage_root);
            return InstallOutcome::Failed(format!("Failed to hash downloaded update: {e}"));
        }
    };
    if actual_sha256 != expected_sha256 {
        let _ = std::fs::remove_dir_all(&stage_root);
        return InstallOutcome::Failed(format!(
            "SHA-256 mismatch! Expected {}..., got {}... Update aborted.",
            &expected_sha256[..12],
            &actual_sha256[..12]
        ));
    }

    let payload_dir = stage_root.join("payload");
    if dl_name.to_ascii_lowercase().ends_with(".zip") {
        if let Err(e) = unpack(&dl_path, &payload_dir) {
            let _ = std::fs::remove_dir_all(&stage_root);
            return InstallOutcome::Failed(format!("Failed to extract update archive: {e}"));
        }
    } else {
        let _ = std::fs::create_dir_all(&payload_dir);
        let _ = std::fs::copy(&dl_path, payload_dir.join(&dl_name));
    }

    let src_dir = unwrap_single_dir(&payload_dir);
    if !compatible(&src_dir) {
        let _ = std::fs::remove_dir_all(&stage_root);
        return InstallOutcome::Failed("This GitHub package has a different launcher layout. No files were replaced.".into());
    }
    let script_path = stage_root.join("apply.ps1");
    let relative = match src_dir.strip_prefix(&stage_root) {
        Ok(path) => path.to_string_lossy().replace('\'', "''"),
        Err(_) => return InstallOutcome::Failed("Invalid release folder".into()),
    };
    let script_body = include_str!("apply-update.ps1").replace("@PAYLOAD@", &relative);
    if let Err(e) = std::fs::write(&script_path, format!("\u{feff}{script_body}")) {
        return InstallOutcome::Failed(format!("Cannot write update helper: {e}"));
    }
    InstallOutcome::ReadyToRestart {
        script: script_path,
        tag: rel.tag.clone(),
    }
}

/// Unpacks a package whose sum was right. (`Expand-Archive` is a script of PowerShell's, and Windows runs none unless it is told to.)
pub(crate) fn unpack(package: &Path, to: &Path) -> Result<(), String> {
    const MOST: u64 = 8 << 30;
    let of = |e: std::io::Error| e.to_string();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(package).map_err(of)?).map_err(|e| e.to_string())?;
    let mut all = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let path = entry.enclosed_name().filter(|_| !entry.is_symlink()).ok_or_else(|| format!("{}: no place for it", entry.name()))?;
        let path = to.join(path);
        if entry.is_dir() {
            std::fs::create_dir_all(&path).map_err(of)?;
            continue;
        }
        all += entry.size();
        if all > MOST {
            return Err("it is too large".into());
        }
        path.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(of)?;
        // (As it is read its own sum is compared.)
        std::io::copy(&mut entry, &mut std::fs::File::create(&path).map_err(of)?).map_err(of)?;
    }
    Ok(())
}

fn compatible(dir: &Path) -> bool {
    ["congac-launcher.exe", "congac.exe", "native/congac_native.dll", "native/congac-native-make.exe", "native/congac-pack.exe", "bin/congac_controls.dll"]
        .iter().all(|name| dir.join(name).is_file())
}

fn unwrap_single_dir(dir: &Path) -> PathBuf {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return dir.to_path_buf();
    };
    let entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    if entries.len() == 1 && entries[0].is_dir() {
        entries[0].clone()
    } else {
        dir.to_path_buf()
    }
}

fn sanitize_changelog_line(raw: &str) -> String {
    let clean: String = raw.chars()
        .filter(|&ch| {
            let cp = ch as u32;
            !((cp < 0x20 && ch != '\t')
                || (0x7F..=0x9F).contains(&cp)
                || (0x202A..=0x202E).contains(&cp)
                || (0x2066..=0x2069).contains(&cp)
                || matches!(cp, 0x200E | 0x200F | 0xFEFF))
        })
        .collect();
    let text = clean.replace("**", "").replace('`', "");
    // Release notes are untrusted plain text. Show link captions without
    // rendering HTML or passing release-provided URLs to the browser.
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some((prefix, after)) = rest.split_once('[') {
        out.push_str(prefix);
        if let Some((caption, url)) = after.split_once("](")
            && !caption.contains('[')
            && url.starts_with("https://")
            && let Some((_, tail)) = url.split_once(')')
        {
            out.push_str(caption);
            rest = tail;
        } else {
            out.push('[');
            rest = after;
        }
    }
    out.push_str(rest);
    if let Some(bullet) = out.strip_prefix("- ") {
        return format!("• {bullet}");
    }
    out
}

pub fn render_updates_tab(
    ui: &mut Ui,
    state: &mut UpdaterState,
    cfg: &mut LauncherConfig,
    dirty: &mut bool,
    compiles: bool,
) {
    if !state.checked_once && !state.checking && cfg.check_updates_on_startup {
        state.trigger_check();
    }

    let latest_rel = state.releases.first().cloned();

    ui.scroll().fill().h_fill().children(|ui| {
        ui.column().w_fill().p(22).gap(14).children(|ui| {
        // Header row
        ui.row().w_fill().justify_between().items_center().children(|ui| {
            ui.column().gap(2).children(|ui| {
                ui.text("Updates").font_bold().text_size(20.0).text_color(TEXT_PRI);
                ui.text("Congac for Windows · Stable channel")
                    .text_size(12.0)
                    .text_color(TEXT_MUTED);
            });
            ui.row().gap(8).items_center().children(|ui| {
                // Status pill
                let (bg, bdr, fg) = if state.update_available {
                    (Color::hex(0x2D1B0E), Color::hex(0x9A3412), ORANGE_TEXT)
                } else if state.last_error.is_some() {
                    (Color::hex(0x281517), Color::hex(0x4A2225), DANGER)
                } else {
                    (Color::hex(0x312417), Color::hex(0x654021), ACCENT)
                };
                ui.row()
                    .h(30)
                    .px(11)
                    .bg(bg)
                    .border(1, bdr)
                    .rounded(8)
                    .items_center()
                    .children(|ui| {
                        ui.text(&state.status_text).text_size(11.5).text_color(fg);
                    });

                // Check now button
                let checking = state.checking;
                let (_, check_btn) = ui
                    .row()
                    .h(30)
                    .px(12)
                    .bg(BG_INPUT)
                    .border(1, BORDER)
                    .rounded(8)
                    .hover(|s| s.bg(Color::hex(0x393028)))
                    .items_center()
                    .children_with_response(|ui| {
                        ui.text(if checking { "Checking..." } else { "Check now" })
                            .text_size(11.5)
                            .text_color(TEXT_PRI);
                    });
                if check_btn.clicked() && !checking {
                    state.probe_binary(&cfg.larp_exe);
                    state.trigger_check();
                }
            });
        });

        // Top 2-column grid: Version & Binary Info | Update Actions & Preferences
        ui.row().w_fill().gap(12).children(|ui| {
            // Left card: Installed versions
            ui.column()
                .fill()
                .p(16)
                .gap(10)
                .bg(BG_CARD)
                .border(1, BORDER)
                .rounded(12)
                .children(|ui| {
                    ui.text("Installed versions")
                        .font_bold()
                        .text_size(13.5)
                        .text_color(TEXT_PRI);
                    ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                    let latest_label = latest_rel
                        .as_ref()
                        .map(|r| {
                            if r.released_at.is_empty() {
                                r.tag.clone()
                            } else {
                                format!("{} ({})", r.tag, r.released_at)
                            }
                        })
                        .unwrap_or_else(|| match (state.checking, &state.last_error, state.checked_once) {
                            (true, ..) => "Checking...",
                            (_, Some(_), _) => "Not known",
                            (_, _, false) => "Not checked yet",
                            _ => "No matching build",
                        }.to_string());

                    for (k, v, val_color) in [
                        (
                            "Launcher version",
                            format!("v{LAUNCHER_VERSION} · {LAUNCHER_REV}"),
                            TEXT_PRI,
                        ),
                        (
                            "Translator binary",
                            format!("{} ({})", state.binary_info.version_line, state.binary_info.size_label),
                            if state.binary_info.present { TEXT_PRI } else { DANGER },
                        ),
                        (
                            "Latest on GitHub",
                            latest_label,
                            if state.update_available { ORANGE_TEXT } else { ACCENT },
                        ),
                        ("Repository", GITHUB_PROJECT.to_string(), TEXT_SEC),
                    ] {
                        ui.row().w_fill().justify_between().items_center().children(|ui| {
                            ui.text(k).text_size(12.0).text_color(TEXT_MUTED);
                            ui.text(v).text_size(12.0).text_color(val_color);
                        });
                    }
                });

            // Right card: Actions & Settings
            ui.column()
                .fill()
                .p(16)
                .gap(12)
                .bg(BG_CARD)
                .border(1, BORDER)
                .rounded(12)
                .children(|ui| {
                    ui.text("Update controls")
                        .font_bold()
                        .text_size(13.5)
                        .text_color(TEXT_PRI);
                    ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                    // Toggle: Check for updates on startup
                    ui.row().w_fill().justify_between().items_center().children(|ui| {
                        ui.column().gap(2).children(|ui| {
                            ui.text("Check for updates on startup")
                                .font_bold()
                                .text_size(12.5)
                                .text_color(TEXT_PRI);
                            ui.text("Runs silently in the background when Congac opens")
                                .text_size(11.0)
                                .text_color(TEXT_MUTED);
                        });
                        if ui.switch(&mut cfg.check_updates_on_startup, "").changed() {
                            *dirty = true;
                        }
                    });

                    ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                    // Primary Update / Reinstall buttons
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        let installing = state.installing;
                        if let Some(rel) = latest_rel.as_ref().filter(|r| show_release(r, LAUNCHER_VERSION)) {
                            if state.update_available {
                                let label = if installing {
                                    format!("Installing {}...", rel.tag)
                                } else {
                                    format!("Update to {}", rel.tag)
                                };
                                let resp = ui.canvas(Sizing::FILL, 36).paint(move |p| {
                                    let (w, h) = p.size();
                                    p.rounded_gradient(
                                        Rect::new(0.0, 0.0, w, h),
                                        9.0,
                                        ORANGE_TOP,
                                        ORANGE_BOT,
                                        90.0,
                                    );
                                    let approx_w = (label.len() as f32) * 6.8;
                                    let tx = ((w - approx_w) * 0.5).max(10.0);
                                    p.text(
                                        Font::ui(12.5),
                                        (tx, (h - 14.0) * 0.5),
                                        &label,
                                        Color::hex(0xFFFFFF),
                                    );
                                });
                                if resp.clicked() && !installing {
                                    state.install_or_say(rel, cfg, compiles);
                                }
                            } else {
                                let label = if installing {
                                    format!("Reinstalling {}...", rel.tag)
                                } else {
                                    format!("Reinstall {}", rel.tag)
                                };
                                let (_, btn) = ui
                                    .row()
                                    .fill()
                                    .h(36)
                                    .px(14)
                                    .bg(BG_INPUT)
                                    .border(1, BORDER)
                                    .rounded(9)
                                    .hover(|s| s.bg(Color::hex(0x393028)))
                                    .items_center()
                                    .justify_center()
                                    .children_with_response(|ui| {
                                        ui.text(&label).font_bold().text_size(12.0).text_color(TEXT_PRI);
                                    });
                                if btn.clicked() && !installing {
                                    state.install_or_say(rel, cfg, compiles);
                                }
                            }
                        } else {
                            ui.row()
                                .fill()
                                .h(36)
                                .px(14)
                                .bg(BG_INPUT)
                                .border(1, BORDER_SUB)
                                .rounded(9)
                                .items_center()
                                .justify_center()
                                .children(|ui| {
                                    ui.text(if state.checking {
                                        "Checking GitHub..."
                                    } else if state.last_error.is_some() {
                                        "Press Check now to try again"
                                    } else {
                                        "No compatible update"
                                    })
                                        .text_size(12.0)
                                        .text_color(TEXT_MUTED);
                                });
                        }

                        // Open GitHub releases page in browser
                        let (_, open_btn) = ui
                            .row()
                            .h(36)
                            .px(12)
                            .bg(BG_INPUT)
                            .border(1, BORDER)
                            .rounded(9)
                            .hover(|s| s.bg(Color::hex(0x393028)))
                            .items_center()
                            .children_with_response(|ui| {
                                ui.text("GitHub").text_size(12.0).text_color(TEXT_SEC);
                            });
                        if open_btn.clicked() {
                            let _ = Command::new("cmd.exe")
                                .args(["/C", "start", "", GITHUB_RELEASES_URL])
                                .spawn();
                        }
                    });

                    if let Some(ref err) = state.last_error {
                        ui.text(err).text_size(11.0).text_color(DANGER).w_fill();
                    }
                    if let Some((said, failed)) = &state.last_install {
                        ui.text(said).text_size(11.0).text_color(if *failed { DANGER } else { TEXT_MUTED }).w_fill();
                    }
                });
        });

        // Show only the current release notes.
        ui.column()
            .w_fill()
            .p(16)
            .gap(12)
            .bg(BG_CARD)
            .border(1, BORDER)
            .rounded(12)
            .children(|ui| {
                ui.row().w_fill().justify_between().items_center().children(|ui| {
                    ui.text("What’s new")
                        .font_bold()
                        .text_size(13.5)
                        .text_color(TEXT_PRI);
                    ui.text("Stable")
                        .text_size(11.0)
                        .text_color(TEXT_MUTED);
                });
                ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});

                if state.releases.is_empty() {
                    ui.text(if state.checking {
                        "Fetching release notes from GitHub..."
                    } else {
                        "Congac Native  ·  Direct launch, live graphics with F10 and frame times with F9."
                    })
                    .text_size(12.0)
                    .text_color(TEXT_MUTED);
                } else {
                    for (idx, rel) in state.releases.iter().enumerate() {
                        if idx > 0 {
                            ui.row().w_fill().h(1).bg(BORDER_SUB).children(|_| {});
                        }
                        ui.column().w_fill().gap(5).children(|ui| {
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.row().gap(8).items_center().children(|ui| {
                                    ui.text(&rel.name)
                                        .font_bold()
                                        .text_size(13.0)
                                        .text_color(TEXT_PRI);
                                    ui.row()
                                        .px(7)
                                        .py(2)
                                        .bg(BG_INPUT)
                                        .border(1, BORDER)
                                        .rounded(5)
                                        .children(|ui| {
                                            ui.text(&rel.tag).text_size(10.5).text_color(if idx == 0 {
                                                ORANGE_TEXT
                                            } else {
                                                TEXT_SEC
                                            });
                                        });
                                });
                                if !rel.released_at.is_empty() {
                                    ui.text(&rel.released_at)
                                        .text_size(11.0)
                                        .text_color(TEXT_MUTED);
                                }
                            });
                            for line in rel.description.lines().take(24) {
                                let clean = sanitize_changelog_line(line.trim());
                                if clean.is_empty() {
                                    continue;
                                }
                                let is_heading = clean.starts_with('#');
                                let display = clean.trim_start_matches('#').trim();
                                if is_heading {
                                    ui.text(display)
                                        .font_bold()
                                        .text_size(12.0)
                                        .text_color(TEXT_PRI);
                                } else {
                                    ui.text(display).text_size(11.5).text_color(TEXT_SEC);
                                }
                            }
                        });
                    }
                }
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_nist_vectors() {
        let dir = std::env::temp_dir().join("congac_sha256_test");
        let _ = std::fs::create_dir_all(&dir);

        let p_empty = dir.join("empty.bin");
        std::fs::write(&p_empty, b"").unwrap();
        assert_eq!(
            sha256_file(&p_empty).unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        let p_abc = dir.join("abc.bin");
        std::fs::write(&p_abc, b"abc").unwrap();
        assert_eq!(
            sha256_file(&p_abc).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let p_multi = dir.join("multi.bin");
        std::fs::write(
            &p_multi,
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
        )
        .unwrap();
        assert_eq!(
            sha256_file(&p_multi).unwrap(),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn display_release_text_as_plain_text() {
        assert_eq!(sanitize_changelog_line("- **F10** [details](https://github.com/owner/project)"), "• F10 details");
        assert_eq!(sanitize_changelog_line("Left [text] without link"), "Left [text] without link");
        assert_eq!(sanitize_changelog_line("A\u{202e}B\u{0}C"), "ABC");
    }

    #[test]
    fn release_feed_selects_only_the_right_windows_artifacts() {
        let json = br#"[
          {"tag_name":"v9.0.0","draft":true},{"tag_name":"v8.0.0","prerelease":true},
          {"tag_name":"../oops"},{"tag_name":"v1.8.0","assets":[]},
          {"tag_name":"v2.6.1","published_at":"2026-12-22T10:00:00Z","body":"Notes","assets":[
            {"name":"congac-win64.zip","browser_download_url":"https://example.com/congac-win64.zip"},
            {"name":"Cognac-runtime-win64.zip","browser_download_url":"https://github.com/tsyeyeywy-jpg/CognacEngine/releases/download/v2.6.1/Cognac-runtime-win64.zip"},
            {"name":"Congac-2.6.1-win64-portable.zip","browser_download_url":"https://github.com/tsyeyeywy-jpg/CognacEngine/releases/download/v2.6.1/Congac-2.6.1-win64-portable.zip"},
            {"name":"SHA256SUMS.txt","browser_download_url":"https://github.com/tsyeyeywy-jpg/CognacEngine/releases/download/v2.6.1/SHA256SUMS.txt"}]}]"#;
        let releases = parse_github_releases(json).unwrap();
        assert_eq!(releases.len(), 1);
        let r = &releases[0];
        assert_eq!(r.assets.len(), 3);
        assert_eq!(r.released_at, "2026-12-22");
        assert_eq!(r.description, "Notes");
        assert_eq!(pick_release_zip(r).unwrap().name, "Congac-2.6.1-win64-portable.zip");
        assert!(available(r));
        assert!(parse_expected_sha256(&format!("{}  other.zip", "a".repeat(64)), "package.zip").is_none());
    }

    #[test]
    fn the_pages_of_github_say_what_its_other_answer_says() {
        assert_eq!(tag_of("https://github.com/tsyeyeywy-jpg/CognacEngine/releases/tag/v2.4.1").as_deref(), Some("v2.4.1"));
        assert_eq!(tag_of("https://github.com/libsdl-org/SDL/releases/tag/release-3.4.0").as_deref(), Some("release-3.4.0"));
        assert!(!numbered_tag("release-3.4.0") && numbered_tag("v2.4.1") && numbered_tag("2.4.1"));
        for no in ["", "https://github.com/login", "https://github.com/a/b/releases/tag/..%2fx", "https://example.com/a/b/releases/tag/v1.0.0"] {
            assert_eq!(tag_of(no), None, "{no}");
        }
        let feed = r#"<feed><title>Release notes</title>
          <entry><id>tag:github.com,2008:Repository/1/v99.0.1</id><updated>2026-12-30T10:11:12Z</updated>
            <link rel="alternate" type="text/html" href="https://github.com/tsyeyeywy-jpg/CognacEngine/releases/tag/v99.0.1"/>
            <title>Congac 99.0.1</title>
            <content type="html">&lt;h2&gt;News&lt;/h2&gt;
&lt;ul&gt;
&lt;li&gt;&lt;p&gt;AMD &amp;amp; Intel, &lt;code&gt;a &amp;lt; b&lt;/code&gt;&lt;/p&gt;&lt;/li&gt;
&lt;li&gt;&lt;strong&gt;F10&lt;/strong&gt; &lt;em&gt;live&lt;/em&gt;&lt;/li&gt;
&lt;/ul&gt;</content></entry>
          <entry><link href="https://github.com/tsyeyeywy-jpg/CognacEngine/releases/tag/v99.0.0"/><title>Older</title></entry></feed>"#;
        let package = package_name("v99.0.1");
        let sums = format!("{}  {package}\n{}  other.zip\n", "a".repeat(64), "b".repeat(64));
        let found = parse_github_releases(&by_pages("v99.0.1", &sums, feed)).unwrap();
        assert_eq!(found.len(), 1);
        assert!(available(&found[0]));
        assert_eq!((found[0].name.as_str(), found[0].released_at.as_str()), ("Congac 99.0.1", "2026-12-30"));
        assert_eq!(found[0].description, "# News\n- AMD & Intel, a < b\n- F10 live");
        assert_eq!(pick_release_zip(&found[0]).unwrap().url, format!("{GITHUB_RELEASES_URL}/download/v99.0.1/{package}"));
        // Without notes it can be installed all the same; without a sum of the package it is no update.
        assert!(available(&parse_github_releases(&by_pages("v99.0.1", &sums, "")).unwrap()[0]));
        assert!(parse_github_releases(&by_pages("v99.0.1", &format!("{}  other.zip\nx\n", "b".repeat(64)), feed)).unwrap().is_empty());
        assert!(parse_github_releases(&by_pages("v99.0.1", "", feed)).unwrap().is_empty());
    }

    #[test]
    fn errors_say_what_to_do() {
        assert!(in_plain_words("curl: (22) The requested URL returned error: 403").contains("Try again in an hour"));
        assert!(in_plain_words("curl: (6) Could not resolve host: github.com").contains("Check the connection"));
        assert!(in_plain_words("").ends_with("no answer"));
        assert_eq!(ended("\u{feff}Updated 7 program files. Rollback files at D:\\x\r\n"), Some(("Updated 7 program files. Rollback files at D:\\x".into(), false)));
        assert!(ended("Update not installed. Close the game before installing an update.").unwrap().1);
        assert_eq!(ended("\r\n"), None);
    }

    #[test]
    fn a_package_is_unpacked_without_a_script() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!("congac-unpack-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let pack = |names: &[&str]| {
            let path = root.join("package.zip");
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
            for name in names {
                zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                zip.write_all(name.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
            path
        };
        unpack(&pack(&["Congac/congac.exe", "Congac/native/congac_native.dll"]), &root.join("good")).unwrap();
        assert_eq!(std::fs::read(root.join("good/Congac/native/congac_native.dll")).unwrap(), b"Congac/native/congac_native.dll");
        assert!(unpack(&pack(&["../outside.exe"]), &root.join("bad")).is_err());
        assert!(!root.join("outside.exe").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn updates_expose_only_the_newest_compatible_notes() {
        fn release(version: &str, app: &str) -> serde_json::Value {
            let tag = format!("v{version}");
            let base = format!("{GITHUB_RELEASES_URL}/download/{tag}/");
            let asset = format!("{app}-{version}-win64-portable.zip");
            serde_json::json!({"tag_name": tag, "body": version, "assets": [
                {"name": asset, "browser_download_url": format!("{base}{asset}")},
                {"name": "SHA256SUMS.txt", "browser_download_url": format!("{base}SHA256SUMS.txt")}
            ]})
        }
        let parse = |rows| parse_github_releases(&serde_json::to_vec(&rows).unwrap()).unwrap();
        let mut feed = vec![release("1.10.0", "Congac"), release("99.1.2", "Other"),
                            release("98.1.2-preview", "Congac")];
        assert!(parse(feed.clone()).is_empty());
        feed.push(release(LAUNCHER_VERSION, "Congac"));
        let installed = parse(feed.clone());
        assert_eq!(installed.len(), 1);
        assert_eq!(installed[0].description, LAUNCHER_VERSION);
        assert!(!available(&installed[0]));
        feed.insert(0, release("40.1.1", "Congac"));
        feed.push(release("41.1.1", "Congac"));
        let latest = parse(feed);
        assert_eq!(latest.len(), 1);
        assert_eq!(latest[0].description, "41.1.1");
        assert!(available(&latest[0]));
    }

    #[test]
    #[ignore = "uses the public production GitHub feed"]
    fn check_live_github_release_pages() {
        let (pages, feed) = (fetch_pages("0.0.0").unwrap(), fetch_feed("0.0.0").unwrap());
        assert_eq!(pages[0].tag, feed[0].tag);
        assert_eq!(pick_release_zip(&pages[0]).unwrap().url, pick_release_zip(&feed[0]).unwrap().url);
    }

    #[test]
    #[ignore = "uses the public production GitHub feed"]
    fn check_live_github_release_feed() {
        // Development builds can be newer than the public feed. Validate its assets using
        // the oldest client, and independently verify the actual update eligibility.
        let releases = fetch_feed("0.0.0").unwrap();
        let latest = releases.first().expect("public release");
        assert_eq!(available(latest), is_newer_version(&latest.tag, LAUNCHER_VERSION));
        let zip = pick_release_zip(latest).unwrap();
        let checksum = pick_checksum_asset(latest, &zip.name).unwrap();
        println!("{} {} {}", latest.tag, zip.name, checksum.name);
        let sums = curl_with_revocation_fallback(&["-fsSL", "--max-time", "30", &checksum.url]).unwrap();
        assert!(sums.status.success());
        assert!(parse_expected_sha256(&String::from_utf8_lossy(&sums.stdout), &zip.name).is_some());
    }

    #[test]
    fn parse_sha256_formats() {
        let h = "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1";
        assert_eq!(
            parse_expected_sha256(&format!("{h}  Congac-v1.6.0-win64.zip\n"), "Congac-v1.6.0-win64.zip"),
            Some(h.to_string())
        );
        assert_eq!(
            parse_expected_sha256(&format!("{}\n", h.to_ascii_uppercase()), "Congac-v1.6.0-win64.zip"),
            Some(h.to_string())
        );
        assert_eq!(parse_expected_sha256("not-a-hash", "Congac-v1.6.0-win64.zip"), None);
    }

    #[test]
    fn schannel_revocation_detection() {
        assert!(is_schannel_revocation_error(
            Some(35),
            "curl: (35) schannel: next InitializeSecurityContext failed: CRYPT_E_NO_REVOCATION_CHECK (0x80092012)"
        ));
        assert!(!is_schannel_revocation_error(
            Some(60),
            "curl: (60) schannel: SEC_E_UNTRUSTED_ROOT"
        ));
        assert!(!is_schannel_revocation_error(
            Some(35),
            "curl: (35) schannel: SEC_E_WRONG_PRINCIPAL"
        ));
    }
}
