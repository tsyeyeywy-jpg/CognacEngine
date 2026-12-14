"""VICTORA Engine Launcher backend: the game's installation, the folders a start uses, the runtime's builds, the
caches' place and the settings' format (owner: INSTALL, 2026-12-06; the page "Установка").

What it reads, and from where (nothing is guessed and nothing of the game is copied anywhere):

    game        the game folder of launcher.json; it is a game folder when it holds game_scarlett_master.exe (the
                file scripts/play-d3d12.ps1 checks: `$title = Join-Path $Game "game_scarlett_master.exe"`). Its
                version: the names and sizes of the package manifest game/xbox-*.json of this checkout (sizes only:
                no file is read) and the Version of <Identity> in its MicrosoftGame.Config, when that file says it.
    detection   no disk is walked: on each fixed drive the root's own folders are listed (one level) and those whose
                name says gta, leonida, victory or vice are looked into (the folder and its Game\\ subfolder), with
                <drive>:\\XboxGames\\*\\Content, the VICTORY_GAME_DIR and LEONIDA_GAME_DIR variables and the folder
                already set. Data folders: <drive>:\\LeonidaData and the script's default.
    builds      d3d12\\target\\{diag,play}\\leonida.exe and built-with.txt, NVIDIA's DLSS and Streamline files.
    folders     the data folder (-Data), its cache-2 (LEONIDA_CACHE_DIR: shaders and pipelines) and data (saves), the
                logs (%LOCALAPPDATA%\\Leonida\\logs), the captures, NVIDIA's own DXCache (shown, never touched), and
                <data>\\cache, the cache of before the renderer changed (play-d3d12.ps1: "one filled before the
                renderer changed (cache\\) does not fit its pipelines"): outdated.
    the owner's start   Play-VIctory.cmd beside the game folder (..\\Launcher\\), compared word by word with the
                RTX-optimized profile's command.
    format      settings-format.json in the launcher's settings folder: the format of its files. Before a file is
                written in a newer format every settings file is copied to backup-<time>-format<n> (nothing is
                deleted); a newer format than this launcher knows is left as it is.

Routes: GET /api/install/overview, POST /api/install/detect, /use, /cache-sizes, /old-cache, /move-data.
Cross-module: launch_problems(ctx) -> [str] (the runner refuses a start with them).
"""
from __future__ import annotations

import importlib.util
import os
import re
import shutil
import sys
import threading
import time
import traceback


def _common():
    """backend/common.py under the one name every module shares (`python -I` leaves this folder off sys.path)."""
    module = sys.modules.get("victora_common")
    if module is None:
        path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "common.py")
        spec = importlib.util.spec_from_file_location("victora_common", path)
        module = importlib.util.module_from_spec(spec)
        sys.modules["victora_common"] = module
        try:
            spec.loader.exec_module(module)
        except BaseException:
            sys.modules.pop("victora_common", None)
            raise
    return module


common = _common()
ApiError = common.ApiError
Msg, tr, pl = common.Msg, common.tr, common.pl

EXE = "game_scarlett_master.exe"
# Words in a folder's name at a drive's root that make it worth a look (one level only, never deeper).
NAME_WORDS = ("gta", "leonida", "victory", "vice", "scarlett")
# Known places under a drive's root, looked at directly.
KNOWN_GAME_DIRS = (r"GTA6\Game", r"GTA 6\Game", r"GTAVI\Game", r"Games\GTA6",
                   r"Games\GTA 6")
DATA_DIR_NAMES = ("LeonidaData",)
OWNER_CMD = "Play-VIctory.cmd"
REFERENCE_PROFILE = "rtx3060-next"
# The settings' format (settings-format.json): 1 = before 2026-12-06 (no such file); 2 = config.json version 2.
FORMAT = 2
FORMAT_STORE = "settings-format"
# Free room on the drive of the caches (READ IN CODE, d3d12/scripts/start-checks.ps1 Test-LeonidaDisk): under 1 GB
# a start stops (exit 75 unless -SkipMemoryCheck); under 6 GB it is low (a first start writes 1.5 GB of caches).
CACHE_STOP_GB = 1.0
CACHE_LOW_GB = 6.0
MOVE_KEEP_FREE_GB = 1.0       # room left on the target drive after a move of the data folder (a launcher rule)
LIST_LIMIT = 400              # entries of a drive's root looked at, at the most

_lock = threading.RLock()
_detected: dict = {}          # id(ctx) -> {"game_dir": [paths], "data_dir": [paths], "at": seconds}
_format_note: dict = {}       # id(ctx) -> what the migration did or why it did not


# ---------------------------------------------------------------- small helpers (pure where they can be)

def norm(path: str) -> str:
    return os.path.normpath(os.path.abspath(path)) if path else ""


def has_exe(folder: str) -> bool:
    return bool(folder) and os.path.isfile(os.path.join(folder, EXE))


def gb(value_bytes: float | None) -> float | None:
    return round(value_bytes / 1024 ** 3, 1) if value_bytes is not None else None


def drive_of(path: str) -> str:
    drive = os.path.splitdrive(norm(path))[0] if path else ""
    return drive.upper() if drive else ""


def disk(path: str) -> dict | None:
    """{drive, free_gb, total_gb} of the nearest folder that exists; None when none does."""
    usage = common.disk_usage(path) if path else None
    if usage is None:
        return None
    return {"drive": drive_of(usage["path"]) or usage["path"], "free_gb": round(usage["free_mb"] / 1024, 1),
            "total_gb": round(usage["total_mb"] / 1024, 1)}


def game_problem(path: str) -> str:
    """Why `path` is not a game folder, in the exact words the page shows ("" when it is one)."""
    if not path:
        return Msg('The game folder is not selected: choose the folder that holds game_scarlett_master.exe.')
    if not os.path.isdir(path):
        return tr('The game folder does not exist: {0}.', (path))
    if not has_exe(path):
        return tr('The game folder has no {0}: {1}. This is not the right folder — you need the one that holds {2}.', (EXE), (path), (EXE))
    return ""


def data_problem(path: str) -> str:
    """Why the data folder cannot be used, without making anything (a GET changes nothing): an existing folder must
    be writable; a missing one must have a parent that exists and is writable ("" when it can be used)."""
    if not path:
        return ""
    if os.path.isdir(path):
        return "" if os.access(path, os.W_OK) else tr('The data folder cannot be written to: {0}.', (path))
    if os.path.exists(path):
        return tr('The data folder is a file, not a folder: {0}.', (path))
    parent = os.path.dirname(norm(path))
    while parent and not os.path.isdir(parent):
        nxt = os.path.dirname(parent)
        if nxt == parent:
            break
        parent = nxt
    if not parent or not os.path.isdir(parent):
        return tr('There is nowhere to create the data folder: there is no drive {0}.', (drive_of(path) or path))
    return "" if os.access(parent, os.W_OK) else tr('The data folder cannot be created in {0}: no write permission.', (parent))


def read_identity_version(game: str) -> str | None:
    """The Version of <Identity> in the game's MicrosoftGame.Config (the package's own name for its version)."""
    try:
        with open(os.path.join(game, "MicrosoftGame.Config"), "rb") as f:
            text = f.read(65536).decode("utf-8", "replace")
    except OSError:
        return None
    match = re.search(r"<Identity\b[^>]*\bVersion\s*=\s*\"([0-9][0-9.]{0,31})\"", text)
    return match.group(1) if match else None


def manifest_check(files: list, game: str, limit: int = 10) -> dict:
    """Names and sizes against the manifest (os.stat only): {total, present, missing: [names], wrong_size: [names],
    missing_count, wrong_count}."""
    missing, wrong, present = [], [], 0
    for rel, size, _digest in files:
        path = os.path.join(game, *rel.split("/"))
        try:
            actual = os.stat(path).st_size
        except OSError:
            missing.append(rel)
            continue
        if actual != size:
            wrong.append(rel)
        else:
            present += 1
    return {"total": len(files), "present": present, "missing": missing[:limit], "missing_count": len(missing),
            "wrong_size": wrong[:limit], "wrong_count": len(wrong)}


def _fixed_drives() -> list[str]:
    """The roots of the fixed drives ("C:\\", ...)."""
    if not common.WINDOWS:
        return []
    import ctypes
    kernel32 = ctypes.WinDLL("kernel32")
    kernel32.GetDriveTypeW.argtypes = [ctypes.c_wchar_p]
    kernel32.GetDriveTypeW.restype = ctypes.c_uint
    roots = os.listdrives() if hasattr(os, "listdrives") else [f"{c}:\\" for c in "CDEFGHIJKLMNOPQRSTUVWXYZ"
                                                                 if os.path.exists(f"{c}:\\")]
    return [root for root in roots if kernel32.GetDriveTypeW(root) == 3]


def _listdir(path: str, limit: int = LIST_LIMIT) -> list[str]:
    try:
        with os.scandir(path) as entries:
            names = []
            for entry in entries:
                if len(names) >= limit:
                    break
                try:
                    if entry.is_dir(follow_symlinks=False):
                        names.append(entry.name)
                except OSError:
                    continue
            return names
    except OSError:
        return []


def detect(roots: list[str] | None = None, environ: dict | None = None, current: dict | None = None,
           local: str | None = None) -> dict:
    """Likely game and data folders, without walking a disk: {"game_dir": [{path, exe, source}], "data_dir": [{path,
    source, cache, saves}]} (the game folders with the executable first). `roots`, `environ` and `local` stand in
    for this PC's in tests."""
    roots = _fixed_drives() if roots is None else roots
    environ = os.environ if environ is None else environ
    current = current or {}
    games: dict = {}

    def add_game(path: str, source: str) -> None:
        path = norm(path)
        if path and path.casefold() not in games and os.path.isdir(path):
            games[path.casefold()] = {"path": path, "exe": has_exe(path), "source": source}

    if current.get("game_dir"):
        add_game(current["game_dir"], Msg('selected now'))
    for name in ("VICTORY_GAME_DIR", "LEONIDA_GAME_DIR"):
        if environ.get(name):
            add_game(environ[name], tr('variable {0}', (name)))
    for root in roots:
        for known in KNOWN_GAME_DIRS:
            add_game(os.path.join(root, known), tr('known place on {0}', (drive_of(root) or root)))
        for name in _listdir(root):
            low = name.casefold()
            if any(word in low for word in NAME_WORDS):
                base = os.path.join(root, name)
                for sub in ("", "Game"):
                    place = os.path.join(base, sub) if sub else base
                    if has_exe(place):
                        add_game(place, tr('folder in the root of {0}', (drive_of(root) or root)))
        xbox = os.path.join(root, "XboxGames")
        for name in _listdir(xbox, 64):
            place = os.path.join(xbox, name, "Content")
            if has_exe(place):
                add_game(place, "XboxGames")
    found_games = sorted(games.values(), key=lambda g: (not g["exe"], g["source"] != Msg('selected now'), g["path"]))
    data: dict = {}

    def add_data(path: str, source: str, must_exist: bool = True) -> None:
        path = norm(path)
        if not path or path.casefold() in data or (must_exist and not os.path.isdir(path)):
            return
        data[path.casefold()] = {"path": path, "source": source, "exists": os.path.isdir(path),
                                 "cache": os.path.isdir(os.path.join(path, "cache-2")),
                                 "saves": os.path.isdir(os.path.join(path, "data"))}

    if current.get("data_dir"):
        add_data(current["data_dir"], Msg('selected now'), must_exist=False)
    for root in roots:
        for name in DATA_DIR_NAMES:
            add_data(os.path.join(root, name), tr('known place on {0}', (drive_of(root) or root)))
    local = local if local is not None else _local_default()
    if local:
        add_data(local, Msg("the script's default (%LOCALAPPDATA%\\Leonida\\d3d12)"), must_exist=False)
    found_data = sorted(data.values(), key=lambda d: (not d["cache"], not d["exists"], d["path"]))
    return {"game_dir": found_games, "data_dir": found_data}


def _local_default() -> str:
    base = os.environ.get("LOCALAPPDATA") or os.path.join(os.path.expanduser("~"), "AppData", "Local")
    return os.path.join(base, "Leonida", "d3d12")


# ---------------------------------------------------------------- the owner's Play-VIctory.cmd

def split_cmd_words(line: str) -> list[str]:
    """A cmd.exe line as words: double quotes group, and are taken off."""
    return [a or b for a, b in re.findall(r'"([^"]*)"|(\S+)', line)]


def parse_owner_cmd(text: str, folder: str) -> dict | None:
    """The play-d3d12.ps1 start of a Play-VIctory.cmd: {script, switches: {name: value or True}, words}, with
    %~dp0 and the VICTORY_GAME_DIR it sets itself put in. None when it has no such start."""
    game_dir = None
    for line in text.splitlines():
        match = re.match(r'\s*if not defined VICTORY_GAME_DIR set "VICTORY_GAME_DIR=([^"]+)"', line, re.I)
        if match:
            game_dir = norm(match.group(1).replace("%~dp0", folder + os.sep))
    for line in text.splitlines():
        if "play-d3d12.ps1" not in line.lower() or line.strip().lower().startswith("rem"):
            continue
        line = line.replace("%~dp0", folder + os.sep)
        if game_dir:
            line = re.sub(r"%VICTORY_GAME_DIR%", lambda _m: game_dir, line, flags=re.I)
        words = split_cmd_words(line)
        script = next((w for w in words if w.lower().endswith("play-d3d12.ps1")), None)
        if script is None:
            continue
        after = words[words.index(script) + 1:]
        switches: dict = {}
        i = 0
        while i < len(after):
            word = after[i]
            if word.startswith("-"):
                if i + 1 < len(after) and not after[i + 1].startswith("-"):
                    switches[word] = after[i + 1]
                    i += 2
                    continue
                switches[word] = True
            i += 1
        return {"script": norm(script), "switches": switches, "words": after}
    return None


def compare_commands(owner: dict, argv: list[str]) -> list[dict]:
    """The differences between the owner's start and a launcher command: [{switch, owner, launcher}]."""
    ours: dict = {}
    script = next((w for w in argv if w.lower().endswith("play-d3d12.ps1")), "")
    rest = argv[argv.index(script) + 1:] if script else []
    i = 0
    while i < len(rest):
        word = rest[i]
        if word.startswith("-"):
            if i + 1 < len(rest) and not rest[i + 1].startswith("-"):
                ours[word] = rest[i + 1]
                i += 2
                continue
            ours[word] = True
        i += 1
    diffs = []
    if script and norm(script).casefold() != owner["script"].casefold():
        diffs.append({"switch": Msg('script'), "owner": owner["script"], "launcher": norm(script)})

    def same(a, b) -> bool:
        if isinstance(a, str) and isinstance(b, str) and (os.sep in a or os.sep in b or ":" in a):
            return norm(a).casefold() == norm(b).casefold()
        return a == b

    for name in sorted(set(owner["switches"]) | set(ours), key=lambda n: n.lower()):
        a, b = owner["switches"].get(name), ours.get(name)
        if not same(a, b):
            diffs.append({"switch": name, "owner": a, "launcher": b})
    return diffs


def owner_cmd_paths(ctx) -> list[str]:
    """Play-VIctory.cmd next to the game folder (..\\Launcher\\) and inside it."""
    game = ctx.game_dir()
    places = []
    if game:
        parent = os.path.dirname(norm(game))
        places += [os.path.join(parent, "Launcher", OWNER_CMD), os.path.join(parent, OWNER_CMD)]
    return [p for p in places if os.path.isfile(p)]


def owner_launch(ctx) -> dict:
    """The owner's Play-VIctory.cmd against the RTX-optimized profile's command: {found, path, words, differences,
    same, error}."""
    paths = owner_cmd_paths(ctx)
    if not paths:
        return {"found": False, "path": None, "differences": [], "same": None, "error": None}
    path = paths[0]
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            text = f.read(65536)
    except OSError as err:
        return {"found": True, "path": path, "differences": [], "same": None,
                "error": tr('cannot be read: {0}', (err.strerror or err))}
    owner = parse_owner_cmd(text, os.path.dirname(path))
    if owner is None:
        return {"found": True, "path": path, "differences": [], "same": None,
                "error": Msg('it does not launch scripts\\play-d3d12.ps1')}
    config = ctx.module("config")
    if config is None or not hasattr(config, "profile_command"):
        return {"found": True, "path": path, "words": owner["words"], "differences": [], "same": None,
                "error": Msg('the "Graphics" section did not load')}
    try:
        argv = config.profile_command(ctx, REFERENCE_PROFILE, game=owner["switches"].get("-Game"))
    except ApiError as err:
        return {"found": True, "path": path, "words": owner["words"], "differences": [], "same": None,
                "error": err.message}
    diffs = compare_commands(owner, argv)
    return {"found": True, "path": path, "words": owner["words"], "launcher_words": argv[argv.index("-Game"):],
            "differences": diffs, "same": not diffs, "error": None}


# ---------------------------------------------------------------- builds and folders

def _built_with(repo: str, build: str) -> str | None:
    try:
        with open(os.path.join(repo, "d3d12", "target", build, "built-with.txt"), encoding="utf-8",
                  errors="replace") as f:
            return f.read(400).strip() or None
    except OSError:
        return None


def builds(ctx) -> dict:
    """{diag, play: {exe, path, size_mb, built_at, features, dlss}, dlss_sdk, streamline, agility}."""
    repo = ctx.repo
    out: dict = {}
    for build in ("diag", "play"):
        exe = os.path.join(repo, "d3d12", "target", build, "leonida.exe")
        try:
            info = os.stat(exe)
        except OSError:
            info = None
        features = _built_with(repo, build)
        out[build] = {"exe": info is not None, "path": exe, "size_mb": round(info.st_size / 1048576, 1) if info else None,
                      "built_at": info.st_mtime if info else None, "features": features,
                      "dlss": None if features is None else "dlss" in features.lower()}
    sdk = os.path.join(repo, "d3d12", "nvidia-sdk")
    out["dlss_sdk"] = os.path.isfile(os.path.join(sdk, "DLSS", "lib", "Windows_x86_64", "rel", "nvngx_dlss.dll"))
    out["streamline"] = os.path.isfile(os.path.join(sdk, "Streamline", "bin", "x64", "sl.interposer.dll"))
    out["agility"] = any(os.path.isfile(os.path.join(repo, "d3d12", "target", b, "D3D12", "D3D12Core.dll"))
                         for b in ("diag", "play"))
    return out


def folders(ctx, caps: dict | None = None) -> list[dict]:
    """The folders a start uses, each {id, label, path, exists, drive, free_gb, kind, note, open}: no size (that is
    a job: POST /api/install/cache-sizes)."""
    core = ctx.core
    data = ctx.data_root()
    kinds = {d.get("drive"): d.get("kind") for d in ((caps or {}).get("drives") or []) if isinstance(d, dict)}
    rows = [
        ("data", Msg('Data folder (-Data)'), data, "data", Msg('runtime caches and saves')),
        ("cache", Msg('Shader and pipeline cache (cache-2)'), os.path.join(data, "cache-2"), "cache",
         Msg('LEONIDA_CACHE_DIR: translated shaders, pipelines (PSO), pictures')),
        ("pipelines", Msg('Pipelines (cache-2\\pipelines)'), os.path.join(data, "cache-2", "pipelines"), "cache",
         Msg('part of the shader cache: built pipelines')),
        ("saves", Msg('Saves (data)'), os.path.join(data, "data"), "saves", "LEONIDA_DATA_DIR"),
        ("old_cache", Msg('Old cache (cache)'), os.path.join(data, "cache"), "data",
         Msg('the cache from before the renderer change: the runtime does not read it (play-d3d12.ps1)')),
        ("quarantine", Msg('Cache quarantine'), os.path.join(data, "cache-quarantine"), "quarantine",
         Msg('files set aside by the launcher')),
        ("logs", Msg('Logs'), core.logs_dir(), "logs", "%LOCALAPPDATA%\\Leonida\\logs"),
        ("captures", Msg('Frame captures (F9)'), core.captures_dir(), "captures", "%LOCALAPPDATA%\\Leonida\\captures"),
        ("dxcache", Msg('NVIDIA driver cache'), os.path.join(core.local_data_dir(), "NVIDIA", "DXCache"), "dxcache",
         Msg("the driver's shared cache: the launcher only shows it and never touches it")),
    ]
    out = []
    for key, label, path, opener, note in rows:
        place = disk(path)
        drive = (place or {}).get("drive") or drive_of(path)
        out.append({"id": key, "label": label, "path": path, "exists": os.path.isdir(path), "drive": drive,
                    "free_gb": (place or {}).get("free_gb"), "kind": kinds.get(drive), "note": note,
                    "open": opener})
    return out


def _caps(ctx) -> dict | None:
    hardware = ctx.module("hardware")
    fn = getattr(hardware, "capabilities", None) if hardware is not None else None
    try:
        return fn(ctx) if callable(fn) else None
    except Exception:   # the hardware module's own failure: shown on its page; nothing here depends on it
        traceback.print_exc()
        return None


def _manifest(ctx) -> dict | None:
    maintenance = ctx.module("maintenance")
    fn = getattr(maintenance, "manifest", None) if maintenance is not None else None
    if not callable(fn):
        return None
    try:
        return fn(ctx)
    except ApiError:
        return None


def game_report(ctx, game: str | None = None, full: bool = True) -> dict:
    """The game folder: {path, ok, problem, exe, version: {manifest, matched, total, verdict, missing...},
    identity_version, disk}. `full` adds the manifest's size check (about a hundred os.stat calls)."""
    game = ctx.game_dir() if game is None else game
    problem = game_problem(game)
    report = {"path": game or None, "ok": not problem, "problem": problem or None, "exe": EXE,
              "disk": disk(game) if game else None, "version": None, "identity_version": None}
    if problem or not full:
        return report
    report["identity_version"] = read_identity_version(game)
    found = _manifest(ctx)
    if found:
        check = manifest_check(found["files"], game)
        matched = check["present"] == check["total"]
        verdict = (tr('matches manifest {0}: {1} of {2} files, names and sizes', (found['version']), (check['present']), (check['total'])) if matched else
                   tr('does not match manifest {0}: {1} missing, {2} with a different size (the full SHA-256 check is on the "Tools" page)', (found['version']), (check['missing_count']), (check['wrong_count'])))
        report["version"] = dict(check, manifest=found["version"], file=found.get("file"), matched=matched,
                                 verdict=verdict)
    return report


def launch_problems(ctx, skip_disk: bool = False) -> list[str]:
    """What stands in the way of a start, in the exact words the page shows; [] when nothing does. Cheap (os.stat
    and one disk_usage): the runner asks it before every start. `skip_disk`: the start passes -SkipMemoryCheck,
    which lets the script go on with under 1 GB free too (start-checks.ps1), so the launcher does as well."""
    problems = []
    game = ctx.game_dir()
    problem = game_problem(game)
    if problem:
        problems.append(problem)
    runtimes = ctx.module("runtimes")
    active = runtimes.active(ctx) if runtimes is not None else None
    victoria_root = active["path"] if active and active.get("adapter") == "victoria-package" else None
    data = os.path.join(victoria_root, "data") if victoria_root else ctx.data_root()
    problem = data_problem(data)
    if problem:
        problems.append(problem)
    cache = os.path.join(victoria_root, "cache") if victoria_root else os.path.join(data, "cache-2")
    place = None if skip_disk else disk(cache)
    if place and place["free_gb"] < CACHE_STOP_GB:
        problems.append(tr('Drive {0} (shader cache) has {1} GB free — less than {2:g} GB: the launch script will not start (free up space or choose another data folder).', (place['drive']), (place['free_gb']), (CACHE_STOP_GB)))
    return problems


def warnings(ctx, caps: dict | None = None) -> list[str]:
    out = []
    data = ctx.data_root()
    place = disk(os.path.join(data, "cache-2"))
    if place and CACHE_STOP_GB <= place["free_gb"] < CACHE_LOW_GB:
        out.append(tr('Drive {0} (shader cache) has {1} GB free: that is little — the first launch writes about 1.5 GB of cache and more with each new place (start-checks.ps1).', (place['drive']), (place['free_gb'])))
    kinds = {d.get("drive"): d.get("kind") for d in ((caps or {}).get("drives") or []) if isinstance(d, dict)}
    for what, path in ((Msg('game'), ctx.game_dir()), (Msg('shader cache'), os.path.join(data, "cache-2"))):
        drive = drive_of(path) if path else ""
        if drive and kinds.get(drive) == "hdd":
            out.append(tr('{0} on hard disk {1} (HDD): the world will load with delays. An SSD or NVMe is better.', (what.capitalize()), (drive)))
    if os.path.isdir(os.path.join(data, "cache")):
        out.append(Msg('The data folder holds the old cache (cache\\) — the runtime does not read it: it can be quarantined with the "Remove old cache" button.'))
    return out


# ---------------------------------------------------------------- the settings' format

def _settings_files(ctx) -> list[str]:
    folder = ctx.settings_dir
    names = []
    try:
        names = [os.path.join(folder, n) for n in os.listdir(folder) if n.endswith(".json")
                 and n != FORMAT_STORE + ".json"]
    except OSError:
        pass
    shared = getattr(ctx, "settings_path", None) or os.path.join(os.path.dirname(folder), "launcher.json")
    if os.path.isfile(shared) and shared not in names:
        names.append(shared)
    return sorted(names)


def _migrate_1_to_2(ctx) -> list[str]:
    """config.json version 1 -> 2: the same content, the version written (a version 1 file reads as it is)."""
    done = []
    path = os.path.join(ctx.settings_dir, "config.json")
    data = common.read_json_file(path, None)
    if isinstance(data, dict) and data.get("version", 1) == 1:
        data = dict(data, version=2, migrated_from=1)
        common.write_json_file(path, data)
        done.append(Msg('config.json: version 1 → 2'))
    return done


MIGRATIONS = {1: _migrate_1_to_2}


def migrate(ctx, now: float | None = None) -> dict:
    """Brings the settings' files to FORMAT, after a copy of every one of them into backup-<time>-format<n>.
    A first start (no settings yet) is written as FORMAT with no backup; a newer format is left alone."""
    now = time.time() if now is None else now
    stored = ctx.read_json(FORMAT_STORE, {})
    stored = stored if isinstance(stored, dict) else {}
    files = _settings_files(ctx)
    # launcher.json is the first launcher's (its own format, untouched here): only VICTORA's own files make an
    # unmarked folder format 1.
    own = [p for p in files if os.path.basename(p).lower() != "launcher.json"]
    current = stored.get("format") if isinstance(stored.get("format"), int) else (1 if own else FORMAT)
    note = {"format": current, "known": FORMAT, "backup": None, "done": [], "error": None}
    if current > FORMAT:
        note["error"] = (tr('The settings were written by a newer launcher version (format {0}, this one knows {1}): they are not rewritten.', (current), (FORMAT)))
        return note
    if current == FORMAT:
        if not stored:
            ctx.write_json(FORMAT_STORE, {"format": FORMAT, "history": []})
        return note
    backup = os.path.join(ctx.settings_dir, time.strftime("backup-%Y%m%d-%H%M%S", time.localtime(now))
                          + f"-format{current}")
    os.makedirs(backup, exist_ok=True)
    for path in files:
        shutil.copy2(path, os.path.join(backup, os.path.basename(path)))
    done = []
    step = current
    while step < FORMAT:
        done += MIGRATIONS[step](ctx)
        step += 1
    history = list(stored.get("history") or []) if isinstance(stored.get("history"), list) else []
    history.append({"from": current, "to": FORMAT, "at": now, "backup": os.path.basename(backup), "done": done})
    ctx.write_json(FORMAT_STORE, {"format": FORMAT, "history": history[-20:]})
    note.update(format=FORMAT, backup=backup, done=done, migrated_from=current)
    return note


# ---------------------------------------------------------------- jobs

def _require_quiet(ctx, what: str) -> None:
    ctx.require_no_game(what)
    maintenance = ctx.module("maintenance")
    fn = getattr(maintenance, "refuse_while_preparing", None) if maintenance is not None else None
    if callable(fn):
        fn(ctx)


def _tree_size(path: str, progress=None) -> tuple[int, int]:
    """(bytes, files) under `path`; links are not followed."""
    total = files = 0
    for root, dirs, names in os.walk(path):
        dirs[:] = [d for d in dirs if not os.path.islink(os.path.join(root, d))]
        for name in names:
            try:
                info = os.lstat(os.path.join(root, name))
            except OSError:
                continue
            total += info.st_size
            files += 1
            if progress is not None and files % 500 == 0:
                progress(None, None, tr('{0} files…', (files)))
    return total, files


def start_cache_sizes(ctx) -> dict:
    data = ctx.data_root()
    places = [("cache", os.path.join(data, "cache-2")), ("pipelines", os.path.join(data, "cache-2", "pipelines")),
              ("old_cache", os.path.join(data, "cache")), ("quarantine", os.path.join(data, "cache-quarantine")),
              ("saves", os.path.join(data, "data"))]

    def work(progress):
        out = {}
        for index, (key, path) in enumerate(places):
            progress(index, len(places), path)
            if os.path.isdir(path):
                size, count = _tree_size(path, progress)
                out[key] = {"bytes": size, "files": count, "gb": gb(size)}
            else:
                out[key] = None
        place = disk(os.path.join(data, "cache-2"))
        out["free_gb"] = place["free_gb"] if place else None
        return out

    return {"job": ctx.jobs.start("install-cache-sizes", work, title=Msg('Shader cache size'))}


def start_old_cache(ctx, body: dict) -> dict:
    """<data>\\cache (the renderer's cache of before; the runtime reads cache-2) into
    <data>\\cache-quarantine\\old-cache-<time>: one rename on the same drive, nothing erased."""
    if body.get("confirm") is not True:
        raise ApiError(Msg('Moving the old cache was not confirmed.'), status=400)
    _require_quiet(ctx, Msg('remove the old cache'))
    data = ctx.data_root()
    source = os.path.join(data, "cache")
    if not os.path.isdir(source) or os.path.islink(source):
        raise ApiError(Msg('There is no old cache (cache\\) in the data folder.'), status=404)
    target = os.path.join(data, "cache-quarantine", time.strftime("old-cache-%Y%m%d-%H%M%S"))

    def work(progress):
        progress(None, None, Msg('Moving to the cache quarantine…'))
        os.makedirs(os.path.dirname(target), exist_ok=True)
        os.replace(source, target)
        ctx.changed("install")
        return {"moved_to": target}

    if not ctx.can_run:
        return dict(common.preview(["move", source, target]))
    return {"job": ctx.jobs.start("install-old-cache", work, title=Msg('Old cache to quarantine'))}


def _same_volume(a: str, b: str) -> bool:
    return drive_of(a) == drive_of(b) and bool(drive_of(a))


def move_data(ctx, source: str, target: str, progress) -> dict:
    """Moves the data folder `source` to `target` (empty or missing). On one drive each entry is renamed; on
    another the tree is copied, checked (same files, same sizes) and then the old folder is renamed to
    <name>.old-<time> beside itself: nothing is erased, the page says where it is. launcher.json then names
    `target`. Raises ApiError with the reason; on a failed copy the copy is left in `target` and nothing else moved."""
    source, target = norm(source), norm(target)
    if source.casefold() == target.casefold():
        raise ApiError(Msg('It is the same folder.'))
    if (target + os.sep).casefold().startswith((source + os.sep).casefold()):
        raise ApiError(Msg('The new folder cannot be inside the old one.'))
    if os.path.isdir(target) and os.listdir(target):
        raise ApiError(tr('Folder {0} is not empty: choose an empty or new one.', (target)))
    problem = data_problem(target)
    if problem:
        raise ApiError(problem)
    entries = [n for n in os.listdir(source)] if os.path.isdir(source) else []
    os.makedirs(target, exist_ok=True)
    if _same_volume(source, target):
        for index, name in enumerate(entries):
            progress(index, len(entries), name)
            os.replace(os.path.join(source, name), os.path.join(target, name))
        aside = None
    else:
        need, count = _tree_size(source, progress)
        place = disk(target)
        if place and place["free_gb"] * 1024 ** 3 < need + MOVE_KEEP_FREE_GB * 1024 ** 3:
            raise ApiError(tr('Drive {0} has {1} GB free, and the data folder needs {2} GB plus {3:g} GB of headroom.', (place['drive']), (place['free_gb']), (gb(need)), (MOVE_KEEP_FREE_GB)))
        copied = [0]

        def copy(src, dst):
            copied[0] += 1
            if copied[0] % 200 == 0:
                progress(copied[0], count, os.path.basename(src))
            return shutil.copy2(src, dst)

        for name in entries:
            src = os.path.join(source, name)
            dst = os.path.join(target, name)
            if os.path.isdir(src) and not os.path.islink(src):
                shutil.copytree(src, dst, copy_function=copy, symlinks=True)
            else:
                copy(src, dst)
        got, got_count = _tree_size(target)
        if (got, got_count) != (need, count):
            raise ApiError(tr('The copy did not match the data folder ({0} files of {1}): the old folder was left as it is, launcher.json was not changed.', (got_count), (count)), status=500)
        aside = source.rstrip("\\/") + time.strftime(".old-%Y%m%d-%H%M%S")
        os.replace(source, aside)
    ctx.update_settings(data_dir=target)
    ctx.changed()
    return {"moved_to": target, "old_kept": aside, "entries": len(entries)}


def start_move_data(ctx, body: dict) -> dict:
    if body.get("confirm") is not True:
        raise ApiError(Msg('Moving the data folder was not confirmed.'), status=400)
    _require_quiet(ctx, Msg('move the data folder'))
    source = ctx.data_root()
    chosen = ctx.pick_folder(Msg('New data folder (caches and saves)'), os.path.dirname(source))
    if not chosen:
        return {"chosen": False}
    return {"chosen": True, "job": ctx.jobs.start("install-move-data",
                                                  lambda progress: move_data(ctx, source, chosen, progress),
                                                  title=Msg('Moving the data folder'))}


# ---------------------------------------------------------------- answers

def overview(ctx) -> dict:
    caps = _caps(ctx)
    settings = ctx.settings()
    report = game_report(ctx)
    data = ctx.data_root()
    config = ctx.module("config")
    describe = None
    if config is not None:
        try:
            describe = config.describe(ctx)
        except ApiError:
            describe = None
    problems = launch_problems(ctx)
    if describe and describe.get("preset_problem"):
        problems.append(tr('Profile "{0}": {1}.', (describe.get('profile_name')), (describe['preset_problem'])))
    with _lock:
        note = _format_note.get(id(ctx))
        found = _detected.get(id(ctx))
    return {
        "game": report,
        "data": {"path": data, "set": bool(str(settings.get("data_dir", "")).strip()), "problem": data_problem(data)
                 or None, "disk": disk(data), "default": _local_default()},
        "builds": builds(ctx),
        "build_in_use": (describe or {}).get("build"),
        "profile": {"id": (describe or {}).get("profile_id"), "name": (describe or {}).get("profile_name"),
                    "preset": (describe or {}).get("preset")},
        "folders": folders(ctx, caps),
        "problems": problems,
        "warnings": warnings(ctx, caps),
        "can_launch": not problems,
        "owner": owner_launch(ctx),
        "format": note,
        "detected": found,
        "can_pick": bool(ctx.can_run),
        "game_running": bool(ctx.game_running()),
        "thresholds": {"cache_stop_gb": CACHE_STOP_GB, "cache_low_gb": CACHE_LOW_GB},
    }


def _detect(ctx) -> dict:
    if getattr(ctx, "isolated", False) and not ctx.can_run:
        # A test's or a preview's launcher looks at its own settings only: no drive, variable or user folder.
        found = detect(roots=[], environ={}, current=ctx.settings(), local="")
    else:
        found = detect(current=ctx.settings())
    with _lock:
        _detected[id(ctx)] = dict(found, at=time.time())
    return dict(found, at=time.time())


def _use(ctx, body: dict) -> dict:
    """Sets a detected folder (by its index in the last detection: paths never come from the page)."""
    what = common.arg_choice(body, "what", ("game_dir", "data_dir"))
    index = common.arg_int(body, "index", lo=0, hi=200)
    with _lock:
        found = _detected.get(id(ctx))
    items = (found or {}).get(what) or []
    if index >= len(items):
        raise ApiError(Msg('There is no such found place: run the search again.'), status=404)
    path = items[index]["path"]
    if what == "game_dir":
        problem = game_problem(path)
    else:
        ctx.require_no_game(Msg('change the data folder'))
        problem = data_problem(path)
    if problem:
        raise ApiError(problem)
    ctx.update_settings(**{what: path})
    ctx.changed()
    return overview(ctx)


def routes(ctx) -> dict:
    return {
        ("GET", "/api/install/overview"): lambda _query: overview(ctx),
        ("POST", "/api/install/detect"): lambda _body: _detect(ctx),
        ("POST", "/api/install/use"): lambda body: _use(ctx, body),
        ("POST", "/api/install/cache-sizes"): lambda _body: start_cache_sizes(ctx),
        ("POST", "/api/install/old-cache"): lambda body: start_old_cache(ctx, body),
        ("POST", "/api/install/move-data"): lambda body: start_move_data(ctx, body),
    }


def state(ctx) -> dict:
    """This module's part of GET /api/state: cheap (os.stat and one disk_usage)."""
    problems = launch_problems(ctx)
    with _lock:
        note = _format_note.get(id(ctx))
    return {"ok": not problems, "problems": problems, "game_dir": ctx.game_dir() or None,
            "data_dir": ctx.data_root(), "format": (note or {}).get("format"),
            "format_error": (note or {}).get("error")}


def start(ctx) -> None:
    try:
        note = migrate(ctx)
    except Exception as err:   # a settings folder that cannot be written: said on the page, the launcher goes on
        traceback.print_exc()
        note = {"format": None, "known": FORMAT, "backup": None, "done": [],
                "error": tr('The settings format was not updated: {0}: {1}', (type(err).__name__), (err))}
    with _lock:
        _format_note[id(ctx)] = note
    if note.get("backup"):
        ctx.log(tr('Launcher settings converted to format {0}; copy of the previous ones: {1}', (FORMAT), (note['backup'])))


def stop(ctx) -> None:
    with _lock:
        _format_note.pop(id(ctx), None)
        _detected.pop(id(ctx), None)
