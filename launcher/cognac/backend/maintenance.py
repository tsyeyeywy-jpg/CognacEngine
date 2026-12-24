"""Cognac Launcher backend: tools, storage, logs, file verification, diagnostics (owner: TOOLS).

Everything here works on this PC only and goes nowhere: the one download the launcher may start is NVIDIA's own DLSS
files (d3d12/Get-NVIDIA-DLSS.cmd), on an explicit click after a confirmation in the page. Nothing long runs on a
request thread: a check, a walk of a folder, a clean-up or a command is a job (ctx.jobs) with progress and cancel.
Paths never come from the page: folders are named by id, logs by their file name, clean-ups by the id of a plan the
server made and showed first; each is looked up in the server's own lists.

    verify       the player's game folder against the newest game/xbox-*.json (name, size, SHA-256 of every file):
                 quick (presence and size, seconds) or full (SHA-256 in 4 MiB chunks on a background-I/O thread,
                 progress in bytes, cancellable). It names what is missing or differs; it never offers a download.
    cache        sizes of <data>/cache-2 (shaders, pipelines, images) and of NVIDIA's DXCache (information only), the
                 certainly broken files (core.damaged_cache_files' rules, found by a fast os.scandir walk) and their
                 move to <data>/cache-quarantine (core.quarantine). The move and the clean-up of the cache wait while
                 a preparation of the shaders works in it (preparation(): this launcher's -PrepareOnly start, a play
                 start at its shader stages, a Shader Center job, or <cache>/pipelines/warm.lock held by a live
                 process), and the runtime's pipeline library moves with its sidecars or not at all (library_stem)
    logs         play-*.log of %LOCALAPPDATA%/Leonida/logs (and its kept/ folder) with the verdict of the run that
                 wrote it, the tail of one (ANSI codes stripped, long lines cut), the last error line of the output
    report       one text for a bug report: versions, builds, DLSS files, this PC, memory, the profile and command,
                 the last runs; the home folder written as "~", the game folder as "<папка игры>"
    run          commands of the tools page, as jobs with their output on the "log" topic: -DryRun of the current
                 options, shader preparation (the runner's own -PrepareOnly start when it is there), a rebuild of
                 the runtime (diag, or play with LTO), NVIDIA's DLSS files
    reset        the launcher's own settings (cognac/*.json, copied to cognac/backup-<time> first; the run history
                 stays) and the title's graphics file back to its first values at the next start (through config)
    storage      the fixed drives, what takes room (game, caches, saves, backups, quarantine, logs, captures, NVIDIA's
                 cache, runtime builds), "open folder" by id, and clean-ups that list what goes before they run
    shortcut     "Cognac Launcher.lnk" on the desktop for the launcher's program (one PowerShell call)
    compare      "Compare A/B" and the last session's hitches: backend/compare.py, whose routes are registered here

With a Cognac package active (backend/cognac_package.py) the folders, the logs, the cache, the libraries and the sizes
are that package's own: it keeps everything in its folder. Its cache is only counted here, and its saves, logs and
saved sessions are never cleaned: the clean-ups then reach only what another runtime left in core's folders.
"""
from __future__ import annotations

import ctypes
import errno
import hashlib
import importlib.util
import json
import os
import pathlib
import platform
import re
import secrets
import shutil
import stat
import subprocess
import sys
import threading
import time
import weakref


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
HERE = os.path.dirname(os.path.abspath(__file__))
compare = common.load_by_path("cognac_compare", os.path.join(HERE, "compare.py"))
package = common.load_by_path("cognac_package", os.path.join(HERE, "cognac_package.py"))

CHUNK = 4 * 1024 * 1024          # bytes read at a time while hashing
LISTED = 300                     # names kept per kind of problem in a result (the counts are always whole)
LOGS_KEPT = 5                    # newest play-*.log (and measure-* folders) a clean-up keeps
TAIL_LINES = 400                 # lines of a log shown by default
TAIL_MAX_LINES = 4000
TAIL_BYTES = 8 * 1024 * 1024     # the most of a log's end that is read for its tail
LINE_CHARS = 2000                # a longer line of a log is cut
PLAN_TTL = 15 * 60               # seconds a clean-up plan may be carried out after it was shown
SHORTCUT_NAME = "Cognac Launcher.lnk"
STATE_FILE = "maintenance"       # <settings>/maintenance.json: the last results, kept across starts
# Measured numbers, kept by a reset of the settings: the runner's run history and last working start, the last
# measured run of each graphics profile (config.py), and the A/B comparisons with the settings they have to give back
# (compare.py).
HISTORY_FILES = ("runs", "runner-last-good", "config-runs", "compare")
# Measured cost of an empty cache (d3d12/docs/findings.md, 2026-11-30): the precompile made 4,873 pipelines in 9 min.
REBUILD_COST = Msg('as measured on 30.11.2026, building 4,873 pipelines took 9 minutes')

# Warnings of the hardware module a report leaves out: they name the programs that run on this PC.
PRIVATE_WARNINGS = (Msg('What can be closed'),)

# The jobs of this module (name -> what the page calls it). A job that runs a command is "spawning".
JOB_TITLES = {
    "verify-quick": Msg('Quick game file check'),
    "verify-full": Msg('Full game file check (SHA-256)'),
    "cache-scan": Msg('Shader cache check'),
    "cache-quarantine": Msg('Moving damaged cache files'),
    "storage-scan": Msg('Counting drive space'),
    "report": Msg('Diagnostics report'),
    "cleanup": Msg('Cleanup'),
    "dry-run": Msg('Trial launch (-DryRun)'),
    "prepare": Msg('Shader preparation'),
    "build": Msg('Runtime build'),
    "build-play": Msg('play runtime build (LTO)'),
    "build-cognac": Msg('Cognac build'),
    "get-dlss": Msg('Downloading the DLSS files'),
    "shortcut": Msg('Desktop shortcut'),
}
SPAWNING = ("dry-run", "prepare", "build", "build-play", "build-cognac", "get-dlss")
BUILDS = ("build", "build-play", "build-cognac")
QUIET = ("cache-scan", "storage-scan", "report", "shortcut")      # short; their page shows them itself

ANSI = re.compile(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\)|[@-Z\\-_])")
CONTROL = re.compile(r"[\x00-\x08\x0b-\x1f\x7f]")
LOG_NAME = re.compile(r"play-[A-Za-z0-9_.-]{1,80}\.log")
MEASURE_NAME = re.compile(r"measure-[A-Za-z0-9_.-]{1,80}")
SHA256 = re.compile(r"[0-9a-f]{64}")
NBSP = "\u00a0"


# ---------------------------------------------------------------- Russian words for numbers

def plural(count, one: str, few: str, many: str) -> str:
    """The form of a word that goes with `count` in the current language: plural(5, *pl("file|files"))."""
    return common.plural(count, one, few, many)


def number(value: float, digits: int = 0) -> str:
    """1234.5 -> "1,234.5" in English, "1 234,5" in Russian, as format.js num() writes it."""
    digits = max(0, digits)
    text = f"{abs(value):,.{digits}f}" if common.language() != "ru" else f"{abs(value):,.{max(0, digits)}f}".replace(",", NBSP).replace(".", ",")
    return ("\u2212" if value < 0 and round(abs(value), digits) != 0 else "") + text


def size_text(value: float | None) -> str:
    """Bytes in the unit that suits them, steps of 1024 as Windows counts: "512 Б", "1,5 МБ", "208,5 ГБ"."""
    if value is None:
        return "\u2014"
    size, unit = float(value), 0
    units = (Msg('B'), Msg('KB'), Msg('MB'), Msg('GB'), Msg('TB'))
    while size >= 1024 and unit < len(units) - 1:
        size /= 1024
        unit += 1
    digits = 0 if unit < 2 or size >= 100 else 1
    text = number(size, digits)
    if "," in text:
        text = text.rstrip("0").rstrip(",")
    return f"{text}{NBSP}{units[unit]}"


def duration_text(seconds: float) -> str:
    """"45 с", "3 мин 05 с", "1 ч 02 мин"."""
    total = max(0, int(round(seconds)))
    if total < 60:
        return tr('{0}{1}s', (total), (NBSP))
    if total < 3600:
        return tr('{0}{1}min {2:02d}{3}s', (total // 60), (NBSP), (total % 60), (NBSP))
    return tr('{0}{1}h {2:02d}{3}min', (total // 3600), (NBSP), (total % 3600 // 60), (NBSP))


def files_text(count: int) -> str:
    return f"{number(count)} {plural(count, *pl('file|files'))}"


def clean_line(text: str, limit: int = LINE_CHARS) -> str:
    """A line of a log for the page: ANSI colour codes and control characters out, cut at `limit` characters."""
    text = CONTROL.sub("", ANSI.sub("", text.rstrip("\r\n")))
    return text if len(text) <= limit else text[:limit - 1] + "\u2026"


# ---------------------------------------------------------------- this module's own state

class _State:
    """What this module keeps between requests for one ctx: the last cache scan (its broken files, by id), the
    clean-up plans shown to the page, the last diagnostics report."""

    def __init__(self):
        self.lock = threading.Lock()
        self.scan: dict | None = None
        self.plans: dict = {}
        self.report: dict | None = None
        self.manifest: tuple | None = None       # ((path, mtime_ns), parsed)


_states: "weakref.WeakKeyDictionary" = weakref.WeakKeyDictionary()
_states_lock = threading.Lock()


def _st(ctx) -> _State:
    with _states_lock:
        state = _states.get(ctx)
        if state is None:
            state = _states[ctx] = _State()
        return state


def _saved(ctx) -> dict:
    return ctx.read_json(STATE_FILE, {})


def _save(ctx, key: str, value: object) -> None:
    def change(data: dict) -> dict:
        data[key] = value
        return data
    ctx.update_json(STATE_FILE, {}, change)


def _running(ctx, *names: str) -> dict | None:
    """The running job of one of `names` (the newest), or None."""
    for job in ctx.jobs.list():
        if job.get("state") == "running" and job.get("name") in names:
            return job
    return None


def _start_job(ctx, name: str, fn, title: str | None = None) -> dict:
    job_id = ctx.jobs.start(name, fn, title=title or JOB_TITLES.get(name, name), quiet=name in QUIET)
    return {"job": job_id, "name": name}


def _module(ctx, name: str, what: str):
    """Another backend module, or ApiError (503) that says it did not load."""
    module = ctx.module(name)
    if module is None:
        reason = ctx.module_errors.get(name, Msg('not loaded'))
        raise ApiError(tr('The "{0}" section did not load ({1}).', (what), (reason)), status=503)
    return module


def _try(fn, default=None):
    """fn() or `default` when it raises: another module's failure is a line of a report, not this page's error."""
    try:
        return fn()
    except Exception:   # noqa: BLE001 (another agent's module: whatever it raises)
        return default


# ---------------------------------------------------------------- walking folders fast

def walk(folder: str, on_file=None, check=None, skip: tuple = ()) -> tuple[int, int]:
    """(bytes, files) of everything under `folder`, by os.scandir (on Windows the size and times come with the
    listing: no call per file). Symbolic links and junctions are not followed; folders in `skip` are left out.
    on_file(entry, stat_result) sees each file; check() (a job's progress.check) is called once a folder."""
    total = files = 0
    skipped = {os.path.normcase(os.path.abspath(path)) for path in skip if path}
    stack = [folder]
    while stack:
        current = stack.pop()
        if check is not None:
            check()
        try:
            listing = os.scandir(current)
        except OSError:
            continue
        with listing:
            for entry in listing:
                try:
                    if entry.is_symlink() or (hasattr(entry, "is_junction") and entry.is_junction()):
                        continue
                    if entry.is_dir(follow_symlinks=False):
                        if not skipped or os.path.normcase(os.path.abspath(entry.path)) not in skipped:
                            stack.append(entry.path)
                        continue
                    info = entry.stat(follow_symlinks=False)
                except OSError:
                    continue
                files += 1
                total += info.st_size
                if on_file is not None:
                    on_file(entry, info)
    return total, files


def damaged_reason(name: str, size: int, mtime: float, now: float) -> str:
    """Why a cache file is certainly broken ("" when it is not), by the rules of core.damaged_cache_files: a
    leftover of a write that was cut short (*.tmp, *.tmp-<pid>-<n>, *.new) older than an hour, an empty file older
    than a minute."""
    lower = name.lower()
    leftover = lower.endswith((".tmp", ".new")) or ".tmp-" in lower
    if leftover and now - mtime > 3600:
        return Msg('the remains of an interrupted write')
    if size == 0 and not leftover and now - mtime > 60:
        return Msg('empty file')
    return ""


def damaged_fast(folder: str, now: float | None = None, limit: int = 200000, check=None) -> list[tuple[str, str]]:
    """What core.damaged_cache_files(folder, now, limit) finds, by the fast walk: [(path, why)], sorted by path."""
    now = time.time() if now is None else now
    found: list[tuple[str, str]] = []
    seen = [0]

    class _Enough(Exception):
        pass

    def each(entry, info):
        seen[0] += 1
        if seen[0] > limit:
            raise _Enough()
        why = damaged_reason(entry.name, info.st_size, info.st_mtime, now)
        if why:
            found.append((entry.path, why))

    try:
        walk(folder, each, check)
    except _Enough:
        pass
    return sorted(found)


# ---------------------------------------------------------------- folders

def dxcache_dir(core) -> str:
    """NVIDIA's own shader cache (shared by every program; the launcher only shows its size)."""
    return os.path.join(core.local_data_dir(), "NVIDIA", "DXCache")


def runtime_dir(ctx) -> str:
    return os.path.join(ctx.repo, "d3d12")


def build_script(ctx) -> str:
    """d3d12\\scripts\\build-nvidia.ps1 of the Leonida checkout the launcher points at (the active runtime's)."""
    return os.path.join(runtime_dir(ctx), "scripts", "build-nvidia.ps1")


def can_build(ctx) -> bool:
    """Whether there is a Leonida checkout to build: the active runtime is one, with its build script. Without one
    (another runtime, or none chosen) the launcher's own folder has nothing to build."""
    return os.path.isfile(build_script(ctx))


def folders(ctx) -> dict:
    """The folders the pages may show and open, by id: {id: {label, path, hint}}. The only paths "open" knows."""
    core = ctx.core
    data = ctx.data_root()
    saves = core._saves_module()
    game = ("game", Msg('Game folder'), ctx.game_dir(), Msg('Your copy of the game. The launcher only reads it.'))
    own = package.active(ctx)
    if own is not None:
        place = package.places(own["root"])
        entries = [
            game,
            ("runtime", Msg('Cognac runtime'), own["root"], Msg('Cognac.exe, the launch script, the settings and the profiles.')),
            ("data", Msg('Data folder'), place["data"], Msg("The game's saves and settings.")),
            ("cache", Msg('Shader cache'), place["cache"], Msg('Translated shaders, pipelines and pictures.')),
            ("saves", Msg('Saves'), saves.saves_root(own["root"]), Msg('Game saves.')),
            ("save_backups", Msg('Save backups'), place["backups"], Msg('ZIP archives and deleted saves.')),
            ("logs", Msg('Logs'), place["logs"], Msg('play.log of the last launch; the saved sessions are in runs.')),
            ("mods", Msg('Mods'), place["mods"], Msg('The .dll and .asi files Cognac.exe loads.')),
            ("former", Msg('Runtime copies'), place["former"], Msg('What runtime updates replaced.')),
            ("dxcache", Msg('NVIDIA driver cache'), dxcache_dir(core), Msg("The driver's shared cache; the launcher does not touch it.")),
            ("settings", Msg('Launcher settings'), ctx.settings_dir, Msg('The cognac\\*.json files.')),
        ]
        # What another runtime left on this PC is shown only where it is.
        entries += [entry for entry in (
            ("other_data", Msg('Data of another runtime'), data, Msg('Its caches and saves: Cognac does not read them.')),
            ("other_logs", Msg('Logs of another runtime'), core.logs_dir(), Msg('Launch logs play-*.log.')),
            ("captures", Msg('Frame captures'), core.captures_dir(), Msg('F9 snapshots.')),
        ) if entry[2] and os.path.isdir(entry[2])]
        return {key: {"label": label, "path": path or "", "hint": hint} for key, label, path, hint in entries}
    entries = [
        game,
        ("data", Msg('Data folder'), data, Msg('Runtime caches and saves.')),
        ("cache", Msg('Shader cache'), core.cache_dir(ctx.settings()), Msg('Translated shaders, pipelines and pictures.')),
        ("saves", Msg('Saves'), saves.saves_root(data), Msg('Game saves.')),
        ("save_backups", Msg('Save backups'), saves.backups_dir(data), Msg('ZIP archives and deleted saves.')),
        ("quarantine", Msg('Cache quarantine'), os.path.join(data, "cache-quarantine"),
         Msg('Damaged cache files moved by the launcher.')),
        ("logs", Msg('Logs'), core.logs_dir(), Msg('Launch logs play-*.log.')),
        ("captures", Msg('Frame captures'), core.captures_dir(), Msg('F9 snapshots.')),
        ("screenshots", Msg('Screenshots'), core.screenshot_dirs(ctx.repo)[0], Msg('Screenshots from the F4 menu.')),
        ("dxcache", Msg('NVIDIA driver cache'), dxcache_dir(core), Msg("The driver's shared cache; the launcher does not touch it.")),
        ("builds", Msg('Runtime builds'), os.path.join(runtime_dir(ctx), "target"), Msg('leonida.exe and build files.')),
        ("settings", Msg('Launcher settings'), ctx.settings_dir, Msg('The cognac\\*.json files.')),
    ]
    return {key: {"label": label, "path": path or "", "hint": hint} for key, label, path, hint in entries}


# ---------------------------------------------------------------- the manifest

def _version_key(path: str) -> tuple:
    found = re.search(r"xbox-([0-9][0-9.]*)\.json$", os.path.basename(path))
    parts = tuple(int(part) for part in found.group(1).split(".") if part.isdigit()) if found else ()
    return parts, os.path.basename(path)


def manifest_paths(repo: str) -> list[str]:
    """game/xbox-*.json of the checkout, oldest version first."""
    folder = os.path.join(repo, "game")
    try:
        names = [name for name in os.listdir(folder) if name.startswith("xbox-") and name.endswith(".json")]
    except OSError:
        return []
    return sorted((os.path.join(folder, name) for name in names), key=_version_key)


def _safe_name(rel: object) -> bool:
    if not isinstance(rel, str) or not rel or len(rel) > 400 or "\\" in rel or ":" in rel or rel.startswith("/"):
        return False
    return all(part not in ("", ".", "..") for part in rel.split("/"))


def parse_manifest(data: object, name: str = "") -> dict:
    """The manifest as {title, version, expected_exe, files: [(name, size, sha256)], bytes}; ApiError when it is not
    one (every entry must have a relative name with "/", a size and a SHA-256)."""
    if not isinstance(data, dict) or not isinstance(data.get("files"), dict) or not data["files"]:
        raise ApiError(tr('Manifest {0} cannot be read: it has no file list.', (name)), status=500)
    files = []
    for rel, info in data["files"].items():
        size = info.get("size") if isinstance(info, dict) else None
        digest = info.get("sha256") if isinstance(info, dict) else None
        if not _safe_name(rel) or isinstance(size, bool) or not isinstance(size, int) or size < 0 \
                or not isinstance(digest, str) or not SHA256.fullmatch(digest.lower()):
            raise ApiError(tr('Manifest {0} cannot be read: the entry "{1}" is incomplete.', (name), (str(rel)[:80])), status=500)
        files.append((rel, size, digest.lower()))
    return {"title": str(data.get("title") or "Xbox Series package"), "version": str(data.get("version") or ""),
            "expected_exe": str(data.get("expected_exe") or ""), "files": files,
            "bytes": sum(size for _rel, size, _digest in files)}


def manifest(ctx) -> dict:
    """The newest manifest of the checkout, parsed once per change of the file. ApiError when there is none."""
    paths = manifest_paths(ctx.repo)
    if not paths:
        raise ApiError(Msg('The repository has no package manifest (game/xbox-*.json): nothing to check against.'), status=404)
    path = paths[-1]
    try:
        key = (path, os.stat(path).st_mtime_ns)
    except OSError as err:
        raise ApiError(tr('The manifest cannot be read: {0}', (err.strerror or err)), status=500) from None
    state = _st(ctx)
    with state.lock:
        if state.manifest and state.manifest[0] == key:
            return state.manifest[1]
    data = common.read_json_file(path, None)
    parsed = parse_manifest(data, os.path.basename(path))
    parsed["file"] = os.path.basename(path)
    with state.lock:
        state.manifest = (key, parsed)
    return parsed


def manifest_summary(ctx) -> dict:
    try:
        found = manifest(ctx)
    except ApiError as err:
        return {"ok": False, "error": err.message}
    return {"ok": True, "file": found["file"], "title": found["title"], "version": found["version"],
            "files": len(found["files"]), "bytes": found["bytes"]}


# ---------------------------------------------------------------- verification

def _target(game: str, rel: str) -> str:
    return os.path.join(game, *rel.split("/"))


def check_presence(game: str, files: list, progress=None) -> dict:
    """Names and sizes only: {"present": [(name, size, sha)], "missing": [...], "wrong_size": [...], "unreadable":
    [...]} (lists of dicts for the page)."""
    present, missing, wrong, unreadable = [], [], [], []
    count = len(files)
    for index, (rel, size, digest) in enumerate(files):
        if progress is not None and (index % 8 == 0 or index == count - 1):
            progress(index, count, rel)
        path = _target(game, rel)
        try:
            info = os.stat(path)
        except (FileNotFoundError, NotADirectoryError):
            missing.append({"name": rel, "expected": size})
            continue
        except OSError as err:
            unreadable.append({"name": rel, "expected": size, "why": err.strerror or str(err)})
            continue
        if not stat.S_ISREG(info.st_mode):
            missing.append({"name": rel, "expected": size, "why": Msg('not a file')})
        elif info.st_size != size:
            wrong.append({"name": rel, "expected": size, "actual": info.st_size})
        else:
            present.append((rel, size, digest))
    return {"present": present, "missing": missing, "wrong_size": wrong, "unreadable": unreadable}


def sha256_of(path: str, on_bytes=None, check=None, chunk: int | None = None) -> str:
    """The SHA-256 of a file read in chunks of `chunk` bytes (CHUNK, 4 MiB, by default; hashlib lets other threads
    run meanwhile). on_bytes(n) after each chunk; check() before each (a job's cancel)."""
    digest = hashlib.sha256()
    buffer = bytearray(chunk or CHUNK)
    view = memoryview(buffer)
    with open(path, "rb", buffering=0) as f:
        while True:
            if check is not None:
                check()
            got = f.readinto(buffer)
            if not got:
                break
            digest.update(view[:got])
            if on_bytes is not None:
                on_bytes(got)
    return digest.hexdigest()


class _BackgroundIO:
    """This thread's I/O and memory priority set to background while it hashes (SetThreadPriority with
    THREAD_MODE_BACKGROUND_BEGIN, Windows): reading 200 GB does not crowd out the PC's other disk work."""

    def __enter__(self):
        self.on = False
        if common.WINDOWS:
            try:
                from ctypes import wintypes
                kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
                self._current = kernel32.GetCurrentThread
                self._current.restype = wintypes.HANDLE
                self._set = kernel32.SetThreadPriority
                self._set.argtypes = [wintypes.HANDLE, ctypes.c_int]
                self._set.restype = wintypes.BOOL
                self.on = bool(self._set(self._current(), 0x00010000))   # THREAD_MODE_BACKGROUND_BEGIN
            except (OSError, AttributeError):
                self.on = False
        return self

    def __exit__(self, *_exc):
        if self.on:
            self._set(self._current(), 0x00020000)                      # THREAD_MODE_BACKGROUND_END
        return False


def _summary(result: dict) -> str:
    """One line of a check's result, for the job card."""
    problems = result["problems"]
    if not problems:
        what = Msg('sizes') if result["mode"] == "quick" else "SHA-256"
        return tr('Everything matches: {0} ({1}).', (files_text(result['checked'])), (what))
    parts = []
    for key, word in (("missing", Msg('no')), ("wrong_size", Msg('different size')), ("wrong_hash", Msg('SHA-256 does not match', 1)),
                      ("unreadable", Msg('cannot be read'))):
        if result["counts"].get(key):
            parts.append(f"{word}: {result['counts'][key]}")
    return tr('Mismatches found ({0}). Restore these files from your copy of the game.', (', '.join(parts)))


def _cap(items: list) -> list:
    return items[:LISTED]


def verify(ctx, mode: str, progress, files: list | None = None, game: str | None = None) -> dict:
    """The check itself (a job's function): `mode` "quick" (names and sizes) or "full" (and SHA-256)."""
    found = manifest(ctx) if files is None else None
    files = found["files"] if found is not None else files
    game = game if game is not None else ctx.game_dir()
    started = time.time()
    progress(0, len(files), Msg('Checking presence and sizes'))
    presence = check_presence(game, files, progress)
    wrong_hash: list = []
    unreadable = list(presence["unreadable"])
    hashed = 0
    if mode == "full":
        total = sum(size for _rel, size, _digest in presence["present"])
        done = [0]
        clock = time.monotonic()
        with _BackgroundIO() as background:
            for rel, size, digest in presence["present"]:
                def on_bytes(count, rel=rel):
                    done[0] += count
                    spent = max(0.001, time.monotonic() - clock)
                    rate = done[0] / spent
                    left = (total - done[0]) / rate if rate > 0 else 0
                    text = (tr('{0}: {1} of {2}, {3}/s', (rel), (size_text(done[0])), (size_text(total)), (size_text(rate)))
                            + (tr(', about {0} left', (duration_text(left))) if done[0] > 64 * 1024 * 1024 else ""))
                    progress(done[0], total, text)
                try:
                    got = sha256_of(_target(game, rel), on_bytes, progress.check)
                except OSError as err:
                    unreadable.append({"name": rel, "expected": size, "why": err.strerror or str(err)})
                    continue
                if got != digest:
                    wrong_hash.append({"name": rel, "expected": size})
            hashed = done[0]
        background_io = background.on
    else:
        background_io = False
    counts = {"missing": len(presence["missing"]), "wrong_size": len(presence["wrong_size"]),
              "wrong_hash": len(wrong_hash), "unreadable": len(unreadable)}
    result = {
        "mode": mode,
        "at": time.time(),
        "seconds": round(time.time() - started, 1),
        "manifest": found["file"] if found is not None else None,
        "version": found["version"] if found is not None else None,
        "checked": len(files),
        "ok": len(files) - sum(counts.values()),
        "bytes_hashed": hashed,
        "background_io": background_io,
        "counts": counts,
        "problems": sum(counts.values()),
        "missing": _cap(presence["missing"]),
        "wrong_size": _cap(presence["wrong_size"]),
        "wrong_hash": _cap(wrong_hash),
        "unreadable": _cap(unreadable),
    }
    result["text"] = _summary(result)
    progress(len(files) if mode == "quick" else hashed, None, result["text"])
    return result


def start_verify(ctx, body: dict) -> dict:
    mode = common.arg_choice(body, "mode", ("quick", "full"), "quick")
    game = ctx.game_dir()
    if not game:
        raise ApiError(Msg('The game folder is not selected: set it in the launcher settings, then repeat the check.'),
                       need="game_dir")
    if not os.path.isdir(game):
        raise ApiError(tr('The game folder does not exist: {0}. Set it again.', (game)), status=404, need="game_dir")
    manifest(ctx)
    if mode == "full":
        ctx.require_no_game(Msg('check the files by SHA-256 (reading the whole game gets in its way)'))
    other = _running(ctx, "verify-quick", "verify-full")
    if other is not None:
        raise ApiError(tr('Already running: {0}.', (other['title'])), status=409, job=other["id"])

    def work(progress):
        result = verify(ctx, mode, progress, game=game)
        _save(ctx, "verify", result)
        ctx.changed("maintenance")
        return result

    return _start_job(ctx, "verify-" + mode, work)


# ---------------------------------------------------------------- the shader cache

CACHE_PARTS = (("shaders", Msg('Shaders')), ("pipelines", Msg('Pipelines')), ("images", Msg('Pictures')))

# A preparation of the shaders reads and writes the cache: its clean-up and the move of its broken files wait for it.
PREPARING = Msg('Shader preparation is running: wait for it to finish or stop it.')
# The warm's lock (the Shader Center plan, SC-7): opened exclusively by `leonida warm` for its whole life, a second
# warm refuses while it is held. Not cache: never judged broken, never moved by a clean-up.
WARM_LOCK = ("pipelines", "warm.lock")
LOCK_NAMES = frozenset({"warm.lock"})
LOCK_BYTES = 4096                       # the most of a lock file read for its pid
# The stages of a play start (runner.STAGES) that translate the shaders and build the pipelines before the game.
PREPARATION_STAGES = ("shaders", "pipelines")
# Jobs of the Shader Center (backend/shaders.py) are named "shaders-<action>": its plan, check, repair and prune run
# leonida.exe on the cache through the start script as jobs of the launcher, not as a start of the runner.
SHADER_JOB_PREFIX = "shaders"


def cache_folder(ctx) -> str:
    return ctx.core.cache_dir(ctx.settings())


def _held_open(path: str) -> bool:
    """Whether another process has `path` open now (Windows): an open that shares nothing fails with
    ERROR_SHARING_VIOLATION (or ERROR_LOCK_VIOLATION) while any handle with data access is open. The handle this
    makes is closed at once. False elsewhere and when it cannot be asked."""
    if not common.WINDOWS:
        return False
    try:
        from ctypes import wintypes
        kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
        create = kernel32.CreateFileW
        create.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p, wintypes.DWORD,
                           wintypes.DWORD, wintypes.HANDLE]
        create.restype = wintypes.HANDLE
        kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
        kernel32.CloseHandle.restype = wintypes.BOOL
        # GENERIC_READ, no sharing, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL
        handle = create(path, 0x80000000, 0, None, 3, 0x80, None)
        if handle is None or handle == ctypes.c_void_p(-1).value:
            return ctypes.get_last_error() in (32, 33)
        kernel32.CloseHandle(handle)
        return False
    except (OSError, AttributeError, ValueError, ctypes.ArgumentError):
        return False


def lock_pid(data: bytes) -> int | None:
    """The process id a lock file names: a JSON object's "pid", "pid=1234" / "pid 1234", or a number on its own
    (the first line). None when it names none."""
    text = data.decode("utf-8", errors="replace").strip()
    if not text:
        return None

    def bounded(pid) -> int | None:
        # A pid is a DWORD: a bigger number would be cut to its low 32 bits by OpenProcess and ask another process.
        return pid if isinstance(pid, int) and not isinstance(pid, bool) and 0 < pid < 2 ** 32 else None

    try:
        parsed = json.loads(text)
    except ValueError:
        parsed = None
    if isinstance(parsed, dict):
        return bounded(parsed.get("pid"))
    if isinstance(parsed, int) and not isinstance(parsed, bool):
        return bounded(parsed)
    found = re.search(r"\bpid\s*[=:]?\s*(\d{1,10})\b", text, re.IGNORECASE) or re.match(r"(\d{1,10})\b", text)
    return bounded(int(found.group(1))) if found else None


def process_started(pid: int) -> float | None:
    """When the process `pid` started, in seconds since the epoch (Windows: GetProcessTimes through a handle with
    PROCESS_QUERY_LIMITED_INFORMATION). None when it cannot be asked: elsewhere than Windows, a process that has
    ended or is not ours to open."""
    if not common.WINDOWS or not isinstance(pid, int) or isinstance(pid, bool) or not 0 < pid < 2 ** 32:
        return None
    try:
        from ctypes import wintypes
        kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
        kernel32.OpenProcess.restype = wintypes.HANDLE
        kernel32.GetProcessTimes.argtypes = [wintypes.HANDLE] + [ctypes.POINTER(wintypes.FILETIME)] * 4
        kernel32.GetProcessTimes.restype = wintypes.BOOL
        kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
        kernel32.CloseHandle.restype = wintypes.BOOL
        handle = kernel32.OpenProcess(0x1000, False, pid)       # PROCESS_QUERY_LIMITED_INFORMATION
        if not handle:
            return None
        try:
            times = [wintypes.FILETIME() for _ in range(4)]     # creation, exit, kernel, user
            if not kernel32.GetProcessTimes(handle, *[ctypes.byref(each) for each in times]):
                return None
        finally:
            kernel32.CloseHandle(handle)
    except (OSError, AttributeError, ValueError, ctypes.ArgumentError):
        return None
    ticks = (times[0].dwHighDateTime << 32) | times[0].dwLowDateTime     # 100 ns since 1601-01-01 UTC
    return (ticks - 116444736000000000) / 10_000_000 if ticks else None


# A live pid named by a lock is its writer only when that process started no later than the lock was last written,
# give or take this many seconds (a file time's grain: FAT keeps 2 s).
LOCK_START_SLACK = 2.0


def _could_have_written(pid: int, written: float | None, started) -> bool:
    """Whether the live process `pid` can be the one that wrote a lock last changed at `written` (seconds since the
    epoch): it started no later than that. A process that started after it only got the pid again from the system
    once the warm that wrote the lock had ended. A start or a write time that cannot be told is taken for the
    writer (a clean-up never guesses in its own favour)."""
    began = _try(lambda: started(pid))
    if written is None or not isinstance(began, (int, float)) or isinstance(began, bool):
        return True
    return began <= written + LOCK_START_SLACK


def warm_lock(folder: str, alive=None, started=None) -> dict | None:
    """<cache>/pipelines/warm.lock while a live process holds it: {"pid": n | None, "open": bool}. Held means the
    file is open in another process (a warm keeps it open for its life) or names a pid that lives (`alive`,
    common.process_alive by default) and could have written it: that process started no later than the lock's last
    write (`started`, process_started by default; a pid Windows has given again to a process that started after a
    crashed warm's lock is a leftover's). "pid" is only ever a live writer: a lock held open that names a dead pid (a
    new warm that has not written its own yet) has the pid None. None when there is no lock or it is a leftover of a
    warm that ended."""
    alive = common.process_alive if alive is None else alive
    started = process_started if started is None else started
    path = os.path.join(folder, *WARM_LOCK)
    try:
        with open(path, "rb") as f:
            data = f.read(LOCK_BYTES)
            written = _try(lambda: os.fstat(f.fileno()).st_mtime)
    except (FileNotFoundError, NotADirectoryError):
        return None
    except OSError:
        # Opened by its holder without sharing, or locked: a live process has it. What cannot be read is not taken
        # for a leftover either (a clean-up never guesses in its own favour).
        return {"pid": None, "open": True}
    pid = lock_pid(data)
    live_pid = pid if pid is not None and alive(pid) and _could_have_written(pid, written, started) else None
    is_open = _held_open(path)
    if is_open or live_pid is not None:
        return {"pid": live_pid, "open": is_open}
    return None


def _runner_stage(ctx, runner) -> str | None:
    """The stage of the runner's start now (runner.state's run), or None."""
    snapshot = _try(lambda: runner.state(ctx))
    run = snapshot.get("run") if isinstance(snapshot, dict) else None
    return run.get("stage") if isinstance(run, dict) else None


def preparation(ctx, folder: str | None = None) -> dict | None:
    """A preparation of the shaders that works in the cache now, or None: {"source", "why", "pid", "job"}.
    `source` is "runner" (this launcher's -PrepareOnly start), "play" (a play start at its shader stages), "lock"
    (pipelines/warm.lock held by a live process: a warm from anywhere) or "job" (a Shader Center job). `why` is the
    Russian sentence a refusal shows."""
    runner = ctx.module("runner")
    if runner is not None:
        kind = _try(lambda: runner.busy_kind() if callable(getattr(runner, "busy_kind", None)) else None)
        if kind == "prepare":
            return {"source": "runner", "why": PREPARING, "pid": None, "job": None}
        if kind == "play" and _runner_stage(ctx, runner) in PREPARATION_STAGES:
            return {"source": "play", "why": PREPARING + Msg(' The game launch is running it now before start.'),
                    "pid": None, "job": None}
    folder = folder if folder is not None else cache_folder(ctx)
    lock = warm_lock(folder) if folder else None
    if lock is not None:
        where = os.path.join(*WARM_LOCK)
        holder = tr('held by process {0}', (lock['pid'])) if lock["pid"] is not None else Msg('open in another process')
        return {"source": "lock", "why": tr('{0} File {1} {2}.', (PREPARING), (where), (holder)), "pid": lock["pid"], "job": None}
    for job in ctx.jobs.list():
        name = str(job.get("name") or "")
        if job.get("state") == "running" and (name == SHADER_JOB_PREFIX or name.startswith(SHADER_JOB_PREFIX + "-")):
            title = job.get("title") or name
            return {"source": "job", "why": tr('{0} Running: {1}.', (PREPARING), (title)), "pid": None, "job": job.get("id")}
    return None


def refuse_while_preparing(ctx, folder: str | None = None) -> None:
    """ApiError (409) with PREPARING while a preparation of the shaders works in the cache."""
    found = preparation(ctx, folder)
    if found is not None:
        raise ApiError(found["why"], status=409, source=found["source"], pid=found["pid"], job=found["job"])


def refuse_cache_moves(ctx, what: str, folder: str | None = None) -> None:
    """The refusals of anything that moves files of the shader cache: a preparation, then the game (the runtime
    reads the cache while it plays), then any other start of the runner."""
    refuse_while_preparing(ctx, folder)
    ctx.require_no_game(what)
    runner = ctx.module("runner")
    if runner is not None and _try(lambda: runner.is_running(), False):
        raise ApiError(PREPARING, status=409, source="runner")


def _cache_busy(ctx, folder: str, game_too: bool) -> str:
    """Why a clean-up or move that already runs must stop now ("" when it may go on): a preparation started
    meanwhile, or (`game_too`) any start of the runner."""
    found = preparation(ctx, folder)
    if found is not None:
        return found["why"]
    runner = ctx.module("runner")
    if game_too and runner is not None and _try(lambda: runner.is_running(), False):
        return Msg('A launch from the launcher has started.')
    return ""


# The runtime's own pipeline library and its sidecars (the Shader Center plan, SC-5): host-pipelines.bin with its
# envelope host-pipelines.meta.json (bytes, BLAKE3, driver) and its name index host-pipelines.names, and the previous
# driver's host-pipelines.<driver>.bin with its own; each may have a .bak. A save that could not replace the mapped
# host-pipelines.bin leaves its library beside it as host-pipelines.next, and the next start renames that over the
# .bin (d3d12/crates/leonida-gpu/src/pipeline/library.rs, NEXT_FILE and Blob::of): it is the library's next
# generation, so it is a member too. They move together or not at all: a library without its meta, or a meta
# without its library, would answer wrongly what is ready.
LIBRARY_PREFIX = "host-pipelines"
LIBRARY_SUFFIXES = (".meta.json", ".names", ".bin", ".next")


def library_stem(name: str) -> str:
    """The library a file of the cache belongs to, lower case ("host-pipelines", "host-pipelines.610.88"); "" for
    any other file. host-pipelines.next (the pending generation a start renames over the .bin) is a member;
    host-pipelines.tmp and host-pipelines.tmp-<pid> are writes in progress, not members."""
    lower = name.lower()
    bak = lower.endswith(".bak")
    if bak:
        lower = lower[:-4]
    for suffix in LIBRARY_SUFFIXES:
        if lower.endswith(suffix):
            lower = lower[:-len(suffix)]
            break
    else:
        if not bak:
            return ""
    return lower if lower == LIBRARY_PREFIX or lower.startswith(LIBRARY_PREFIX + ".") else ""


def library_group(path: str) -> list[str]:
    """`path` and the files beside it of the same library (library_stem), sorted; [path] for any other file."""
    stem = library_stem(os.path.basename(path))
    if not stem:
        return [path]
    folder = os.path.dirname(path)
    found = {os.path.normcase(path): path}
    for name in _listdir(folder):
        other = os.path.join(folder, name)
        if library_stem(name) == stem and not _is_link(other) and os.path.isfile(other):
            found.setdefault(os.path.normcase(other), other)
    return sorted(found.values(), key=lambda p: os.path.basename(p).lower())


def _move(source: str, target: str) -> None:
    """os.replace, and a copy and a delete only where the two are on different drives (a file another program holds
    is refused, never half copied)."""
    try:
        os.replace(source, target)
    except OSError as err:
        if err.errno != errno.EXDEV and getattr(err, "winerror", None) != 17:     # ERROR_NOT_SAME_DEVICE
            raise
        shutil.move(source, target)


def move_together(pairs: list[tuple[str, str]]) -> tuple[int, int, list[tuple[str, str]]]:
    """Moves every (source, target) of one group, or none: when one cannot be moved, those already moved go back
    to their places. (bytes moved, entries left at their places, stranded): `stranded` are the (target, source) of
    the files that were moved but could not be moved back - the group is split and they must be put back by hand;
    their bytes are the bytes moved."""
    done: list[tuple[str, str]] = []
    size = 0
    for source, target in pairs:
        got = _entry_size(source)
        try:
            os.makedirs(os.path.dirname(target), exist_ok=True)
            _move(source, target)
        except OSError:
            stranded: list[tuple[str, str]] = []
            for back_source, back_target in reversed(done):
                try:
                    _move(back_target, back_source)
                except OSError:
                    stranded.append((back_target, back_source))   # (it stays in the quarantine, its place known)
            for folder in sorted({os.path.dirname(target) for _source, target in pairs}, key=len, reverse=True):
                try:
                    os.rmdir(folder)        # only when the attempt left it empty
                except OSError:
                    pass
            stranded.reverse()
            return sum(_entry_size(now) for now, _place in stranded), len(pairs) - len(stranded), stranded
        done.append((source, target))
        size += got
    return size, 0, []


def split_text(stranded: list[tuple[str, str]]) -> str:
    """The sentence a result adds when a library could not be moved whole nor put back whole ("" when none was)."""
    if not stranded:
        return ""
    now = "; ".join(sorted({os.path.dirname(path) for path, _place in stranded}))
    places = "; ".join(sorted({os.path.dirname(place) for _path, place in stranded}))
    return (tr(' The pipeline library got split: {0} could not be returned from quarantine ({1}) to {2} — return it by hand.', (files_text(len(stranded))), (now), (places)))


def cache_scan(folder: str, now: float | None = None, check=None, progress=None, judge: bool = True) -> dict:
    """Sizes of the cache's parts and its certainly broken files, in one walk. Without `judge` nothing is called
    broken: the rules of damaged_reason are the other runtime's, not checked for Cognac's cache."""
    now = time.time() if now is None else now
    parts = {key: {"bytes": 0, "files": 0} for key, _label in CACHE_PARTS}
    parts["other"] = {"bytes": 0, "files": 0}
    damaged: list = []
    base = os.path.normcase(os.path.abspath(folder))
    seen = [0]

    def each(entry, info):
        rel = os.path.relpath(os.path.normcase(os.path.abspath(entry.path)), base)
        top = rel.split(os.sep, 1)[0] if os.sep in rel else ""
        part = parts.get(top, parts["other"])
        part["bytes"] += info.st_size
        part["files"] += 1
        seen[0] += 1
        if progress is not None and seen[0] % 2000 == 0:
            progress(None, None, tr('Looked through {0}', (files_text(seen[0]))))
        why = damaged_reason(entry.name, info.st_size, info.st_mtime, now) if judge else ""
        if why and entry.name.lower() in LOCK_NAMES:
            why = ""            # a lock may be empty: it is not cache, and moving it would let a second warm in
        if why and len(damaged) < 200000:
            damaged.append({"path": entry.path, "rel": os.path.relpath(entry.path, folder), "why": why,
                            "bytes": info.st_size, "library": bool(library_stem(entry.name))})

    exists = os.path.isdir(folder)
    total, files = walk(folder, each, check) if exists else (0, 0)
    damaged.sort(key=lambda item: item["rel"])
    return {"folder": folder, "exists": exists, "bytes": total, "files": files, "parts": parts,
            "damaged": damaged, "judged": judge, "at": time.time()}


def _public_scan(scan: dict, listed: int = 200) -> dict:
    """A scan as the page sees it: no paths beyond the cache folder, the broken files by their place in it."""
    return {"id": scan.get("id"), "folder": scan["folder"], "exists": scan["exists"], "bytes": scan["bytes"],
            "files": scan["files"], "parts": scan["parts"], "at": scan["at"], "judged": scan.get("judged", True),
            "damaged_count": len(scan["damaged"]),
            "damaged_bytes": sum(item["bytes"] for item in scan["damaged"]),
            "damaged": [{"rel": item["rel"], "why": item["why"], "bytes": item["bytes"],
                         "library": bool(item.get("library"))} for item in scan["damaged"][:listed]],
            "damaged_library": sum(1 for item in scan["damaged"] if item.get("library")),
            "dxcache": scan.get("dxcache")}


def shown_cache(ctx) -> str:
    """The cache the tools page counts: the active Cognac package's own, else the one the clean-ups work in."""
    own = package.active(ctx)
    return package.places(own["root"])["cache"] if own is not None else cache_folder(ctx)


def start_cache_scan(ctx, _body: dict) -> dict:
    folder = shown_cache(ctx)
    judge = package.active(ctx) is None
    driver = dxcache_dir(ctx.core)

    def work(progress):
        progress(None, None, Msg('Looking through the shader cache'))
        scan = cache_scan(folder, check=progress.check, progress=progress, judge=judge)
        size, count = walk(driver, check=progress.check) if os.path.isdir(driver) else (0, 0)
        scan["dxcache"] = {"folder": driver, "exists": os.path.isdir(driver), "bytes": size, "files": count}
        scan["id"] = secrets.token_hex(6)
        state = _st(ctx)
        with state.lock:
            state.scan = scan
        public = _public_scan(scan)
        _save(ctx, "cache", {key: value for key, value in public.items() if key != "damaged"})
        broken = public["damaged_count"]
        if judge:
            progress(None, None, tr('Damaged files: {0}.', (broken)) if broken else Msg('No damaged files.'))
        else:
            progress(None, None, tr('Counted: {0}.', (size_text(public['bytes']))))
        return public

    return _start_job(ctx, "cache-scan", work)


def start_quarantine(ctx, body: dict) -> dict:
    scan_id = common.arg_str(body, "scan", max_len=40)
    if body.get("confirm") is not True:
        raise ApiError(Msg('The move to quarantine was not confirmed.'), status=400)
    state = _st(ctx)
    with state.lock:
        scan = state.scan
    refuse_cache_moves(ctx, Msg('move cache files'), scan["folder"] if scan is not None else None)
    if scan is None or scan.get("id") != scan_id:
        raise ApiError(Msg('The list is out of date: check the cache again.'), status=409)
    if not scan["damaged"]:
        raise ApiError(Msg('No damaged files: nothing to move.'), status=409)

    def work(progress):
        folder = scan["folder"]
        now = time.time()
        still = []
        for index, item in enumerate(scan["damaged"]):
            progress(index, len(scan["damaged"]), item["rel"])
            try:   # judged again now: a file written since the scan is not moved
                info = os.stat(item["path"])
            except OSError:
                continue
            if damaged_reason(os.path.basename(item["path"]), info.st_size, info.st_mtime, now):
                still.append(item["path"])
        why = _cache_busy(ctx, folder, game_too=True)
        if why:
            raise ApiError(tr('{0} Nothing was moved.', (why)), status=409)
        # A broken file of the pipeline library takes the library's other files along: the library, its meta and
        # its name index are never parted.
        singles: list[str] = []
        groups: dict = {}
        for path in still:
            stem = library_stem(os.path.basename(path))
            if stem:
                groups.setdefault((os.path.normcase(os.path.dirname(path)), stem), set()).add(path)
            else:
                singles.append(path)
        stamp = time.strftime("%Y%m%d-%H%M%S")
        target = os.path.join(os.path.dirname(os.path.normpath(folder)), "cache-quarantine", stamp)
        moved = along = failed = 0
        stranded: list[tuple[str, str]] = []
        for key in sorted(groups):
            broken = groups[key]
            members = [path for path in library_group(next(iter(broken))) if _under(path, folder)]
            _got, bad, split = move_together([(path, os.path.join(target, os.path.relpath(path, folder)))
                                              for path in members])
            if bad or split:
                failed += bad
                stranded += split
            else:
                moved += len(members)
                along += len(members) - len(broken)
        _target, single_moved = ctx.core.quarantine(singles, folder, stamp)
        moved += single_moved
        failed += len(singles) - single_moved
        with state.lock:
            if state.scan is scan:
                state.scan = None
        text = tr('Moved to quarantine: {0}', (files_text(moved))) if moved else Msg('It turned out there was nothing to move')
        if along:
            text += tr(', of them {0} of the pipeline library — together with the damaged one', (files_text(along)))
        if failed:
            text += tr('; could not move: {0} (in use by another program?)', (files_text(failed)))
        text += "." + split_text(stranded)
        progress(None, None, text)
        ctx.changed("maintenance")
        return {"moved": moved, "along": along, "failed": failed, "stranded": len(stranded),
                "asked": len(scan["damaged"]), "target": target if moved or stranded else None, "text": text}

    return _start_job(ctx, "cache-quarantine", work)


# ---------------------------------------------------------------- logs

def list_logs(folder: str) -> list[dict]:
    """play-*.log of the logs folder and of its kept/ folder, newest first: {id, name, kept, path, bytes, modified}."""
    found = []
    for sub, kept in (("", False), ("kept", True)):
        place = os.path.join(folder, sub) if sub else folder
        try:
            listing = list(os.scandir(place))
        except OSError:
            continue
        for entry in listing:
            if not LOG_NAME.fullmatch(entry.name):
                continue
            try:
                if not entry.is_file(follow_symlinks=False):
                    continue
                info = entry.stat(follow_symlinks=False)
            except OSError:
                continue
            found.append({"id": ("kept/" if kept else "") + entry.name, "name": entry.name, "kept": kept,
                          "path": entry.path, "bytes": info.st_size, "modified": info.st_mtime})
    found.sort(key=lambda item: item["modified"], reverse=True)
    return found


def tail_lines(path: str, count: int = TAIL_LINES, max_bytes: int = TAIL_BYTES) -> dict:
    """The last `count` lines of a text file, read from its end (at most `max_bytes`), cleaned for the page."""
    with open(path, "rb") as f:
        f.seek(0, os.SEEK_END)
        size = f.tell()
        start = max(0, size - max_bytes)
        f.seek(start)
        data = f.read()
    text = data.decode("utf-8", errors="replace")
    lines = text.splitlines()
    cut = start > 0
    if cut and lines:
        lines = lines[1:]          # the first line read is likely a part of one
    more = len(lines) > count
    lines = lines[-count:] if count else []
    return {"lines": [clean_line(line) for line in lines], "bytes": size, "partial": cut or more}


def _runs(ctx) -> list[dict]:
    """The runner's run history, newest first ([] when there is none): its own GET /api/runner/history, else the
    file it keeps (runs.json)."""
    runner = ctx.module("runner")
    if runner is not None and callable(getattr(runner, "routes", None)):
        handler = _try(lambda: runner.routes(ctx).get(("GET", "/api/runner/history")))
        answer = _try(lambda: handler({"limit": "50"})) if handler is not None else None
        if isinstance(answer, dict) and isinstance(answer.get("runs"), list):
            return [entry for entry in answer["runs"] if isinstance(entry, dict)]
    history = ctx.read_json("runs", [])
    return [entry for entry in reversed(history) if isinstance(entry, dict)]


# The rule of d3d12/scripts/start-checks.ps1 Get-LeonidaLastError: a fatal message or an ERROR line, else the last
# warning that is not one of those written by the hundred in every run.
FATAL = re.compile(r"LLVM ERROR|Buffer allocation failed|0x8007000E|panicked at|0x887A0005|0x887A0006|0x887A0007"
                   r"| ERROR |unhandled exception|title aborts|title calls terminate", re.IGNORECASE)
NOISY = re.compile(r"a texture picked by index changed|a view record in the title.s heap|pipeline creation method "
                   r"that is not implemented", re.IGNORECASE)


def log_last_error(lines: list[str]) -> str:
    """The last line of a log that names an error (the start scripts' own rule); "" when there is none."""
    for line in reversed(lines):
        if FATAL.search(line):
            return clean_line(line.strip(), 300)
    for line in reversed(lines):
        if " WARN " in line.upper() and not NOISY.search(line):
            return clean_line(line.strip(), 300)
    return ""


def _scene_numbers(entry: dict) -> dict:
    scene = entry.get("scene") if isinstance(entry.get("scene"), dict) else {}
    every = entry.get("all") if isinstance(entry.get("all"), dict) else {}

    def pick(block, key):
        value = block.get(key)
        return value if isinstance(value, (int, float)) and not isinstance(value, bool) else None

    return {"fps": pick(scene, "fps_average"), "low": pick(scene, "fps_1_percent_low"),
            "scene_frames": pick(scene, "frames"), "menu_fps": pick(every, "fps_average")}


def all_logs(ctx) -> tuple[str, list[dict]]:
    """(the logs' folder, its logs) of the active runtime: a Cognac package's own (package.logs), else core's."""
    own = package.active(ctx)
    if own is not None:
        return package.places(own["root"])["logs"], package.logs(own["root"])
    folder = ctx.core.logs_dir()
    return folder, list_logs(folder)


def _session_end(folder: str) -> dict | None:
    """How a saved session of a Cognac package ended, by its run.txt: {verdict, verdict_text, tone}; None when the
    file does not say (the launch was cut off while it saved)."""
    code = _try(lambda: int(compare.tool().identity(pathlib.Path(folder)).get("exit", "")))
    if code is None:
        return None
    text = compare._exit_text(code)
    return {"verdict": text, "verdict_text": text, "tone": "ok" if code == 0 else "bad"}


def logs_list(ctx, _query: dict) -> dict:
    folder, logs = all_logs(ctx)
    runs = {}
    for entry in _runs(ctx):
        path = entry.get("log_path")
        if isinstance(path, str) and path:
            runs.setdefault(os.path.normcase(os.path.abspath(path)), entry)
    rows = []
    for item in logs:
        run = runs.get(os.path.normcase(os.path.abspath(item["path"])))
        row = {key: item[key] for key in ("id", "name", "kept", "bytes", "modified")}
        if item.get("session"):
            row["run"] = _session_end(item["session"])
        if run is not None:
            numbers = _scene_numbers(run)
            row["run"] = {"verdict": run.get("verdict"), "verdict_text": run.get("verdict_text"),
                          "tone": run.get("tone"), "profile": run.get("profile_name"), "fps": numbers["fps"],
                          "low": numbers["low"], "when": run.get("when")}
        rows.append(row)
    return {"folder": folder, "exists": os.path.isdir(folder), "logs": rows, "kept": LOGS_KEPT,
            "package": package.active(ctx) is not None}


def _log_by_id(ctx, log_id: str) -> dict:
    for item in all_logs(ctx)[1]:
        if item["id"] == log_id:
            return item
    raise ApiError(Msg('There is no such log (it may have been deleted): refresh the list.'), status=404)


def logs_tail(ctx, query: dict) -> dict:
    item = _log_by_id(ctx, common.arg_str(query, "id", max_len=120))
    count = common.arg_int(query, "lines", TAIL_LINES, lo=1, hi=TAIL_MAX_LINES)
    try:
        tail = tail_lines(item["path"], count)
    except OSError as err:
        raise ApiError(tr('The log cannot be read: {0}', (err.strerror or err)), status=500) from None
    error = log_last_error(tail["lines"])
    return {"id": item["id"], "name": item["name"], "modified": item["modified"], "bytes": tail["bytes"],
            "partial": tail["partial"], "lines": tail["lines"], "error_line": error or None}


def last_error(ctx, _query: dict) -> dict:
    """The scripts' line naming the log's last error: of this session's output, else of the last run kept."""
    lines = ctx.log_tail(2000)["lines"]
    line = ctx.core.last_error_line(lines)
    if line:
        return {"line": clean_line(line), "source": "output"}
    for entry in _runs(ctx)[:1]:
        if entry.get("error_line"):
            return {"line": clean_line(str(entry["error_line"])), "source": "history", "when": entry.get("when")}
    return {"line": None, "source": None}


# ---------------------------------------------------------------- opening folders and files

def open_thing(ctx, body: dict) -> dict:
    what = common.arg_str(body, "what", max_len=40)
    if what == "log":
        item = _log_by_id(ctx, common.arg_str(body, "id", max_len=120))
        return ctx.open_file(item["path"])
    known = folders(ctx)
    if what not in known:
        raise ApiError(Msg('The launcher does not know such a folder.'), status=404)
    path = known[what]["path"]
    if not path:
        raise ApiError(tr('{0}: no folder selected.', (known[what]['label'])), status=404)
    if not os.path.isdir(path):
        raise ApiError(tr('{0}: the folder does not exist yet ({1}).', (known[what]['label']), (path)), status=404)
    return ctx.open_folder(path)


# ---------------------------------------------------------------- builds and NVIDIA's files

def build_info(ctx, profile: str) -> dict:
    target = os.path.join(runtime_dir(ctx), "target", profile)
    exe = os.path.join(target, "leonida.exe")
    info = {"profile": profile, "exists": os.path.isfile(exe), "built": None, "bytes": None, "features": [],
            "dlss": False}
    try:
        st = os.stat(exe)
        info["built"], info["bytes"] = st.st_mtime, st.st_size
    except OSError:
        pass
    try:
        with open(os.path.join(target, "built-with.txt"), encoding="ascii", errors="replace") as f:
            words = f.read().strip()
        info["features"] = [word.strip() for word in words.split(",") if word.strip()][:12]
        info["dlss"] = "dlss" in info["features"]
    except OSError:
        pass
    return info


def cognac_build(ctx) -> dict | None:
    """The card "Runtime builds" for Cognac: the active package as it is ({name, version, build, root, exe, built,
    bytes}) and the source folder a new Cognac.exe can be built in. None when the active runtime is another
    project's checkout, whose own builds the card shows."""
    own = package.active(ctx)
    if own is None and can_build(ctx):
        return None
    return {"package": own, "sources": package.sources(ctx)}


def dlss_plan(ctx) -> dict:
    """What "Скачать файлы DLSS" fetches. NVIDIA's Streamline files serve only DLSS frame generation, which needs an
    RTX 40 or 50: on another card (an RTX 3060) the download is DLSS only (Get-NVIDIA-DLSS.cmd -NoStreamline, about
    60 MB); with such a card, or while the card is not known, DLSS and Streamline (about 70 MB, and the whole 263 MB
    Streamline archive when NVIDIA's server will not give parts of it: d3d12/scripts/get-nvidia-sdks.ps1)."""
    config = ctx.module("config")
    judge = getattr(config, "dlss_frame_generation_card", None) if config is not None else None
    card_fg = _try(lambda: judge(ctx)) if callable(judge) else None
    streamline = card_fg is not False
    return {"streamline": streamline, "card_fg": card_fg, "about_mb": 70 if streamline else 60,
            "fallback_mb": 263 if streamline else None}


def dlss_files(ctx) -> dict:
    own = package.active(ctx)
    if own is not None:
        found = package.libraries(own["root"])
        return {"present": found["dlss"]["present"], "bytes": found["dlss"]["bytes"], "amd_present": found["fsr"]["present"],
                "folder": os.path.dirname(found["dlss"]["path"]), "script": False, "plan": None, "package": True}
    path = os.path.join(runtime_dir(ctx), "nvidia-sdk", "DLSS", "lib", "Windows_x86_64", "rel", "nvngx_dlss.dll")
    try:
        size = os.path.getsize(path)
    except OSError:
        size = None
    amd = os.path.join(runtime_dir(ctx), "amd-sdk", "FidelityFX", "bin")
    amd_present = os.path.isdir(amd) and any(name.lower().endswith(".dll") for name in _listdir(amd))
    return {"present": size is not None, "bytes": size, "amd_present": amd_present,
            "script": os.path.isfile(os.path.join(runtime_dir(ctx), "Get-NVIDIA-DLSS.cmd")), "plan": dlss_plan(ctx)}


def _listdir(path: str) -> list[str]:
    try:
        return os.listdir(path)
    except OSError:
        return []


# ---------------------------------------------------------------- commands (jobs with their output on "log")

def action_command(ctx, action: str) -> list[str]:
    """The command of a tools button. ApiError when it cannot be made (no game folder, the graphics module)."""
    core = ctx.core
    own = package.active(ctx)
    if action == "dry-run" and own is not None:
        raise ApiError(Msg('The Cognac launch script has no trial mode: what a launch passes to the game is shown by the launch check on the "Settings selection" page.'),
                       status=409)
    if action == "get-dlss" and own is not None:
        raise ApiError(Msg('The DLSS files of the Cognac runtime are installed on the "Components" page.'), status=409)
    if action == "dry-run":
        config = _module(ctx, "config", Msg('Graphics'))
        return list(config.play_command(ctx)) + ["-DryRun"]
    if action == "prepare":
        config = _module(ctx, "config", Msg('Graphics'))
        return list(config.play_command(ctx, prepare_only=True))
    if not common.WINDOWS:
        raise ApiError(Msg('This command exists only on Windows (see docs/linux.md).'), status=400)
    if action == "build-cognac":
        found = package.sources(ctx)
        if not found["present"]:
            raise ApiError(tr('There are no Cognac sources here ({0}): Cognac.exe is built only in a checkout of the CognacEngine repository. A ready-made package needs no build.',
                              found["folder"]), status=409, stage="sources")
        return ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", found["script"]]
    if action in ("build", "build-play") and not can_build(ctx):
        raise ApiError(Msg('There is no Leonida checkout to build: the active runtime is not one. Choose the folder of a Leonida checkout in Settings → Runtime; its leonida.exe is built there.'),
                       status=409, stage="runtime")
    if action == "build":
        return core.tool_command("build", ctx.repo)
    if action == "build-play":
        return core.tool_command("build", ctx.repo) + ["-Profile", "play"]
    if action == "get-dlss":
        return core.tool_command("get_dlss", ctx.repo) + ([] if dlss_plan(ctx)["streamline"] else ["-NoStreamline"])
    raise ApiError(Msg('There is no such command.'), status=404)


def _shown(command: list) -> str:
    return " ".join(f'"{word}"' if " " in str(word) else str(word) for word in command)


def run_action(ctx, body: dict) -> dict:
    action = common.arg_choice(body, "action", SPAWNING)
    if action in (*BUILDS, "get-dlss") and body.get("confirm") is not True:
        raise ApiError(Msg('The command was not confirmed.'), status=400)
    if action == "prepare":
        # A warm that already works in the cache (its lock, a Shader Center job, a start's shader stages) is not
        # started a second time from here: the second would only wait on the lock and exit.
        refuse_while_preparing(ctx)
    runner = ctx.module("runner")
    if action == "prepare" and runner is not None and callable(getattr(runner, "routes", None)):
        # The runner's own -PrepareOnly start: its stages, progress and verdict on the "run" topic, as on the Play
        # page, and it refuses what it refuses (a game or a job running).
        handler = runner.routes(ctx).get(("POST", "/api/runner/play"))
        if handler is not None:
            answer = handler({"prepare_only": True}) or {}
            answer = dict(answer)
            answer["delegated"] = "runner"
            return answer
    command = action_command(ctx, action)
    if not ctx.can_run:
        answer = common.preview(command)
        answer["action"] = action
        return answer
    ctx.require_no_game({"dry-run": Msg('run a trial launch'), "prepare": Msg('prepare shaders'),
                         "build": Msg('rebuild the runtime'), "build-play": Msg('rebuild the runtime'),
                         "build-cognac": Msg('rebuild the runtime'), "get-dlss": Msg('download the DLSS files')}[action])
    other = _running(ctx, *SPAWNING)
    if other is not None:
        raise ApiError(tr('Already running: {0}. Wait for it to end or cancel it.', (other['title'])), status=409,
                       job=other["id"])
    title = JOB_TITLES[action]

    def work(progress):
        tail: list[str] = []
        found: dict = {}

        def on_line(raw: str) -> None:
            line = clean_line(raw, 4000)
            mark = ctx.core.parse_mark(line)
            if mark is None:
                ctx.log(line)
                if line.strip():
                    tail.append(line.strip())
                    del tail[:-8]
                    if not progress.cancelled and action in (*BUILDS, "get-dlss"):
                        progress(None, None, line.strip()[:160])
                return
            if "verdict" in mark:
                found["verdict"] = mark["verdict"]
            if line.strip().startswith("@leonida picture "):
                found["picture"] = mark
            step = ctx.core.progress_of(mark)
            if progress.cancelled:
                return
            if step is not None:
                done, total, left = step
                progress(done, total, ctx.core.progress_text(mark.get("stage", ""), done, total, left))
            elif mark.get("stage") in getattr(ctx.core, "STAGE_NAMES", {}):
                progress(None, None, ctx.core.STAGE_NAMES[mark["stage"]])

        ctx.log("", "> " + _shown(command))
        progress(None, None, Msg('Started: ') + title)
        code = common.run_process(ctx, command, cwd=ctx.repo, on_line=on_line, progress=progress)
        code &= 0xFFFFFFFF
        if code != 0:
            last = tr(' Last line: {0}', (tail[-1])) if tail else ""
            raise ApiError(tr('{0}: finished with code {1}.{2}', (title), (code), (last)), status=500)
        text = {"dry-run": Msg('The trial launch passed: the settings and memory check are in the output.'),
                "prepare": Msg('Shaders prepared.'), "build": Msg('Runtime built.'),
                "build-play": Msg('play runtime built.'), "get-dlss": Msg('DLSS files downloaded.'),
                "build-cognac": Msg('Cognac.exe built in the source folder; the installed runtime was not changed.')}[action]
        progress(None, None, text)
        ctx.changed("maintenance")
        return {"code": code, "action": action, "verdict": found.get("verdict"), "picture": found.get("picture"),
                "text": text}

    return _start_job(ctx, action, work, title)


# ---------------------------------------------------------------- the diagnostics report

def redact(text: str, home: str, named: list[tuple[str, str]]) -> str:
    """`text` with each path of `named` written as its label (longest first, any case, either slash) and the home
    folder as "~"; any other C:\\Users\\<name> as C:\\Users\\<пользователь>."""
    pairs = sorted(((path, label) for path, label in named if path and len(path) > 3), key=lambda p: -len(p[0]))
    if home and len(home) > 3:
        pairs.append((home, "~"))
    for path, label in pairs:
        base = path.rstrip("\\/")
        for variant in {base, base.replace("\\", "/"), base.replace("/", "\\")}:
            text = re.sub(re.escape(variant), lambda _m, label=label: label, text, flags=re.IGNORECASE)
    text = re.sub(r"(?i)\b([a-z]:[\\/](?:users|documents and settings)[\\/])([^\\/\s\"'<>:;,]+)",
                  lambda m: m.group(1) + Msg('<user>'), text)
    user = os.environ.get("USERNAME") or os.environ.get("USER") or ""
    if len(user) >= 3:
        text = re.sub(rf"(?i)(?<![\w]){re.escape(user)}(?![\w])", Msg('<user>'), text)
    return text


def _git(ctx, *args: str) -> str:
    code, out = common.quiet_run(["git", "-C", ctx.repo, *args], timeout=5.0)
    return out.strip() if code == 0 else ""


def _gb(value) -> str:
    return tr('{0} GB', (number(value, 1))) if isinstance(value, (int, float)) and not isinstance(value, bool) else "\u2014"


def _when(stamp) -> str:
    if not isinstance(stamp, (int, float)) or isinstance(stamp, bool) or stamp <= 0:
        return "\u2014"
    return time.strftime("%d.%m.%Y %H:%M", time.localtime(stamp))


def _package_lines(ctx, runtimes, own: dict) -> list[str]:
    """The report's lines of an active Cognac package: its settings as its file holds them, the command of a start, what
    the launcher warns of, and the last measured session."""
    values = _try(lambda: runtimes._ve_read(own["root"])) or {}
    lines = [tr('Settings: {0}', (", ".join(f"{key}={value}" for key, value in values.items()) or "\u2014"))]
    try:
        plan = runtimes.launch_plan(ctx)
        lines.append(Msg('Command: ') + subprocess.list2cmdline([str(word) for word in plan["argv"]]))
    except ApiError as err:
        lines.append(tr('Command: not built ({0})', (err.message)))
    except Exception as err:   # noqa: BLE001 (another agent's module)
        lines.append(tr('Command: error {0}: {1}', (type(err).__name__), (err)))
    for alert in (_try(lambda: runtimes.notices(ctx)) or {}).get("alerts") or []:
        lines.append(f"  ! {common.localize(alert.get('text'))}")
    last = _try(lambda: compare.last_session(ctx)) or {}
    world = (last.get("scenes") or {}).get("world")
    if world:
        found = world["hitches"]
        lines.append(tr('Last measured session {0}: {1} FPS, 1% low {2}, p95 {3} ms, p99 {4} ms; hitches over {5} ms: {6}',
                        (last.get('name')), (number(world['fps'], 1)), (number(world['low1'], 1)), (number(world['p95'], 1)),
                        (number(world['p99'], 1)), (number(found['limit'])), (found['count'])))
    elif last.get("found"):
        why = str(common.localize(last.get("why")) or "\u2014").rstrip(".")
        lines.append(tr('Last session {0}: not measured ({1})', (last.get('name')), (why)))
    return lines


def diagnostics_report(ctx, home: str | None = None, facts: dict | None = None) -> str:
    """The text a user copies into a bug report. No game data, no path with the user's name, no game folder."""
    core = ctx.core
    home = home if home is not None else os.path.expanduser("~")
    lines: list[str] = [tr('{0} — diagnostics report', (common.APP_NAME)), tr('Created: {0}', (_when(time.time()))), ""]
    win = platform.win32_ver() if common.WINDOWS else ()
    system = f"Windows {win[0]} ({win[1]})" if win and win[1] else platform.platform(terse=True)
    commit = _git(ctx, "rev-parse", "--short", "HEAD")
    branch = _git(ctx, "rev-parse", "--abbrev-ref", "HEAD")
    lines += [Msg('[Launcher]'),
              tr('Version: {0}; Python {1}; {2}', (common.VERSION), (platform.python_version()), (system)),
              tr('Repository: {0}', (commit or Msg('no git'))) + (f" ({branch})" if branch and branch != "HEAD" else ""),
              tr('Mode: {0}', (Msg('launching allowed') if ctx.can_run else Msg('preview (--no-run)'))), ""]
    lines.append(Msg('[Runtime]'))
    runtime_paths = []
    runtimes = ctx.module("runtimes")
    if runtimes is not None:
        listing = _try(lambda: runtimes.listing(ctx)) or {}
        known = [r for r in listing.get("runtimes") or [] if isinstance(r, dict)]
        runtime_paths = [r.get("path") or "" for r in known]
        active_one = next((r for r in known if r.get("active")), None)
        if active_one is None:
            lines.append(Msg('Active runtime: none selected'))
        else:
            sha = active_one.get("sha256") or ""
            lines.append(tr('Active runtime: {0}; {1}; version {2}; build {3}; commit {4}; SHA-256 {5}',
                            active_one.get("kind") or "—", active_one.get("status_text") or "—",
                            active_one.get("version") or "—", active_one.get("build") or "—",
                            active_one.get("commit") or "—", sha[:16] or "—"))
            for problem in active_one.get("problems") or []:
                lines.append(f"  ! {problem.get('text')}")
            for limit in active_one.get("limits") or []:
                lines.append(f"  - {limit}")
        counts = {s: sum(1 for r in known if r.get("status") == s) for s in ("supported", "partial", "unsupported")}
        lines.append(tr('Runtimes known: {0} (supported {1}, partially {2}, unsupported {3})', len(known),
                        counts["supported"], counts["partial"], counts["unsupported"]))
    own = package.active(ctx)
    for profile in ("diag", "play") if own is None else ():
        info = build_info(ctx, profile)
        if info["exists"]:
            lines.append(tr('{0}: leonida.exe built {1}, {2}; features: {3}', (profile), (_when(info['built'])), (size_text(info['bytes'])), (', '.join(info['features']) or Msg('not recorded'))))
        else:
            lines.append(tr('{0}: not built', (profile)))
    if own is not None:
        runtime_paths.append(own["root"])
        lines.append(tr('Cognac.exe: built {0}, {1}', (_when(own['built'])), (size_text(own['bytes']))))
    dlss = dlss_files(ctx)
    lines.append("DLSS: " + (tr('nvngx_dlss.dll present ({0})', (size_text(dlss['bytes']))) if dlss["present"]
                             else Msg('no nvngx_dlss.dll (the "Components" page)') if own is not None
                             else Msg('no NVIDIA files (Get-NVIDIA-DLSS.cmd)')))
    lines.append("FidelityFX (AMD): " + (Msg('files present') if dlss["amd_present"] else Msg('no files')))
    found = _try(lambda: manifest(ctx))
    lines.append(tr('Package manifest: {0} ({1} files)', (found['file']), (len(found['files']))) if found else Msg('Manifest: none'))
    lines.append("")

    hardware = ctx.module("hardware")
    if facts is None and hardware is not None:
        facts = _try(lambda: hardware.facts(ctx))
    lines.append(Msg('[Computer]'))
    if isinstance(facts, dict):
        card = core.main_card(facts)
        driver = core.nvidia_driver(str(card.get("driver", ""))) if card.get("driver") else "\u2014"
        lines += [tr('Processor: {0} ({1} cores, {2} threads)', (facts.get('cpu') or '—'), (facts.get('cores') or '—'), (facts.get('threads') or '—')),
                  tr('Graphics card: {0}, driver {1}, video memory {2}', (card.get('name') or '—'), (driver), (_gb(facts.get('vram_gb')))),
                  tr('RAM: {0}; commit limit: {1}; page file ', (_gb(facts.get('ram_gb'))), (_gb(facts.get('commit_limit_gb'))))
                  + (Msg('system-managed') if facts.get("page_auto") else Msg('set by hand')) + ": "
                  + (", ".join(f"{p.get('path')} {_gb(p.get('gb'))}" for p in facts.get("page_files", [])
                               if isinstance(p, dict)) or "—")]
        drives = [d for d in facts.get("drives", []) if isinstance(d, dict)]
        if drives:
            lines.append(Msg('Drives: ') + "; ".join(tr('{0} {1} free of {2}', (d.get('drive')), (_gb(d.get('free_gb'))), (_gb(d.get('gb')))) for d in drives))
    else:
        lines.append(Msg('System information was not received.'))
    memory = common.memory_status()
    if memory:
        lines.append(tr('Memory now: RAM free {0} of {1}; committable memory free {2} of {3}', (size_text(memory['ram_free_mb'] * 1048576)), (size_text(memory['ram_total_mb'] * 1048576)), (size_text(memory['commit_free_mb'] * 1048576)), (size_text(memory['commit_limit_mb'] * 1048576))))
    lines.append("")

    lines.append(Msg('[Profile and launch command]'))
    config = ctx.module("config")
    describe = None
    if own is not None:
        lines += _package_lines(ctx, runtimes, own)
    elif config is None:
        lines.append(tr('The "Graphics" section did not load: {0}', (ctx.module_errors.get('config', Msg('not loaded')))))
    else:
        try:
            describe = config.describe(ctx)
        except ApiError as err:
            lines.append(tr('Settings description: {0}', (err.message)))
        except Exception as err:   # noqa: BLE001 (another agent's module)
            lines.append(tr('Settings description: error {0}: {1}', (type(err).__name__), (err)))
        if isinstance(describe, dict):
            res = lambda pair: "×".join(str(v) for v in pair) if isinstance(pair, (list, tuple)) else "—"  # noqa: E731
            sharpen = describe.get("sharpen")
            sharpen = number(sharpen, 2).rstrip("0").rstrip(",") if isinstance(sharpen, (int, float)) \
                and not isinstance(sharpen, bool) else "—"
            lines.append(tr('Profile: {0} ({1}); {2}; upscaler {3}; output {4}, render {5}; frame limit {6}; sharpness {7}; game settings set {8}; {9}; ray tracing {10}; {11}', (describe.get('profile_name') or '—'), (describe.get('profile_id') or '—'), (describe.get('console') or '—'), (describe.get('upscaler') or '—'), (res(describe.get('output'))), (res(describe.get('render'))), (describe.get('fps_cap') if describe.get('fps_cap') else Msg('no')), (sharpen), (describe.get('title_graphics') or '—'), (describe.get('anisotropy_text') or Msg('anisotropy —')), (Msg('on', 1) if describe.get('ray_tracing') else Msg('off', 1)), (Msg('fullscreen') if describe.get('fullscreen') else Msg('windowed'))))
            for warning in describe.get("warnings") or []:
                lines.append(f"  ! {warning}")
        try:
            command = config.play_command(ctx)
            lines.append(Msg('Command: ') + subprocess.list2cmdline([str(word) for word in command]))
        except ApiError as err:
            lines.append(tr('Command: not built ({0})', (err.message)))
        except Exception as err:   # noqa: BLE001
            lines.append(tr('Command: error {0}: {1}', (type(err).__name__), (err)))
    if hardware is not None and isinstance(describe, dict):
        warnings = _try(lambda: hardware.warnings(ctx, describe.get("console") or "series-s"), [])
        for warning in warnings or []:
            if str(warning).startswith(PRIVATE_WARNINGS):
                continue        # (which programs run on this PC is nobody else's business)
            lines.append(f"  ! {warning}")
    lines.append("")

    lines.append(Msg('[Last launches]'))
    runs = _runs(ctx)[:5]
    if not runs:
        lines.append(Msg('There have been no launches from this launcher yet.'))
    for entry in runs:
        numbers = _scene_numbers(entry)
        fps = (tr('scene {0} FPS', (number(numbers['fps'], 1)))
               + (tr(', 1 % worst frames {0}', (number(numbers['low'], 1))) if numbers["low"] is not None else "")
               if numbers["fps"] is not None and numbers["scene_frames"] else Msg('scene not measured'))
        lines.append(f"{_when(entry.get('when'))} — {entry.get('verdict') or '—'} — "
                     f"{entry.get('profile_name') or '—'} — {fps}")
        if entry.get("error_line"):
            lines.append(f"  {clean_line(str(entry['error_line']), 300)}")
    error = core.last_error_line(ctx.log_tail(2000)["lines"])
    if error:
        lines.append(tr('Last error in the output: {0}', (clean_line(error, 300))))
    settings = ctx.settings()
    named = [(settings.get("game_dir", "").strip(), Msg('<game folder>')),
             (_try(ctx.data_root, ""), Msg('<data folder>')),
             (_try(ctx.mods_dir, ""), Msg('<mods folder>')),
             (ctx.settings_dir, Msg('<launcher settings>'))]
    for path in runtime_paths:
        # a runtime executable stands for itself by its name; a runtime folder (a checkout) by a label
        if path and os.path.isfile(path):
            named.append((os.path.dirname(path), Msg('<runtime folder>')))
        elif path:
            named.append((path, Msg('<runtime folder>')))
    app_root = getattr(ctx, "app_root", None)
    if app_root:
        named.append((app_root, Msg('<launcher folder>')))
    return redact("\n".join(lines) + "\n", home, named)


def start_report(ctx, _body: dict) -> dict:
    def work(progress):
        progress(None, None, Msg('Collecting information', 1))
        facts = None
        hardware = ctx.module("hardware")
        if hardware is not None:
            facts = _try(lambda: hardware.facts(ctx))
        if facts is None:
            progress(None, None, Msg('Querying the system (PowerShell, a few seconds)'))
            facts = _try(ctx.core.read_facts)
        text = diagnostics_report(ctx, facts=facts)
        report = {"text": text, "at": time.time()}
        state = _st(ctx)
        with state.lock:
            state.report = report
        progress(None, None, Msg('The report is ready.'))
        return report

    return _start_job(ctx, "report", work)


def save_report(ctx, _body: dict) -> dict:
    state = _st(ctx)
    with state.lock:
        report = state.report
    if report is None:
        raise ApiError(Msg('Build the report first.'), status=409)
    name = "cognac-diagnostics-" + time.strftime("%Y%m%d-%H%M", time.localtime(report["at"])) + ".txt"
    path = ctx.pick_file(Msg('Save report'), os.path.expanduser("~"), ((Msg('Text'), "*.txt"),), save=True, name=name)
    if not path:
        return {"saved": None}
    try:
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            f.write(report["text"])
    except OSError as err:
        raise ApiError(tr('The report was not saved: {0}', (err.strerror or err)), status=500) from None
    return {"saved": path}


# ---------------------------------------------------------------- resets

def _settings_files(ctx) -> list[str]:
    """The launcher's own cognac/*.json: what a reset backs up and removes (not the run history, not the first
    launcher's launcher.json, not this module's own results)."""
    keep = {name + ".json" for name in HISTORY_FILES} | {"launcher.json", STATE_FILE + ".json"}
    names = []
    for name in _listdir(ctx.settings_dir):
        path = os.path.join(ctx.settings_dir, name)
        if name.lower().endswith(".json") and name.lower() not in keep and os.path.isfile(path):
            names.append(name)
    return sorted(names)


def reset_preview(ctx, _query: dict) -> dict:
    return {"folder": ctx.settings_dir, "files": _settings_files(ctx),
            "kept": [name + ".json" for name in HISTORY_FILES if os.path.isfile(
                os.path.join(ctx.settings_dir, name + ".json"))]}


def reset_settings(ctx, body: dict) -> dict:
    if body.get("confirm") is not True:
        raise ApiError(Msg('The reset was not confirmed.'), status=400)
    ctx.require_no_game(Msg('reset the launcher settings'))
    names = _settings_files(ctx)
    if not names:
        return {"removed": [], "backup": None, "text": Msg('Nothing to reset: the launcher settings have not been written yet.')}
    backup = os.path.join(ctx.settings_dir, "backup-" + time.strftime("%Y%m%d-%H%M%S"))
    os.makedirs(backup, exist_ok=True)
    for name in names:
        shutil.copy2(os.path.join(ctx.settings_dir, name), os.path.join(backup, name))
    removed = []
    for name in names:
        try:
            os.remove(os.path.join(ctx.settings_dir, name))
            removed.append(name)
        except OSError:
            continue
    ctx.changed()
    return {"removed": removed, "backup": backup,
            "text": tr('Reset: {0}. Copy: {1}.', (files_text(len(removed))), (os.path.basename(backup)))}


def reset_title_graphics(ctx, body: dict) -> dict:
    """The next start writes the title's graphics file back to its first values: -TitleGraphics original with
    nothing written over it (config.restore_title_file: the anisotropy and the single keys "Как в наборе", no motion
    blur). A graphics module without that function gets only the set, and the answer says what is still written."""
    if body.get("confirm") is not True:
        raise ApiError(Msg('The action was not confirmed.'), status=400)
    if package.active(ctx) is not None:
        raise ApiError(Msg("A Cognac launch writes the game's graphics settings itself, from its profile: choose the profile on the \"Graphics\" page."),
                       status=409)
    config = _module(ctx, "config", Msg('Graphics'))
    whole = getattr(config, "restore_title_file", None)
    setter = getattr(config, "set_option", None)
    if callable(whole):                        # config.restore_title_file(ctx): the set and every key over it
        answer = whole(ctx)
    elif callable(setter):                     # config.set_option(ctx, option_id, value): validated, saved
        answer = setter(ctx, "title_graphics", "original")
    else:                                      # its route, when only that is there
        route = config.routes(ctx).get(("POST", "/api/config/option")) \
            if callable(getattr(config, "routes", None)) else None
        if route is None:
            raise ApiError(Msg('The "Graphics" section cannot change the game settings set.'), status=501)
        answer = route({"id": "title_graphics", "value": "original"})
    ctx.changed("config")
    profile = answer.get("profile") if isinstance(answer, dict) else None
    custom = profile == "custom" or (isinstance(profile, dict) and profile.get("id") == "custom")
    if callable(whole):
        text = Msg("On the next launch the game's graphics settings file will return to its first values.")
    else:
        text = (Msg('The "Original game file" set is selected. Anisotropy and individual switches chosen on the "Graphics" page will still be written on top.'))
    if custom:
        text += Msg(' The profile became "Custom settings".')
    return {"done": True, "text": text, "custom": custom, "whole": callable(whole)}


# ---------------------------------------------------------------- storage

def fixed_drives() -> list[str]:
    """The roots of the PC's fixed drives ("C:\\", "D:\\"); ["/"] where there are no drive letters."""
    if not common.WINDOWS:
        return ["/"]
    try:
        from ctypes import wintypes
        kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel32.GetLogicalDrives.restype = wintypes.DWORD
        kernel32.GetDriveTypeW.argtypes = [wintypes.LPCWSTR]
        kernel32.GetDriveTypeW.restype = wintypes.UINT
        mask = kernel32.GetLogicalDrives()
        return [f"{chr(65 + i)}:\\" for i in range(26)
                if mask & (1 << i) and kernel32.GetDriveTypeW(f"{chr(65 + i)}:\\") == 3]   # DRIVE_FIXED
    except (OSError, AttributeError):
        return []


def _drive(path: str) -> str:
    if not path:
        return ""
    drive = os.path.splitdrive(os.path.abspath(path))[0]
    return (drive.upper() + "\\") if drive else "/"


def disks(ctx) -> list[dict]:
    roles: dict = {}
    own = package.active(ctx)
    places = ((ctx.data_root(), Msg('cache and saves')), (ctx.core.local_data_dir(), Msg('logs and driver cache')),
              (ctx.repo, Msg('runtime'))) if own is None else (
        (own["root"], Msg('Cognac: cache, saves and logs')), (ctx.core.local_data_dir(), Msg('driver cache')))
    for path, role in ((ctx.game_dir(), Msg('game')), *places):
        drive = _drive(path)
        if drive:
            roles.setdefault(drive, [])
            if role not in roles[drive]:
                roles[drive].append(role)
    found = []
    for root in sorted(set(fixed_drives()) | set(roles)):
        try:
            usage = shutil.disk_usage(root)
        except OSError:
            continue
        found.append({"drive": root.rstrip("\\") or root, "total": usage.total, "free": usage.free,
                      "used": usage.total - usage.free, "roles": roles.get(root, [])})
    return found


# What takes room, by kind, in the order of the storage page: a scan of the other project's runtime, and one of a Cognac
# package. maintenance.json keeps the counted kinds, and a text read from a file is plain English: storage_info names
# them from here again, so that the page has them in its language.
KIND_LABELS = {
    "game": Msg('Game'), "runtime": Msg('Cognac files'), "cache": Msg('Shader cache'), "saves": Msg('Saves'),
    "save_backups": Msg('Save copies'), "quarantine": Msg('Cache quarantine'), "data_other": Msg('Other data'),
    "logs": Msg('Logs'), "mods": Msg('Mods'), "former": Msg('Runtime copies'), "captures": Msg('Frame captures'),
    "screenshots": Msg('Screenshots'), "dxcache": Msg('NVIDIA driver cache'), "builds": Msg('Runtime builds'),
    "other": Msg('Another runtime'),
}


def storage_info(ctx, _query: dict) -> dict:
    """The cheap part of the storage page: drives, the folders with their paths, the last counted sizes."""
    known = folders(ctx)
    saved = _saved(ctx)
    sizes = saved.get("storage") if isinstance(saved.get("storage"), dict) else None
    rows = []
    for key, entry in known.items():
        path = entry["path"]
        row = {"id": key, "label": entry["label"], "hint": entry["hint"], "path": path,
               "exists": bool(path) and os.path.isdir(path)}
        if sizes and isinstance(sizes.get("folders"), dict) and isinstance(sizes["folders"].get(key), dict):
            measured = sizes["folders"][key]
            if measured.get("path") == path:
                row["bytes"], row["files"] = measured.get("bytes"), measured.get("files")
        rows.append(row)
    own = package.active(ctx)
    if sizes and sizes.get("package") != (own["root"] if own is not None else None):
        sizes = None            # counted while another runtime was the active one: its kinds are not these
    if sizes and isinstance(sizes.get("kinds"), list):
        sizes = {**sizes, "kinds": [{**kind, "label": KIND_LABELS.get(kind.get("id"), kind.get("label"))}
                                    for kind in sizes["kinds"] if isinstance(kind, dict)]}
    return {"disks": disks(ctx), "folders": rows, "scan": sizes, "can_run": ctx.can_run,
            "package": own is not None, "cleanups": cleanups_of(ctx),
            "running": _running(ctx, "storage-scan", "cleanup")}


def _game_size(ctx, game: str, force: bool, progress) -> dict | None:
    """The game folder's size and file count: counted once, then taken from maintenance.json while the folder's
    modified time is the same."""
    if not game or not os.path.isdir(game):
        return None
    mtime = os.stat(game).st_mtime_ns
    cached = _saved(ctx).get("game_size")
    if not force and isinstance(cached, dict) and cached.get("path") == game and cached.get("mtime") == mtime:
        return dict(cached, cached=True)
    progress(None, None, Msg('Counting the game folder'))
    size, count = walk(game, check=progress.check)
    result = {"path": game, "mtime": mtime, "bytes": size, "files": count, "at": time.time()}
    _save(ctx, "game_size", result)
    return dict(result, cached=False)


def package_scan(ctx, own: dict, force: bool, progress) -> dict:
    """storage_scan of an active Cognac package: its own folders, the rest of it (the program, its libraries and
    profiles), and what another runtime left in core's folders."""
    known = {key: entry["path"] for key, entry in folders(ctx).items()}
    sizes: dict = {}

    def count(key: str, label, path: str | None, skip: tuple = ()) -> None:
        if path and os.path.isdir(path):
            progress(None, None, tr('Counting {0}', (label)))
            sizes[key] = walk(path, check=progress.check, skip=skip)

    inside = tuple(known[key] for key in ("data", "cache", "logs", "mods", "former"))
    count("runtime", Msg('the Cognac files'), own["root"], inside)
    for key, label in (("cache", Msg('the shader cache')), ("saves", Msg('the saves')), ("save_backups", Msg('the save backups')),
                       ("logs", Msg('logs')), ("mods", Msg('the mods')), ("former", Msg('the runtime copies')),
                       ("dxcache", Msg('the driver cache')), ("settings", Msg('settings'))):
        count(key, label, known[key])
    count("data_other", Msg('the other data'), known["data"], (known["saves"], known["save_backups"]))
    for key, label in (("other_data", Msg('the data of another runtime')), ("other_logs", Msg('logs')), ("captures", Msg('captures'))):
        count(key, label, known.get(key))
    game = _game_size(ctx, known["game"], force, progress)
    found = {key: {"path": known[key], "bytes": size, "files": files} for key, (size, files) in sizes.items()
             if key not in ("runtime", "data_other")}
    for key, parts in (("data", ("data_other", "saves", "save_backups")),
                       ("runtime", ("runtime", "cache", "logs", "mods", "former", "data_other", "saves", "save_backups"))):
        there = [sizes[part] for part in parts if part in sizes]
        if os.path.isdir(known[key]):
            found[key] = {"path": known[key], "bytes": sum(size for size, _files in there),
                          "files": sum(files for _size, files in there)}
    if game is not None:
        found["game"] = {"path": game["path"], "bytes": game["bytes"], "files": game["files"], "cached": game["cached"]}
        sizes["game"] = (game["bytes"], game["files"])
    others = [sizes.pop(key) for key in ("other_data", "other_logs", "captures") if key in sizes]
    if others:
        sizes["other"] = (sum(size for size, _files in others), sum(files for _size, files in others))
    kinds = [{"id": key, "label": label, "bytes": sizes[key][0], "files": sizes[key][1]}
             for key, label in KIND_LABELS.items() if key in sizes]
    return {"at": time.time(), "kinds": kinds, "folders": found, "total": sum(kind["bytes"] for kind in kinds),
            "package": own["root"]}


def storage_scan(ctx, force: bool, progress) -> dict:
    """What takes room, by kind (the stacked bar) and by folder (the table)."""
    own = package.active(ctx)
    if own is not None:
        return package_scan(ctx, own, force, progress)
    known = folders(ctx)
    data = known["data"]["path"]
    parts = {key: {"bytes": 0, "files": 0} for key in ("cache", "saves", "save_backups", "quarantine", "data_other")}
    prefixes = []
    for key in ("cache", "saves", "save_backups", "quarantine"):
        rel = os.path.relpath(known[key]["path"], data) if data else ""
        prefixes.append((os.path.normcase(rel) + os.sep, key))
    base = os.path.normcase(os.path.abspath(data)) if data else ""

    def each(entry, info):
        rel = os.path.relpath(os.path.normcase(os.path.abspath(entry.path)), base)
        key = next((name for prefix, name in prefixes if rel.startswith(prefix)), "data_other")
        parts[key]["bytes"] += info.st_size
        parts[key]["files"] += 1

    folders_found: dict = {}
    if data and os.path.isdir(data):
        progress(None, None, Msg('Counting the data folder'))
        size, count = walk(data, each, progress.check)
        folders_found["data"] = {"path": data, "bytes": size, "files": count}
        for key in ("cache", "saves", "save_backups", "quarantine"):
            folders_found[key] = {"path": known[key]["path"], **parts[key]}
    game = _game_size(ctx, known["game"]["path"], force, progress)
    if game is not None:
        folders_found["game"] = {"path": game["path"], "bytes": game["bytes"], "files": game["files"],
                                 "cached": game["cached"]}
    screenshots = known["screenshots"]["path"]
    for key, label in (("logs", Msg('logs')), ("captures", Msg('captures')), ("screenshots", Msg('screenshots')),
                       ("dxcache", Msg('the driver cache')), ("builds", Msg('runtime builds')), ("settings", Msg('settings'))):
        path = known[key]["path"]
        if not path or not os.path.isdir(path):
            continue
        progress(None, None, tr('Counting {0}', (label)))
        skip = (screenshots,) if key == "builds" else ()
        size, count = walk(path, check=progress.check, skip=skip)
        folders_found[key] = {"path": path, "bytes": size, "files": count}
    kinds = []
    for key, label in KIND_LABELS.items():
        if key == "data_other":
            amount = parts["data_other"] if "data" in folders_found else None
        else:
            amount = folders_found.get(key)
        if amount is not None:
            kinds.append({"id": key, "label": label, "bytes": amount["bytes"], "files": amount["files"]})
    return {"at": time.time(), "kinds": kinds, "folders": folders_found,
            "total": sum(kind["bytes"] for kind in kinds)}


def start_storage_scan(ctx, body: dict) -> dict:
    force = common.arg_bool(body, "force", False)

    def work(progress):
        result = storage_scan(ctx, force, progress)
        _save(ctx, "storage", result)
        progress(None, None, tr('Counted: {0}.', (size_text(result['total']))))
        return result

    return _start_job(ctx, "storage-scan", work)


# ---------------------------------------------------------------- clean-ups (a plan shown first, then carried out)

def _is_link(path: str) -> bool:
    """A symbolic link or an NTFS junction (a mount point): a clean-up never goes through one, and never lists it
    (os.path.islink is False for a junction, os.walk goes into one)."""
    try:
        if os.path.islink(path):
            return True
        isjunction = getattr(os.path, "isjunction", None)     # Python 3.12+
        return bool(isjunction and isjunction(path))
    except OSError:
        return True     # what cannot be asked is not deleted


def _entry_size(path: str) -> int:
    if _is_link(path):
        return 0
    if os.path.isdir(path):
        return walk(path)[0]
    try:
        return os.path.getsize(path)
    except OSError:
        return 0


def plan_items(ctx, kind: str, days: int, now: float | None = None) -> tuple[str, list[dict]]:
    """(folder, [{name, path, bytes, folder?}]) of what a clean-up of `kind` removes. Nothing here is a save, the
    game folder or the shader cache, except "shader-cache", which is the cache itself."""
    now = time.time() if now is None else now
    core = ctx.core
    items: list[dict] = []
    if kind == "logs":
        folder = core.logs_dir()
        logs = [item for item in list_logs(folder) if not item["kept"]]
        for item in logs[LOGS_KEPT:]:
            items.append({"name": item["name"], "path": item["path"], "bytes": item["bytes"]})
        measures = []
        for name in _listdir(folder):
            path = os.path.join(folder, name)
            if MEASURE_NAME.fullmatch(name) and os.path.isdir(path) and not _is_link(path):
                try:
                    measures.append((os.path.getmtime(path), name, path))
                except OSError:
                    continue
        for _mtime, name, path in sorted(measures, reverse=True)[LOGS_KEPT:]:
            items.append({"name": name + os.sep, "path": path, "bytes": _entry_size(path), "folder": True})
        return folder, items
    if kind == "quarantine":
        folder = os.path.join(ctx.data_root(), "cache-quarantine")
        for name in sorted(_listdir(folder)):
            path = os.path.join(folder, name)
            if _is_link(path):
                continue
            items.append({"name": name + (os.sep if os.path.isdir(path) else ""), "path": path,
                          "bytes": _entry_size(path), "folder": os.path.isdir(path)})
        return folder, items
    if kind == "captures":
        folder = core.captures_dir()
        limit = now - days * 86400

        def each(entry, info):
            if info.st_mtime < limit:
                items.append({"name": os.path.relpath(entry.path, folder), "path": entry.path,
                              "bytes": info.st_size})

        if os.path.isdir(folder):
            walk(folder, each)
        items.sort(key=lambda item: item["name"])
        return folder, items
    if kind == "shader-cache":
        folder = core.cache_dir(ctx.settings())
        for name in sorted(_listdir(folder)):
            path = os.path.join(folder, name)
            if _is_link(path):
                continue
            if name.lower() == "pipelines" and os.path.isdir(path):
                # The lists of what the game draws with stay: only a run of the game writes them again, and without
                # them the precompile has nothing to make, so every pipeline is compiled in the game (a clean-up of
                # 2026-12-02 07:26 took them along; the next starts were black for minutes). The library and its
                # sidecars are one item: they move together or not at all.
                groups: dict = {}
                for inner in sorted(_listdir(path)):
                    inner_path = os.path.join(path, inner)
                    if _is_link(inner_path) or pipelines_kept(inner, inner_path):
                        continue
                    stem = library_stem(inner) if os.path.isfile(inner_path) else ""
                    if stem:
                        groups.setdefault(stem, []).append(inner_path)
                        continue
                    items.append({"name": os.path.join(name, inner) + (os.sep if os.path.isdir(inner_path) else ""),
                                  "path": inner_path, "bytes": _entry_size(inner_path),
                                  "folder": os.path.isdir(inner_path)})
                for stem in sorted(groups):
                    members = groups[stem]
                    lead = next((p for p in members if p.lower().endswith(".bin")), members[0])
                    items.append({"name": os.path.join(name, os.path.basename(lead)), "path": lead,
                                  "members": members, "bytes": sum(_entry_size(p) for p in members),
                                  "folder": False})
                continue
            items.append({"name": name + (os.sep if os.path.isdir(path) else ""), "path": path,
                          "bytes": _entry_size(path), "folder": os.path.isdir(path)})
        return folder, items
    raise ApiError(Msg('There is no such cleanup.'), status=404)


# In <cache>\pipelines: what the game was seen to draw with and the title's shaders those pipelines need (the
# precompile's input), what each profile used (used-pipelines.tsv) and how long each make took on this driver
# (warm-times.tsv): records only runs and warms write, not compiled code. "Clear the shader cache" keeps them, with
# the .bak of each (the previous generation, early-pipelines.txt.bak), the per-run ledgers (runs\<stamp>-made.tsv,
# which name what the game had to compile) and the warm's lock.
PIPELINE_LISTS_KEPT = frozenset({
    "known-pipelines.bin", "known-shaders.bin", "early-pipelines.txt", "slow-pipelines.txt", "warm-bad.txt",
    "static-samplers.txt", "used-pipelines.tsv", "warm-times.tsv",
})
PIPELINE_FOLDERS_KEPT = frozenset({"runs"})


def pipelines_kept(name: str, path: str | None = None) -> bool:
    """Whether an entry of <cache>\\pipelines stays on a clean-up of the shader cache (`path` tells a folder)."""
    lower = name.lower()
    if lower in PIPELINE_LISTS_KEPT or lower in LOCK_NAMES:
        return True
    if lower.endswith(".bak") and lower[:-4] in PIPELINE_LISTS_KEPT:
        return True
    return lower in PIPELINE_FOLDERS_KEPT and (path is None or os.path.isdir(path))


def kept_entries(folder: str) -> list[str]:
    """The entries of <cache>\\pipelines a clean-up of the shader cache leaves (pipelines_kept), as "pipelines\\x"."""
    place = os.path.join(folder, "pipelines")
    return [os.path.join("pipelines", name) + (os.sep if os.path.isdir(os.path.join(place, name)) else "")
            for name in sorted(_listdir(place)) if pipelines_kept(name, os.path.join(place, name))]

CLEANUPS = {
    "logs": Msg('Old logs'),
    "quarantine": Msg('Cache quarantine'),
    "captures": Msg('Old frame captures'),
    "shader-cache": Msg('Shader cache'),
}


def cleanups_of(ctx) -> list[str]:
    """The clean-ups the storage page offers: all of them for the other project's runtime. A Cognac package's cache,
    saves, logs and saved sessions are not cleaned by the launcher: with one active, only those whose folder another
    runtime left on this PC."""
    if package.active(ctx) is None:
        return list(CLEANUPS)
    core = ctx.core
    places = {"logs": core.logs_dir(), "quarantine": os.path.join(ctx.data_root(), "cache-quarantine"),
              "captures": core.captures_dir(), "shader-cache": core.cache_dir(ctx.settings())}
    return [kind for kind in CLEANUPS if os.path.isdir(places[kind])]


# The clean-ups a preparation of the shaders refuses: the cache itself, and its quarantine (a repair of the cache
# moves damaged files into it while it runs).
CACHE_KINDS = ("shader-cache", "quarantine")


def cleanup_plan(ctx, query: dict) -> dict:
    kind = common.arg_choice(query, "kind", tuple(CLEANUPS))
    days = common.arg_int(query, "days", 30, lo=1, hi=3650)
    folder, items = plan_items(ctx, kind, days)
    plan_id = secrets.token_hex(6)
    state = _st(ctx)
    now = time.time()
    with state.lock:
        state.plans = {key: plan for key, plan in state.plans.items() if now - plan["at"] < PLAN_TTL}
        state.plans[plan_id] = {"kind": kind, "days": days, "folder": folder, "items": items, "at": now}
    total = sum(item["bytes"] for item in items)
    folders_count = sum(1 for item in items if item.get("folder"))
    files_count = sum(len(item.get("members") or [None]) for item in items if not item.get("folder"))
    busy = preparation(ctx) if kind in CACHE_KINDS else None

    def public(item: dict) -> dict:
        entry = {"name": item["name"], "bytes": item["bytes"], "folder": bool(item.get("folder"))}
        if item.get("members"):
            entry["members"] = [os.path.basename(path) for path in item["members"]]
        return entry

    return {"plan": plan_id, "kind": kind, "title": CLEANUPS[kind], "days": days, "folder": folder,
            "count": len(items), "bytes": total, "folders": folders_count, "files": files_count,
            "items": [public(item) for item in items[:400]],
            "kept": LOGS_KEPT if kind == "logs" else None,
            "keeps": kept_entries(folder) if kind == "shader-cache" else [],
            "aside": kind == "shader-cache",
            "blocked": busy["why"] if busy else None,
            "cost": REBUILD_COST if kind == "shader-cache" else None}


def _unlink_link(path: str) -> None:
    """Removes a symbolic link or a junction itself (never what it points at): os.unlink takes a file link and,
    on Windows, a directory link or junction; os.rmdir is the other way to take the reparse point away."""
    try:
        os.unlink(path)
    except OSError:
        os.rmdir(path)


def _remove(path: str, check=None) -> tuple[int, int]:
    """Deletes a file or a folder with what is in it: (bytes freed, entries that could not be removed). A symbolic
    link or a junction, here or anywhere below, is removed as the link itself: what it points at is never entered or
    deleted (os.walk would go into a junction, and os.path.islink does not see one). check() (a job's
    progress.check) is called once a folder."""
    if _is_link(path):
        try:
            _unlink_link(path)
            return 0, 0
        except OSError:
            return 0, 1
    if not os.path.isdir(path):
        try:
            size = os.path.getsize(path)
            os.remove(path)
            return size, 0
        except OSError:
            return 0, 1
    freed = failed = 0
    found = [path]              # the folders, each after the one it is in
    stack = [path]
    while stack:
        current = stack.pop()
        if check is not None:
            check()
        try:
            with os.scandir(current) as listing:
                entries = list(listing)
        except OSError:
            failed += 1
            continue
        for entry in entries:
            try:
                link = entry.is_symlink() or (hasattr(entry, "is_junction") and entry.is_junction())
                folder = not link and entry.is_dir(follow_symlinks=False)
            except OSError:
                failed += 1
                continue
            if link:
                try:
                    _unlink_link(entry.path)
                except OSError:
                    failed += 1
            elif folder:
                found.append(entry.path)
                stack.append(entry.path)
            else:
                try:
                    size = entry.stat(follow_symlinks=False).st_size
                    os.remove(entry.path)
                    freed += size
                except OSError:
                    failed += 1
    for folder in reversed(found):      # the deepest first
        try:
            os.rmdir(folder)
        except OSError:
            failed += 1 if os.path.lexists(folder) else 0
    return freed, failed


def _set_aside(path: str, to: str) -> tuple[int, int]:
    """Moves a file or a folder to `to` (made with its parents): (bytes moved, entries that could not be moved). A
    rename where both are on one disk, else a copy and a delete. A link is moved as the link itself."""
    size = _entry_size(path)
    try:
        os.makedirs(os.path.dirname(to), exist_ok=True)
        try:
            os.replace(path, to)
        except OSError:
            shutil.move(path, to)
        return size, 0
    except OSError:
        return 0, 1


def _under(path: str, folder: str) -> bool:
    """Whether `path` lies inside `folder` (and is not the folder itself): by the text of the paths, and again by
    where they really are (os.path.realpath), so that nothing reached through a link or junction counts as inside."""
    def inside(a: str, b: str) -> bool:
        try:
            a, b = os.path.normcase(a), os.path.normcase(b)
            return os.path.commonpath([a, b]) == b and a != b
        except ValueError:
            return False
    try:
        real_path, real_folder = os.path.realpath(path), os.path.realpath(folder)
    except (OSError, ValueError):
        return False
    return inside(os.path.abspath(path), os.path.abspath(folder)) and inside(real_path, real_folder)


def run_cleanup(ctx, body: dict) -> dict:
    plan_id = common.arg_str(body, "plan", max_len=40)
    if body.get("confirm") is not True:
        raise ApiError(Msg('The cleanup was not confirmed.'), status=400)
    state = _st(ctx)
    with state.lock:
        plan = state.plans.get(plan_id)
    if plan is None or time.time() - plan["at"] > PLAN_TTL:
        raise ApiError(Msg('The list is out of date: open the cleanup again.'), status=409)
    cache = cache_folder(ctx)
    if plan["kind"] == "shader-cache":
        refuse_cache_moves(ctx, Msg('clear the shader cache'), plan["folder"])
    elif plan["kind"] in CACHE_KINDS:
        refuse_while_preparing(ctx, cache)
    if not plan["items"]:
        raise ApiError(Msg('Nothing to delete.'), status=409)

    # The shader cache goes to the cache's quarantine, not to nothing: a start of the same day brings it back by
    # moving the folder back, and "Карантин кэша" deletes it for good.
    aside = None
    if plan["kind"] == "shader-cache":
        aside = os.path.join(ctx.data_root(), "cache-quarantine",
                             time.strftime("shader-cache-%Y%m%d-%H%M%S", time.localtime()))

    def members_now(item: dict) -> list[str]:
        """The library's files as they are now (a sidecar written since the plan goes along), inside the folder."""
        found: dict = {}
        for path in item["members"]:
            for member in library_group(path):
                found.setdefault(os.path.normcase(member), member)
        return [path for path in found.values() if _under(path, plan["folder"]) and os.path.lexists(path)]

    def work(progress):
        freed = failed = removed = 0
        stranded: list[tuple[str, str]] = []
        count = len(plan["items"])
        for index, item in enumerate(plan["items"]):
            progress(index, count, item["name"])
            if plan["kind"] in CACHE_KINDS:
                # A preparation (or, for the cache, a start) that began after the request: stop between items, so
                # what was moved is whole and the rest stays where it was.
                why = _cache_busy(ctx, cache, game_too=plan["kind"] == "shader-cache")
                if why:
                    raise ApiError(tr('{0} Cleanup stopped: {1} of {2} done.{3}', (why), (index), (count), (split_text(stranded))),
                                   status=409)
            if item.get("members"):
                members = members_now(item)
                if not members:
                    continue
                if aside is not None:
                    got, bad, split = move_together([(path, os.path.join(aside, os.path.relpath(path, plan["folder"])))
                                                     for path in members])
                    stranded += split
                else:
                    got = bad = 0
                    for path in members:
                        one, wrong = _remove(path, progress.check)
                        got, bad = got + one, bad + wrong
                freed += got
                failed += bad
                removed += 1 if not any(os.path.lexists(path) for path in members) else 0
                continue
            if not _under(item["path"], plan["folder"]) or not os.path.lexists(item["path"]):
                continue
            if aside is not None:
                got, bad = _set_aside(item["path"], os.path.join(aside, os.path.relpath(item["path"], plan["folder"])))
            else:
                got, bad = _remove(item["path"], progress.check)
            freed += got
            failed += bad
            removed += 1 if not os.path.lexists(item["path"]) else 0
        with state.lock:
            state.plans.pop(plan_id, None)
        if aside is not None:
            text = (tr("{0}: {1} moved to the cache quarantine ({2}); the game's pipeline lists and build measurements were kept", (CLEANUPS[plan['kind']]), (size_text(freed)), (aside))) + (
                tr(', could not move: {0} (in use by another program?)', (files_text(failed))) if failed else "") + "." + (
                split_text(stranded))
        else:
            text = tr('{0}: freed {1}', (CLEANUPS[plan['kind']]), (size_text(freed))) + (
                tr(', could not delete: {0} (in use by another program?)', (files_text(failed))) if failed else "") + "."
        progress(count, count, text)
        ctx.changed("maintenance")
        return {"kind": plan["kind"], "removed": removed, "freed": freed, "failed": failed,
                "stranded": len(stranded), "text": text}

    return _start_job(ctx, "cleanup", work, title=tr('Cleanup: {0}', (CLEANUPS[plan['kind']].lower())))


# ---------------------------------------------------------------- the desktop shortcut

SHORTCUT_SCRIPT = r"""
$ErrorActionPreference = 'Stop'
$desktop = [Environment]::GetFolderPath('Desktop')
$link = Join-Path $desktop $env:COGNAC_LINK_NAME
$shell = New-Object -ComObject WScript.Shell
$s = $shell.CreateShortcut($link)
$s.TargetPath = $env:COGNAC_LINK_TARGET
$s.WorkingDirectory = $env:COGNAC_LINK_DIR
$s.IconLocation = "$($env:COGNAC_LINK_ICON),0"
$s.Description = 'Cognac Launcher'
$s.Save()
Write-Output $link
"""


def desktop_dir() -> str:
    """The user's desktop (SHGetKnownFolderPath, so a desktop moved to OneDrive is found); "" when unknown."""
    if not common.WINDOWS:
        return os.path.join(os.path.expanduser("~"), "Desktop")
    try:
        from ctypes import wintypes

        class GUID(ctypes.Structure):
            _fields_ = [("Data1", ctypes.c_uint32), ("Data2", ctypes.c_uint16), ("Data3", ctypes.c_uint16),
                        ("Data4", ctypes.c_ubyte * 8)]

        desktop = GUID(0xB4BFCC3A, 0xDB2C, 0x424C, (ctypes.c_ubyte * 8)(0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41))
        shell32 = ctypes.WinDLL("shell32")
        ole32 = ctypes.WinDLL("ole32")
        shell32.SHGetKnownFolderPath.argtypes = [ctypes.POINTER(GUID), wintypes.DWORD, wintypes.HANDLE,
                                                 ctypes.POINTER(ctypes.c_void_p)]
        shell32.SHGetKnownFolderPath.restype = ctypes.c_long
        ole32.CoTaskMemFree.argtypes = [ctypes.c_void_p]
        pointer = ctypes.c_void_p()
        if shell32.SHGetKnownFolderPath(ctypes.byref(desktop), 0, None, ctypes.byref(pointer)) != 0:
            return ""
        try:
            return ctypes.wstring_at(pointer.value)
        finally:
            ole32.CoTaskMemFree(pointer)
    except (OSError, AttributeError, ValueError):
        return ""


def shortcut_paths() -> dict:
    """What the shortcut opens: the launcher's own window (CognacLauncher.exe of a release), else the script that
    opens it in a browser window."""
    repo = common.REPO
    window = os.path.join(repo, "CognacLauncher.exe")
    return {"target": window if os.path.isfile(window) else os.path.join(repo, "CognacLauncher.bat"), "dir": repo,
            "icon": os.path.join(common.ROOT, "web", "img", "cognac.ico")}


def shortcut_info(_ctx=None) -> dict:
    folder = desktop_dir()
    path = os.path.join(folder, SHORTCUT_NAME) if folder else ""
    target = shortcut_paths()["target"]
    return {"exists": bool(path) and os.path.isfile(path), "path": path or None,
            "target": os.path.basename(target), "target_exists": os.path.isfile(target)}


def make_shortcut(ctx, _body: dict) -> dict:
    paths = shortcut_paths()
    command = ["powershell", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command",
               SHORTCUT_SCRIPT.strip()]
    if not common.WINDOWS:
        raise ApiError(Msg('A shortcut can only be made on Windows.'), status=400)
    if not os.path.isfile(paths["target"]):
        raise ApiError(tr('There is no file {0}: the shortcut has nothing to point to.', (paths['target'])), status=404)
    if not ctx.can_run:
        answer = common.preview(command)
        answer["env"] = {"COGNAC_LINK_TARGET": paths["target"], "COGNAC_LINK_ICON": paths["icon"]}
        return answer

    def work(progress):
        progress(None, None, Msg('Creating a shortcut'))
        env = dict(os.environ, COGNAC_LINK_NAME=SHORTCUT_NAME, COGNAC_LINK_TARGET=paths["target"],
                   COGNAC_LINK_DIR=paths["dir"], COGNAC_LINK_ICON=paths["icon"])
        try:
            done = subprocess.run(command, capture_output=True, text=True, encoding="utf-8", errors="replace",
                                  timeout=60, check=False, stdin=subprocess.DEVNULL, env=env,
                                  creationflags=common.NO_WINDOW)
        except (OSError, subprocess.SubprocessError) as err:
            raise ApiError(tr('PowerShell did not start: {0}', (err)), status=500) from None
        if done.returncode != 0:
            why = (done.stderr or done.stdout).strip().splitlines()
            raise ApiError(Msg('The shortcut was not created') + (f": {why[-1]}" if why else "."), status=500)
        path = done.stdout.strip().splitlines()[-1] if done.stdout.strip() else ""
        progress(None, None, Msg('The shortcut was created on the desktop.'))
        return {"path": path, "text": Msg('The "Cognac Launcher" shortcut was created on the desktop.')}

    return _start_job(ctx, "shortcut", work)


# ---------------------------------------------------------------- the overview the tools page opens with

def overview(ctx, query: dict) -> dict:
    # ?only=preparing: the page's 10 s poll of whether the cache's clean-up and quarantine wait (cache_busy), cheap.
    if common.arg_choice(query, "only", ("all", "preparing"), "all") == "preparing":
        return {"preparing": cache_busy(ctx, {})}
    game = ctx.game_dir()
    saved = _saved(ctx)
    config = ctx.module("config")
    profile = None
    config_error = None
    if config is None:
        config_error = tr('The "Graphics" section did not load ({0}).', (ctx.module_errors.get('config', Msg('not loaded'))))
    else:
        try:
            described = config.describe(ctx)
            profile = {"id": described.get("profile_id"), "name": described.get("profile_name"),
                       "console": described.get("console"), "upscaler": described.get("upscaler")}
        except ApiError as err:
            config_error = err.message
        except Exception as err:   # noqa: BLE001 (another agent's module)
            config_error = f"{type(err).__name__}: {err}"
    runner = ctx.module("runner")
    jobs = {}
    for job in ctx.jobs.list():
        if job.get("state") == "running" and job.get("name") in JOB_TITLES and job["name"] not in jobs:
            jobs[job["name"]] = job
    with _st(ctx).lock:
        scan = _st(ctx).scan
    cache = shown_cache(ctx)
    counted = _public_scan(scan) if scan else saved.get("cache")
    if not isinstance(counted, dict) or os.path.normcase(str(counted.get("folder"))) != os.path.normcase(cache):
        counted = None          # (counted for another runtime's cache, or before the data folder was changed)
    return {
        "can_run": ctx.can_run,
        "windows": common.WINDOWS,
        "game_running": ctx.game_running(),
        "preparing": cache_busy(ctx, {}),
        "game": {"set": bool(game), "path": game, "exists": bool(game) and os.path.isdir(game),
                 "exe": bool(game) and ctx.core.game_exe_present(game)},
        "manifest": manifest_summary(ctx),
        "verify": saved.get("verify"),
        "cache": counted,
        "cache_folder": cache,
        "builds": [build_info(ctx, "diag"), build_info(ctx, "play")],
        "can_build": can_build(ctx),
        "cognac": cognac_build(ctx),
        "dlss": dlss_files(ctx),
        "profile": profile,
        "config_error": config_error,
        "runner": runner is not None,
        "jobs": jobs,
        "shortcut": shortcut_info(ctx),
        "logs_folder": all_logs(ctx)[0],
        "rebuild_cost": REBUILD_COST,
    }


def cache_busy(ctx, _query: dict) -> dict:
    """Whether the cache's clean-up and quarantine wait for a preparation now (the page greys their buttons with
    `why`; GET /api/maintenance/overview?only=preparing): {busy, source, why, pid}. Cheap: the runner's state, one
    small file, one process check."""
    found = preparation(ctx)
    if found is None:
        return {"busy": False, "source": None, "why": None, "pid": None}
    return {"busy": True, "source": found["source"], "why": found["why"], "pid": found["pid"]}


# ---------------------------------------------------------------- the module's contract

def routes(ctx) -> dict:
    """(METHOD, "/api/maintenance/<action>") -> handler(body: dict) -> dict. GET handlers get the query as the dict."""
    return {
        ("GET", "/api/maintenance/overview"): lambda query: overview(ctx, query),
        ("POST", "/api/maintenance/verify"): lambda body: start_verify(ctx, body),
        ("GET", "/api/maintenance/verify"): lambda _query: {"last": _saved(ctx).get("verify"),
                                                             "manifest": manifest_summary(ctx)},
        ("POST", "/api/maintenance/cache/scan"): lambda body: start_cache_scan(ctx, body),
        ("POST", "/api/maintenance/cache/quarantine"): lambda body: start_quarantine(ctx, body),
        ("GET", "/api/maintenance/logs"): lambda query: logs_list(ctx, query),
        ("GET", "/api/maintenance/logs/tail"): lambda query: logs_tail(ctx, query),
        ("GET", "/api/maintenance/logs/last-error"): lambda query: last_error(ctx, query),
        ("POST", "/api/maintenance/open"): lambda body: open_thing(ctx, body),
        ("POST", "/api/maintenance/report"): lambda body: start_report(ctx, body),
        ("POST", "/api/maintenance/report/save"): lambda body: save_report(ctx, body),
        ("POST", "/api/maintenance/run"): lambda body: run_action(ctx, body),
        ("GET", "/api/maintenance/reset/settings"): lambda query: reset_preview(ctx, query),
        ("POST", "/api/maintenance/reset/settings"): lambda body: reset_settings(ctx, body),
        ("POST", "/api/maintenance/reset/title-graphics"): lambda body: reset_title_graphics(ctx, body),
        ("GET", "/api/maintenance/storage"): lambda query: storage_info(ctx, query),
        ("POST", "/api/maintenance/storage/scan"): lambda body: start_storage_scan(ctx, body),
        ("GET", "/api/maintenance/cleanup"): lambda query: cleanup_plan(ctx, query),
        ("POST", "/api/maintenance/cleanup"): lambda body: run_cleanup(ctx, body),
        ("POST", "/api/maintenance/shortcut"): lambda body: make_shortcut(ctx, body),
        **compare.routes(ctx),
    }


def start(ctx) -> None:
    """At the launcher's start: the settings a cut-off A/B start left changed are given back (compare.begin)."""
    compare.begin(ctx)


def state(ctx) -> dict:
    """This module's part of GET /api/state (under "maintenance"): the jobs of this module that run, and the last
    file check's count of problems. Cheap: no walking, no hashing."""
    jobs = {}
    for job in ctx.jobs.list():
        if job.get("state") == "running" and job.get("name") in JOB_TITLES:
            jobs.setdefault(job["name"], job["id"])
    verify_last = _saved(ctx).get("verify")
    summary = None
    if isinstance(verify_last, dict):
        summary = {"at": verify_last.get("at"), "mode": verify_last.get("mode"),
                   "problems": verify_last.get("problems")}
    return {"jobs": jobs, "verify": summary}
