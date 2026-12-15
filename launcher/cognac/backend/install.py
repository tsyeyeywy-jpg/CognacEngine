"""Cognac Launcher backend: the game's installation, the folders a start uses, the runtime's builds, the
caches' place and the settings' format (owner: INSTALL, 2026-12-06; the page "Установка").

What it reads, and from where (nothing is guessed and nothing of the game is copied anywhere):

    game        the game folder of launcher.json; it is a game folder when it holds game_scarlett_master.exe (the
                file scripts/play-d3d12.ps1 checks: `$title = Join-Path $Game "game_scarlett_master.exe"`). Its
                version: the names and sizes of the package manifest game/xbox-*.json of this checkout (sizes only:
                no file is read) and the Version of <Identity> in its MicrosoftGame.Config, when that file says it.
    detection   no disk is walked: on each fixed drive the root's own folders are listed (one level) and those whose
                name says gta, leonida, victory or vice are looked into (the folder and its Game\\ subfolder), with
                <drive>:\\XboxGames\\*\\Content, the VICTORY_GAME_DIR and LEONIDA_GAME_DIR variables and the folder
                already set. Data folders: the one in use, the older ones (<drive>:\\LeonidaData and the old default
                %LOCALAPPDATA%\\Leonida\\d3d12, when they exist) and the places of a CognacData folder
                (%LOCALAPPDATA%\\CognacData and <drive>:\\CognacData, there already or not).
    data folder a new install keeps its saves, settings and caches in a folder named CognacData. The core
                (tools/leonida_launcher.py data_root) and the start script fall back to %LOCALAPPDATA%\\Leonida\\d3d12
                when launcher.json names no data_dir, so the name is given the only way that reaches every module and
                the start's -Data: at the launcher's start, a launcher.json without a data_dir on a PC with no older
                data folder gets data_dir = %LOCALAPPDATA%\\CognacData (adopt_default). An install that has an older
                folder keeps working where it is: nothing is moved by itself. The page offers a copy into a CognacData
                folder (migrate_data): the copy is made beside its place as CognacData.partial-<time>, every file of
                it is checked against its source (count, size, SHA-256), and only then is it renamed and launcher.json
                pointed at it. The old folder is only ever read: it stays as the rollback copy. A CognacData that
                already holds something is a conflict: nothing is copied, merged or switched until the user says
                which copy to use. data-migration.json in the settings folder keeps what was done, for the way back.
                Made for a shader cache of hundreds of thousands of files and for a PC whose power may go at any
                moment: the source is listed once and everything else is compared as it is walked; what the game
                cannot make again (all but the *cache* folders) is flushed to the disk as it is copied; the rename
                is flushed before launcher.json changes; a copy the launcher did not live to end is found again
                under its .partial name and said on the page.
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

Routes: GET /api/install/overview, POST /api/install/detect, /use, /cache-sizes, /old-cache, /move-data,
/migrate-data, /migrate-choose, /migrate-rollback.
Cross-module: launch_problems(ctx) -> [str] (the runner refuses a start with them), default_data_dir() -> str (the
CognacData folder of a new install).
"""
from __future__ import annotations

import concurrent.futures
import hashlib
import importlib.util
import os
import re
import shutil
import stat
import sys
import threading
import time
import traceback
import weakref
from pathlib import Path


def _common():
    """backend/common.py under the one name every module shares (`python -I` leaves this folder off sys.path)."""
    module = sys.modules.get("cognac_common")
    if module is None:
        path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "common.py")
        spec = importlib.util.spec_from_file_location("cognac_common", path)
        module = importlib.util.module_from_spec(spec)
        sys.modules["cognac_common"] = module
        try:
            spec.loader.exec_module(module)
        except BaseException:
            sys.modules.pop("cognac_common", None)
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
DATA_DIR_NAME = "CognacData"                   # the data folder of a new install, and the name a copy is made under
OLD_DATA_DIR_NAMES = ("LeonidaData",)          # older names: recognised where they are, never moved by themselves
OLD_DEFAULT_PARTS = ("Leonida", "d3d12")       # under %LOCALAPPDATA%: the core's and the start script's default
MIGRATION_STORE = "data-migration"             # data-migration.json: what a copy to CognacData did, for the way back
MIGRATION_JOB = "install-migrate-data"
MOVE_JOB = "install-move-data"
FORMER_JOB = "install-take-former"      # updates.apply knows the name too
RENAME_PATIENCE = 30.0      # seconds a whole and checked copy waits for a program that still has one of its files open
PARTIAL_MARK = ".partial-"                     # <target>.partial-<time>: a copy that is not whole yet (never in use)
PARTIAL_NOTE = "COGNAC-UNFINISHED-COPY.txt"    # written into one that could not be removed, saying what it is
HASH_CHUNK = 1 << 20
VERIFY_THREADS = 4                             # files read at once when a copy is checked against its source
VERIFY_BATCH = 64                              # files between two words to the job (its progress, its cancel)
HISTORY_KEPT = 20
CONFLICT_ROWS = 40                             # top-level names of the two folders shown side by side, at the most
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
# Kept by the context itself, not by its id: a context that is gone takes its entry along (an id is given again).
_older = weakref.WeakKeyDictionary()      # ctx -> [the older data folders seen at the start or by the last search]
_adopted = weakref.WeakKeyDictionary()    # ctx -> the CognacData folder this start gave a new install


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


def _local_base() -> str:
    """%LOCALAPPDATA%: where the old default data folder lives and where the one of a new install is made."""
    return os.environ.get("LOCALAPPDATA") or os.path.join(os.path.expanduser("~"), "AppData", "Local")


def old_default_data_dir(local: str | None = None) -> str:
    """The data folder the core and the start script use when launcher.json names none
    (%LOCALAPPDATA%\\Leonida\\d3d12): an older data folder. "" when `local` is ""."""
    local = _local_base() if local is None else local
    return os.path.join(local, *OLD_DEFAULT_PARTS) if local else ""


def default_data_dir(local: str | None = None) -> str:
    """The data folder of a new install: %LOCALAPPDATA%\\CognacData. "" when `local` is ""."""
    local = _local_base() if local is None else local
    return os.path.join(local, DATA_DIR_NAME) if local else ""


def data_kind(path: str, local: str | None = None) -> str:
    """What a data folder is by its name and place, whether it exists or not: "cognac" (a folder named CognacData),
    "older" (an older name: LeonidaData, or the old default %LOCALAPPDATA%\\Leonida\\d3d12) or "other" (a folder the
    user named)."""
    path = norm(path)
    name = os.path.basename(path.rstrip("\\/")).casefold()
    if name == DATA_DIR_NAME.casefold():
        return "cognac"
    if name in (old.casefold() for old in OLD_DATA_DIR_NAMES):
        return "older"
    old_default = old_default_data_dir(local)
    if path and old_default and norm(old_default).casefold() == path.casefold():
        return "older"
    return "other"


def older_data_folders(roots: list[str], local: str) -> list[str]:
    """The older data folders that exist: <root>\\LeonidaData of each drive root and the old default. One os.stat
    each: no disk is walked."""
    found = []
    for root in roots:
        for name in OLD_DATA_DIR_NAMES:
            path = os.path.join(root, name)
            if os.path.isdir(path):
                found.append(norm(path))
    old_default = old_default_data_dir(local)
    if old_default and os.path.isdir(old_default):
        found.append(norm(old_default))
    return found


def new_install_data_dir(settings: dict, roots: list[str], local: str) -> str | None:
    """The CognacData folder a new install starts with, or None when this is not one: launcher.json names a data
    folder already, or an older data folder exists (it then stays in use where it is, and the page offers the
    copy)."""
    if str(settings.get("data_dir", "")).strip() or not local:
        return None
    if older_data_folders(roots, local):
        return None
    return norm(default_data_dir(local))


def detect(roots: list[str] | None = None, environ: dict | None = None, current: dict | None = None,
           local: str | None = None) -> dict:
    """Likely game and data folders, without walking a disk: {"game_dir": [{path, exe, source}], "data_dir": [{path,
    source, exists, cache, saves, kind}]} (the game folders with the executable first). The data folders are the one
    in use, the older ones that exist (kind "older": <root>\\LeonidaData, the old default) and the places of a
    CognacData folder (kind "cognac": the default of a new install and each root's, there already or not: a place
    not made yet is an offer). `roots`, `environ` and `local` (the user's %LOCALAPPDATA%; "" for none) stand in for
    this PC's in tests."""
    roots = _fixed_drives() if roots is None else roots
    environ = os.environ if environ is None else environ
    local = _local_base() if local is None else local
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
                                 "saves": os.path.isdir(os.path.join(path, "data")),
                                 "kind": data_kind(path, local)}

    # The folder in use: the one launcher.json names, else the core's fallback (the old default).
    in_use = str(current.get("data_dir", "")).strip() or (old_default_data_dir(local) if current else "")
    if in_use:
        add_data(in_use, Msg('selected now'), must_exist=False)
    # The older folders, only where they are: an install that has one keeps working with it.
    for root in roots:
        for name in OLD_DATA_DIR_NAMES:
            add_data(os.path.join(root, name), tr('older data folder on {0}', (drive_of(root) or root)))
    if local:
        add_data(old_default_data_dir(local), Msg('older default (%LOCALAPPDATA%\\Leonida\\d3d12)'))
        add_data(default_data_dir(local), Msg('the default of a new install (%LOCALAPPDATA%\\CognacData)'),
                 must_exist=False)
    # A CognacData folder in each root: one that is there, or the place where one can be made.
    for root in roots:
        add_data(os.path.join(root, DATA_DIR_NAME), tr('CognacData on {0}', (drive_of(root) or root)),
                 must_exist=False)
    found_data = sorted(data.values(), key=lambda d: (not d["cache"], not d["exists"], d["kind"] != "cognac",
                                                      d["path"]))
    return {"game_dir": found_games, "data_dir": found_data}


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


def package_root(ctx) -> str | None:
    """The folder of the chosen Cognac runtime, which keeps its saves and caches in itself (data, cache) whatever the
    data folder is; None for the other runtimes: theirs are in the data folder."""
    runtimes = ctx.module("runtimes")
    active = runtimes.active(ctx) if runtimes is not None else None
    return active["path"] if active and active.get("adapter") == "cognac-package" else None


def launch_problems(ctx, skip_disk: bool = False) -> list[str]:
    """What stands in the way of a start, in the exact words the page shows; [] when nothing does. Cheap (os.stat
    and one disk_usage): the runner asks it before every start. `skip_disk`: the start passes -SkipMemoryCheck,
    which lets the script go on with under 1 GB free too (start-checks.ps1), so the launcher does as well."""
    problems = []
    game = ctx.game_dir()
    problem = game_problem(game)
    if problem:
        problems.append(problem)
    cognac_root = package_root(ctx)
    data = os.path.join(cognac_root, "data") if cognac_root else ctx.data_root()
    problem = data_problem(data)
    if problem:
        problems.append(problem)
    cache = os.path.join(cognac_root, "cache") if cognac_root else os.path.join(data, "cache-2")
    place = None if skip_disk else disk(cache)
    if place and place["free_gb"] < CACHE_STOP_GB:
        problems.append(tr('Drive {0} (shader cache) has {1} GB free — less than {2:g} GB: the launch script will not start (free up space or choose another data folder).', (place['drive']), (place['free_gb']), (CACHE_STOP_GB)))
    if _runs(ctx, MIGRATION_JOB):
        # A game that writes into the folder being read would make the copy something else than its source.
        problems.append(Msg('The data folder is being copied to CognacData: wait for the copy to end, or cancel it.'))
    elif _runs(ctx, MOVE_JOB):
        problems.append(Msg('The data folder is being copied or moved right now: wait for that to end.'))
    elif _runs(ctx, FORMER_JOB):
        problems.append(Msg('Saves and settings are being taken over from VictoriaEngine: wait for that to end, or cancel it.'))
    return problems


def _runs(ctx, name: str) -> bool:
    """Whether the job of that name runs now (cheap: the jobs' own list)."""
    jobs = getattr(ctx, "jobs", None)
    return bool(jobs is not None and jobs.running(name))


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
    # launcher.json is the first launcher's (its own format, untouched here): only COGNAC's own files make an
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
    _require_no_data_job(ctx)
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
    `target`. Raises ApiError with the reason. A move that fails or is cancelled on the way is undone: what was renamed
    goes back under its name, so the saves are never in one folder and the caches in the other. On a failed copy the
    copy is left in `target` and nothing else moved."""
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
    renamed: list[tuple[str, str]] = []         # (from, to), in order: what a failure has to rename back
    try:
        aside = _move_entries(source, target, entries, renamed, progress)
        ctx.update_settings(data_dir=target)
    except BaseException as err:
        stuck = []
        for before, now in reversed(renamed):
            try:
                os.replace(now, before)
            except OSError:
                stuck.append(now)
        if stuck:
            traceback.print_exc()
            raise ApiError(tr('The data folder was not moved: {0}. These parts of it could not be put back: {1}. Move them to {2} by hand.', (err.message if isinstance(err, ApiError) else _os_text(err)), (", ".join(stuck)), (source)), status=500) from None
        if isinstance(err, OSError):
            raise ApiError(tr('The data folder was not moved: {0}. Everything is where it was: {1}.', (_os_text(err)), (source)), status=500) from None
        raise
    ctx.changed()
    return {"moved_to": target, "old_kept": aside, "entries": len(entries)}


def _move_entries(source: str, target: str, entries: list[str], renamed: list, progress) -> str | None:
    """The work of move_data: every rename done is added to `renamed`. Returns where the old folder was kept after a
    copy to another drive, None on one drive."""
    if _same_volume(source, target):
        for index, name in enumerate(entries):
            progress(index, len(entries), name)
            os.replace(os.path.join(source, name), os.path.join(target, name))
            renamed.append((os.path.join(source, name), os.path.join(target, name)))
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
        renamed.append((source, aside))
    return aside


def start_move_data(ctx, body: dict) -> dict:
    if body.get("confirm") is not True:
        raise ApiError(Msg('Moving the data folder was not confirmed.'), status=400)
    _require_quiet(ctx, Msg('move the data folder'))
    _require_no_data_job(ctx)
    source = ctx.data_root()
    chosen = ctx.pick_folder(Msg('New data folder (caches and saves)'), os.path.dirname(source))
    if not chosen:
        return {"chosen": False}
    _require_quiet(ctx, Msg('move the data folder'))        # the dialog may have been open for a while
    _require_no_data_job(ctx)
    return {"chosen": True, "job": ctx.jobs.start(MOVE_JOB,
                                                  lambda progress: move_data(ctx, source, chosen, progress),
                                                  title=Msg('Moving the data folder'))}


def _require_no_data_job(ctx) -> None:
    """ApiError (409) while the data folder is being copied to CognacData or moved: one of them at a time, and the
    folder in use is not changed under either."""
    if ctx.jobs.running(MIGRATION_JOB) or ctx.jobs.running(MOVE_JOB):
        raise ApiError(Msg('The data folder is being copied or moved right now: wait for that to end.'), status=409)


# ---------------------------------------------------------------- the data folder of a new install: CognacData

NOTHING_COPIED = Msg('Nothing was copied: the old folder and the data folder setting are as they were.')


def _scope(ctx) -> tuple[list[str], str]:
    """(drive roots, the user's %LOCALAPPDATA%) where this launcher looks for data folders and makes a CognacData one
    by itself. A launcher with a settings folder of its own (ctx.isolated: a test, --settings-dir) looks at neither:
    nothing of the user's is offered or adopted there (its "Find on drives" still searches, as before)."""
    if getattr(ctx, "isolated", False):
        return [], ""
    return _fixed_drives(), _local_base()


def _is_link(path: str) -> bool:
    return os.path.islink(path) or os.path.isjunction(path)


def _has_entries(path: str) -> bool:
    """Whether a folder holds anything at all (one look, nothing is walked); False when it is not there."""
    try:
        with os.scandir(path) as entries:
            return next(entries, None) is not None
    except OSError:
        return False


def _inside(child: str, parent: str) -> bool:
    return (child.rstrip("\\/") + os.sep).casefold().startswith((parent.rstrip("\\/") + os.sep).casefold())


def _place_id(path: str) -> str:
    """The name the page gives back for a folder of this module's own lists (a path never comes from the page)."""
    return hashlib.sha256(norm(path).casefold().encode("utf-8", "surrogatepass")).hexdigest()[:12]


def _said(*parts) -> str:
    """Texts joined into one, each put into the interface's language here (a Msg joined to another text would stay
    English: an answer's texts are only put into the language whole)."""
    return " ".join(str(common.localize(part)) for part in parts if part)


def _os_text(err: BaseException) -> str:
    if isinstance(err, OSError) and err.strerror:
        return err.strerror
    return f"{type(err).__name__}: {err}"


# ---- what was done, kept for the page and for the way back (data-migration.json)

def _store_of(data: object) -> dict:
    """data-migration.json as this module reads it: {version, last: the last thing done or None, history: the ended
    ones, done: the older folders already dealt with (folded paths), default_declined: the user went back to the
    old default by hand}. Anything of another shape reads as not there."""
    data = data if isinstance(data, dict) else {}
    last, history, done = data.get("last"), data.get("history"), data.get("done")
    return {"version": 1,
            "last": last if isinstance(last, dict) else None,
            "history": [row for row in history if isinstance(row, dict)] if isinstance(history, list) else [],
            "done": [path for path in done if isinstance(path, str)] if isinstance(done, list) else [],
            "default_declined": data.get("default_declined") is True}


def _store(ctx) -> dict:
    return _store_of(ctx.read_json(MIGRATION_STORE, {}))


def _remember(ctx, record: dict | None, done_add: str | None = None, done_remove: str | None = None,
              default_declined: bool | None = None) -> None:
    """Keeps `record` as the last thing done with the data folder; one that has ended goes into the history too
    (without a conflict's table). Its texts are kept in the interface's language of the moment."""
    kept = common.localize(dict(record)) if record is not None else None

    def change(data):
        store = _store_of(data)
        if kept is not None:
            store["last"] = kept
            if kept.get("state") not in ("copying", "verified"):
                slim = {key: value for key, value in kept.items() if key != "conflict"}
                store["history"] = (store["history"] + [slim])[-HISTORY_KEPT:]
        if done_add:
            store["done"] = sorted(set(store["done"]) | {norm(done_add).casefold()})
        if done_remove:
            store["done"] = sorted(set(store["done"]) - {norm(done_remove).casefold()})
        if default_declined is not None:
            store["default_declined"] = bool(default_declined)
        return store

    ctx.update_json(MIGRATION_STORE, {}, change)


def _settled(last: dict | None, current: str, running: bool) -> dict | None:
    """The last record as it stands now, for the page and for the way back. A copy the launcher did not live to end
    reads as "interrupted" (nothing was switched; `whole` says whether the copy was already verified under its own
    name), unless launcher.json names the verified copy: then the switch was made and only its note was not."""
    if last is None:
        return None
    last = dict(last)
    in_use = bool(last.get("now")) and norm(str(last["now"])).casefold() == current.casefold()
    if last.get("state") in ("copying", "verified") and not running:
        whole = last["state"] == "verified"
        if whole and in_use:
            before = norm(str(last.get("in_use_before") or "")).casefold()
            last["state"] = "switched" if before != current.casefold() else "copied"
        else:
            last["state"] = "interrupted"
            last["whole"] = whole
            if not (last.get("partial") and os.path.isdir(str(last["partial"]))):
                last["partial"] = None
    last["in_use"] = in_use
    return last


def _remember_failure(ctx, record: dict) -> None:
    """The record of a copy that did not end well. The settings folder may be what failed: the error the user is
    told must not be replaced by this one."""
    try:
        _remember(ctx, record)
    except Exception:   # said on the console; the copy's own error goes to the page
        traceback.print_exc()


# ---- reading two folders

# A shader cache is hundreds of thousands of files (one PC's: 470 000 files, 24 GB): a folder is listed once into
# an inventory, and everything it is compared with afterwards is walked and compared as it comes, never kept.

def _walk(root: str):
    """Everything under a folder, links not followed: ("file", relative path, size, mtime_ns), ("dir", relative
    path, 0, 0) (a parent before its children) and ("link", relative path, 0, 0) for a symbolic link, a junction and
    whatever is neither a file nor a folder. OSError when something in it cannot be listed: a folder that does not
    read is never taken for an empty one."""
    pending = [""]
    while pending:
        rel = pending.pop()
        with os.scandir(os.path.join(root, rel) if rel else root) as entries:
            for entry in entries:
                name = os.path.join(rel, entry.name) if rel else entry.name
                if entry.is_symlink() or entry.is_junction():
                    yield "link", name, 0, 0
                elif entry.is_dir(follow_symlinks=False):
                    pending.append(name)
                    yield "dir", name, 0, 0
                elif entry.is_file(follow_symlinks=False):
                    info = entry.stat(follow_symlinks=False)
                    yield "file", name, info.st_size, info.st_mtime_ns
                else:
                    yield "link", name, 0, 0


def _counted(entries, progress):
    """`entries` as they come, with a word to the job every 500 files (which is also where a cancel is heard)."""
    files = 0
    for entry in entries:
        if entry[0] == "file":
            files += 1
            if progress is not None and files % 500 == 0:
                progress(None, None, tr('{0} files…', (files)))
        yield entry


def _empty_inventory() -> dict:
    return {"files": {}, "dirs": [], "links": [], "bytes": 0}


def _inventory(root: str, progress=None) -> dict:
    """What a folder holds: {"files": {relative path: (size, mtime_ns)}, "dirs": [relative paths, a parent before its
    children], "links": [relative paths that are no file and no folder: see _walk], "bytes": the files' sizes
    together}."""
    found = _empty_inventory()
    for kind, rel, size, mtime in _counted(_walk(root), progress):
        if kind == "file":
            found["files"][rel] = (size, mtime)
            found["bytes"] += size
        else:
            found["dirs" if kind == "dir" else "links"].append(rel)
    return found


def _entries_of(inventory: dict):
    """An inventory as _walk gives a folder."""
    for rel, (size, mtime) in inventory["files"].items():
        yield "file", rel, size, mtime
    for rel in inventory["dirs"]:
        yield "dir", rel, 0, 0
    for rel in inventory["links"]:
        yield "link", rel, 0, 0


def _compare(root: str, plan: dict, times: bool) -> dict:
    """A folder against an inventory, walked once and not kept: {same, files, bytes, at}. `same`: it holds exactly
    the inventory's files with their sizes (with `times`, their times of change too), its folders and no link; `at`:
    the first relative path where it does not ("" when something is only missing), with `got` and `want` (sizes)
    when that is a file of another size."""
    files, dirs = plan["files"], set(plan["dirs"])
    out = {"same": True, "files": 0, "bytes": 0, "at": None}
    seen_dirs = 0

    def differs(rel: str, **more) -> None:
        if out["same"]:
            out.update(same=False, at=rel, **more)

    if os.path.isdir(root):
        for kind, rel, size, mtime in _walk(root):
            if kind == "file":
                out["files"] += 1
                out["bytes"] += size
                want = files.get(rel)
                if want is None:
                    differs(rel)
                elif want[0] != size:
                    differs(rel, got=size, want=want[0])
                elif times and want[1] != mtime:
                    differs(rel)
            elif kind == "dir":
                seen_dirs += 1
                if rel not in dirs:
                    differs(rel)
            else:
                differs(rel)
    if out["files"] != len(files) or seen_dirs != len(dirs):
        differs("")
    return out


def _tops(entries) -> dict:
    """What lies under each name at the top of a folder: {folded name: {name, files, bytes, print}}. `print` is a
    sum over the files' (folded relative path, size): the same for the same names and sizes in any order, so two
    folders are compared without either list being kept."""
    out: dict = {}
    for kind, rel, size, _mtime in entries:
        top, _sep, rest = rel.partition(os.sep)
        row = out.setdefault(top.casefold(), {"name": top, "files": 0, "bytes": 0, "print": 0})
        if kind == "file":
            row["files"] += 1
            row["bytes"] += size
            mark = hashlib.blake2b(f"{rest.casefold()}\0{size}".encode("utf-8", "surrogatepass"), digest_size=8)
            row["print"] = (row["print"] + int.from_bytes(mark.digest(), "big")) & 0xFFFFFFFFFFFFFFFF
    return out


def conflict_of(source: str, old: dict, target: str, new: dict) -> dict:
    """Two data folders side by side, by the names at their top (`old` and `new`: their _tops): {source, target:
    {path, files, bytes}, entries: [{name, source: {files, bytes} or None, target: the same, same}], more, both,
    only_source, only_target, same}. `same` is about names and sizes only: nothing is hashed for a conflict, and the
    page says so."""
    rows = []
    for key in sorted(set(old) | set(new)):
        a, b = old.get(key), new.get(key)
        rows.append({"name": (a or b)["name"],
                     "source": {"files": a["files"], "bytes": a["bytes"]} if a else None,
                     "target": {"files": b["files"], "bytes": b["bytes"]} if b else None,
                     "same": bool(a and b and (a["files"], a["bytes"], a["print"]) == (b["files"], b["bytes"],
                                                                                       b["print"]))})

    def whole(tops: dict, path: str) -> dict:
        return {"path": path, "files": sum(row["files"] for row in tops.values()),
                "bytes": sum(row["bytes"] for row in tops.values())}

    return {"source": whole(old, source), "target": whole(new, target),
            "entries": rows[:CONFLICT_ROWS], "more": max(0, len(rows) - CONFLICT_ROWS),
            "both": sum(1 for row in rows if row["source"] and row["target"]),
            "only_source": sum(1 for row in rows if not row["target"]),
            "only_target": sum(1 for row in rows if not row["source"]),
            "same": bool(rows) and all(row["same"] for row in rows)}


# ---- the copy

def _copy_file(source: str, target: str) -> None:
    """One file of the data folder into the unfinished copy, with its times and attributes. The only writer of a
    copy (a test stands in for it to stop a copy in its middle)."""
    shutil.copy2(source, target)


def _kept_data(rel: str) -> bool:
    """Whether a file of the data folder is something the game cannot make again (saves, settings, anything not
    known): everything but what lies under a top folder with "cache" in its name (cache-2, cache, cache-quarantine,
    victory-cache...), which the runtime translates again by itself when an entry does not read back."""
    return "cache" not in rel.partition(os.sep)[0].casefold()


def _flush_file(path: str) -> None:
    """Has a file's bytes written to the disk now, so that a power cut after this cannot lose them (they would
    otherwise wait in the system's memory for some seconds). Its times and its read-only mark stay as they are."""
    mode = None
    try:
        fd = os.open(path, os.O_RDWR | getattr(os, "O_BINARY", 0))
    except PermissionError:
        mode = os.stat(path).st_mode            # a read-only file: writable for the moment of the flush
        os.chmod(path, stat.S_IWRITE)
        try:
            fd = os.open(path, os.O_RDWR | getattr(os, "O_BINARY", 0))
        except OSError:
            os.chmod(path, mode)
            raise
    try:
        os.fsync(fd)
    finally:
        os.close(fd)
        if mode is not None:
            os.chmod(path, mode)


def _flush_quietly(path: str) -> None:
    """_flush_file for a small file of the launcher's own (launcher.json, data-migration.json), where a failure
    changes nothing that was done."""
    try:
        _flush_file(path)
    except OSError:
        pass


def _settle(folder: str) -> None:
    """Asks the file system to write to the disk what was just done to the folders of `folder`'s drive (the rename
    that gave the copy its name): a small file is made in the folder, flushed and removed, and a flush makes the
    file system write its journal up to there. Without it a power cut could leave launcher.json naming a folder
    whose rename never reached the disk. Whatever fails here is left alone: the copy is whole and checked either
    way."""
    probe = os.path.join(folder, f".cognac-sync-{os.getpid()}.tmp")
    try:
        with open(probe, "wb") as f:
            f.write(b"\n")
            f.flush()
            os.fsync(f.fileno())
    except OSError:
        pass
    try:
        os.remove(probe)
    except OSError:
        pass


def sha256_of(path: str, tick=None) -> str:
    """The SHA-256 of a file's bytes; `tick(count)` is told of every piece read (progress, and the cancel)."""
    digest = hashlib.sha256()
    with open(path, "rb") as f:
        while True:
            block = f.read(HASH_CHUNK)
            if not block:
                break
            digest.update(block)
            if tick is not None:
                tick(len(block))
    return digest.hexdigest()


def _new_partial(target: str) -> str:
    """Makes <target>.partial-<time> beside the target and returns it: a folder this copy alone made, so everything
    in it is the copy's and can be removed with it. A CognacData folder is thereby never half a copy."""
    parent = os.path.dirname(target)
    if parent:
        os.makedirs(parent, exist_ok=True)
    stamp = time.strftime("%Y%m%d-%H%M%S")
    for attempt in range(1000):
        path = f"{target}{PARTIAL_MARK}{stamp}" + (f"-{attempt}" if attempt else "")
        try:
            os.mkdir(path)
        except FileExistsError:
            continue
        return path
    raise FileExistsError(f"{target}{PARTIAL_MARK}{stamp}")


def _remove_tree(path: str) -> None:
    """Deletes an unfinished copy: only ever a folder named *.partial-* that this module made (ValueError for any
    other). Links are not followed (shutil.rmtree removes a link, never what it names)."""
    if PARTIAL_MARK not in os.path.basename(path.rstrip("\\/")):
        raise ValueError(f"not an unfinished copy: {path}")

    def retry(function, name, _error):
        os.chmod(name, stat.S_IWRITE)       # a read-only file, copied with its attribute
        function(name)

    shutil.rmtree(path, onexc=retry)


def _discard_partial(partial: str, source: str) -> str | None:
    """Removes the unfinished copy. None when it is gone; when it cannot be removed, its path: it then stays under
    its .partial name (nothing ever uses a folder of that name) with a note in it that says what it is."""
    if not partial or not os.path.lexists(partial):
        return None
    try:
        _remove_tree(partial)
    except OSError:
        pass                # said to the user below: the folder stays under its .partial name
    if not os.path.lexists(partial):
        return None
    try:
        with open(os.path.join(partial, PARTIAL_NOTE), "w", encoding="utf-8", newline="\n") as f:
            f.write(tr('This folder is an unfinished copy of {0}, made by Cognac Launcher on {1}. Nothing uses it: it can be deleted.', (source), (time.strftime("%Y-%m-%d %H:%M"))) + "\n")
    except OSError:
        pass
    return partial


def _check_copy(source: str, target: str) -> None:
    """ApiError with the reason a copy of `source` into `target` cannot even begin. Nothing is made or changed."""
    if source.casefold() == target.casefold():
        raise ApiError(Msg('It is the same folder.'))
    if _inside(target, source):
        raise ApiError(Msg('The new folder cannot be inside the old one.'))
    if _inside(source, target):
        raise ApiError(Msg('The old folder is inside the new one: choose another place.'))
    if os.path.exists(source) and not os.path.isdir(source):
        raise ApiError(tr('The data folder is a file, not a folder: {0}.', (source)))
    if os.path.lexists(target) and _is_link(target):
        raise ApiError(tr('{0} is a link to another folder: choose another place.', (target)))
    problem = data_problem(target)
    if problem:
        raise ApiError(problem)


def _verify_copy(source: str, copy: str, plan: dict, progress, done: int, total: int) -> None:
    """ApiError unless `copy` holds exactly the files of `plan` (their count, names and sizes) and each of them has
    the SHA-256 of its source, read again from the disk. `done` of `total` bytes is where the progress stands."""
    count = len(plan["files"])
    got = _compare(copy, plan, times=False)
    if got["files"] != count:
        raise ApiError(tr('The copy does not hold the files of the data folder: {0} of {1}.', (got["files"]), (count)))
    if "want" in got:
        raise ApiError(tr('The copy of {0} has another size: {1} bytes, its source has {2}.', (got["at"]), (got["got"]), (got["want"])))
    if got["bytes"] != plan["bytes"]:
        raise ApiError(tr('The copy has another size than the data folder: {0} bytes of {1}.', (got["bytes"]), (plan["bytes"])))
    if not got["same"]:
        raise ApiError(tr('The copy does not hold what the data folder holds: {0}.', (got["at"] or "?")))

    def matches(rel: str):
        try:
            return sha256_of(os.path.join(source, rel)) == sha256_of(os.path.join(copy, rel))
        except OSError as err:
            return err

    # Reading is what takes the time with hundreds of thousands of small files: a few files are read at once, and
    # their answers are taken in the files' order (the first file that fails is the one named).
    names = sorted(plan["files"])
    readers = concurrent.futures.ThreadPoolExecutor(max_workers=VERIFY_THREADS, thread_name_prefix="cognac-verify")
    try:
        for start in range(0, count, VERIFY_BATCH):
            batch = names[start:start + VERIFY_BATCH]
            progress(done, total, tr('Verifying {0} of {1}: {2}', (start + 1), (count), (batch[0])))
            for rel, same in zip(batch, readers.map(matches, batch)):
                if isinstance(same, OSError):
                    raise ApiError(tr('{0} could not be read again to be checked: {1}.', (rel), (_os_text(same))))
                if not same:
                    raise ApiError(tr('The copy of {0} does not match its source: the SHA-256 differs.', (rel)))
                done += 2 * plan["files"][rel][0]
    finally:
        readers.shutdown(wait=True, cancel_futures=True)


def migrate_data(ctx, source: str, target: str, progress) -> dict:
    """Copies the data folder `source` into a new CognacData folder `target` and, once every file of the copy was
    checked against its source (count, size, SHA-256), points launcher.json at it. `source` is only ever read: it
    stays where it is, whole, as the rollback copy.

    A `target` that already holds something is a conflict: nothing is copied, merged or overwritten and nothing is
    switched; the answer ({state: "conflict", conflict}) says what each folder holds, and /migrate-choose takes the
    user's choice. Otherwise the copy is made in <target>.partial-<time> beside the target and renamed to it at the
    end. When anything stops it (an error, a cancel, a file that changed meanwhile, the game started) that folder is
    removed (or, if it cannot be, left under its .partial name with a note in it), launcher.json is not touched, and
    the reason is raised as an ApiError and kept in data-migration.json for the page.

    Returns {state: "switched" | "copied" | "conflict", from, to, files, bytes, switched, ...}; "copied" is a copy
    made into the folder already in use (there was nothing to switch)."""
    source, target = norm(source), norm(target)
    in_use = norm(ctx.data_root())
    record = {"at": time.time(), "from": source, "to": target, "stage": "check",
              "setting_before": str(ctx.settings().get("data_dir", "")).strip(), "in_use_before": in_use,
              "before_existed": os.path.isdir(in_use)}
    try:
        return _migrate(ctx, source, target, progress, record)
    except common.JobCancelled:
        _remember_failure(ctx, dict(record, state="cancelled", ended=time.time()))
        ctx.changed("install")
        raise
    except ApiError as err:
        _remember_failure(ctx, dict(record, state="failed", error=err.message, ended=time.time()))
        ctx.changed("install")
        raise
    except Exception as err:
        traceback.print_exc()
        text = _said(tr('The copy to {0} did not work: {1}.', (target), (_os_text(err))),
                     NOTHING_COPIED if record["stage"] in ("check", "conflict") else None)
        _remember_failure(ctx, dict(record, state="failed", error=text, ended=time.time()))
        ctx.changed("install")
        raise ApiError(text, status=500) from None


def _migrate(ctx, source: str, target: str, progress, record: dict) -> dict:
    try:
        _check_copy(source, target)
    except ApiError as err:
        raise ApiError(_said(err.message, NOTHING_COPIED), status=err.status) from None
    progress(None, None, tr('Reading the old data folder…'))
    try:
        plan = _inventory(source, progress) if os.path.isdir(source) else _empty_inventory()
    except OSError as err:
        raise ApiError(_said(tr('The old data folder {0} cannot be read: {1}.', (source), (_os_text(err))),
                             NOTHING_COPIED), status=500) from None
    count, need = len(plan["files"]), plan["bytes"]
    record.update(files=count, bytes=need)
    if plan["links"]:
        names = ", ".join(plan["links"][:3]) + ("…" if len(plan["links"]) > 3 else "")
        raise ApiError(_said(tr('The data folder holds links to other places ({0}): the launcher does not follow them, so it cannot make a whole copy.', (names)), NOTHING_COPIED))
    if _has_entries(target):
        # The conflict. Both folders hold something: nothing is copied, merged or overwritten, and nothing is
        # switched until the user says which copy to use.
        progress(None, None, tr('Reading the CognacData folder…'))
        try:
            new = _tops(_counted(_walk(target), progress))
        except OSError as err:
            raise ApiError(_said(tr('The folder {0} already holds something and cannot be read: {1}.', (target), (_os_text(err))), NOTHING_COPIED), status=500) from None
        conflict = conflict_of(source, _tops(_entries_of(plan)), target, new)
        record.update(state="conflict", stage="conflict", conflict=conflict, ended=time.time())
        _remember(ctx, record)
        ctx.changed("install")
        return {"state": "conflict", "from": source, "to": target, "files": count, "bytes": need,
                "switched": False, "conflict": conflict}
    usage = common.disk_usage(target)
    if usage is not None and usage["free_mb"] * 1048576 < need + MOVE_KEEP_FREE_GB * 1024 ** 3:
        raise ApiError(_said(tr('Drive {0} has {1} GB free, and the data folder needs {2} GB plus {3:g} GB of headroom.', (drive_of(usage["path"]) or usage["path"]), (round(usage["free_mb"] / 1024, 1)), (gb(need)), (MOVE_KEEP_FREE_GB)), NOTHING_COPIED))

    partial = None
    total = max(1, need * 3)            # the bytes are read three times: the copy, then the source and the copy again
    try:
        partial = _new_partial(target)
        record.update(stage="copy", partial=partial)
        _remember(ctx, dict(record, state="copying"))
        for rel in plan["dirs"]:
            os.makedirs(os.path.join(partial, rel), exist_ok=True)
        copied = 0
        for index, rel in enumerate(sorted(plan["files"])):
            record["at_file"] = rel
            progress(copied, total, tr('Copying {0} of {1}: {2}', (index + 1), (count), (rel)))
            _copy_file(os.path.join(source, rel), os.path.join(partial, rel))
            if _kept_data(rel):
                _flush_file(os.path.join(partial, rel))     # saves and settings: on the disk before they are checked
            copied += plan["files"][rel][0]
        for rel in reversed(plan["dirs"]):
            try:
                shutil.copystat(os.path.join(source, rel), os.path.join(partial, rel))
            except OSError:
                pass                    # a folder's own times: nothing the game reads
        record.pop("at_file", None)
        record["stage"] = "verify"
        _verify_copy(source, partial, plan, progress, copied, total)
        record["stage"] = "switch"
        progress(total, total, tr('Every file matches. Switching to the CognacData folder…'))
        deadline = time.monotonic() + RENAME_PATIENCE
        while True:
            if not _compare(source, plan, times=True)["same"]:
                raise ApiError(Msg('The old data folder changed while it was being copied: the copy is not used.'))
            if ctx.game_running():
                raise ApiError(Msg('The game was started while the data folder was being copied: the copy is not used.'))
            if str(ctx.settings().get("data_dir", "")).strip() != record["setting_before"]:
                raise ApiError(Msg('The data folder was changed in the settings while the copy ran: the copy is not used.'))
            if _has_entries(target):
                raise ApiError(tr('The folder {0} got files of its own while the copy ran: nothing in it was touched.', (target)))
            if os.path.lexists(target):
                os.rmdir(target)        # an empty folder of that name: the whole copy takes its place
            try:
                os.replace(partial, target)
                break
            except PermissionError:
                # Windows renames no folder while a file in it is open, and an antivirus reads what was just written.
                # The checks above are made anew before each try.
                if time.monotonic() >= deadline:
                    raise
            progress(total, total, Msg('Every file matches. Waiting until another program (an antivirus, as a rule) has read the copy…'))
            time.sleep(0.5)
        _settle(target)                 # the rename is on the disk before launcher.json may name the folder
    except BaseException as err:
        left = _discard_partial(partial, source) if partial else None
        record["partial"] = left
        if not isinstance(err, Exception) or isinstance(err, common.JobCancelled):
            raise
        if isinstance(err, ApiError):
            head = err.message
        elif record.get("at_file") and record["stage"] == "copy":
            head = tr('The copy stopped at {0}: {1}.', (record["at_file"]), (_os_text(err)))
        else:
            head = tr('The copy stopped: {0}.', (_os_text(err)))
        if partial is None:
            tail = NOTHING_COPIED
        elif left is None:
            tail = tr('The unfinished copy was removed. The old folder {0} and the data folder setting are as they were.', (source))
        else:
            tail = tr('The unfinished copy could not be removed: it is in {0} (nothing uses it: delete it by hand). The old folder {1} and the data folder setting are as they were.', (left), (source))
        if not isinstance(err, (ApiError, OSError)):
            traceback.print_exc()       # not a fault of the disk: a mistake of this code, said on the console too
        raise ApiError(_said(head, tail), status=500) from None

    # From here the copy is whole and checked, under its own name. The way back is written down before the switch.
    switched = target.casefold() != record["in_use_before"].casefold()
    record.pop("partial", None)
    record.update(stage="switch", now=target, how="copied", verified={"files": count, "bytes": need,
                                                                     "algorithm": "sha256"})
    try:
        _remember(ctx, dict(record, state="verified"))
        _flush_quietly(os.path.join(ctx.settings_dir, MIGRATION_STORE + ".json"))
        if switched:
            ctx.update_settings(data_dir=target)
            if norm(ctx.data_root()).casefold() != target.casefold():
                raise OSError(0, "launcher.json did not keep the new folder")
            _flush_quietly(getattr(ctx, "settings_path", None) or ctx.core.config_path())
    except Exception as err:
        traceback.print_exc()
        raise ApiError(tr('The copy in {0} is whole and verified, but the launcher could not switch to it ({1}). The old folder {2} is still in use and was not touched; start the copy again to choose the CognacData copy.', (target), (_os_text(err)), (source)), status=500) from None
    record.update(state="switched" if switched else "copied", ended=time.time())
    try:
        _remember(ctx, record, done_add=source)
    except Exception:   # the switch is made and was written down as verified: the page reads it from that
        traceback.print_exc()
    ctx.changed()
    ctx.log(tr('Data folder copied to {0} and verified ({1} files, {2} bytes, SHA-256 of every file). The old folder {3} was left as it is.', (target), (count), (need), (source)))
    return {"state": record["state"], "from": source, "to": target, "files": count, "bytes": need,
            "verified": record["verified"], "switched": switched, "old_kept": source,
            "seconds": round(record["ended"] - record["at"], 1)}


def start_migrate_data(ctx, body: dict) -> dict:
    """POST /api/install/migrate-data {confirm: true, source: <id>, target: <id> | pick: true}: the copy of an older
    data folder (one of migration_view's sources, by its id) into a CognacData folder (one of that source's targets,
    or CognacData in a folder chosen in the system's dialog). Answers {chosen, job, from, to}; in preview nothing is
    copied: {preview, would_run}."""
    if body.get("confirm") is not True:
        raise ApiError(Msg('Copying the data folder to CognacData was not confirmed.'), status=400)
    _require_quiet(ctx, Msg('copy the data folder'))
    _require_no_data_job(ctx)
    wanted = common.arg_str(body, "source", max_len=64)
    found = next((row for row in migration_view(ctx)["sources"] if row["id"] == wanted), None)
    if found is None:
        raise ApiError(Msg('There is no such older data folder any more: open the page again.'), status=404)
    source = found["path"]
    if body.get("pick") is True:
        chosen = ctx.pick_folder(Msg('Where to make the CognacData folder'), os.path.dirname(source))
        if not chosen:
            return {"chosen": False}
        _require_quiet(ctx, Msg('copy the data folder'))        # the dialog may have been open for a while
        _require_no_data_job(ctx)
        chosen = norm(chosen)
        target = chosen if data_kind(chosen, "") == "cognac" else os.path.join(chosen, DATA_DIR_NAME)
    else:
        wanted = common.arg_str(body, "target", max_len=64)
        place = next((row for row in found["targets"] if row["id"] == wanted), None)
        if place is None:
            raise ApiError(Msg('There is no such place for the CognacData folder any more: open the page again.'), status=404)
        target = place["path"]
    _check_copy(norm(source), norm(target))
    if not ctx.can_run:
        return dict(common.preview(["copy", source, target]))
    job = ctx.jobs.start(MIGRATION_JOB, lambda progress: migrate_data(ctx, source, target, progress),
                         title=Msg('Copying the data folder to CognacData'))
    return {"chosen": True, "job": job, "from": source, "to": target}


def choose_copy(ctx, body: dict) -> dict:
    """POST /api/install/migrate-choose {confirm: true, use: "old" | "new"}: after a conflict, which of the two
    folders the launcher uses: the older one ("old") or the CognacData one ("new"), each as it is. Nothing is copied,
    merged or deleted; only launcher.json may change (and can be switched back). Answers the overview."""
    if body.get("confirm") is not True:
        raise ApiError(Msg('The choice between the two data folders was not confirmed.'), status=400)
    use = common.arg_choice(body, "use", ("old", "new"))
    _require_quiet(ctx, Msg('choose the data folder'))
    _require_no_data_job(ctx)
    last = _store(ctx)["last"]
    if (not last or last.get("state") != "conflict" or not isinstance(last.get("from"), str) or not last["from"]
            or not isinstance(last.get("to"), str) or not last["to"]):
        raise ApiError(Msg('There are no two data folders to choose between: start the copy to CognacData first.'), status=409)
    source, target = norm(last["from"]), norm(last["to"])
    chosen = target if use == "new" else source
    if use == "new" and not _has_entries(target):
        raise ApiError(tr('The CognacData folder {0} holds nothing now: start the copy again.', (target)), status=409)
    problem = data_problem(chosen)
    if problem:
        raise ApiError(problem)
    in_use = norm(ctx.data_root())
    record = {"at": time.time(), "from": source, "to": target, "how": "chosen", "chosen": use, "now": chosen,
              "setting_before": str(ctx.settings().get("data_dir", "")).strip(), "in_use_before": in_use,
              "before_existed": os.path.isdir(in_use), "ended": time.time()}
    record["state"] = "switched" if chosen.casefold() != in_use.casefold() else "kept"
    _remember(ctx, record, done_add=source)             # the way back is written down before the switch
    if record["state"] == "switched":
        ctx.update_settings(data_dir=chosen)
        ctx.log(tr('Data folder: {0} is used now (chosen); {1} was left as it is.', (chosen), (source if use == "new" else target)))
    ctx.changed()
    return overview(ctx)


def _rollback_info(last: dict | None, current: str) -> dict:
    """Whether the last switch of the data folder can be undone: {available, to: the folder it would go back to,
    why: the reason it cannot, when there was a switch}."""
    if not last or last.get("state") != "switched" or "setting_before" not in last:
        return {"available": False, "to": None, "why": None}
    back = str(last.get("in_use_before") or "")
    if norm(str(last.get("now") or "")).casefold() != current.casefold():
        return {"available": False, "to": back, "why": None}       # another folder was chosen since
    if last.get("before_existed") and not os.path.isdir(back):
        return {"available": False, "to": back,
                "why": tr('The folder {0} is no longer there: there is nothing to switch back to.', (back))}
    return {"available": True, "to": back, "why": None}


def rollback_data(ctx, body: dict) -> dict:
    """POST /api/install/migrate-rollback {confirm: true}: launcher.json back to the data folder it named before the
    last switch. The folder switched away from is kept as it is: nothing is deleted. Answers the overview."""
    if body.get("confirm") is not True:
        raise ApiError(Msg('Switching back to the previous data folder was not confirmed.'), status=400)
    _require_quiet(ctx, Msg('switch the data folder back'))
    _require_no_data_job(ctx)
    last = _settled(_store(ctx)["last"], norm(ctx.data_root()), False)
    info = _rollback_info(last, norm(ctx.data_root()))
    if not info["available"]:
        raise ApiError(info["why"] or Msg('There is nothing to switch back: the launcher did not switch the data folder.'), status=409)
    before = str(last["setting_before"])
    left = norm(ctx.data_root())
    ctx.update_settings(data_dir=before)
    record = {key: value for key, value in last.items() if key not in ("in_use", "whole")}
    record.update(state="rolled-back", rolled_back_at=time.time())
    # Going back to no setting at all is a choice: the next start must not take it for a new install.
    _remember(ctx, record, done_remove=last.get("from"), default_declined=True if not before else None)
    ctx.changed()
    ctx.log(tr('Data folder switched back to {0}. The folder {1} was kept as it is.', (norm(ctx.data_root())), (left)))
    return overview(ctx)


def target_places(source: str, roots: list[str], local: str) -> list[dict]:
    """Where a CognacData folder for a copy of `source` may be: beside the older folder first (the old default's goes
    to the default of a new install), then the default, then each drive root; each {id, path, where, exists,
    has_data, drive, free_gb, problem, suggested}. The first is the suggested one."""
    source = norm(source)
    places: dict = {}

    def add(path: str, where: str) -> None:
        path = norm(path)
        if (not path or path.casefold() in places or path.casefold() == source.casefold() or _inside(path, source)
                or _inside(source, path)):
            return
        room = disk(path)
        places[path.casefold()] = {"id": _place_id(path), "path": path, "where": where,
                                   "exists": os.path.isdir(path), "has_data": _has_entries(path),
                                   "drive": (room or {}).get("drive") or drive_of(path),
                                   "free_gb": (room or {}).get("free_gb"), "problem": data_problem(path) or None,
                                   "suggested": False}

    old_default = old_default_data_dir(local)
    if not (old_default and norm(old_default).casefold() == source.casefold()):
        add(os.path.join(os.path.dirname(source), DATA_DIR_NAME), Msg('beside the older folder'))
    if local:
        add(default_data_dir(local), Msg('the default of a new install (%LOCALAPPDATA%\\CognacData)'))
    for root in roots:
        add(os.path.join(root, DATA_DIR_NAME), tr('CognacData on {0}', (drive_of(root) or root)))
    out = list(places.values())
    if out:
        out[0]["suggested"] = True
    return out


def migration_view(ctx) -> dict:
    """What the page shows of the data folder's name: {name, kind, current, sources, last, rollback, job, adopted,
    default}. `adopted`: the folder this start chose for a new install's saves, None when the chosen runtime does not
    use it. `sources` are the older data folders a copy to CognacData is offered for: the one in use when its name
    is an older one, and those found that were not dealt with yet; each {id, path, in_use, exists, has_data, cache,
    saves, targets}. Cheap: the folders are looked at, never walked."""
    roots, local = _scope(ctx)
    current = norm(ctx.data_root())
    store = _store(ctx)
    with _lock:
        seen = _older.get(ctx)
        adopted = _adopted.get(ctx)
    if seen is None:
        seen = older_data_folders(roots, local)
        with _lock:
            _older[ctx] = seen
    sources = []

    def add_source(path: str, in_use: bool) -> None:
        sources.append({"id": _place_id(path), "path": path, "in_use": in_use, "exists": os.path.isdir(path),
                        "has_data": _has_entries(path), "cache": os.path.isdir(os.path.join(path, "cache-2")),
                        "saves": os.path.isdir(os.path.join(path, "data")),
                        "targets": target_places(path, roots, local)})

    kind = data_kind(current, local)
    if kind == "older":
        add_source(current, True)
    for path in seen:
        if path.casefold() != current.casefold() and path.casefold() not in store["done"] and os.path.isdir(path):
            add_source(path, False)
    running = next((job["id"] for job in ctx.jobs.list() if job["name"] == MIGRATION_JOB
                    and job["state"] == "running"), None)
    last = _settled(store["last"], current, running is not None)
    return {"name": DATA_DIR_NAME, "kind": kind, "current": current, "sources": sources, "last": last,
            "rollback": _rollback_info(last, current), "job": running,
            "adopted": None if package_root(ctx) else adopted,
            "default": default_data_dir(local) or None}


def adopt_default(ctx, roots: list[str] | None = None, local: str | None = None) -> str | None:
    """A new install keeps its data in CognacData: when launcher.json names no data folder and no older one exists
    (new_install_data_dir), data_dir becomes %LOCALAPPDATA%\\CognacData. The setting is the only thing written: the
    folder itself is made by the first start, as the old default was. Returns the folder, or None when nothing was
    adopted: an existing install is never repointed, and neither is one whose user switched back to the old default.
    A launcher.json that is there and does not read is an existing install too: the folder it named is not known, and a
    new one written over it would hide the saves. `roots` and `local` stand in for this PC's in tests."""
    if ctx.core.settings_unreadable(ctx.settings_path):
        return None
    if roots is None or local is None:
        roots, local = _scope(ctx)
    chosen = new_install_data_dir(ctx.settings(), roots, local)
    if chosen is None or _store(ctx)["default_declined"]:
        return None
    ctx.update_settings(data_dir=chosen)
    with _lock:
        _adopted[ctx] = chosen
    return chosen


# ---------------------------------------------------------------- the installation of the former name, VictoriaEngine
# Launcher 1.3.0 with its runtime 1.3.1.5, which this launcher does not start: its saves, settings, mods and cache are
# offered once to a Cognac runtime that was not played yet. The work is tools\\adopt_install.py's, the guide's command.

FORMER_STORE = "former-installation"    # <settings folder>\\former-installation.json: {"declined": [folded paths]}
FORMER_MARK = "victoria-runtime.json"
FORMER_LOOK = 200                       # folders looked at beside the launcher's own, at the most


def _adopt():
    return common.load_by_path("cognac_adopt_install", os.path.join(common.REPO, "tools", "adopt_install.py"))


def _has_a_file(folder: str) -> bool:
    return any(names for _root, _dirs, names in os.walk(folder))


def former_installations(ctx) -> list[str]:
    """The runtimes of the former name that have saves: those this launcher knows (1.3.0 wrote its list, taken over at
    the first start), then the ones in the folders beside its own. Names are looked at, no disk is walked."""
    places, out = [], []
    runtimes = ctx.module("runtimes")
    if runtimes is not None:
        places += [record.get("path") for record in runtimes.load(ctx)["runtimes"].values() if isinstance(record, dict)]
    app = norm(getattr(ctx, "app_root", None) or ctx.repo)
    places.append(os.path.join(app, "runtime"))
    for around in dict.fromkeys((os.path.dirname(app), os.path.dirname(os.path.dirname(app)))):
        try:
            with os.scandir(around) as entries:
                beside = [entry.path for _n, entry in zip(range(FORMER_LOOK), entries) if entry.is_dir()]
        except OSError:
            continue
        for folder in beside:       # the runtime, its launcher's folder, the folder an archive was extracted to
            places += [folder, os.path.join(folder, "runtime"), os.path.join(folder, "VictoriaEngine", "runtime")]
    for place in dict.fromkeys(norm(p) for p in places if isinstance(p, str) and p):
        if (os.path.isfile(os.path.join(place, FORMER_MARK)) and place.casefold() not in {p.casefold() for p in out}
                and _has_a_file(os.path.join(place, "data"))):
            out.append(place)
    return out


def former_offer(ctx) -> dict:
    """GET /api/install/former: {found, target, job}. `found` is the folder of a former runtime whose saves can be taken
    over into `target`, the chosen Cognac runtime: only while that one has no saves of its own (two sets are never
    mixed) and the offer was not declined."""
    job = next((job["id"] for job in ctx.jobs.list() if job["name"] == FORMER_JOB and job["state"] == "running"), None)
    target, found = package_root(ctx), None
    if (job is None and ctx.can_run and target and os.path.isfile(os.path.join(target, "bin", "Cognac.exe"))
            and not _has_a_file(os.path.join(target, "data"))):
        kept = ctx.read_json(FORMER_STORE, {})
        declined = kept.get("declined") if isinstance(kept, dict) else None
        declined = declined if isinstance(declined, list) else []
        found = next((path for path in former_installations(ctx) if path.casefold() not in declined), None)
    return {"found": found, "target": target, "job": job}


def decline_former(ctx, body: dict) -> dict:
    """POST /api/install/former/decline {source}: this folder is not offered again. Nothing else changes."""
    path = norm(common.arg_str(body, "source")).casefold()
    ctx.update_json(FORMER_STORE, {}, lambda kept: {"declined": sorted({path, *(
        p for p in (kept.get("declined") if isinstance(kept, dict) else None) or [] if isinstance(p, str))})})
    return former_offer(ctx)


def start_take_former(ctx, body: dict) -> dict:
    """POST /api/install/former/take {confirm: true, source}: the offered folder's saves, settings, mods, components and
    cache into the chosen runtime, as a job."""
    if body.get("confirm") is not True:
        raise ApiError(Msg('Taking over the former installation was not confirmed.'), status=400)
    _require_quiet(ctx, Msg('take over the former installation'))
    _require_no_data_job(ctx)
    if _runs(ctx, "updates"):
        raise ApiError(Msg('An update is already being installed.'), status=409)
    offer = former_offer(ctx)
    if not offer["found"] or norm(common.arg_str(body, "source")).casefold() != offer["found"].casefold():
        raise ApiError(Msg('This installation is not offered any more: open the page again.'), status=404)
    return {"job": ctx.jobs.start(FORMER_JOB, lambda progress: take_former(ctx, offer["found"], offer["target"], progress),
                                  title=Msg('Taking over saves and settings from VictoriaEngine'))}


def take_former(ctx, source: str, target: str, progress) -> dict:
    """The job of start_take_former. The old folder is only read. Saves take their place only whole and checked; what a
    failure or a cancel leaves in the new folder is used by the next try."""
    adopt = _adopt()
    progress(None, None, Msg('Looking at the files of the former installation…'))
    try:
        old, new = adopt.check(Path(source), Path(target))
    except adopt.Refused as err:
        if adopt.game_runs(Path(source)):
            raise ApiError(Msg('The game of the former installation is running: close it first.'), status=409) from None
        raise ApiError(str(err)) from None
    plan = adopt.make_plan(old, new)
    free = shutil.disk_usage(new).free
    plan.fit(free)
    need = plan.totals()["copy"]["bytes"]
    if need + (1 << 30) > free:
        raise ApiError(tr('Drive {0} has {1} GB free, and {2} GB are to be copied. Nothing was changed.', drive_of(target), gb(free), gb(need)))
    done = adopt.take_over(plan, old, say=lambda *_: None, progress=lambda at, count, _text: progress(
        at, count, tr('Taking over: {0} of {1} files', at, count)))
    ctx.log(tr('From {0} to {1}: {2} files taken over.', source, target, done["made"]), *plan.left_out, *done["problems"])
    ctx.changed("install")
    if done["problems"]:
        raise ApiError(tr('Not everything could be taken over: {0}. The old folder is as it was: try again, the whole list is in the launcher\'s log.', done["problems"][0]), status=500)
    return {"from": source, "to": target, "files": done["made"], "settings": plan.refused}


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
    migration = migration_view(ctx)
    return {
        "game": report,
        "data": {"path": data, "set": bool(str(settings.get("data_dir", "")).strip()), "problem": data_problem(data)
                 or None, "disk": disk(data), "default": migration["default"], "kind": migration["kind"],
                 "has_data": _has_entries(data), "package": package_root(ctx)},
        "migration": migration,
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
        # The older data folders this search saw: the page offers their copy to CognacData.
        _older[ctx] = [row["path"] for row in found["data_dir"] if row["kind"] == "older" and row["exists"]]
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
        _require_no_data_job(ctx)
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
        ("POST", "/api/install/migrate-data"): lambda body: start_migrate_data(ctx, body),
        ("POST", "/api/install/migrate-choose"): lambda body: choose_copy(ctx, body),
        ("POST", "/api/install/migrate-rollback"): lambda body: rollback_data(ctx, body),
        ("GET", "/api/install/former"): lambda _query: former_offer(ctx),
        ("POST", "/api/install/former/take"): lambda body: start_take_former(ctx, body),
        ("POST", "/api/install/former/decline"): lambda body: decline_former(ctx, body),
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
    # The data folder's name, before any other module reads launcher.json: a new install gets CognacData; an
    # install with an older data folder keeps it (the page offers the copy; nothing is moved by itself).
    try:
        roots, local = _scope(ctx)
        with _lock:
            _older[ctx] = older_data_folders(roots, local)
        adopted = adopt_default(ctx, roots, local)
    except Exception:   # settings that cannot be written: the launcher goes on with the folder it had
        traceback.print_exc()
        adopted = None
    if adopted:
        ctx.log(tr('New install: the data folder is {0}.', (adopted)))


def stop(ctx) -> None:
    with _lock:
        _format_note.pop(id(ctx), None)
        _detected.pop(id(ctx), None)
        _older.pop(ctx, None)
        _adopted.pop(ctx, None)
