//! Portable runtime installation. Only names from the embedded manifest ever become destinations.
use crate::{
    config::{self, LauncherConfig},
    runner,
    updater::{self, download, parse_expected_sha256, sha256_file},
};
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    time::Instant,
};

type Result<T> = std::result::Result<T, String>;
#[derive(Deserialize, Debug)]
pub struct Package {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}
#[derive(Deserialize, Debug)]
pub struct Entry {
    pub path: String,
    member: String,
    pub sha256: Option<String>,
    publisher: String,
    size: Option<u64>,
}
#[derive(Deserialize, Debug)]
pub struct Component {
    pub id: String,
    pub name: String,
    pub version: String,
    pub source: String,
    pub license: String,
    pub cards: String,
    pub folder: String,
    pub dependencies: Vec<String>,
    pub packages: Vec<Package>,
    pub import_archive: Option<Package>,
    pub files: Vec<Entry>,
}
pub fn manifest() -> &'static [Component] {
    static DATA: OnceLock<Vec<Component>> = OnceLock::new();
    DATA.get_or_init(|| serde_json::from_str(include_str!("components.json")).expect("tested manifest"))
}
pub fn get(id: &str) -> &'static Component {
    manifest().iter().find(|c| c.id == id).expect("component id")
}
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub missing: Vec<String>,
    pub bad: Vec<String>,
    pub older: bool,
    pub backup: bool,
    pub present: bool,
    pub version: String,
}
impl Row {
    pub fn ok(&self) -> bool {
        self.present && self.missing.is_empty() && self.bad.is_empty() && !self.older
    }
}
#[derive(Clone, Debug)]
pub enum Action {
    Scan,
    Install,
    Import(PathBuf),
    Discover(PathBuf),
    ImportSet(PathBuf),
    Remove,
    Undo,
    Updates,
}
pub enum Event {
    Found(PathBuf, Vec<String>),
    Progress(String, u64, u64, f64),
    Done(Result<()>, Vec<Row>, Vec<String>),
}
pub struct Job {
    pub root: PathBuf,
    pub data: PathBuf,
    pub sources: Vec<PathBuf>,
    pub cancel: Arc<AtomicBool>,
    pub tx: Sender<Event>,
}
pub fn temporary(root: &Path) -> bool {
    let temp = std::env::temp_dir();
    let low = root.to_string_lossy().to_ascii_lowercase();
    low.starts_with(&format!("{}\\", temp.to_string_lossy().to_ascii_lowercase().trim_end_matches('\\')))
        || root.components().any(|part| {
            let n = part.as_os_str().to_string_lossy().to_ascii_lowercase();
            n == "temp" || n.starts_with("rar$") || n.ends_with(".rartemp") || n.starts_with("7zo")
        })
}
pub fn portable(c: &Component, cfg: &LauncherConfig) -> bool {
    let path = match c.folder.as_str() {
        "sdk/dlss" => &cfg.dlss_path,
        "sdk/fsr" => &cfg.fsr_path,
        "sdk/xess" => &cfg.xess_path,
        _ => return true,
    };
    path.replace('\\', "/").trim_start_matches("./").trim_end_matches('/').eq_ignore_ascii_case(&c.folder) && !path.contains("..")
        || config::resolve_path(path) == config::exe_dir().join(&c.folder)
}
pub fn running() -> bool {
    use windows::Win32::{Foundation::CloseHandle, System::Diagnostics::ToolHelp::*};
    // SAFETY: the snapshot is owned here, entry has the documented size.
    unsafe {
        let Ok(h) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return true };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(h, &mut e).is_ok();
        let mut active = !more;
        while more {
            let name = String::from_utf16_lossy(&e.szExeFile).trim_end_matches('\0').to_lowercase();
            if matches!(name.as_str(), "congac.exe" | "congac-native.exe" | "congac-native-make.exe" | "congac-pack.exe") {
                active = true;
                break;
            }
            more = Process32NextW(h, &mut e).is_ok();
        }
        let _ = CloseHandle(h);
        active
    }
}
fn safe(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['\\', ':', '\0'])
        && name.split('/').all(|p| !p.is_empty() && p != "." && p != ".." && !p.ends_with([' ', '.']))
}
fn plain(path: &Path) -> bool {
    for part in path.ancestors() {
        match part.symlink_metadata() {
            Ok(m) if m.file_attributes() & 0x400 != 0 => return false,
            Err(e) if e.kind() != io::ErrorKind::NotFound => return false,
            _ => {}
        }
    }
    true
}
fn ioerr(_: io::Error) -> String {
    "io".into()
}
fn copy<R: Read>(mut input: R, to: &Path, cancel: &AtomicBool) -> Result<()> {
    let mut out = File::options().write(true).create_new(true).open(to).map_err(ioerr)?;
    let mut bytes = 0;
    let mut buf = vec![0; 131072];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancel".into());
        }
        let n = input.read(&mut buf).map_err(ioerr)?;
        if n == 0 {
            break;
        }
        bytes += n;
        if bytes > 320 << 20 {
            return Err("size".into());
        }
        out.write_all(&buf[..n]).map_err(ioerr)?;
    }
    out.sync_all().map_err(ioerr)
}
fn unzip(file: &Path, c: &Component, stage: &Path, cancel: &AtomicBool) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(file).map_err(ioerr)?).map_err(|_| "zip")?;
    if zip.len() > 30000 {
        return Err("zip".into());
    }
    let mut found = vec![None; c.files.len()];
    for i in 0..zip.len() {
        let z = zip.by_index_raw(i).map_err(|_| "zip")?;
        let n = z.name().trim_end_matches('/');
        if !safe(n)
            || z.enclosed_name().is_none()
            || z.is_symlink()
            || z.unix_mode().is_some_and(|m| !matches!(m & 0o170000, 0 | 0o100000 | 0o040000))
        {
            return Err("zip".into());
        }
        if z.is_dir() {
            continue;
        }
        for (k, e) in c.files.iter().enumerate() {
            if (e.member.eq_ignore_ascii_case(n) || c.import_archive.is_none() && e.path.eq_ignore_ascii_case(n))
                && found[k].replace(i).is_some()
            {
                return Err("zip".into());
            }
        }
    }
    for (f, i) in c.files.iter().zip(found) {
        let z = zip.by_index(i.ok_or_else(|| format!("missing {}", f.path))?).map_err(|_| "zip")?;
        copy(z, &stage.join(&f.path), cancel)?;
    }
    Ok(())
}
fn x64(path: &Path) -> bool {
    fn check(p: &Path) -> io::Result<bool> {
        let mut f = File::open(p)?;
        let mut b = [0; 64];
        f.read_exact(&mut b)?;
        if &b[..2] != b"MZ" {
            return Ok(false);
        }
        f.seek(io::SeekFrom::Start(u32::from_le_bytes(b[60..].try_into().unwrap()) as u64))?;
        f.read_exact(&mut b)?;
        Ok(&b[..6] == b"PE\0\0\x64\x86" && b[23] & 0x20 != 0 && b[24..26] == [11, 2])
    }
    check(path).unwrap_or(false)
}
/// Use the OS Authenticode policy, then require the expected publisher, not just any valid certificate.
/// Paths are JSON data, never PowerShell expressions. No imported module is loaded into this process.
fn inspect(files: &[(PathBuf, String)]) -> Result<Vec<(bool, String)>> {
    if files.is_empty() {
        return Ok(vec![]);
    }
    let ps = PathBuf::from(std::env::var_os("SystemRoot").ok_or("system")?).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let script = r#"$ErrorActionPreference='Stop'
 foreach($pair in (ConvertFrom-Json -InputObject $env:CONGAC_FILE_CHECK)){
 $p=$pair[0]; $pub=$pair[1]; $ok=$true
 if($pub){
 $s=Get-AuthenticodeSignature -LiteralPath $p
 $cn=switch($pub){'NVIDIA'{'NVIDIA Corporation'} 'Microsoft'{'Microsoft Corporation'} 'Intel'{'Intel Corporation'} 'AMD'{'Advanced Micro Devices'}}
 $ok=$s.Status -eq 'Valid' -and $s.SignerCertificate.GetNameInfo('SimpleName',$false) -eq $cn
 }
 $v=[Diagnostics.FileVersionInfo]::GetVersionInfo($p)
 Write-Output ("{0} {1}.{2}.{3}.{4}" -f [int]$ok,$v.FileMajorPart,$v.FileMinorPart,$v.FileBuildPart,$v.FilePrivatePart)
 }"#;
    let o = Command::new(&ps)
        .env("PSModulePath", ps.parent().unwrap().join("Modules"))
        .creation_flags(0x08000000)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("CONGAC_FILE_CHECK", serde_json::to_string(files).map_err(|_| "path")?)
        .output()
        .map_err(ioerr)?;
    let rows = String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter_map(|l| l.split_once(' ').map(|(b, v)| (b == "1", v.to_owned())))
        .collect::<Vec<_>>();
    if !o.status.success() || rows.len() != files.len() {
        return Err("signature".into());
    }
    Ok(rows)
}
fn verify(c: &Component, dir: &Path) -> Row {
    verify_checked(c, dir, None)
}
type SignatureTable = std::collections::HashMap<PathBuf, (bool, String)>;
// One system verifier for a foreground scan. Do not cache trust across scans or transactions.
fn signatures(root: &Path) -> Option<SignatureTable> {
    let mut files = vec![];
    for c in manifest() {
        for entry in &c.files {
            if !entry.path.ends_with(".dll") {
                continue;
            }
            let file = root.join(&c.folder).join(&entry.path);
            if plain(&file) && file.is_file() && x64(&file) {
                files.push((file, entry.publisher.clone()))
            }
        }
    }
    let values = inspect(&files).ok()?;
    Some(files.into_iter().map(|(file, _)| file).zip(values).collect())
}
fn verify_checked(c: &Component, dir: &Path, checked: Option<&SignatureTable>) -> Row {
    let mut row = Row::default();
    let mut files = vec![];
    let mut info = vec![];
    for f in &c.files {
        let p = dir.join(&f.path);
        if !plain(&p) {
            row.bad.push(f.path.clone());
            continue;
        }
        if !p.is_file() {
            row.missing.push(f.path.clone());
            continue;
        }
        row.present = true;
        let exact = match &f.sha256 {
            Some(expected) => p.metadata().is_ok_and(|m| m.len() <= 320 << 20) && sha256_file(&p).is_ok_and(|h| h == *expected),
            None => true,
        };
        if f.size.is_some_and(|n| p.metadata().map_or(true, |m| m.len() != n)) && exact {
            row.bad.push(f.path.clone());
            continue;
        }
        if f.path.ends_with(".dll") {
            if !x64(&p) {
                row.bad.push(format!("{} (x64)", f.path));
                continue;
            }
            files.push((p, f.publisher.clone()));
            info.push((f, exact));
        } else if !exact {
            row.bad.push(f.path.clone())
        }
    }
    let checks = match checked {
        Some(map) => files.iter().map(|(path, _)| map.get(path).cloned().unwrap_or_default()).collect(),
        None => inspect(&files).unwrap_or_default(),
    };
    for (i, (e, exact)) in info.into_iter().enumerate() {
        let Some((true, v)) = checks.get(i) else {
            row.bad.push(format!("{} (Authenticode)", e.path));
            continue;
        };
        if row.version.is_empty() {
            row.version = v.clone()
        }
        if !exact {
            if c.import_archive.is_none()
                && i == 0
                && !e.publisher.is_empty()
                && v != "0.0.0.0"
                && updater::is_newer_version(&c.version, v)
                && !matches!(c.id.as_str(), "xess" | "fsr")
            {
                row.older = true
            } else {
                row.bad.push(format!("{} (SHA-256)", e.path))
            }
        } else if e.sha256.is_none() && v == "0.0.0.0" {
            row.bad.push(format!("{} (version)", e.path))
        }
    }
    row
}
fn package_ok(path: &Path, p: &Package) -> bool {
    let Ok(m) = path.metadata() else { return false };
    m.len() == p.size && parse_expected_sha256(&p.sha256, "").is_some_and(|h| sha256_file(path).is_ok_and(|actual| actual == h))
}
/// A user-selected portable installation is read only. Never enumerate arbitrary
/// paths, launch its binaries, or include third-party plugins in bulk imports.
fn layout(source: &Path, c: &Component) -> Option<PathBuf> {
    let alias = match c.id.as_str() {
        "d3d" => "D3D12",
        "sdl" => ".",
        "dlss" | "rr" | "nr" | "warp" => "dlss",
        "fsr" => "fsr",
        "xess" => "xess",
        "sl" => "streamline",
        _ => return None,
    };
    [source.join(&c.folder), source.join(alias), source.to_owned()]
        .into_iter()
        .find(|base| c.files.iter().all(|e| candidate(base, c, e).is_some()))
}
fn candidate(base: &Path, c: &Component, e: &Entry) -> Option<PathBuf> {
    let file = if c.id == "sdl" && e.path == "LICENSE.txt" { "sdl3-license.txt" } else { e.path.as_str() };
    [base.join(file), base.join(&e.path), base.join(&e.member)].into_iter().find(|f| plain(f) && f.is_file())
}
fn local(source: &Path, c: &Component, stage: &Path, stop: &AtomicBool, existing: &Path) -> Result<()> {
    if !plain(source) {
        return Err("path".into());
    }
    if source.is_file() && source.metadata().map_err(ioerr)?.len() > c.import_archive.as_ref().map_or(512 << 20, |p| p.size) {
        return Err("size".into());
    }
    if source.is_file() && source.extension().is_some_and(|s| s.eq_ignore_ascii_case("zip") || s.eq_ignore_ascii_case("nupkg")) {
        if let Some(package) = &c.import_archive {
            // The two NR binaries have identical base names. A pinned archive has a
            // distinct member for each. Other archives can only supply a single DLL.
            if package_ok(source, package) {
                return unzip(source, c, stage, stop);
            }
            if source.metadata().map_err(ioerr)?.len() > 320 << 20 {
                return Err("SHA-256".into());
            }
            let mut zip = zip::ZipArchive::new(File::open(source).map_err(ioerr)?).map_err(|_| "zip")?;
            if zip.len() != 1 {
                return Err("zip".into());
            }
            let entry = zip.by_index(0).map_err(|_| "zip")?;
            if entry.name() != c.files[0].path || entry.is_symlink() || entry.enclosed_name().is_none() {
                return Err("zip".into());
            }
            return copy(entry, &stage.join(&c.files[0].path), stop);
        }
        return unzip(source, c, stage, stop);
    }
    let base = if source.is_dir() {
        source
    } else {
        if !c.files.iter().any(|e| [&e.path, &e.member].iter().any(|p| Path::new(p).file_name() == source.file_name())) {
            return Err("name".into());
        }
        source.parent().ok_or("path")?
    };
    for e in &c.files {
        let selected =
            source.is_file() && [e.path.as_str(), e.member.as_str()].iter().any(|n| Path::new(n).file_name() == source.file_name());
        let p = if selected {
            source.to_owned()
        } else {
            candidate(base, c, e)
                .or_else(|| {
                    let old = existing.join(&e.path);
                    (source.is_file() && plain(&old) && old.is_file() && e.sha256.is_some()).then_some(old)
                })
                .ok_or_else(|| format!("missing {}", e.path))?
        };
        copy(File::open(p).map_err(ioerr)?, &stage.join(&e.path), stop)?;
    }
    Ok(())
}

// Backups and candidates live on the same volume. Each successful rename has an inverse.
// Retain recovery data if Windows refuses an inverse operation (e.g. an external file lock).
#[derive(Default)]
struct Moves(Vec<(PathBuf, PathBuf)>);
impl Moves {
    fn move_to(&mut self, src: &Path, dst: &Path) -> Result<()> {
        if !plain(src) || !plain(dst) || dst.try_exists().map_err(ioerr)? {
            return Err("path".into());
        }
        fs::create_dir_all(dst.parent().ok_or("path")?).map_err(ioerr)?;
        fs::rename(src, dst).map_err(ioerr)?;
        self.0.push((src.to_owned(), dst.to_owned()));
        Ok(())
    }
    fn revert(self) -> bool {
        let mut ok = true;
        for (old, new) in self.0.into_iter().rev() {
            ok &= fs::rename(new, old).is_ok()
        }
        ok
    }
}
fn check_updates(c: &Component) -> Result<bool> {
    let Some(repo) = c.source.strip_prefix("https://github.com/").and_then(|s| s.split_once("/releases/")).map(|p| p.0) else {
        if c.id != "d3d" {
            return Ok(false);
        }
        let o = crate::updater::curl_with_revocation_fallback(&[
            "-fsS",
            "--max-time",
            "10",
            "https://api.nuget.org/v3-flatcontainer/microsoft.direct3d.d3d12/index.json",
        ])
        .map_err(|_| "network")?;
        let v: serde_json::Value = serde_json::from_slice(&o.stdout).map_err(|_| "network")?;
        return Ok(v["versions"]
            .as_array()
            .ok_or("network")?
            .iter()
            .filter_map(|x| x.as_str())
            .any(|s| !s.contains('-') && updater::is_newer_version(s, &c.version)));
    };
    if c.packages.is_empty() {
        return Ok(false);
    }
    let clean = |s: &str| s.trim_start_matches("release-").trim_start_matches("build-").to_owned();
    let newer = |tag: &str| updater::is_newer_version(&clean(tag), &clean(&c.version));
    // (The page is asked first: the other way has 60 answers an hour for everybody behind one address.)
    if let Ok(tag) = updater::latest_tag(repo) {
        return Ok(newer(&tag));
    }
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let o = crate::updater::curl_with_revocation_fallback(&[
        "-fsSL",
        "--proto",
        "=https",
        "--max-time",
        "10",
        "-A",
        "Congac-Launcher",
        &url,
    ])
    .map_err(|_| "network")?;
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).map_err(|_| "network")?;
    Ok(newer(v["tag_name"].as_str().ok_or("network")?))
}
impl Job {
    fn stopped(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) { Err("cancel".into()) } else { Ok(()) }
    }
    fn writable(&self) -> Result<()> {
        self.stopped()?;
        if temporary(&self.root) || !plain(&self.root) {
            return Err("temp".into());
        }
        if runner::game_holds_data(&self.data) || running() {
            return Err("busy".into());
        }
        Ok(())
    }
    fn progress(&self, id: &str, n: u64, total: u64, speed: f64) {
        let _ = self.tx.send(Event::Progress(id.into(), n, total, speed));
    }
    fn prepare(&self, c: &Component, task: &Action, stage: &Path) -> Result<()> {
        for e in &c.files {
            if !safe(&e.path) || !safe(&c.folder) {
                return Err("path".into());
            }
            fs::create_dir_all(stage.join(&e.path).parent().ok_or("path")?).map_err(ioerr)?;
        }
        self.stopped()?;
        match task {
            Action::Import(source) => local(source, c, stage, &self.cancel, &self.root.join(&c.folder))?,
            Action::ImportSet(source) => local(&layout(source, c).ok_or("path")?, c, stage, &self.cancel, &self.root.join(&c.folder))?,
            Action::Undo => {
                let old = self.root.join(".components").join(&c.id);
                let snapshot = old.join(".snapshot");
                if !plain(&snapshot) || !snapshot.is_file() || snapshot.metadata().map_err(ioerr)?.len() > 65536 {
                    return Err("backup".into());
                }
                let recorded: std::collections::BTreeMap<String, String> =
                    serde_json::from_slice(&fs::read(snapshot).map_err(ioerr)?).map_err(|_| "backup")?;
                for e in &c.files {
                    let file = old.join(&e.path);
                    if !plain(&file) {
                        return Err("path".into());
                    }
                    if file.is_file() {
                        let dst = stage.join(&e.path);
                        copy(File::open(file).map_err(ioerr)?, &dst, &self.cancel)?;
                        if recorded.get(&e.path) != Some(&sha256_file(&dst).map_err(|_| "backup")?) {
                            return Err("backup".into());
                        }
                    } else if recorded.contains_key(&e.path) {
                        return Err("backup".into());
                    }
                }
                // Never restore an executable failing a vendor signature or a pinned unsigned file.
                let row = verify(c, stage);
                if row
                    .bad
                    .iter()
                    .any(|f| !f.ends_with("(SHA-256)") || !c.files.iter().any(|e| !e.publisher.is_empty() && f.starts_with(&e.path)))
                {
                    return Err("backup".into());
                }
                return Ok(());
            }
            Action::Remove => return Ok(()),
            Action::Install => {
                if c.packages.is_empty() {
                    return Err("import".into());
                }
                // Only reuse an exact match. Never execute a candidate from a game directory.
                for dir in &self.sources {
                    let src = dir.join(c.files[0].path.as_str());
                    if src.is_file() && plain(&src) && verify(c, dir).ok() {
                        local(dir, c, stage, &self.cancel, dir)?;
                        return self.accept(c, stage);
                    }
                }
                let total = c.packages.iter().map(|p| p.size).sum();
                let mut done = 0;
                let start = Instant::now();
                for (i, p) in c.packages.iter().enumerate() {
                    let archive = !p.url.ends_with(".dll");
                    let dest = if archive { stage.join(".download") } else { stage.join(&c.files[i].path) };
                    download(&p.url, &dest, p.size, |n| {
                        self.progress(&c.id, done + n, total, (done + n) as f64 / start.elapsed().as_secs_f64().max(0.1));
                        self.stopped().is_ok()
                    })?;
                    if !package_ok(&dest, p) {
                        return Err("SHA-256".into());
                    }
                    if archive {
                        unzip(&dest, c, stage, &self.cancel)?;
                    }
                    done += p.size;
                }
            }
            _ => return Err("task".into()),
        }
        self.accept(c, stage)
    }
    fn accept(&self, c: &Component, dir: &Path) -> Result<()> {
        self.progress(&c.id, 0, 0, 0.);
        let row = verify(c, dir);
        if !row.ok() {
            return Err(format!("verify {}", row.bad.into_iter().chain(row.missing).next().unwrap_or(row.version)));
        }
        self.stopped()
    }
    fn transaction(&self, task: &Action, ids: &[String]) -> Result<()> {
        self.writable()?;
        let base = self.root.join(".components");
        if !plain(&base) {
            return Err("path".into());
        }
        fs::create_dir_all(&base).map_err(ioerr)?;
        let lock = base.join(".lock");
        if !plain(&lock) {
            return Err("path".into());
        }
        let _lock = File::options().write(true).create(true).truncate(false).share_mode(0).open(lock).map_err(|_| "busy")?;
        let work = base.join(format!(
            "stage-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
        ));
        fs::create_dir(&work).map_err(ioerr)?;
        let mut moves = Moves::default();
        let result = (|| {
            for id in ids {
                self.progress(id, 0, 0, 0.);
                let c = get(id);
                let dir = self.root.join(&c.folder);
                for e in &c.files {
                    let file = dir.join(&e.path);
                    if !plain(&file) || file.exists() && !file.is_file() {
                        return Err("path".into());
                    }
                }
                self.prepare(c, task, &work.join(id))?;
            }
            self.writable()?;
            for id in ids {
                let c = get(id);
                let dir = self.root.join(&c.folder);
                let stage = work.join(id);
                let backup = base.join(id);
                if backup.exists() {
                    if !backup.join(".snapshot").is_file() || !plain(&backup.join(".snapshot")) {
                        return Err("path".into());
                    }
                    moves.move_to(&backup, &work.join(format!("prev-{id}")))?
                }
                let old = work.join(format!("old-{id}"));
                fs::create_dir(&old).map_err(ioerr)?;
                let mut recorded = std::collections::BTreeMap::new();
                for e in &c.files {
                    self.stopped()?;
                    let dst = dir.join(&e.path);
                    if dst.try_exists().map_err(ioerr)? {
                        let prev = old.join(&e.path);
                        moves.move_to(&dst, &prev)?;
                        recorded.insert(&e.path, sha256_file(&prev).map_err(|_| "io")?);
                    }
                    let file = stage.join(&e.path);
                    if file.is_file() {
                        moves.move_to(&file, &dst)?
                    }
                }
                fs::write(old.join(".snapshot"), serde_json::to_vec(&recorded).map_err(|_| "backup")?).map_err(ioerr)?;
                moves.move_to(&old, &backup)?;
            }
            self.writable()
        })();
        if result.is_err() && !moves.revert() {
            return Err("recovery".into());
        }
        let _ = fs::remove_dir_all(work);
        let log = base.join("history.txt");
        if plain(&log)
            && let Ok(mut f) = File::options().append(true).create(true).open(log)
        {
            let op = match task {
                Action::Undo => "undo",
                Action::Remove => "remove",
                Action::Import(_) | Action::ImportSet(_) => "import",
                _ => "install",
            };
            let _ = writeln!(
                f,
                "{} {} {} {}",
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs(),
                op,
                ids.join(","),
                if result.is_ok() { "OK" } else { "FAIL" }
            );
        }
        result
    }
    pub fn run(self, task: Action, ids: Vec<String>) {
        let mut updates = vec![];
        let mut rows = vec![];
        if let Action::Discover(path) = &task {
            let mut found = vec![];
            for (i, id) in ids.iter().enumerate() {
                if self.stopped().is_err() {
                    let _ = self.tx.send(Event::Done(Err("cancel".into()), vec![], vec![]));
                    return;
                }
                self.progress(id, i as u64, ids.len() as u64, 0.);
                let c = get(id);
                if let Some(dir) = layout(path, c)
                    && c.files.iter().all(|e| {
                        let Some(f) = candidate(&dir, c, e) else { return false };
                        f.metadata().is_ok_and(|m| m.len() <= 320 << 20)
                            && e.sha256.as_ref().is_some_and(|hash| sha256_file(&f).as_ref() == Ok(hash))
                    })
                {
                    found.push(id.clone())
                }
            }
            let _ = self.tx.send(Event::Found(path.clone(), found));
            return;
        }
        let mut result = match task {
            Action::Scan | Action::Updates => Ok(()),
            _ => self.transaction(&task, &ids),
        };
        self.progress(&manifest()[0].id, 0, manifest().len() as u64, 0.);
        let trusted = if self.stopped().is_ok() { signatures(&self.root) } else { None };
        for (n, c) in manifest().iter().enumerate() {
            if self.stopped().is_err() {
                if matches!(task, Action::Scan | Action::Updates) {
                    result = Err("cancel".into())
                }
                break;
            }
            self.progress(&c.id, n as u64, manifest().len() as u64, 0.);
            let mut row = verify_checked(c, &self.root.join(&c.folder), trusted.as_ref());
            row.backup = self.root.join(".components").join(&c.id).join(".snapshot").is_file();
            rows.push(row);
            if matches!(task, Action::Updates) {
                match check_updates(c) {
                    Ok(true) => updates.push(c.id.clone()),
                    Err(e) => result = Err(e),
                    _ => {}
                }
            }
        }
        let _ = self.tx.send(Event::Done(result, rows, updates));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    fn lab() -> Job {
        let root = std::env::current_exe().unwrap().parent().unwrap().join(format!(
            "kit-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        job(root)
    }
    fn job(root: PathBuf) -> Job {
        Job { data: root.join("data"), root, tx: std::sync::mpsc::channel().0, cancel: Arc::default(), sources: vec![] }
    }
    #[test]
    fn embedded_manifest() {
        let mut owned = std::collections::HashSet::new();
        for c in manifest() {
            assert!(c.source.starts_with("https://") && !c.license.is_empty() && safe(&c.folder));
            for d in &c.dependencies {
                assert_ne!(get(d).id, c.id)
            }
            for f in &c.files {
                assert!(safe(&f.path) && safe(&f.member) && owned.insert(format!("{}/{}", c.folder, f.path).to_lowercase()));
                if !c.packages.is_empty() {
                    assert!(parse_expected_sha256(f.sha256.as_ref().unwrap(), "").is_some())
                }
            }
            for p in &c.packages {
                assert!(
                    p.size > 0
                        && parse_expected_sha256(&p.sha256, "").is_some()
                        && ["https://api.nuget.org/", "https://github.com/", "https://raw.githubusercontent.com/"]
                            .iter()
                            .any(|prefix| p.url.starts_with(prefix))
                )
            }
        }
    }
    #[test]
    fn invalid_digest() {
        let j = lab();
        let f = j.root.join("test");
        fs::write(&f, b"kit").unwrap();
        assert!(!package_ok(&f, &Package { url: String::new(), size: 3, sha256: "f".repeat(64) }))
    }
    #[test]
    fn unsafe_archives() {
        use zip::write::SimpleFileOptions;
        let j = lab();
        for (i, name) in ["../out", "/out", "C:/out", "evil\\..\\out", "link"].iter().enumerate() {
            let p = j.root.join(format!("{i}.zip"));
            let mut z = zip::ZipWriter::new(File::create(&p).unwrap());
            if i == 4 {
                z.add_symlink("link", "outside", SimpleFileOptions::default()).unwrap()
            } else {
                z.start_file(*name, SimpleFileOptions::default()).unwrap()
            }
            z.finish().unwrap();
            assert_eq!(unzip(&p, get("sdl"), &j.root, &j.cancel), Err("zip".into()));
        }
    }
    #[test]
    fn wrong_architecture_and_temp() {
        let mut b = [0; 144];
        b[..2].copy_from_slice(b"MZ");
        b[60] = 64;
        b[64..70].copy_from_slice(b"PE\0\0\x4c\x01");
        b[87] = 32;
        b[88] = 11;
        b[89] = 1;
        let j = lab();
        let f = j.root.join("nvngx_dlss.dll");
        fs::write(&f, b).unwrap();
        assert!(!x64(&f));
        let stage = j.root.join("stage");
        fs::create_dir(&stage).unwrap();
        local(&f, get("dlss"), &stage, &j.cancel, &j.root).unwrap();
        assert!(!verify(get("dlss"), &stage).ok());
        assert!(temporary(Path::new(r"C:\Temp\app")));
        assert!(temporary(Path::new(r"D:\Stuff\Rar$123\app")));
    }
    #[test]
    fn partial_download_cancel_and_offline() {
        let j = lab();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/kit", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().unwrap();
                let mut buf = [0; 2048];
                let _ = socket.read(&mut buf);
                let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 300\r\nConnection: close\r\n\r\npartial");
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
        });
        let file = j.root.join("package");
        assert_eq!(download(&url, &file, 300, |_| true), Err("network".into()));
        let start = Instant::now();
        assert_eq!(download(&url, &file, 300, |_| start.elapsed().as_millis() < 175), Err("cancel".into()));
        worker.join().unwrap();
        assert_eq!(download(&url, &file, 300, |_| true), Err("network".into()));
        assert!(download("http://invalid.test/", &file, 300, |_| true).is_err())
    }
    #[test]
    fn reverse_partial_commit() {
        let j = lab();
        let old = j.root.join("old");
        let bak = j.root.join("backup");
        let new = j.root.join("candidate");
        fs::write(&old, b"v1").unwrap();
        fs::write(&new, b"v2").unwrap();
        let mut moves = Moves::default();
        moves.move_to(&old, &bak).unwrap();
        moves.move_to(&new, &old).unwrap();
        assert!(moves.move_to(&new, &old).is_err());
        assert!(moves.revert());
        assert_eq!(fs::read(old).unwrap(), b"v1")
    }
    #[test]
    fn rejects_missing_backup_file() {
        let j = lab();
        let path = j.root.join("native/sdl");
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("LICENSE.txt"), b"test").unwrap();
        j.transaction(&Action::Remove, &["sdl".into()]).unwrap();
        fs::remove_file(j.root.join(".components/sdl/LICENSE.txt")).unwrap();
        assert_eq!(j.transaction(&Action::Undo, &["sdl".into()]), Err("backup".into()));
    }
    #[test]
    #[ignore = "read-only local installation and verified NR package required"]
    fn portable_import() {
        let base = PathBuf::from(std::env::var_os("CONGAC_KIT_LAB").unwrap());
        let src = PathBuf::from(std::env::var_os("CONGAC_KIT_SOURCE").unwrap());
        let mut scan = lab();
        let (tx, rx) = std::sync::mpsc::channel();
        scan.tx = tx;
        scan.run(Action::Discover(src.clone()), manifest().iter().map(|c| c.id.clone()).collect());
        let found = rx.into_iter().find_map(|e| if let Event::Found(_, ids) = e { Some(ids) } else { None }).unwrap();
        for id in ["d3d", "dlss", "sdl", "warp"] {
            assert!(found.iter().any(|s| s == id))
        }
        assert!(!found.iter().any(|s| matches!(s.as_str(), "open_nr" | "mfg" | "int8")));
        let target = base.join(format!("imported-{}", std::process::id()));
        fs::create_dir(&target).unwrap();
        let j = job(target);
        j.transaction(&Action::ImportSet(src.clone()), &found).unwrap();
        println!("Portable import OK {found:?} {}", j.root.display());
        for id in ["sl", "int8", "mfg"] {
            let c = get(id);
            let zip = base.join(c.packages[0].url.rsplit('/').next().unwrap());
            if !found.iter().any(|name| name == id) {
                assert!(package_ok(&zip, &c.packages[0]));
                j.transaction(&Action::Import(zip), &[id.into()]).unwrap();
                println!("Complete official package {id} {}", c.version);
            }
        }
        j.transaction(&Action::Import(src.join("dlss-nr-compat")), &["open_nr".into()]).unwrap();
        for id in ["d3d", "sdl", "dlss", "rr", "nr", "warp", "fsr", "xess", "sl", "int8", "open_nr", "mfg"] {
            let c = get(id);
            let row = verify(c, &j.root.join(&c.folder));
            println!("Verified {id} {row:?}");
            assert!(row.ok())
        }
        let cache = signatures(&j.root).unwrap();
        for id in ["d3d", "sdl", "dlss", "rr", "nr", "warp", "fsr", "xess", "sl", "int8", "open_nr", "mfg"] {
            let c = get(id);
            assert!(verify_checked(c, &j.root.join(&c.folder), Some(&cache)).ok());
        }
        let j = lab();
        for id in ["nr", "open_nr"] {
            let c = get(id);
            let zip = base.join(c.import_archive.as_ref().unwrap().url.rsplit('/').next().unwrap());
            j.transaction(&Action::Import(zip), &[id.into()]).unwrap();
            let row = verify(c, &j.root.join(&c.folder));
            println!("{id} {row:?}");
            assert!(row.ok());
            assert_eq!(row.version, "310.9.16.0");
        }
        assert!(j.transaction(&Action::Import(base.join("inspect/compat/nvngx_dlssnr.dll")), &["nr".into()]).is_err());
        assert!(verify(get("nr"), &j.root.join("sdk/dlss")).ok());
    }
    #[test]
    fn hardware_detection() {
        let cards = crate::gpu::detect();
        println!("DXGI {cards:?}");
    }
    #[test]
    #[ignore = "explicit consent and isolated directory required"]
    fn clean_install() {
        let base = PathBuf::from(std::env::var_os("CONGAC_KIT_LAB").unwrap());
        let root = base.join(format!("clean-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let mut j = job(root.clone());
        if let Some(cache) = std::env::var_os("CONGAC_KIT_VERIFIED") {
            let cache = PathBuf::from(cache);
            j.sources = manifest().iter().map(|c| cache.join(&c.folder)).collect();
        }
        let g = crate::gpu::detect().into_iter().next().unwrap();
        let cfg = LauncherConfig {
            upscaler: "dlss".into(),
            ray_tracing: true,
            ray_reconstruction: "on".into(),
            frame_generation: "off".into(),
            ..Default::default()
        };
        let ids = g.recommended(&cfg, false);
        println!("Clean lab {} {:?}", g.name, ids);
        j.transaction(&Action::Install, &ids).unwrap();
        for id in &ids {
            let c = get(id);
            let row = verify(c, &root.join(&c.folder));
            println!("{id} {row:?}");
            assert!(row.ok())
        }
        let main = root.join("native/sdl/SDL3.dll");
        let sdl = get("sdl");
        let f = base.join(sdl.packages[0].url.split('/').next_back().unwrap());
        let old = fs::read(&main).unwrap();
        fs::write(&main, b"corrupt").unwrap();
        assert!(!verify(sdl, main.parent().unwrap()).ok());
        j.transaction(&Action::Import(f), &["sdl".into()]).unwrap();
        assert_eq!(fs::read(&main).unwrap(), old);
        j.transaction(&Action::Remove, &["sdl".into()]).unwrap();
        assert!(!main.exists());
        j.transaction(&Action::Undo, &["sdl".into()]).unwrap();
        assert_eq!(fs::read(main).unwrap(), old);
        println!("Damage -> repair -> remove -> rollback OK");
    }
    #[test]
    #[ignore = "uses previously verified packages, no network"]
    fn package_imports() {
        let base = PathBuf::from(std::env::var_os("CONGAC_KIT_LAB").unwrap());
        let j = lab();
        for c in manifest().iter().filter(|c| !c.packages.is_empty()) {
            let p = base.join(c.packages[0].url.split('/').next_back().unwrap());
            assert!(package_ok(&p, &c.packages[0]));
            let result = j.transaction(&Action::Import(if c.id == "fsr" { base.clone() } else { p }), std::slice::from_ref(&c.id));
            println!("{} {:?}", c.id, result);
            assert!(result.is_ok());
        }
    }
}
