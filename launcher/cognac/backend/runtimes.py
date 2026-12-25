"""Cognac Launcher backend: the runtimes the game can be started with (the runtime provider).

The launcher ships no runtime of its own. It knows several runtime architectures, each through an adapter that finds
it, identifies its build, checks it and builds its launch command:

    leonida-script   a Leonida checkout or package: scripts\\play-d3d12.ps1 and d3d12\\target\\<build>\\leonida.exe.
                     Every launcher setting reaches it (the Graphics page's switches, shader preparation, live
                     status). Switches an older or newer script does not take are left out and named.
    victory-script   a VIctory checkout: scripts\\play.ps1 (PowerShell 7) and target\\<build>\\victory.exe. Started
                     with -Exe and -Console; the script picks its own settings.
    victory-cli      one VIctory-family executable (e.g. a release or fork build): "<exe> run <game exe> --console
                     <series-s|series-x> --execute", with the VICTORY_* settings of the Play-VIctory.cmd beside it.
    leonida-cli      a Leonida executable on its own, without its launch script: the same command line, LEONIDA_*
                     settings for the cache and saves only.
    cognac-package the Cognac runtime package, started by its own integration script with a local cache.
    fork-package     any package of a VIctory-family runtime (LARP, or a fork the launcher has never seen): its
                     executable at the top, in bin\\ or in target\\<build>\\, started the way the package's own
                     starter (.cmd/.bat, and the PowerShell script it calls) starts it. The starter is read, never run
                     (backend/starters.py): its arguments keep their names and order, its settings are passed as it
                     sets them, the package's cache\\ and data\\ stay the runtime's.
    <family>-cli     any other VIctory-family executable on its own (larp-cli, acme-cli; fork-cli when it names no
                     settings): the command line its help text shows.

A file's name decides nothing. The family is read from the executable's bytes: the prefix of its settings
(<PREFIX>_CACHE_DIR, <PREFIX>_DATA_DIR, <PREFIX>_LOG ...). Known families (PROFILES: leonida, victory, larp) win over
the generic fork profile. An executable is accepted only when it is a 64-bit Windows program that carries the command
line of the VIctory family ("run", "--execute", the console names) and when every DLL it imports can be found; a
settings prefix it does not show is a named limit, not a refusal. Nothing found is ever run while it is identified:
the files are only read.

Each runtime gets a status: "supported" (a known family, and everything the launcher passes reaches it: for a package,
its launch command is the one its own starter builds, with nothing left unread), "partial" (it starts the game, but
some things do not apply or were not verified: each is listed) or "unsupported" (it cannot start the game: the
reasons and what to do are listed). Runtimes are remembered (runtimes.json in the launcher's settings folder) with
their identity (size, time, SHA-256, version, branch, commit), one of them active; the user switches between them at
any time.

Where runtimes are looked for: a folder or file the user picks; a scan the user starts (folders the user names, or
the drives: their roots and, a few levels down, folders whose names say gta, leonida, victory, cognac, recomp,
runtime, larp or fork, or whose starter runs a program with --execute); the "runtime" folder beside the launcher (a
package may bring one); and the checkout the launcher itself sits in. Nothing is looked for without the user asking,
except those last two places, which are the launcher's own.
"""
from __future__ import annotations

import calendar
import ctypes
import hashlib
import importlib.util
import json
import mmap
import ntpath
from pathlib import Path
import os
import re
import shutil
import statistics
import string
import struct
import sys
import threading
import time
import traceback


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


def _starters():
    """backend/starters.py (the static reader of a package's starters), loaded by path like common.py."""
    module = sys.modules.get("cognac_starters")
    if module is None:
        path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "starters.py")
        spec = importlib.util.spec_from_file_location("cognac_starters", path)
        module = importlib.util.module_from_spec(spec)
        sys.modules["cognac_starters"] = module
        try:
            spec.loader.exec_module(module)
        except BaseException:
            sys.modules.pop("cognac_starters", None)
            raise
    return module


starters = _starters()
# The Cognac runtime's switches, feature -> settings key -> variable, in one table: backend/features.py.
features = common.load_by_path("cognac_features", os.path.join(os.path.dirname(os.path.abspath(__file__)), "features.py"))

FILE = "runtimes"                 # <settings folder>\runtimes.json
FORMAT = 1
CHECKS = 5                        # the version of the checks and their texts: a runtime checked by older ones is checked
                                  # again (and identified again: 3 knows any fork's family and package layout; 4 a
                                  # package not set up yet, and the console a starter's script takes as a switch)
STATUSES = ("supported", "partial", "unsupported")
STATUS_NAMES = {"supported": Msg('Supported'), "partial": Msg('Partially supported'),
                "unsupported": Msg('Unsupported')}
GAME_EXE = "game_scarlett_master.exe"
CONSOLES = ("series-s", "series-x")

# What a VIctory-family executable carries when it has the command line the launcher passes (read in the files, never
# by running them): the "run" subcommand's help, the --execute switch and the console names.
CLI_MARKERS = (b"pass --execute to start the title", b"--execute", b"series-s", b"series-x")
# The settings a runtime reads are named <PREFIX>_<ROLE>; the prefix names its family. The roles the launcher knows:
SETTING_ROLES = ("CACHE_DIR", "DATA_DIR", "LOG", "DLSS_PATH", "FSR_PATH", "FRAME_RATE", "GAME_DIR")
STRONG_ROLES = {"CACHE_DIR", "DATA_DIR"}      # a prefix counts only with one of these (RUST_LOG is not a family)
PREFIX_STOP = {"RUST", "CARGO", "XDG", "DXVK", "VKD3D", "MESA", "WINE", "PROTON", "SDL", "VK", "NV", "AMD", "D3D12",
               "DXGI", "PIPELINE", "SHADER"}
_ROLE_RX = re.compile(rb"([A-Z][A-Z0-9]{1,31})_(" + b"|".join(r.encode() for r in SETTING_ROLES) + rb")(?![A-Za-z0-9_])")
# The families the launcher knows. A runtime whose prefix is none of these is a fork of the generic profile.
PROFILES = {
    "leonida": {"prefix": "LEONIDA", "title": "Leonida"},
    "victory": {"prefix": "VICTORY", "title": "VIctory"},
    "larp": {"prefix": "LARP", "title": "LARP"},
}
FAMILY_MARKERS = {key: (profile["prefix"] + "_").encode() for key, profile in PROFILES.items()}
RUNTIME_WORDS = ("gta", "leonida", "victory", "cognac", "victoria", "victora", "recomp", "runtime", "vice", "larp", "fork")
SKIP_DIRS = {"windows", "$recycle.bin", "system volume information", "programdata", "node_modules", ".git",
             "__pycache__", "deps", "incremental", "build", ".fingerprint", "appdata", "recovery", "perflogs",
             "windowsapps", "msocache", "config.msi"}
SKIP_EXES = ("unins", "vc_redist", "crashpad", "dxsetup")
MAX_EXE_MB = 400                  # a runtime is tens of MB; a larger file is not read for markers
MIN_EXE_BYTES = 1024 * 1024       # a smaller program is a helper, not a runtime (when looked for, not when chosen)
# Where a package keeps its runtime executable, below the package's own folder: at most PACKAGE_EXE_DEPTH folders down.
PACKAGE_EXE_DIRS = ("", "bin", os.path.join("target", "release"), os.path.join("target", "diag"),
                    os.path.join("target", "play"))
PACKAGE_EXE_DEPTH = 2
SCAN_SECONDS = 45.0
SCAN_DIRS = 60000
SCAN_DEPTH_DRIVE = 3              # how deep packages are looked for (not how deep an executable sits in its package)
SCAN_DEPTH_FOLDER = 5
GAME_TOKEN = starters.GAME_TOKEN  # the launcher's game folder, in a starter read before it is known

_lock = threading.RLock()


# ---------------------------------------------------------------- reading executables (never running them)

def pe_info(path: str) -> dict:
    """What the PE header of `path` says: {ok, machine, x64, subsystem, imports, why}. Reads the headers and the
    import table only."""
    info = {"ok": False, "machine": None, "x64": False, "subsystem": None, "imports": [], "why": ""}
    try:
        with open(path, "rb") as f:
            head = f.read(4096)
            if head[:2] != b"MZ" or len(head) < 0x40:
                info["why"] = "not a Windows program (no MZ header)"
                return info
            pe = struct.unpack_from("<I", head, 0x3C)[0]
            if pe + 24 > len(head):
                f.seek(0)
                head = f.read(pe + 4096)
            if head[pe:pe + 4] != b"PE\0\0":
                info["why"] = "not a Windows program (no PE header)"
                return info
            machine, sections, _, _, _, opt_size, _ = struct.unpack_from("<HHIIIHH", head, pe + 4)
            opt = pe + 24
            magic = struct.unpack_from("<H", head, opt)[0]
            info["machine"] = machine
            info["x64"] = machine == 0x8664 and magic == 0x20B
            info["subsystem"] = struct.unpack_from("<H", head, opt + 68)[0]
            info["ok"] = True
            if magic != 0x20B:
                info["why"] = "a 32-bit program"
                return info
            dirs = opt + 112
            import_rva, _import_size = struct.unpack_from("<II", head, dirs + 8)
            table = opt + opt_size
            spans = []
            for i in range(sections):
                at = table + 40 * i
                if at + 40 > len(head):
                    break
                vsize, vaddr, rsize, raw = struct.unpack_from("<IIII", head, at + 8)
                spans.append((vaddr, max(vsize, rsize), raw))

            def offset(rva: int) -> int | None:
                for vaddr, size, raw in spans:
                    if vaddr <= rva < vaddr + size:
                        return raw + (rva - vaddr)
                return None

            at = offset(import_rva) if import_rva else None
            names = []
            while at is not None and len(names) < 256:
                f.seek(at)
                entry = f.read(20)
                if len(entry) < 20:
                    break
                name_rva = struct.unpack_from("<I", entry, 12)[0]
                if name_rva == 0:
                    break
                where = offset(name_rva)
                if where is None:
                    break
                f.seek(where)
                raw_name = f.read(260).split(b"\0", 1)[0]
                names.append(raw_name.decode("ascii", "replace"))
                at += 20
            info["imports"] = names
    except (OSError, struct.error) as err:
        info["ok"] = False
        info["why"] = f"cannot be read ({err.__class__.__name__})"
    return info


def find_markers(path: str, markers) -> dict:
    """{marker: found} for byte strings in the file (memory-mapped, read only)."""
    found = {marker: False for marker in markers}
    try:
        size = os.path.getsize(path)
        if size == 0 or size > MAX_EXE_MB * 1024 * 1024:
            return found
        with open(path, "rb") as f, mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as mm:
            for marker in markers:
                found[marker] = mm.find(marker) >= 0
    except (OSError, ValueError):
        pass
    return found


_content_cache: dict = {}


def _content_key(path: str):
    try:
        stat = os.stat(path)
    except OSError:
        return None
    return (os.path.normcase(os.path.abspath(path)), stat.st_size, stat.st_mtime_ns)


def settings_prefix(path: str) -> tuple[str | None, list[str]]:
    """The prefix of the settings the executable reads ("LARP" for LARP_CACHE_DIR, LARP_DATA_DIR ...) and the roles
    found with it, read from its bytes (memory-mapped, read only, at most MAX_EXE_MB); (None, []) when it names none.

    A binary keeps its strings run together, so a name may be glued to the text before it ("...DIRLEONIDA_GAME_DIR"):
    every tail of a captured prefix gets the roles, and of the prefixes with the most roles (one of them the cache or
    the data folder) the longest wins, then the one written most often, then a known family."""
    key = _content_key(path)
    cached = _content_cache.get(("prefix",) + key) if key else None
    if cached is not None:
        return cached
    if len(_content_cache) > 512:
        _content_cache.clear()
    roles_of: dict = {}
    result: tuple = (None, [])
    try:
        size = os.path.getsize(path)
        if 0 < size <= MAX_EXE_MB * 1024 * 1024:
            with open(path, "rb") as f, mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as mm:
                for match in _ROLE_RX.finditer(mm):
                    captured = match.group(1).decode("ascii")
                    role = match.group(2).decode("ascii")
                    for start in range(len(captured) - 1):
                        tail = captured[start:]
                        if tail[0].isalpha():
                            roles_of.setdefault(tail, set()).add(role)
                eligible = {p: r for p, r in roles_of.items() if p not in PREFIX_STOP and r & STRONG_ROLES}
                if eligible:
                    best = max(len(r) for r in eligible.values())
                    top = [p for p, r in eligible.items() if len(r) == best]
                    top = [p for p in top if not any(q != p and q.endswith(p) for q in top)]

                    def written(prefix: str) -> int:
                        rx = re.compile(rb"(?<![A-Z0-9])" + prefix.encode("ascii") + rb"_[A-Z]")
                        count = 0
                        for _ in rx.finditer(mm):
                            count += 1
                            if count >= 100000:
                                break
                        return count

                    known = {p["prefix"] for p in PROFILES.values()}
                    if len(top) > 1:
                        top.sort(key=lambda p: (-written(p), p not in known, p))
                    prefix = top[0]
                    result = (prefix, [r for r in SETTING_ROLES if r in eligible[prefix]])
    except (OSError, ValueError):
        result = (None, [])
    if key:
        _content_cache[("prefix",) + key] = result
    return result


def family_of_prefix(prefix: str | None) -> str:
    """The family a settings prefix names: a known profile's key, the prefix in lower case for a fork, "fork" when the
    executable names no settings."""
    if not prefix:
        return "fork"
    for key, profile in PROFILES.items():
        if profile["prefix"] == prefix:
            return key
    return prefix.lower()


def family_title(family: str | None, prefix: str | None = None) -> str:
    """How a family is named: "LARP", "VIctory", or "Fork ACME" for one the launcher has no profile of."""
    if family == "cognac-engine":
        return "Cognac"
    if family in PROFILES:
        return PROFILES[family]["title"]
    if prefix or (family and family != "fork"):
        return tr('Fork {0}', prefix or str(family).upper())
    return tr('Unknown fork')


def has_cli_help(path: str) -> bool:
    """The cheap first test of a runtime: the "run" subcommand's help of the VIctory family is in the file."""
    key = _content_key(path)
    if key and ("help",) + key in _content_cache:
        return _content_cache[("help",) + key]
    found = find_markers(path, CLI_MARKERS[:1])[CLI_MARKERS[0]]
    if key:
        _content_cache[("help",) + key] = found
    return found


def file_version(path: str) -> str | None:
    """The FileVersion of the executable's version resource ("1.2.3.4"), None when it has none."""
    if not common.WINDOWS:
        return None
    try:
        version = ctypes.WinDLL("version")
        size = version.GetFileVersionInfoSizeW(path, None)
        if not size:
            return None
        buffer = ctypes.create_string_buffer(size)
        if not version.GetFileVersionInfoW(path, 0, size, buffer):
            return None
        pointer = ctypes.c_void_p()
        length = ctypes.c_uint()
        if not version.VerQueryValueW(buffer, "\\", ctypes.byref(pointer), ctypes.byref(length)) or length.value < 52:
            return None
        fixed = ctypes.string_at(pointer.value, 52)
        ms, ls = struct.unpack_from("<II", fixed, 8)
        parts = (ms >> 16, ms & 0xFFFF, ls >> 16, ls & 0xFFFF)
        return ".".join(str(p) for p in parts) if any(parts) else None
    except (OSError, AttributeError, ValueError):
        return None


def sha256_of(path: str, cache: dict | None = None) -> str | None:
    """The file's SHA-256 (hex). `cache` ({size, mtime_ns, sha256} of an earlier look) spares reading it again."""
    try:
        stat = os.stat(path)
    except OSError:
        return None
    if cache and cache.get("size") == stat.st_size and cache.get("mtime_ns") == stat.st_mtime_ns and cache.get("sha256"):
        return cache["sha256"]
    digest = hashlib.sha256()
    try:
        with open(path, "rb") as f:
            for block in iter(lambda: f.read(1 << 20), b""):
                digest.update(block)
    except OSError:
        return None
    return digest.hexdigest()


def system_dirs() -> list[str]:
    root = os.environ.get("SystemRoot") or os.environ.get("windir") or "C:\\Windows"
    return [os.path.join(root, "System32"), root]


def missing_dlls(exe: str, imports: list[str]) -> list[str]:
    """The DLLs the executable imports that are neither beside it nor in Windows (API sets are Windows' own)."""
    here = os.path.dirname(exe)
    places = [here] + system_dirs()
    missing = []
    for name in imports:
        low = name.lower()
        if low.startswith(("api-ms-win-", "ext-ms-")):
            continue
        if not any(os.path.isfile(os.path.join(place, name)) for place in places):
            missing.append(name)
    return missing


def powershell_exe() -> str | None:
    """Windows PowerShell 5.1 (part of Windows): its full path, never a name looked up on PATH."""
    for folder in system_dirs()[:1]:
        path = os.path.join(folder, "WindowsPowerShell", "v1.0", "powershell.exe")
        if os.path.isfile(path):
            return path
    return shutil.which("powershell.exe")


def pwsh_exe() -> str | None:
    """PowerShell 7 (a separate install), which VIctory's scripts ask for."""
    found = shutil.which("pwsh.exe") or shutil.which("pwsh")
    if found:
        return found
    for base in (os.environ.get("ProgramFiles"), os.environ.get("ProgramW6432"), "C:\\Program Files"):
        if base:
            path = os.path.join(base, "PowerShell", "7", "pwsh.exe")
            if os.path.isfile(path):
                return path
    return None


def git_commit(root: str) -> str | None:
    """The short commit of a checkout, read from its .git folder (no git needed)."""
    git = os.path.join(root, ".git")
    try:
        if os.path.isfile(git):
            with open(git, encoding="utf-8") as f:
                line = f.read(1024).strip()
            if line.startswith("gitdir:"):
                git = os.path.normpath(os.path.join(root, line[7:].strip()))
        with open(os.path.join(git, "HEAD"), encoding="utf-8") as f:
            head = f.read(256).strip()
        if not head.startswith("ref:"):
            return head[:7] or None
        ref = head[4:].strip()
        common_dir = git
        commondir = os.path.join(git, "commondir")
        if os.path.isfile(commondir):
            with open(commondir, encoding="utf-8") as f:
                common_dir = os.path.normpath(os.path.join(git, f.read(512).strip()))
        for base in (git, common_dir):
            path = os.path.join(base, *ref.split("/"))
            if os.path.isfile(path):
                with open(path, encoding="utf-8") as f:
                    return f.read(64).strip()[:7] or None
        packed = os.path.join(common_dir, "packed-refs")
        if os.path.isfile(packed):
            with open(packed, encoding="utf-8") as f:
                for line in f:
                    parts = line.split()
                    if len(parts) == 2 and parts[1] == ref:
                        return parts[0][:7]
    except OSError:
        return None
    return None


def cargo_version(path: str) -> str | None:
    """The version of a Cargo.toml ([package] or [workspace.package])."""
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            text = f.read(65536)
    except OSError:
        return None
    match = re.search(r'^\s*version\s*=\s*"([^"]+)"', text, re.M)
    return match.group(1) if match else None


def script_params(path: str) -> dict | None:
    """The parameters of a PowerShell script's param() block: {name: "switch" | "value"}; None when unreadable."""
    try:
        with open(path, encoding="utf-8-sig", errors="replace") as f:
            text = f.read(400000)
    except OSError:
        return None
    start = re.search(r"(?im)^\s*param\s*\(", text)
    if not start:
        return {}
    depth, end = 0, len(text)
    for i in range(start.end() - 1, len(text)):
        if text[i] == "(":
            depth += 1
        elif text[i] == ")":
            depth -= 1
            if depth == 0:
                end = i
                break
    block = text[start.end():end]
    params = {}
    for match in re.finditer(r"((?:\[[^\]]*\]\s*)*)\$([A-Za-z_][A-Za-z0-9_]*)", block):
        attrs, name = match.group(1).lower(), match.group(2)
        if name.lower() in ("true", "false", "null"):
            continue
        params[name] = "switch" if "[switch]" in attrs else "value"
    return params


def cmd_settings(folder: str, exe_name: str, family: str) -> tuple[dict, str | None]:
    """The <FAMILY>_* settings a .cmd/.bat beside the executable sets before it runs it (set "X=..." lines, with
    %VAR% expanded): ({name: value}, the file's name). The game folder is left out: the launcher passes it."""
    prefix = family.upper() + "_"
    try:
        names = sorted(os.listdir(folder))
    except OSError:
        return {}, None
    for name in names:
        if not name.lower().endswith((".cmd", ".bat")):
            continue
        path = os.path.join(folder, name)
        try:
            with open(path, encoding="utf-8", errors="replace") as f:
                text = f.read(65536)
        except OSError:
            continue
        if exe_name.lower() not in text.lower() or "--execute" not in text:
            continue
        found = {}
        for match in re.finditer(r'(?im)\bset\s+"?(' + prefix + r'[A-Z0-9_]+)=([^"\r\n]*)"?', text):
            key, value = match.group(1).upper(), match.group(2).strip()
            if key.endswith("_GAME_DIR") or key in found:
                continue
            found[key] = re.sub(r"%([A-Za-z0-9_]+)%", lambda m: os.environ.get(m.group(1), m.group(0)), value)
        return found, name
    return {}, None


# ---------------------------------------------------------------- the adapters

def _problem(text, fix="", path=None) -> dict:
    return {"text": text, "fix": fix, "path": path}


def _exe_identity(exe: str, previous: dict | None = None) -> dict:
    try:
        stat = os.stat(exe)
    except OSError:
        return {"exe": exe, "exists": False}
    return {"exe": exe, "exists": True, "size": stat.st_size, "mtime_ns": stat.st_mtime_ns,
            "modified": stat.st_mtime, "sha256": sha256_of(exe, previous), "file_version": file_version(exe)}


def check_cli_exe(exe: str, family: str | None = None) -> dict:
    """What an executable is, by its contents: {pe, cli, prefix, roles, family, known, problems, limits,
    missing_dlls}. What it needs to start the game: a 64-bit x64 program, the VIctory family's command line and every
    DLL it imports (each one missing is a problem). Its family comes from the prefix of its settings; `family`, when
    given, is the one a launch script expects (a build of another family is a limit: those settings do not reach it).
    A prefix that cannot be found is a limit too, never a refusal."""
    problems, limits = [], []
    name = os.path.basename(exe)
    pe = pe_info(exe)
    if not pe["ok"]:
        problems.append(_problem(tr('{0} is not a Windows program: {1}.', name, pe["why"]),
                                 Msg('Choose the runtime executable itself, not a shortcut or an archive.'), exe))
        return {"pe": pe, "family": family, "prefix": None, "roles": [], "known": False, "problems": problems,
                "limits": limits, "cli": False, "missing_dlls": []}
    if not pe["x64"]:
        problems.append(_problem(tr('{0} is not a 64-bit x64 program.', name),
                                 Msg('The game needs a 64-bit runtime build.'), exe))
    marks = find_markers(exe, CLI_MARKERS)
    cli = all(marks[m] for m in CLI_MARKERS)
    if not cli:
        problems.append(_problem(
            tr('{0} does not have the runtime command line the launcher uses ("run <game> --console ... --execute").',
               name),
            Msg('This file is not a VIctory-family runtime (Leonida, VIctory, LARP or a fork of them), or a build too different from the ones the launcher knows. A file name alone says nothing.'),
            exe))
    prefix, roles = settings_prefix(exe)
    found = family_of_prefix(prefix)
    if family and family != "fork" and family in PROFILES and prefix and found != family:
        limits.append(tr('{0} reads its settings as {1}_*, not {2}_*: the {2}_* settings of its launch script do not reach it.',
                         name, prefix, PROFILES[family]["prefix"]))
    if prefix is None and cli:
        limits.append(tr('No settings names (such as <PREFIX>_CACHE_DIR or <PREFIX>_DATA_DIR) were found in {0}: where it keeps its cache and saves is its own choice.', name))
    family = found if (prefix or not family) else family
    missing = missing_dlls(exe, pe["imports"])
    if missing:
        vc = [m for m in missing if m.lower().startswith(("vcruntime", "msvcp", "concrt", "vccorlib"))]
        fix = (Msg('Install the Microsoft Visual C++ Redistributable (x64) from Microsoft, or put the DLLs the runtime package brings next to its executable.')
               if vc else Msg('Put the DLLs of the runtime package next to its executable.'))
        problems.append(_problem(tr('DLLs the runtime needs are missing: {0}.', ", ".join(missing)), fix, exe))
    return {"pe": pe, "family": family, "prefix": prefix, "roles": roles, "known": found in PROFILES,
            "problems": problems, "limits": limits, "cli": cli, "missing_dlls": missing}


class Adapter:
    id = ""
    name = Msg('Runtime')
    family = ""
    # The launcher's features this architecture takes (the rest is said as a limit when it is the active one).
    features: tuple = ()

    def detect(self, path: str) -> list[dict]:
        return []

    def kind(self, record: dict):
        """How this runtime's kind is said (the family of a fork is the record's own)."""
        return self.name

    def inspect(self, record: dict) -> dict:
        raise NotImplementedError

    def command(self, ctx, record: dict, prepare: bool) -> dict:
        raise NotImplementedError


class LeonidaScript(Adapter):
    id = "leonida-script"
    name = Msg('Leonida (launch script)')
    family = "leonida"
    features = ("graphics", "prepare", "status", "presets")
    SCRIPT = os.path.join("scripts", "play-d3d12.ps1")
    BUILDS = ("play", "diag", "release")
    CORE_SWITCHES = ("Game", "SeriesS", "SeriesX")

    def detect(self, path):
        if os.path.isdir(path) and os.path.isfile(os.path.join(path, self.SCRIPT)):
            return [{"adapter": self.id, "path": os.path.abspath(path)}]
        return []

    def inspect(self, record):
        root = record["path"]
        problems, limits = [], []
        script = os.path.join(root, self.SCRIPT)
        params = script_params(script)
        builds = {}
        identity = {"script": script, "cargo_version": cargo_version(os.path.join(root, "d3d12", "Cargo.toml")),
                    "commit": git_commit(root)}
        if params is None:
            problems.append(_problem(Msg('The launch script cannot be read.'), "", script))
        else:
            lacking = [name for name in self.CORE_SWITCHES if name not in params]
            if lacking:
                problems.append(_problem(
                    tr('The launch script does not take {0}: it is not a Leonida launch script this launcher knows.',
                       ", ".join("-" + n for n in lacking)), "", script))
        previous = (record.get("identity") or {}).get("builds") or {}
        for build in self.BUILDS:
            exe = os.path.join(root, "d3d12", "target", build, "leonida.exe")
            if not os.path.isfile(exe):
                continue
            check = check_cli_exe(exe, "leonida")
            entry = _exe_identity(exe, previous.get(build))
            entry["ok"] = not check["problems"]
            entry["problems"] = check["problems"]
            entry["limits"] = check["limits"]
            try:
                with open(os.path.join(os.path.dirname(exe), "built-with.txt"), encoding="utf-8", errors="replace") as f:
                    entry["built_with"] = f.read(400).strip() or None
            except OSError:
                entry["built_with"] = None
            builds[build] = entry
        identity["builds"] = builds
        good = [b for b, e in builds.items() if e["ok"]]
        if not builds:
            if shutil.which("cargo"):
                limits.append(Msg('No build yet: the launch script builds leonida.exe with cargo at the first start (several minutes).'))
            else:
                problems.append(_problem(Msg('There is no leonida.exe build in d3d12\\target\\play, diag or release.'),
                                         Msg('Use a runtime package that includes its build, or build it (cargo, see the runtime\'s README).'),
                                         os.path.join(root, "d3d12", "target")))
        elif not good:
            for build, entry in builds.items():
                problems.extend(entry["problems"])
        if not powershell_exe():
            problems.append(_problem(Msg('Windows PowerShell (powershell.exe) was not found.'),
                                     Msg('It is part of Windows: repair Windows or enable it in Windows features.')))
        unknown = sorted(name for name in self.LAUNCHER_SWITCHES if params is not None and name not in params)
        if unknown and not problems:
            limits.append(tr('This launch script is older or newer than the launcher: its settings {0} are not passed.',
                             ", ".join("-" + n for n in unknown)))
        if not os.path.isfile(os.path.join(root, "d3d12", "nvidia-sdk", "DLSS", "lib", "Windows_x86_64", "rel",
                                           "nvngx_dlss.dll")):
            limits.append(Msg('No DLSS files in this runtime: DLSS is off until they are added (Tools page).'))
        main = good[0] if good else (next(iter(builds)) if builds else None)
        if main and good:
            limits.extend(builds[main].get("limits") or [])
        identity["main_build"] = main
        record.update(identity=identity, problems=problems, limits=limits, params=sorted(params or {}),
                      version=identity["cargo_version"], build=main,
                      sha256=(builds.get(main) or {}).get("sha256") if main else None)
        return record

    # The switches config.py passes (any of them missing in an older script is left out of the command).
    LAUNCHER_SWITCHES = ("Game", "Data", "SeriesS", "SeriesX", "Dlss", "NoDlss", "Lowest", "Resolution", "Stable",
                         "Log", "QuietLog", "FrameGen", "NoFrameGen", "FsrFrameGen", "FpsCap", "Sharpen",
                         "TitleGraphics", "Anisotropy", "TitleSet", "MoreText", "Fullscreen", "PresentScale",
                         "RayTracing", "MotionBlur", "NoPrecompile", "Capture", "Measure", "SkipMemoryCheck", "Build",
                         "PrepareOnly", "Preset")

    def command(self, ctx, record, prepare):
        config = ctx.module("config")
        if config is None:
            raise ApiError(tr('The "Graphics" section did not load ({0}): there is nothing to build the launch command from.',
                              ctx.module_errors.get("config", Msg('not loaded'))), status=503)
        argv = [str(word) for word in config.play_command(ctx, prepare_only=prepare)]
        shell = powershell_exe()
        if argv and argv[0].lower() in ("powershell", "powershell.exe") and shell:
            argv[0] = shell
        params = set(record.get("params") or ())
        dropped = []
        if params:
            kept, i = [], 0
            # everything up to and with "-File <script>" is PowerShell's own
            try:
                start = argv.index("-File") + 2
            except ValueError:
                start = 0
            kept = argv[:start]
            words = argv[start:]
            while i < len(words):
                word = words[i]
                if word.startswith("-") and len(word) > 1 and word[1].isalpha():
                    name = word[1:]
                    takes_value = i + 1 < len(words) and not (words[i + 1].startswith("-") and len(words[i + 1]) > 1
                                                              and words[i + 1][1].isalpha())
                    if name not in params:
                        dropped.append(word)
                        i += 2 if takes_value else 1
                        continue
                    kept.append(word)
                    if takes_value:
                        kept.append(words[i + 1])
                        i += 2
                        continue
                    i += 1
                    continue
                kept.append(word)
                i += 1
            argv = kept
        return {"argv": argv, "cwd": record["path"], "env": {}, "dropped": dropped}


class CliRuntime(Adapter):
    """One VIctory-family executable, started with its own command line (no package starter of it to follow)."""

    def __init__(self, family: str):
        self.family = family
        self.id = family + "-cli"
        if family == "victory":
            self.name = Msg('VIctory (executable)')
        elif family == "leonida":
            self.name = Msg('Leonida (executable only)')
        else:
            self.name = tr('{0} (executable)', family_title(family))
        self.features = ()

    def kind(self, record: dict):
        if self.family in ("victory", "leonida"):
            return self.name
        return tr('{0} (executable)', family_title(self.family, record.get("prefix")))

    def detect(self, path):
        if os.path.isfile(path) and path.lower().endswith(".exe"):
            return [{"adapter": self.id, "path": os.path.abspath(path)}]
        return []

    def inspect(self, record):
        exe = record["path"]
        problems, limits, notes = [], [], []
        record["family"] = self.family
        if not os.path.isfile(exe):
            problems.append(_problem(Msg('The runtime executable is gone.'), Msg('Add the runtime again from where it is now.'), exe))
            record.update(problems=problems, limits=limits, notes=notes, identity={"exe": exe, "exists": False})
            return record
        check = check_cli_exe(exe, self.family)
        problems.extend(check["problems"])
        limits.extend(check["limits"])
        record.update(prefix=check["prefix"], roles=check["roles"])
        identity = _exe_identity(exe, record.get("identity"))
        identity.update(package_identity(os.path.dirname(exe), exe, identity.get("sha256"), notes))
        settings, cmd = cmd_settings(os.path.dirname(exe), os.path.basename(exe),
                                     check["prefix"].lower() if check["prefix"] else self.family)
        identity["settings_file"] = cmd
        identity["settings"] = sorted(settings)
        record["env"] = settings
        limits.append(Msg('The Graphics page\'s settings, shader preparation ahead and the live frame numbers do not apply to this runtime: it starts the game with its own settings.'))
        if self.family == "victory":
            if cmd:
                limits.append(tr('Its settings come from {0} beside it ({1}).', cmd,
                                 tr('{0} values', len(settings))))
            else:
                limits.append(Msg('No Play-VIctory.cmd beside it: the runtime runs with its built-in defaults.'))
        elif self.family == "leonida":
            limits.append(Msg('Without its launch script (scripts\\play-d3d12.ps1) the runtime runs with its built-in defaults: use the whole Leonida package for the full set of settings.'))
        else:
            if cmd:
                limits.append(tr('Its settings come from {0} beside it ({1}).', cmd, tr('{0} values', len(settings))))
            limits.append(Msg('No starter of a package runs this executable: it is started with the command line its help text shows (run <game> --console <console> --execute) and its built-in defaults. Add its whole package to start it the way the package does.'))
            if self.family not in PROFILES:
                limits.append(tr('{0} is a fork the launcher has no profile of: it was not checked against a known build.',
                                 family_title(self.family, check["prefix"])))
        record.update(identity=identity, problems=problems, limits=limits, notes=notes,
                      version=identity.get("version") or identity.get("file_version"),
                      build=os.path.basename(exe), sha256=identity.get("sha256"))
        return record

    def command(self, ctx, record, prepare):
        if prepare:
            raise ApiError(Msg('This runtime cannot prepare shaders ahead: it builds them while the game runs.'),
                           status=409, stage="runtime")
        game = ctx.game_dir()
        console = _console(ctx)
        argv = [record["path"], "run", os.path.join(game, GAME_EXE), "--console", console, "--execute"]
        env = dict(record.get("env") or {})
        data = ctx.data_root()
        if self.family == "victory":
            env.setdefault("VICTORY_CACHE_DIR", os.path.join(data, "victory-cache"))
            if not any(key in env for key in ("VICTORY_LOG",)) and not os.environ.get("RUST_LOG"):
                env["VICTORY_LOG"] = "warn"
        elif self.family == "leonida":
            env.setdefault("LEONIDA_CACHE_DIR", os.path.join(data, "cache-2"))
            env.setdefault("LEONIDA_DATA_DIR", os.path.join(data, "data"))
        else:
            prefix, roles = record.get("prefix"), record.get("roles") or []
            if prefix and "CACHE_DIR" in roles:
                env.setdefault(prefix + "_CACHE_DIR", os.path.join(data, self.family + "-cache"))
            if prefix and "DATA_DIR" in roles:
                env.setdefault(prefix + "_DATA_DIR", os.path.join(data, self.family + "-data"))
        return {"argv": argv, "cwd": os.path.dirname(record["path"]), "env": env, "dropped": []}


class VictoryScript(Adapter):
    id = "victory-script"
    name = Msg('VIctory (launch script)')
    family = "victory"
    features = ()
    SCRIPT = os.path.join("scripts", "play.ps1")
    BUILDS = ("diag", "release")

    def detect(self, path):
        if (os.path.isdir(path) and os.path.isfile(os.path.join(path, self.SCRIPT))
                and (os.path.isdir(os.path.join(path, "apps", "victory"))
                     or any(os.path.isfile(os.path.join(path, "target", b, "victory.exe")) for b in self.BUILDS))):
            return [{"adapter": self.id, "path": os.path.abspath(path)}]
        return []

    def inspect(self, record):
        root = record["path"]
        problems, limits = [], []
        script = os.path.join(root, self.SCRIPT)
        params = script_params(script) or {}
        for name in ("Exe", "Console"):
            if name not in params:
                problems.append(_problem(tr('The script does not take -{0}: not a VIctory launch script this launcher knows.', name), "", script))
        builds = {}
        previous = (record.get("identity") or {}).get("builds") or {}
        for build in self.BUILDS:
            exe = os.path.join(root, "target", build, "victory.exe")
            if os.path.isfile(exe):
                check = check_cli_exe(exe, "victory")
                entry = _exe_identity(exe, previous.get(build))
                entry["ok"], entry["problems"] = not check["problems"], check["problems"]
                entry["limits"] = check["limits"]
                builds[build] = entry
        good = [b for b, e in builds.items() if e["ok"]]
        if not builds:
            problems.append(_problem(Msg('This VIctory checkout has no build: target\\diag\\victory.exe and target\\release\\victory.exe are missing.'),
                                     Msg('Build it as its README says (cargo build), or add a VIctory release executable instead.'),
                                     os.path.join(root, "target")))
        elif not good:
            for entry in builds.values():
                problems.extend(entry["problems"])
        if not pwsh_exe():
            problems.append(_problem(Msg('PowerShell 7 (pwsh.exe), which this script needs, is not installed.'),
                                     Msg('Install PowerShell 7 from Microsoft, or add the VIctory executable itself instead of its checkout.')))
        limits.append(Msg('The Graphics page\'s settings, shader preparation ahead and the live frame numbers do not apply to this runtime: its script picks its own settings.'))
        main = "diag" if "diag" in good else (good[0] if good else None)
        if main:
            limits.extend(builds[main].get("limits") or [])
        identity = {"script": script, "builds": builds, "main_build": main, "commit": git_commit(root),
                    "cargo_version": cargo_version(os.path.join(root, "Cargo.toml"))}
        record.update(identity=identity, problems=problems, limits=limits, params=sorted(params),
                      version=identity["cargo_version"], build=main,
                      sha256=(builds.get(main) or {}).get("sha256") if main else None)
        return record

    def command(self, ctx, record, prepare):
        if prepare:
            raise ApiError(Msg('This runtime cannot prepare shaders ahead: it builds them while the game runs.'),
                           status=409, stage="runtime")
        shell = pwsh_exe()
        if not shell:
            raise ApiError(Msg('PowerShell 7 (pwsh.exe), which this script needs, is not installed.'), status=409,
                           stage="dependencies")
        argv = [shell, "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", os.path.join(record["path"], self.SCRIPT),
                "-Exe", os.path.join(ctx.game_dir(), GAME_EXE), "-Console", _console(ctx)]
        build = (record.get("identity") or {}).get("main_build")
        if build and build != "diag":
            argv += ["-Build", build]
        return {"argv": argv, "cwd": record["path"], "env": {}, "dropped": []}


# ---------------------------------------------------------------- packages of any fork

def package_identity(root: str, exe: str, sha256: str | None, notes: list | None = None) -> dict:
    """What a package says of its build: {version, branch, commit, build_name, build_sha256} from BUILD.txt, VERSION or
    version.txt at its top (and beside the executable), the executable's file version and the package's git checkout.
    A SHA-256 the package names for the executable that is not its own is said in `notes`."""
    out: dict = {}
    places = [root] + ([os.path.dirname(exe)] if os.path.dirname(exe) != root else [])
    exe_name = os.path.basename(exe).lower()
    for place in places:
        for name in ("BUILD.txt", "VERSION", "VERSION.txt", "version.txt"):
            text = starters.read_text(os.path.join(place, name), 16 * 1024)
            if not text:
                continue
            lines = [line.strip() for line in text.splitlines() if line.strip()]
            if not lines:
                continue
            if name.upper() == "BUILD.TXT":
                out.setdefault("build_name", lines[0][:120])
                for line in lines:
                    key, sep, value = line.partition(":")
                    if not sep:
                        continue
                    low, value = key.strip().lower(), value.strip()
                    if low == "branch":
                        out.setdefault("branch", value[:80])
                    elif low in ("commit", "revision", "rev"):
                        out.setdefault("commit_full", value[:64])
                        out.setdefault("commit", value[:7])
                    elif low in ("version",):
                        out.setdefault("version", value[:40])
                    elif "sha-256" in low or "sha256" in low:
                        named = low.replace("sha-256", "").replace("sha256", "").strip()
                        if not named or named == exe_name:
                            out.setdefault("build_sha256", value.lower()[:64])
            match = re.search(r"\bv?(\d+\.\d+(?:\.\d+){0,2}(?:[-+][0-9A-Za-z.]+)?)\b", lines[0])
            if match and "version" not in out:
                out["version"] = match.group(1)
            if name.upper() != "BUILD.TXT":
                out.setdefault("version_file", name)
    out.setdefault("file_version", file_version(exe))
    if "version" not in out and out.get("file_version"):
        out["version"] = out["file_version"]
    if "commit" not in out:
        commit = git_commit(root)
        if commit:
            out["commit"] = commit
    named = out.get("build_sha256")
    if named and sha256 and re.fullmatch(r"[0-9a-f]{64}", named) and named != sha256.lower() and notes is not None:
        notes.append(tr('BUILD.txt names another SHA-256 for {0} ({1}…): the executable is not the one that file describes.',
                        os.path.basename(exe), named[:12]))
    return out


def package_exes(root: str) -> list[str]:
    """The executables a package may keep its runtime in: at its top, in bin\\, in target\\<release|diag|play>\\
    (PACKAGE_EXE_DEPTH folders down at most)."""
    out = []
    for sub in PACKAGE_EXE_DIRS:
        if sub.count(os.sep) + (1 if sub else 0) > PACKAGE_EXE_DEPTH:
            continue
        out += _candidate_exes(os.path.join(root, sub) if sub else root)
    return out


def package_roots(exe: str) -> list[str]:
    """The folders that may be the package of an executable, the outer first: the one above bin\\ or
    target\\<build>\\, then its own."""
    folder = os.path.dirname(os.path.abspath(exe))
    parent = os.path.dirname(folder)
    roots = []
    if os.path.basename(folder).lower() == "bin":
        roots.append(parent)
    if os.path.basename(folder).lower() in ("release", "diag", "play") and os.path.basename(parent).lower() == "target":
        roots.append(os.path.dirname(parent))
    roots.append(folder)
    return roots


def starters_running(root: str, exe: str, prefix: str | None) -> list[dict]:
    """The starters at the top of `root` that start `exe` with --execute, each read (never run)."""
    out = []
    for path in starters.starters_of(root):
        try:
            result = starters.read_starter(root, path, exe, prefix)
        except Exception:   # noqa: BLE001 (a starter this reader trips on is not followed; the runtime is still found)
            traceback.print_exc()
            continue
        if result["runs"]:
            out.append(result)
    return out


def _starter_name(result: dict) -> str:
    return " → ".join(result.get("chain") or [result.get("file") or "?"])


# Console switches a runtime may take as single words (kept as the starter writes them, never rewritten).
CONSOLE_SWITCHES = {"-seriess": "series-s", "--series-s": "series-s", "-seriesx": "series-x", "--series-x": "series-x"}


def _console_of(args) -> str | None:
    """The console a starter's arguments ask for ("--console series-s", "--console=series-x", "-SeriesS"), None when
    they name none (the runtime's own choice)."""
    if not isinstance(args, list):
        return None
    for i, word in enumerate(args):
        if word == "--":
            break
        if word == "--console" and i + 1 < len(args):
            return args[i + 1]
        if word.startswith("--console="):
            return word.split("=", 1)[1]
        if word.lower() in CONSOLE_SWITCHES:
            return CONSOLE_SWITCHES[word.lower()]
    return None


CONSOLE_TITLES = {"series-s": "Xbox Series S", "series-x": "Xbox Series X"}
KNOWN_ARGS = {"run", "--execute", "--console", "--stream-budget", "--"}


def analyse_package(root: str, exe: str, prefix: str | None, roles=(), runs: list | None = None) -> dict:
    """How the package's own starters start `exe`, per console the launcher may ask for: {by_console: {console:
    {starter, how}}, mapped: [texts], limits: [texts], problems: [problem], notes: [texts], game_dir: {source,
    value} | None, starters: [names]}. Read only."""
    runs = starters_running(root, exe, prefix) if runs is None else runs
    mapped, limits, problems, notes = [], [], [], []
    out = {"by_console": {}, "mapped": mapped, "limits": limits, "problems": problems, "notes": notes,
           "game_dir": None, "starters": [_starter_name(r) for r in runs]}
    if not runs:
        limits.append(tr('No starter of the package runs {0} with --execute: it is started with the command line its help text shows (run <game> --console <console> --execute).',
                         os.path.relpath(exe, root)))
        return out
    explicit, default = {}, []
    for result in runs:
        args = result["args"]
        if not isinstance(args, list):
            limits.append(tr('The arguments {0} passes cannot be read: {1}.', _starter_name(result),
                             getattr(args, "why", "?")))
            continue
        console = _console_of(args)
        if console in CONSOLES:
            explicit.setdefault(console, result)
        elif console is None:
            default.append(result)
        else:
            limits.append(tr('{0} passes --console {1}, which the launcher does not know.', _starter_name(result), console))
    switched = {} if default else _switched_starters(root, exe, prefix, explicit)
    for console in CONSOLES:
        other = [c for c in CONSOLES if c != console][0]
        if console in explicit:
            out["by_console"][console] = {"starter": explicit[console], "how": "explicit"}
            mapped.append(tr('{0}: started as {1} starts it (--console {2}).', CONSOLE_TITLES[console],
                             _starter_name(explicit[console]), console))
        elif console in switched:
            result, switch = switched[console]
            out["by_console"][console] = {"starter": result, "how": "switch"}
            mapped.append(tr('{0}: started as {1} starts it without {2} (the package has no starter of its own for it).',
                             CONSOLE_TITLES[console], _starter_name(result), "-" + switch))
        elif default and other in explicit:
            out["by_console"][console] = {"starter": default[0], "how": "default"}
            mapped.append(tr('{0}: started as {1} starts it (no --console: the runtime\'s own choice; the package\'s other starter is the {2} one).',
                             CONSOLE_TITLES[console], _starter_name(default[0]), CONSOLE_TITLES[other]))
        elif default or explicit:
            chosen = default[0] if default else explicit[other]
            out["by_console"][console] = {"starter": chosen, "how": "other"}
            limits.append(tr('No starter of the package starts it as {0}: the launcher\'s console choice does not reach it ({1} is used).',
                             CONSOLE_TITLES[console], _starter_name(chosen)))
    if not out["by_console"]:
        return out
    used = []
    for console in CONSOLES:
        entry = out["by_console"].get(console)
        if entry and entry["starter"] not in used:
            used.append(entry["starter"])
    for result in used:
        _map_starter(root, exe, prefix, roles, result, mapped, limits, problems, notes, out)
    for items in (mapped, limits, notes):
        unique = []
        for item in items:
            if item not in unique:
                unique.append(item)
        items[:] = unique
    seen = set()
    problems[:] = [p for p in problems if not (str(p["text"]) in seen or seen.add(str(p["text"])))]
    return out


def _switched_starters(root: str, exe: str, prefix: str | None, explicit: dict) -> dict:
    """{console: (starter result, switch)} for a console no starter of the package asks for, when the starter of the
    other console asks for its own through a switch of the PowerShell script it calls (series-s.cmd → bin\\launch.ps1
    -SeriesS): that starter read again without the switch, as the package's series-x.cmd would start the script.
    Taken only when, without the switch, the script passes that console or none at all (the runtime's own choice,
    the one the switch does not ask for)."""
    out = {}
    for console in CONSOLES:
        other = [c for c in CONSOLES if c != console][0]
        if console in explicit or other not in explicit:
            continue
        source = explicit[other]
        switches = [d["name"] for declared in (source.get("declared") or {}).values() for d in declared
                    if d["given"] and CONSOLE_SWITCHES.get(("-" + d["name"]).lower()) == other]
        for switch in switches:
            try:
                again = starters.read_starter(root, os.path.join(root, source["file"]), exe, prefix, without=(switch,))
            except Exception:   # noqa: BLE001 (as in starters_running: not followed, the package is still found)
                traceback.print_exc()
                continue
            if again["runs"] and isinstance(again["args"], list) and _console_of(again["args"]) in (console, None):
                out[console] = (again, switch)
                break
    return out


def _map_starter(root, exe, prefix, roles, result, mapped, limits, problems, notes, out) -> None:
    # Named by the file that starts the runtime (bin\launch.ps1 for both series-*.cmd that call it).
    name = result.get("script") or _starter_name(result)
    for text in result["unknown"]:
        limits.append(tr('Not followed in the starter (named, not guessed): {0}', text))
    for text in result["fails"]:
        problems.append(_problem(tr('The package\'s own starter would stop: {0}', text),
                                 tr('Correct it as {0} expects, then check the runtime again.', name)))
    args = result["args"] if isinstance(result["args"], list) else []
    # The arguments: the ones the launcher knows keep their place; any other one is named.
    title_seen = False
    i = 0
    while i < len(args):
        word = args[i]
        if word == "--":
            break
        if i == 1 and ntpath.basename(word).lower() == GAME_EXE:
            title_seen = True
            i += 1
            continue
        if word in ("--console", "--stream-budget") and i + 1 < len(args):
            i += 2
            continue
        if word in KNOWN_ARGS or word.startswith("--console=") or word.lower() in CONSOLE_SWITCHES:
            i += 1
            continue
        value = args[i + 1] if i + 1 < len(args) and not args[i + 1].startswith("-") else None
        limits.append(tr('{0} passes {1}, which the launcher does not know: it is passed as the starter passes it.',
                         name, word + (" " + value if value is not None else "")))
        i += 2 if value is not None else 1
    if not title_seen:
        limits.append(tr('{0} does not pass the game as "run <game folder>\\{1}": the launcher passes its own game folder there.',
                         name, GAME_EXE))
    budget = next((args[k + 1] for k in range(len(args) - 1) if args[k] == "--stream-budget"), None)
    if budget is not None:
        mapped.append(tr('--stream-budget {0} (from {1}).', budget, name))
    elif _chain_mentions(root, result, "--stream-budget"):
        mapped.append(tr('--stream-budget: not passed, as {0} does with these options.', name))
    if "--" in args:
        title_args = args[args.index("--") + 1:]
        mapped.append(tr('Arguments for the title (after "--"): {0}.', " ".join(title_args)) if title_args
                      else Msg('No arguments for the title after "--".'))
    # Switches a script of the chain declares that its starter does not pass (a user could add them by hand): the
    # launcher starts it as a double-click on the starter does, without them; they are named, not offered.
    for script, declared in (result.get("declared") or {}).items():
        left = ["-" + d["name"] for d in declared
                if not d["given"] and ("-" + d["name"]).lower() not in CONSOLE_SWITCHES]
        if left:
            mapped.append(tr('{0} is started without {1}, as a double-click on its starter starts it (the launcher does not offer these switches).',
                             script, ", ".join(left)))
    # The settings.
    shown = []
    for key, value in result["env"].items():
        if isinstance(value, starters.Unknown):
            limits.append(tr('{0} computes {1} in a way the launcher does not read: it is left out.', name, key))
            continue
        if value is None:
            continue
        role = next((r for r in SETTING_ROLES if prefix and key.upper() == f"{prefix}_{r}"), None)
        if role in ("CACHE_DIR", "DATA_DIR", "DLSS_PATH", "FSR_PATH") and not starters.is_game_path(value):
            where = os.path.relpath(value, root) + "\\" if starters.inside(value, root) else value
            if not os.path.isdir(value) and role in ("DLSS_PATH", "FSR_PATH"):
                limits.append(tr('{0} = {1}: that folder is not in the package.', key, where))
            shown.append(f"{key}={where}")
        elif starters.is_game_path(value):
            shown.append(f"{key}=<{tr('game folder')}>")
        else:
            shown.append(f"{key}={value}")
    if shown:
        mapped.append(tr('Settings, as {0} sets them: {1}.', name, ", ".join(shown)))
    if result["env_clear"]:
        mapped.append(tr('Cleared from the inherited environment, as the starter does: {0}.', ", ".join(result["env_clear"])))
    if prefix:
        for role in ("CACHE_DIR", "DATA_DIR"):
            key = f"{prefix}_{role}"
            folder = os.path.join(root, "cache" if role == "CACHE_DIR" else "data")
            if role in roles and key not in result["env"] and os.path.isdir(folder):
                mapped.append(tr('{0} = the package\'s {1}\\ (its own, so its saves and shader cache are not split).',
                                 key, os.path.basename(folder)))
    frame = [f"{k}={v}" for k, v in result["env"].items() if k.upper().endswith("_FRAME_RATE") and isinstance(v, str)]
    options = result.get("options") or {}
    if result["reads"].get("options"):
        source = os.path.relpath(result["reads"]["options"], root)
        listed = ", ".join(f"{k} = {v}" + ("" if result["option_source"].get(k) == "file" else " " + tr('(its default)'))
                           for k, v in options.items())
        mapped.append(tr('Options read from {0} (key = value): {1}.', source, listed or tr('none')))
    if frame:
        mapped.append(tr('Frame rate: {0}.', ", ".join(frame)))
    cwd = result["cwd"]
    if isinstance(cwd, starters.Unknown):
        limits.append(tr('The folder {0} starts it in cannot be read: the package\'s folder is used.', name))
    elif isinstance(cwd, str) and cwd:
        where = os.path.relpath(cwd, root) if starters.inside(cwd, root) else cwd
        mapped.append(Msg("Started in the package's folder.") if where == "." else tr('Started in {0}.', where))
    for folder in result["dirs"]:
        if isinstance(folder, starters.Unknown):
            limits.append(tr('{0} creates a folder the launcher cannot name before the start.', name))
        elif isinstance(folder, str) and not starters.is_game_path(folder) and not os.path.isdir(folder):
            limits.append(tr('{0} creates {1} before the start. The launcher does not write into the package: whether the runtime creates it itself is not verified.',
                             name, (os.path.relpath(folder, root) + "\\") if starters.inside(folder, root) else folder))
    output = result.get("output")
    if isinstance(output, str) and output:
        note = tr('{0} writes the runtime\'s output to {1}; the launcher keeps it in its own log instead.', name,
                  os.path.relpath(output, root) if starters.inside(output, root) else output)
        if note not in notes:
            notes.append(note)
    game_dir = result.get("game_dir")
    if game_dir and game_dir.get("value") is None:
        mapped.append(tr('{0} is not there yet (the package\'s own setup writes it): the launcher passes its own game folder in its place.',
                         game_dir.get("source") or "game-dir.txt"))
    if game_dir and out["game_dir"] is None:
        out["game_dir"] = game_dir


def _chain_mentions(root: str, result: dict, word: str) -> bool:
    for rel in result.get("chain") or []:
        text = starters.read_text(os.path.join(root, rel), 256 * 1024) or ""
        if word in text:
            return True
    return False


class ForkPackage(Adapter):
    """A package of a VIctory-family runtime (LARP, a fork the launcher has never seen, or a known family in a layout
    of its own), started the way the package's own starter starts it."""
    id = "fork-package"
    name = Msg('Fork (package)')
    family = ""
    features = ()

    def kind(self, record: dict):
        return tr('{0} (package)', family_title(record.get("family"), record.get("prefix")))

    def detect(self, path):
        return [r for r in _package_records(path) if r["adapter"] == self.id]

    def inspect(self, record):
        root = record["path"]
        problems, limits, notes = [], [], []
        record.setdefault("family", "fork")
        if not os.path.isdir(root):
            problems.append(_problem(Msg('The runtime package folder is gone.'), Msg('Add the runtime again from where it is now.'), root))
            record.update(problems=problems, limits=limits, notes=notes)
            return record
        exe = record.get("exe")
        runs = None
        if not exe or not os.path.isfile(exe):
            found = _package_runtime(root)
            if found is None:
                problems.append(_problem(Msg('The runtime executable is gone.'), Msg('Add the runtime again from where it is now.'),
                                         exe or root))
                record.update(problems=problems, limits=limits, notes=notes,
                              identity=dict(record.get("identity") or {}, exists=False))
                return record
            if exe:
                notes.append(tr('The runtime executable is now {0}.', os.path.relpath(found[0], root)))
            exe, runs = found
        check = check_cli_exe(exe)
        problems.extend(check["problems"])
        limits.extend(check["limits"])
        prefix, family = check["prefix"], check["family"]
        record.update(exe=exe, prefix=prefix, family=family, roles=check["roles"])
        identity = _exe_identity(exe, record.get("identity"))
        identity.update(package_identity(root, exe, identity.get("sha256"), notes))
        analysis = analyse_package(root, exe, prefix, check["roles"], runs)
        problems.extend(analysis["problems"])
        limits.extend(analysis["limits"])
        notes.extend(n for n in analysis["notes"] if n not in notes)
        if family not in PROFILES:
            limits.append(tr('{0} is a fork the launcher has no profile of: it is started the way its own starter starts it, but no build of it has been checked.',
                             family_title(family, prefix)))
        notes.append(Msg('The Graphics page\'s settings, shader preparation ahead and the live frame numbers do not apply to this runtime: it starts with the package\'s own settings.'))
        consoles = {}
        for console, entry in analysis["by_console"].items():
            result = entry["starter"]
            consoles[console] = {"file": result["file"], "chain": result["chain"], "how": entry["how"],
                                 "args": result["args"] if isinstance(result["args"], list) else None}
        first = next(iter(analysis["by_console"].values()), None)
        env = {}
        if first is not None:
            for key, value in first["starter"]["env"].items():
                if isinstance(value, str):
                    env[key] = value
        identity["starter"] = analysis["starters"][0] if analysis["starters"] else None
        identity["starters"] = analysis["starters"]
        identity["settings_file"] = first["starter"]["file"] if first is not None else None
        identity["settings"] = sorted(env)
        identity["exe_rel"] = os.path.relpath(exe, root)
        record.update(identity=identity, problems=problems, limits=limits, notes=notes, mapped=analysis["mapped"],
                      consoles=consoles, env=env,
                      env_clear=first["starter"]["env_clear"] if first is not None else [],
                      game_dir_starter=(analysis["game_dir"] or {}).get("value"),
                      game_dir_source=(analysis["game_dir"] or {}).get("source"),
                      version=identity.get("version"), build=os.path.basename(exe), sha256=identity.get("sha256"))
        return record

    def command(self, ctx, record, prepare):
        if prepare:
            raise ApiError(Msg('This runtime cannot prepare shaders ahead: it builds them while the game runs.'),
                           status=409, stage="runtime")
        root, exe = record["path"], record["exe"]
        game = ctx.game_dir()
        console = _console(ctx)
        prefix = record.get("prefix")
        # Read again now: the options file may have changed since the runtime was checked.
        analysis = analyse_package(root, exe, prefix, record.get("roles") or ())
        entry = analysis["by_console"].get(console)
        notes = [str(common.localize(n)) for n in analysis["notes"]]
        if entry is None or not isinstance(entry["starter"]["args"], list):
            argv = [exe, "run", os.path.join(game, GAME_EXE), "--console", console, "--execute"]
            return {"argv": argv, "cwd": root, "env": {}, "dropped": [], "notes": notes, "starter": None}
        result = entry["starter"]
        args = []
        for word in result["args"]:
            if word.startswith(GAME_TOKEN):
                word = game + word[len(GAME_TOKEN):]
            args.append(word)
        if len(args) > 1 and ntpath.basename(args[1]).lower() == GAME_EXE:
            args[1] = os.path.join(game, GAME_EXE)
        env: dict = {}
        for pattern in result["env_clear"]:
            rx = starters._ps_wildcard(pattern)
            for key in os.environ:
                if rx.match(key):
                    env[key] = None           # cleared, as the starter clears it
        for key, value in result["env"].items():
            if isinstance(value, starters.Unknown):
                continue
            if isinstance(value, str) and GAME_TOKEN in value:
                value = value.replace(GAME_TOKEN, game)
            env[key] = value
        roles = record.get("roles") or []
        if prefix:
            for role, sub in (("CACHE_DIR", "cache"), ("DATA_DIR", "data")):
                key = f"{prefix}_{role}"
                folder = os.path.join(root, sub)
                if role in roles and key not in env and os.path.isdir(folder):
                    env[key] = folder
        cwd = result["cwd"] if isinstance(result["cwd"], str) and result["cwd"] else root
        starter = _starter_name(result)
        if result.get("without"):
            starter = tr('{0} without {1}', starter, ", ".join("-" + s for s in result["without"]))
        return {"argv": [exe] + args, "cwd": cwd, "env": env, "dropped": [], "notes": notes, "starter": starter}



# Settings are shared with the standalone starter. Never accept a path or a command from the page.
_VE_DEFAULTS = {'profile': 'clear', 'console': 'series-s', 'output': '1920x1080', 'scale': '0.667', 'mode': 'borderless', 'hdr': '0', 'vsync': '0', 'tearing': '1', 'cap': '60', 'pacing': '0', 'upscaler': 'dlss', 'preset': 'K', 'sharp': '0.4', 'fg': 'off', 'af': '16x', 'controls': 'auto', 'prompts': 'auto', 'triggers': '1', 'mods': '1', 'intro': '0', 'mips': '2048', 'warm': '1'}
_VE_ALLOWED = {'profile': ['metro', 'metro-plus', 'clear', 'quality', 'balanced', 'performance', 'stable25', 'city', 'classic'], 'console': ['series-s', 'series-x'], 'output': ['1600x900', '1920x1080', '2560x1440', '3840x2160'], 'scale': ['0.333', '0.375', '0.42', '0.45', '0.5', '0.58', '0.60', '0.667', '0.75', '1'], 'mode': ['borderless', 'windowed'], 'cap': ['20', '25', '30', '40', '60', '120', '240'], 'hdr': ['0', '1'], 'vsync': ['0', '1'], 'tearing': ['0', '1'], 'pacing': ['0', '1'], 'upscaler': ['dlss', 'fsr', 'off'], 'preset': ['E', 'K', 'L', 'M'], 'sharp': ['0', '0.2', '0.3', '0.4', '0.5', '0.6', '0.8', '1'], 'fg': ['off', '2x'], 'af': ['8x', '16x'], 'controls': ['auto', 'mnk', 'pad'], 'prompts': ['auto', 'keys', 'xbox', 'playstation'], 'triggers': ['0', '1'], 'mods': ['0', '1'], 'intro': ['0', '1'], 'mips': ['512', '1024', '1536', '2048', '2560'], 'warm': ['0', '1']}
# The 22 keys every Cognac package has had since 1.3.1.5 (bin\launch.ps1 refuses a file without one of them).
_VE_BASE_KEYS = tuple(_VE_DEFAULTS)


# The optional switches (backend/features.py OPTIONAL): each off by default and optional in the file, so a settings
# file of before them reads, and starts, exactly as it did.
_VE_DEFAULTS = {**_VE_DEFAULTS, **features.defaults(), "menu_layout":"compact"}
_VE_ALLOWED = {**_VE_ALLOWED, **features.allowed(), "menu_layout":["compact","wide"]}
_VE_ALLOWED["profile"][:0] = ["console", *features.FULL_POOL, "street"]
_VE_ALLOWED["console"].append("ps5-pro")
_VE_ALLOWED["mips"].insert(0, "256")
SETTINGS_FILE = "cognac-settings.json"
# A profile whose options file a package may lack (an older package): offered only where the file is.
_VE_PROFILE_FILES = {"metro": "settings-metro.ini", "metro-plus": "settings-metro-plus.ini", "street": "settings-street.ini",
                     **{profile: features.PRESET_FILES[profile] for profile in features.FULL_POOL}}


# What choosing a profile sets besides its preset file (bin/launch.ps1 picks the file): real engine switches only,
# each one a setting of its own the user may change afterwards. City Clear and Quality render at 0.667 of the
# output (1280x720 for 1080p, DLSS Quality); 0.45 (864x480) is no longer anyone's default. Stable 25 caps the
# frame rate and paces frames evenly: a steady 40 ms instead of 30-55 ms swings, not a faster game. The legacy
# "city" and "classic" keep the values they have. No profile turns the City Detail filter on (2026-12-15: it stood
# in for the sharpening the player chose and softened the picture); it is the optional setting `detail`.
# Metro+ is Metro with the layer's new picture rows (features.PROFILE_EXTRAS): not verified in the game yet. Its
# sharpness is 1 where its RCAS filter comes on (RCAS 1 is about NIS 0.4: features.SHARP_NOTE), else Metro's 0.4:
# _ve_profile_sharp.
_VE_PROFILE_SETS = {
    "series-x-performance": {"console": "series-x", "scale": "0.75", "cap": "40", "preset": "K", "sharp": "0.3",
                             "af": "16x", "pacing": "1", "fg": "off", "mips": "512"},
    "1440p-balanced": {"console": "series-x", "scale": "0.75", "cap": "40", "preset": "K", "sharp": "0.3",
                       "af": "16x", "pacing": "1", "fg": "off", "mips": "1024"},
    "1440p-quality": {"console": "series-x", "scale": "0.75", "cap": "40", "preset": "K", "sharp": "0.3",
                      "af": "16x", "pacing": "1", "fg": "off", "mips": "1536"},
    # The same values as bin\launch.ps1 -RTX3060RT. 25 is what it aims at and is held to, not what it is sure of.
    "rtx3060-1440p-rt": {"console": "series-x", "output": "2560x1440", "scale": "0.60", "upscaler": "dlss", "preset": "K",
                         "neural": "1", "neural_scale": "25", "sharp": "0", "af": "16x", "cap": "25", "pacing": "1",
                         "fg": "off", "mips": "512", "texture_detail": "0", "reflex": "boost"},
    # The same values as bin\launch.ps1 -RTX3060Optimized Balanced and QualityRT: they differ in the options file only.
    **{profile: {"console": "series-x", "output": "2560x1440", "scale": "0.60", "upscaler": "dlss", "preset": "K",
                 "neural": "0", "sharp": "0.4", "af": "16x", "cap": "30", "pacing": "1", "fg": "off", "mips": "512",
                 "texture_detail": "0", "reflex": "boost"} for profile in features.OPTIMIZED},
    # The same values as bin\launch.ps1 -City Stable20 and the others; the title's options are in the file of each.
    **{profile: {"console": "series-x", "output": "2560x1440", "scale": scale, "upscaler": "dlss", "preset": "M",
                 "neural": "0", "sharp": sharp, "af": af, "cap": cap, "pacing": "1", "fg": fg, "fg_gen": "auto",
                 "mips": "1024", "texture_detail": "0", "reflex": reflex, "frame_warp": "0"}
       for profile, scale, cap, sharp, af, fg, reflex in (
           ("city-stable-20", "0.60", "20", "0.4", "16x", "off", "boost"), ("city-quality", "0.667", "25", "0.3", "16x", "off", "boost"),
           ("city-performance", "0.5", "30", "0.4", "8x", "off", "boost"), ("city-smooth-40", "0.5", "20", "0.4", "16x", "2x", "boost"),
           ("city-smooth-60", "0.5", "20", "0.4", "16x", "3x", "boost"),
           # (Boost holds the clocks up in every pause of the card, and heat is what holds this one back.)
           ("city-stable-25", "0.60", "25", "0.5", "16x", "off", "on"))},
    "street": {"console": "series-x", "scale": "0.75", "cap": "40", "preset": "K", "sharp": "0.4",
               "af": "8x", "pacing": "0", "vsync": "0", "tearing": "1", "fg": "off", "mips": "256",
               "warm": "1", "frame_warp": "0", "neural": "0", "detail": "0"},
    "metro": {"scale": "0.667", "preset": "K", "sharp": "0.4", "af": "16x", "pacing": "0"},
    "metro-plus": {"scale": "0.667", "preset": "K", "sharp": "0.4", "af": "16x", "pacing": "0"},
    "clear": {"scale": "0.667", "cap": "60", "pacing": "0"},
    "quality": {"scale": "0.667", "cap": "60", "pacing": "0"},
    "balanced": {"scale": "0.58", "cap": "60", "pacing": "0"},
    "performance": {"scale": "0.5", "cap": "60", "pacing": "0"},
    "stable25": {"scale": "0.5", "cap": "25", "pacing": "1"},
}


_SCRIPTS: dict = {}     # {path: (time, size, text)} of the packages' launch scripts read


def _ve_script(root) -> str | None:
    """The text of the package's bin\\launch.ps1 (read, never run; kept by the file's time and size); None when it
    cannot be read."""
    path = os.path.join(root, "bin", "launch.ps1")
    try:
        found = os.stat(path)
        kept = _SCRIPTS.get(path)
        if kept is None or kept[:2] != (found.st_mtime_ns, found.st_size):
            with open(path, encoding="utf-8", errors="replace") as f:
                kept = _SCRIPTS[path] = (found.st_mtime_ns, found.st_size, f.read())
        return kept[2]
    except OSError:
        return None


def _ve_choices(root) -> dict:
    """{key: [values]} that may be saved for the package in `root`: the launcher's own lists cut to what the
    package's own bin\\launch.ps1 takes (features.base_choices: an older package's script stops the start at a value
    it does not list, as "Invalid Cognac setting: sharp" for 0.8), and a profile whose options file the package
    lacks left out. Nothing outside these lists is offered, saved, recommended or applied for that package."""
    choices = features.base_choices(_VE_ALLOWED, _ve_script(root))
    if "COGNAC_MENU_LAYOUT" not in (_ve_script(root) or ""):
        choices["menu_layout"] = []
    choices["profile"] = [p for p in choices["profile"] if p not in _VE_PROFILE_FILES
                          or os.path.isfile(os.path.join(root, "tools", "presets", _VE_PROFILE_FILES[p]))]
    if "ps5-pro" in choices["console"] and not os.path.isfile(os.path.join(root, "tools", "presets", "settings-ps5-pro.ini")):
        choices["console"].remove("ps5-pro")
    if "console" in choices["profile"] and not all(os.path.isfile(os.path.join(root, "tools", "presets", n))
                                                   for n in ("settings-series-x-performance.ini", "settings-city-clear.ini")):
        choices["profile"].remove("console")
    return choices


def _series_x_native(root, values):
    if values.get("console") != "series-x" or values.get("profile") != "series-x-performance" or values.get("output") != "2560x1440":
        return False
    return "$nativeSeriesX1440 =" in (_ve_script(root) or "")


def _ve_file(root) -> dict:
    """cognac-settings.json as it is on the disk: {state ("ok" | "missing" | "unreadable"), why, raw {key: value}
    (the keys the launcher knows, with a value this package takes, as the file holds them), refused {key: value} (a
    key it knows with a value that is not listed: a hand edit, or a value of a newer package than this one, named
    in `newer`), extra {key: value} (keys it does not know)}. A byte order
    mark is read over (Windows PowerShell and some editors write one). The file is NEVER renamed or replaced here:
    until 2026-12-15 a file with a BOM was put aside as .corrupt and the 1080p defaults took its place."""
    path = os.path.join(root, SETTINGS_FILE)
    out = {"state": "ok", "why": None, "raw": {}, "refused": {}, "extra": {}, "newer": [], "path": path}
    choices = _ve_choices(root)
    try:
        with open(path, encoding="utf-8-sig") as f:
            data = json.load(f)
    except FileNotFoundError:
        out.update(state="missing", why="файла нет")
        return out
    except (OSError, ValueError) as err:
        out.update(state="unreadable", why=f"{type(err).__name__}: {err}")
        return out
    if not isinstance(data, dict):
        out.update(state="unreadable", why="в файле не объект JSON")
        return out
    for key, value in data.items():
        if key not in _VE_ALLOWED:
            out["extra"][key] = value
        elif isinstance(value, str) and value in choices[key]:
            out["raw"][key] = value
        else:
            out["refused"][key] = value
            if isinstance(value, str) and value in _VE_ALLOWED[key]:
                out["newer"].append(key)        # a value this launcher knows and this package's script does not
    if _series_x_native(root, out["raw"]):
        out["raw"]["scale"] = "1"
        out["refused"].pop("scale", None)
    return out


def _ve_values(raw: dict, declared) -> dict:
    """The settings as a page shows them and a start takes them: the file's values; for an optional key the file
    does not hold, what its profile turns on by itself (Metro+: the rows of its options file, as far as the runtime
    declares them); else the default."""
    profile = raw.get("profile", _VE_DEFAULTS["profile"])
    own = features.profile_extras(profile, declared) if profile in features.PROFILE_EXTRAS else {}
    return {**_VE_DEFAULTS, **own, **raw}


def _ve_kept(values: dict, declared) -> dict:
    """What of `values` the settings file holds: the 22 keys every package has, always; an optional key only when it
    is not at its default, or when the profile would set it otherwise by itself (then the file must say so). So a
    file of before the optional switches gains none of them until the player turns one on, and a start with another
    profile (bin\\launch.ps1 -ProfileOnce) finds no line of the player's against that profile's own."""
    own = features.profile_extras(values["profile"], declared) if values["profile"] in features.PROFILE_EXTRAS else {}
    return {key: value for key, value in values.items()
            if key in _VE_BASE_KEYS or value != _VE_DEFAULTS[key] or own.get(key, value) != value}


def _ve_profile_sharp(values: dict, choices: dict, previous: str | None) -> str | None:
    """The sharpness choosing a profile sets with its filter: Metro+ with RCAS on takes 1 (about NIS 0.4), where the
    package takes that value; left for a profile that says nothing of sharpness, the 1 goes back to 0.4 with the
    filter. None: the profile's own set (or the player's value) stands."""
    if values["profile"] == "metro-plus":
        return "1" if values.get("upscaler_sharpener") == "rcas" and "1" in choices["sharp"] else "0.4"
    if previous == "metro-plus" and values["sharp"] in features.SHARP_FOR_NIS and "sharp" not in _VE_PROFILE_SETS.get(values["profile"], {}):
        return "0.4"
    return None


def _ve_read(root):
    """The settings a page shows: the file's values, the default for a key it does not hold (or holds wrongly)."""
    return _ve_values(_ve_file(root)["raw"], _ve_declared(root))


def _ve_declared(root) -> list:
    """The optional features the runtime package in `root` declares (cognac-features.json); [] without the file."""
    return features.read_features(root)["features"]


def _ve_context(ctx, root) -> dict:
    """What a switch's availability depends on besides the runtime: the package's files, what its own launch script
    handles, and the selected card."""
    context = {"root": root, "class": None, "vendor": None, "script_keys": features.script_keys(_ve_script(root))}
    hardware = ctx.module("hardware") if hasattr(ctx, "module") else None
    selected = getattr(hardware, "adapter", None)
    if callable(selected):
        try:
            card = selected(ctx) or {}
        except Exception:   # another module's mistake: the card is then not known, and nothing is refused for it
            traceback.print_exc()
            card = {}
        context.update({"class": card.get("class"), "vendor": card.get("vendor"),
                        "adapter": {k: card.get(k) for k in ("name", "vram_mb", "vram_gb")}})
        if "city-nr-ngx" in _ve_declared(root) and card.get("class") in ("rtx30", "rtx40", "rtx50"):
            check = getattr(ctx.module("components"), "city_neural_problem", None)
            if callable(check):
                context["city_nr_problem"] = check(root, card)
    declared = _ve_declared(root)
    if "city-warp-direct" in declared or "city-streamline" in declared:
        component = ctx.module("components") if hasattr(ctx, "module") else None
        if component:
            if "city-warp-direct" in declared:
                context["city_warp_ready"] = bool(component.city_warp_hash(root))
            if "city-streamline" in declared:
                context["city_sl_ready"] = component.city_fg_ready(root, "sl")
                context["city_mfg_ready"] = component.city_fg_ready(root, "mfg")
    return context


def _ve_card_profiles(profiles: list, card, current: dict) -> list:
    """The profiles named after a card are offered on that card (and where the card is not known), and stay in the
    list for a settings file that holds one."""
    if not card or "3060" in str(card) or current.get("profile") in features.CARD_NAMED:
        return profiles
    return [profile for profile in profiles if profile not in features.CARD_NAMED]


def _ve_profiles(root) -> list:
    return _ve_choices(root)["profile"]


def _machine():
    """backend/machine.py: the words and the lists every Cognac page shares."""
    return common.load_by_path("cognac_machine", os.path.join(os.path.dirname(os.path.abspath(__file__)), "machine.py"))


def _ve_profile_name(profile: str) -> str:
    """A profile by the name the pages give it."""
    return _machine().PROFILE_NAMES.get(profile) or {"metro-plus": "Metro+ 2К"}.get(profile, profile)


def package_describe(ctx) -> dict | None:
    """What a start of the active Cognac package gives the runtime (CognacRuntime.describe: the description
    launch_plan gives with the command), for the first page; None for another runtime, or when none is chosen. It
    needs no game folder: what stops a start is preflight's to say."""
    record = active(ctx)
    if not record or record.get("adapter") != CognacRuntime.id:
        return None
    return adapter_of(record["adapter"]).describe(record)


def _ve_optional(declared, current, context=None, choices=None) -> list:
    """The optional switches as the pages draw them: each with its words, whether the active runtime has it and, when
    not, the reason; each value likewise. All of them take effect at the next start."""
    found = features.availability(declared, current, context)
    rows = []
    for row in features.OPTIONAL:
        info = found[row["key"]]
        names = features.VALUE_NAMES.get(row["key"], features.ON_OFF)
        for value in row["values"]:         # a value the package's own script does not take (an older package)
            if choices is not None and value not in choices[row["key"]] and info["values"][value] is None:
                info["values"][value] = "Скрипт запуска этой сборки рантайма не принимает это значение."
        rows.append({"key": row["key"], "label": row["label"], "hint": row["hint"], "group": row["group"],
                     "group_name": features.GROUP_NAMES[row["group"]], "kind": row["kind"],
                     "to": row["env"] or (row["option"] and f"{row['option']} = …") or "; ".join(row["lines"]),
                     "default": row["default"], "experimental": row["experimental"], "with": row["with_key"] or None,
                     "number": list(row["number"]) if row["number"] else None,
                     "toggle": len(row["values"]) == 2 and set(row["values"]) <= {"0", "1", "off", "on"},
                     "on_value": next((v for v in row["values"] if v in ("1", "on")), None),
                     "off_value": next((v for v in row["values"] if v in ("0", "off")), None),
                     "available": info["available"], "reason": info["reason"], "blocked": info.get("blocked"),
                     "note": info.get("note"),
                     "values": [{"value": v, "label": names.get(v, v), "reason": info["values"][v]} for v in row["values"]],
                     "restart": True})
    return rows


def _ve_optional_values(declared, context, key) -> list:
    """The values of an optional switch the active runtime takes now ([] when it does not have the switch)."""
    info = features.availability(declared, {}, context)[key]
    return [value for value, reason in info["values"].items() if info["available"] and reason is None]


def _graphics_memory(root, context, output):
    """Show observations separately from the existing per-resolution planning figures."""
    result = dict(context.get("adapter") or {})
    result["baseline_gb"] = _machine().NEED_VRAM_GB.get(output)
    try:
        with open(os.path.join(root, "logs", "play.log"), "rb") as log:
            log.seek(0, os.SEEK_END)
            log.seek(max(0, log.tell() - 524288))
            data = log.read().decode("utf-8", errors="replace")
    except OSError:
        return result
    samples = [(int(used), int(budget)) for used, budget in
               re.findall(r"the card's own in use (\d+) MB of a budget of (\d+) MB", data)
               if int(budget) > 0 and int(used) > 0][-8:]
    if samples:
        readings = [used for used, _ in samples]
        result.update(last_low_mb=min(readings), last_high_mb=max(readings), budget_mb=samples[-1][1])
    return result


_STATE_LINE = re.compile(r"state now: ((?:[a-z_]+=\S+ ?)+)")
_RATE_LINE = re.compile(r"([\d.]+) fps, ([\d.]+) ms/frame \(.*?, (\d+) draws/frame.*?(?:the card about (\d+)% busy|$)")
_VRAM_LINE = re.compile(r"the card's own in use (\d+) MB of a budget of (\d+) MB")
_LOG_TIME = re.compile(r"^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d)(?:\.\d+)?Z")
SCENE_DRAWS = 1000          # fewer draws a frame is a menu or a load, as the runtime itself counts
LIVE_SECONDS = 20           # the runtime writes its figures each five


def _measured(text: str) -> list:
    """The measured figures in a play.log's text, one dict a report of the runtime: of 1.4.2.1 its own line
    ("state now: ..."), else what the frame-rate and memory lines say (the card's time is then its busy share of the
    frame, and there is no processor's time). A figure that was not measured is None, never 0."""
    out, own, at = [], False, None
    for line in re.sub(r"\x1b\[[0-9;]*m", "", text).splitlines():
        when = _LOG_TIME.match(line)
        if when:
            at = calendar.timegm(time.strptime(when.group(1), "%Y-%m-%dT%H:%M:%S"))
        state = _STATE_LINE.search(line)
        if state:
            said = dict(pair.split("=", 1) for pair in state.group(1).split())
            if not own:
                out, own = [], True
            number = lambda key: float(said[key]) if re.fullmatch(r"\d+(\.\d+)?", said.get(key, "")) else None
            size = lambda key: [int(n) for n in said[key].split("x")] if re.fullmatch(r"\d+x\d+", said.get(key, "")) else None
            limit = said.get("limit")
            out.append({"at": at, "fps": number("fps"), "frame_ms": number("frame_ms"), "draws": number("draws"),
                        "gpu_ms": number("gpu_ms"), "cpu_ms": number("cpu_ms"), "vram_mb": number("vram_mb"),
                        "vram_budget_mb": number("vram_budget_mb"), "ram_mb": number("ram_mb"),
                        "commit_mb": number("commit_mb"), "render": size("render"), "output": size("output"),
                        "upscaler": said.get("upscaler"), "rays": {"on": True, "off": False}.get(said.get("rays")),
                        "neural": said.get("neural"), "neural_runs": number("neural_runs"),
                        "limit": limit if limit in ("gpu", "cpu", "cap") else None})
            continue
        if own:
            continue
        rate = _RATE_LINE.search(line)
        if rate:
            ms = float(rate.group(2))
            out.append({"at": at, "fps": float(rate.group(1)), "frame_ms": ms, "draws": float(rate.group(3)),
                        "gpu_ms": ms * int(rate.group(4)) / 100 if rate.group(4) else None, "cpu_ms": None,
                        "vram_mb": None, "vram_budget_mb": None, "ram_mb": None, "commit_mb": None, "render": None,
                        "output": None, "upscaler": None, "rays": None, "neural": None, "neural_runs": None, "limit": None})
        vram = _VRAM_LINE.search(line)
        if vram and out:
            out[-1].update(vram_mb=float(vram.group(1)), vram_budget_mb=float(vram.group(2)))
    return out


def frame_state(ctx) -> dict:
    """GET /api/runtimes/frame: what the active Cognac package's runtime measured, from the end of its logs\\play.log:
    {active, live (the last report is of now: the game runs), at, reports, now {...} | None: the last report, scene
    {...} | None: of the last session's reports in the world (SCENE_DRAWS draws and more) the median of each figure,
    estimate_gb: the page's planning figure for the output, which is no measurement}. Nothing is measured here and
    nothing is made up: a figure the log does not have is None."""
    record = active(ctx)
    if not record or record.get("adapter") != CognacRuntime.id:
        return {"active": False}
    root = record["path"]
    out = {"active": True, "live": False, "at": None, "reports": 0, "now": None, "scene": None,
           "estimate_gb": _machine().NEED_VRAM_GB.get(_ve_values(_ve_file(root)["raw"], _ve_declared(root))["output"])}
    try:
        with open(os.path.join(root, "logs", "play.log"), "rb") as log:
            log.seek(0, os.SEEK_END)
            log.seek(max(0, log.tell() - 2 * 1024 * 1024))
            text = log.read().decode("utf-8", errors="replace")
    except OSError:
        return out
    reports = _measured(text)
    if not reports:
        return out
    last = reports[-1]
    out.update(now=last, at=last["at"], live=last["at"] is not None and abs(time.time() - last["at"]) < LIVE_SECONDS)
    scenes = [r for r in reports if (r["draws"] or 0) >= SCENE_DRAWS]
    out["reports"] = len(scenes)
    if scenes:
        scene = dict(scenes[-1])
        for key, value in scene.items():
            measured = [r[key] for r in scenes if isinstance(r[key], float)]
            if isinstance(value, float) and measured:
                scene[key] = round(statistics.median(measured), 1)
        # Frames over time, not the middle report's: 1000 over the median frame is its own figure.
        seconds = [(r["fps"], r["frame_ms"]) for r in scenes if r["fps"] and r["frame_ms"]]
        scene["fps"] = round(1000 / statistics.fmean(ms for _fps, ms in seconds), 1) if seconds else None
        named = [r["limit"] for r in scenes if r["limit"]]
        most = statistics.mode(named) if named else None
        scene["limit"] = most if most and named.count(most) * 2 > len(scenes) else None
        scene["vram_peak_mb"] = max((r["vram_mb"] for r in scenes if r["vram_mb"]), default=None)
        out["scene"] = scene
    return out


def _ve_settings(ctx, patch=None, force=False):
    """The Cognac package's settings (cognac-settings.json), read; with `patch` changed first. `force`: the launcher's
    own tests of the write path in an isolated folder (never a page's request)."""
    rec = active(ctx)
    if not rec or rec.get("adapter") != "cognac-package":
        if patch is not None:
            raise ApiError("Сначала выберите Cognac.", status=409)
        return {"active": False}
    root = rec["path"]
    context = _ve_context(ctx, root)
    with _lock:
        file = _ve_file(root)
        declared_file = features.read_features(root)
        declared = declared_file["features"]
        current = _ve_values(file["raw"], declared)
        choices = _ve_choices(root)
        choices["profile"] = _ve_card_profiles(choices["profile"], (context.get("adapter") or {}).get("name"), current)
        if patch is not None:
            if rec.get("status") == "unsupported":
                raise ApiError("Проверьте папку сборки.",status=409)
            if (not ctx.can_run or ctx.isolated) and not force:
                raise ApiError("В режиме просмотра изменения отключены.", status=409)
            if not isinstance(patch, dict) or any(k not in choices or v not in choices[k] for k,v in patch.items()):
                raise ApiError("Проверьте значения настроек.", status=400)
            if not CognacRuntime().detect(root):
                raise ApiError("Пакет Cognac не найден.", status=409)
            if file["state"] == "unreadable":
                # A file the launcher cannot read is never replaced by its defaults behind the player's back.
                raise ApiError(f"{SETTINGS_FILE} не читается ({file['why']}): лаунчер не заменяет файл, который не смог "
                               "прочитать. Исправьте его или сбросьте кнопкой «Сбросить файл настроек».", status=409,
                               file=file["path"])
            before = features.problems(current, declared, context)
            previous = current["profile"]
            # Follow the selected resolution only on the stock pair. Keep manual scales.
            if previous == patch.get("profile", previous) == "series-x-performance" and "scale" not in patch:
                scales = {"2560x1440": "0.5", "1920x1080": "0.667"}
                if patch.get("output") in scales and current["scale"] == scales.get(current["output"]):
                    manifest = common.read_json_file(os.path.join(root, CognacRuntime.MANIFEST), {})
                    if isinstance(manifest, dict) and manifest.get("version") in features.DXGI_BUDGET:
                        if "$nativeSeriesX1440 =" not in (_ve_script(root) or ""):
                            current["scale"] = scales[patch["output"]]
            if patch.get("profile") in _VE_PROFILE_SETS and patch.get("profile") != previous:
                defaults = _VE_PROFILE_SETS[patch["profile"]]
                if patch["profile"] == "series-x-performance":
                    manifest = common.read_json_file(os.path.join(root, CognacRuntime.MANIFEST), {})
                    if isinstance(manifest, dict) and manifest.get("version") in features.DXGI_BUDGET:
                        output = patch.get("output", current["output"])
                        scale = "1" if "$nativeSeriesX1440 =" in (_ve_script(root) or "") else (
                            "0.5" if output == "2560x1440" else "0.667")
                        if output == "2560x1440" and scale == "1":
                            defaults = dict(defaults, sharp="0", af="8x")
                        defaults = dict(defaults, scale=scale,
                                        mips="1024", cap="60")
                # An optional switch is turned on only where the active runtime and its components have it.
                current.update({k: v for k, v in defaults.items() if k not in patch and v in choices[k] and (
                    k not in features.ROWS or v == features.ROWS[k]["default"]
                    or v in _ve_optional_values(declared, context, k))})
            if "profile" in patch and patch["profile"] != previous:
                # A profile's extras (Metro+: the new picture rows) come on with it, as far as the active runtime
                # declares them, and go off again when it is left; each stays a switch of its own afterwards.
                extras = features.profile_extras(patch["profile"], declared, previous)
                current.update({k: v for k, v in extras.items() if k not in patch})
            current.update(patch)
            if _series_x_native(root, current):
                current["scale"] = "1"
            if "city-warp-direct" in declared:
                if patch.get("frame_warp") == "1":
                    current.update(upscaler="dlss", fg="off", fg_gen="auto", mfg_unlocker="0")
                elif patch.get("fg", "off") != "off":
                    current["frame_warp"] = "0"
            if "city-ampere-fg" in declared:
                if patch.get("mfg_unlocker") == "0" and current["fg_gen"] == "dlss" and context["class"] == "rtx30":
                    current.update(fg="off", fg_gen="auto")
                elif patch.get("mfg_unlocker") == "1" and context["class"] == "rtx30":
                    current.update(fg=current["fg"] if current["fg"] in features.HIGH_MULTIPLIERS else "2x",
                                   fg_gen="dlss", upscaler="dlss", frame_warp="0")
                if current["fg_gen"] != "dlss" or current["fg"] == "off" or current["upscaler"] == "off":
                    current["mfg_unlocker"] = "0"
                    if current["fg_gen"] == "dlss":
                        current["fg_gen"] = "auto"
            if "city-nr-ngx" in declared and current["upscaler"] != "dlss" and "neural" not in patch:
                current["neural"] = "0"
            if "city-warp-direct" in declared and current["upscaler"] != "dlss" and "frame_warp" not in patch:
                current["frame_warp"] = "0"
            if "profile" in patch and patch["profile"] != previous and "sharp" not in patch:
                sharp = _ve_profile_sharp(current, choices, previous)
                if sharp is not None:
                    current["sharp"] = sharp
            if patch.get("tearing") == "1" and "vsync" not in patch:
                current["vsync"] = "0"
            if current["vsync"] == "1":
                current["tearing"] = "0"
            if current["fg"] != "off" and current["upscaler"] == "off":
                current["fg"] = "off"
            # Nothing the active runtime does not declare, and no forbidden pairing (Frame Warp with FSR frame
            # generation), is ever written: the reason is said and the file stays as it was.
            new = [text for text in features.problems(current, declared, context) if text not in before]
            if new:
                raise ApiError(" ".join(new), status=409, problems=new)
            # What the file holds besides: keys this launcher does not know, and values it does not list (a hand
            # edit), stay as they are until the player changes that very key. Nothing is replaced silently.
            kept = {k: v for k, v in file["refused"].items() if k not in patch}
            output={**file["extra"], **_ve_kept(current, declared), **kept}
            if file["state"]=="ok" and output!={**file["raw"],**file["extra"],**file["refused"]}:
                backup=os.path.join(root,"backup","profiles")
                if not os.path.realpath(backup).startswith(os.path.realpath(root)+os.sep):
                    raise ApiError("Неверный путь резервной копии.")
                os.makedirs(backup,exist_ok=True)
                with open(file["path"],"rb") as src, open(os.path.join(backup,str(time.time_ns())+".json"),"xb") as out:
                    shutil.copyfileobj(src,out)
                    out.flush()
                    os.fsync(out.fileno())
            common.write_json_file(file["path"], output)
            file = _ve_file(root)
            current = _ve_values(file["raw"], declared)
        refused = [{"key": k, "value": v if isinstance(v, (str, int, float, bool)) or v is None else str(v)[:80],
                    "default": _VE_DEFAULTS[k], "newer": k in file["newer"]} for k, v in file["refused"].items()]
        notes = {}
        if "metro-plus" in choices["profile"]:
            missing = features.profile_missing("metro-plus", declared)
            notes["metro-plus"] = features.METRO_PLUS_NOTE + (
                " Активный рантайм не объявляет: " + ", ".join(missing) + " — эти строки он пропустит." if missing else "")
        # The game's own scaler ("off") silently renders at two thirds.
        # Native rendering needs a working provider at 1.0, including after a reset.
        providers = []
        if context.get("class") in _machine().RTX_CLASSES or (not context.get("class") and current["upscaler"] == "dlss"):
            providers.append(("dlss", ("dlss", "nvngx_dlss.dll")))
        providers.append(("fsr", ("fsr", "amd_fidelityfx_loader_dx12.dll")))
        available = [name for name, rel in providers if name in choices["upscaler"]
                     and _ve_library(ctx, root, name, rel) == "ok"]
        scaler = current["upscaler"] if current["upscaler"] in available else next(iter(available), None)
        return {"active":True, "values":current, "defaults":_VE_DEFAULTS, "choices":choices,
                "native_series_x": _series_x_native(root, current),
                "preset_scaler": scaler,
                "graphics_memory": _graphics_memory(root, context, current["output"]),
                "game":ctx.game_dir(), "root":root, "features": declared,
                "features_file": {"state": declared_file["state"], "label": declared_file["label"],
                                  "experimental": declared_file["experimental"]},
                "optional": _ve_optional(declared, current, context, choices),
                "problems": features.problems(current, declared, context),
                # Two sharpening filters, two scales: said under the sharpness row; and the value to OFFER (a
                # button, never a silent change) when the number held was made for the other filter.
                "sharp_note": features.SHARP_NOTE if "rcas" in _ve_optional_values(declared, context, "upscaler_sharpener") else None,
                "sharp_offer": features.sharp_offer(current, choices["sharp"]),
                "experimental_on": [key for key in features.EXPERIMENTAL_MAIN if features.on(current, key)],
                "file": {"state": file["state"], "why": file["why"], "refused": refused, "name": SETTINGS_FILE},
                "profile_notes": notes, "base_keys": list(_VE_BASE_KEYS)}


def _profile_history(ctx, body=None):
    """Read only this runtime's snapshots. Restores use the normal settings validator."""
    with _lock:
        data=_ve_settings(ctx)
        if not data.get("active"):
            return {"items":[]}
        folder=os.path.join(data["root"],"backup","profiles")
        if not os.path.isdir(folder) or os.path.normcase(os.path.realpath(folder))!=os.path.normcase(os.path.abspath(folder)):
            return {"items":[]}
        items=[]
        for name in sorted(os.listdir(folder),reverse=True):
            if not re.fullmatch(r"\d{16,20}\.json",name): continue
            path=os.path.join(folder,name)
            if os.path.islink(path) or not os.path.isfile(path) or os.path.getsize(path)>1<<20: continue
            if body is not None and name!=body.get("id"): continue
            try:
                with open(path,encoding="utf-8-sig") as f: old=json.load(f)
            except (ValueError,OSError): continue
            if not isinstance(old,dict): continue
            valid={k:v for k,v in old.items() if k in data["choices"] and v in data["choices"][k]}
            prior=_ve_values(valid,data["features"])
            diff={k:v for k,v in prior.items() if data["values"].get(k)!=v and v in data["choices"][k]
                  and (k not in old or k in valid)}
            if body is not None:
                if not diff: raise ApiError("Этот профиль уже выбран.")
                if body.get("diff")!=diff: raise ApiError("Настройки изменились. Откройте историю заново.")
                return _ve_settings(ctx,diff)
            items.append(dict(id=name,time=int(name[:-5])/1e9,diff=diff,profile=prior["profile"]))
            if len(items)>=40: break
        if body is not None: raise ApiError("Копия не найдена.")
        return {"items":items}


def _ve_reset(ctx, body):
    """A settings file the launcher cannot read, put aside and written anew from the defaults: only when asked, only
    with `confirm`, and the unreadable file stays beside it as cognac-settings.json.unreadable-<time>."""
    if body.get("confirm") is not True:
        raise ApiError("Сброс файла настроек не подтверждён.", status=400)
    rec = active(ctx)
    if not rec or rec.get("adapter") != "cognac-package":
        raise ApiError("Сначала выберите Cognac.", status=409)
    if not ctx.can_run or ctx.isolated:
        raise ApiError("В режиме просмотра изменения отключены.", status=409)
    ctx.require_no_game("сбросить файл настроек")
    with _lock:
        file = _ve_file(rec["path"])
        if file["state"] == "ok":
            raise ApiError(f"{SETTINGS_FILE} читается: сбрасывать нечего. Значения меняются на странице «Графика».",
                           status=409)
        aside = None
        if file["state"] == "unreadable":
            aside = file["path"] + time.strftime(".unreadable-%Y%m%d-%H%M%S")
            os.replace(file["path"], aside)
        common.write_json_file(file["path"], {key: _VE_DEFAULTS[key] for key in _VE_BASE_KEYS})
    answer = _ve_settings(ctx)
    answer["kept"] = aside
    return answer


SAFE_FILE = "safe-start"        # <settings folder>\\safe-start.json: a start that failed with an experimental feature on
FAILED_VERDICTS = ("not-started", "crashed", "fatal-log", "no-frame")


def safe_offer(ctx) -> dict | None:
    """«Безопасный запуск» offered by itself: {when, features [labels], text} after a start of this launcher that
    failed (did not start, crashed, ended on a fatal log line, showed no frame; never one the player stopped) while
    an experimental feature was passed to it. Kept in safe-start.json, so it is still offered after the launcher was
    closed; taken back by the next start that goes well, by a safe start, and when the features are switched off."""
    runner = ctx.module("runner") if hasattr(ctx, "module") else None
    supervisor = getattr(runner, "SUP", None)
    snap = None
    try:
        snap = supervisor.snapshot() if supervisor is not None else None
    except Exception:   # the runner's own state: without it only what was kept is known
        traceback.print_exc()
    kept = ctx.read_json(SAFE_FILE, {})
    kept = kept if isinstance(kept, dict) and kept.get("features") else None
    if snap and not snap.get("busy") and snap.get("kind") == "play" and snap.get("settled"):
        describe = snap.get("describe") if isinstance(snap.get("describe"), dict) else {}
        experimental = [key for key in describe.get("experimental") or [] if key in features.ROWS]
        failed = (snap.get("tone") == "bad" or snap.get("verdict") in FAILED_VERDICTS) and not snap.get("stop")
        when = snap.get("ended_at")
        if experimental and not describe.get("safe") and failed:
            fresh = {"when": when, "keys": experimental, "features": [features.ROWS[key]["label"] for key in experimental],
                     "text": str(common.localize(snap.get("verdict_text") or "")) or "Запуск не удался."}
            if not kept or kept.get("when") != when:
                ctx.write_json(SAFE_FILE, fresh)
            kept = fresh
        elif kept and (kept.get("when") or 0) < (when or 0):
            ctx.write_json(SAFE_FILE, {})       # a later start that went well, or a safe one: the offer is spent
            kept = None
    if kept:
        rec = active(ctx)
        if rec and rec.get("adapter") == "cognac-package":
            current = _ve_read(rec["path"])
            if not any(features.on(current, key) for key in kept.get("keys") or []):
                ctx.write_json(SAFE_FILE, {})   # the features were switched off since
                return None
        return {"when": kept.get("when"), "features": kept.get("features") or [],
                "text": "Последний запуск с функциями «" + "», «".join(kept.get("features") or []) + "» не удался: "
                        + str(kept.get("text") or "")}
    return None


def notices(ctx) -> dict:
    """GET /api/runtimes/notices: what a page must say prominently: {alerts (backend/machine.py alerts: a chosen
    upscaler whose library is missing or did not pass its check, before a start; a last run whose upscaler did not
    work, after it), safe_offer}. The shell shows them on every page."""
    hardware = ctx.module("hardware") if hasattr(ctx, "module") else None
    found = []
    rec = active(ctx)
    if hardware is not None and hasattr(hardware, "pc") and rec and rec.get("adapter") == "cognac-package":
        try:
            found = hardware.pc(ctx).get("alerts") or []
        except Exception:   # another module's mistake must not take every page's banner row with it
            traceback.print_exc()
    return {"alerts": found, "safe_offer": safe_offer(ctx)}


def _ve_library(ctx, root, key, rel) -> str:
    """"ok" | "missing" | "changed": a component's files by the components module's own check (SHA-256 against the
    pinned list, remembered per file state); by the file's presence alone when that module did not load."""
    if not os.path.isfile(os.path.join(root, "bin", *rel)):
        return "missing"
    components = ctx.module("components") if hasattr(ctx, "module") else None
    inspect_one = getattr(components, "inspect", None)
    if callable(inspect_one):
        try:
            import pathlib
            found = inspect_one(pathlib.Path(root) / "bin", key)
            return "ok" if found.get("ok") else ("missing" if found.get("missing") and not found.get("changed") else "changed")
        except Exception:   # the check itself failed: the file is there, and that is all that is known
            traceback.print_exc()
    return "ok"


def cognac_info(ctx) -> dict:
    """What the active Cognac runtime has, for backend/machine.py (the capability checks, the alerts and the
    recommendation): {active, root, cache, name, label, experimental, version, features (declared), features_file,
    upscalers, profiles, outputs, fg, choices, files {dlss, fsr, xess, streamline}, files_state {dlss, fsr}, reflex
    (the value a start gives: the switch, else the active profile's options file), values, settings_file}.
    {"active": False} when the active runtime is not a Cognac package. Reads files only."""
    rec = active(ctx)
    if not rec or rec.get("adapter") != "cognac-package":
        return {"active": False}
    root = rec["path"]
    file = _ve_file(root)
    declared_file = features.read_features(root)
    declared = declared_file["features"]
    current = _ve_values(file["raw"], declared)
    base = _ve_choices(root)
    hardware = ctx.module("hardware") if hasattr(ctx, "module") else None
    selected = getattr(hardware, "adapter", None)
    try:
        card = (selected(ctx) or {}).get("name") if callable(selected) else None
    except Exception:       # as in _ve_context: the card is then not known
        traceback.print_exc()
        card = None
    profiles = base["profile"] = _ve_card_profiles(base["profile"], card, current)
    allowed = {key: [v for v in values if v in base[key]] or [features.ROWS[key]["default"]]
               for key, values in features.choices(declared).items()}
    choices = {**base, **allowed}

    def there(*rel):
        return os.path.isfile(os.path.join(root, "bin", *rel))

    reflex = None
    try:
        with open(os.path.join(root, "tools", "presets", features.preset_file(current)), encoding="utf-8",
                  errors="replace") as f:
            found = re.search(r"^\s*reflex\s*=\s*([a-z]+)", f.read(), re.M)
            reflex = found.group(1) if found else None
    except OSError:
        pass
    if "reflex" in declared and current.get("reflex", "preset") != "preset":
        reflex = current["reflex"]
    return {"active": True, "root": root, "cache": os.path.join(root, "cache"), "name": "Cognac",
            "label": declared_file["label"] or "Cognac", "experimental": declared_file["experimental"],
            "version": rec.get("version"), "features": declared, "features_file": declared_file["state"],
            "upscalers": list(base["upscaler"]), "profiles": profiles, "outputs": list(base["output"]),
            "fg": allowed["fg"], "choices": choices,
            "files": {"dlss": there("dlss", "nvngx_dlss.dll"), "fsr": there("fsr", "amd_fidelityfx_loader_dx12.dll"),
                      "xess": there("xess", "libxess.dll"), "streamline": there("streamline", "sl.interposer.dll")},
            "files_state": {"dlss": _ve_library(ctx, root, "dlss", ("dlss", "nvngx_dlss.dll")),
                            "fsr": _ve_library(ctx, root, "fsr", ("fsr", "amd_fidelityfx_loader_dx12.dll"))},
            "reflex": reflex, "values": current, "settings_file": file["state"]}


def _ve_check(ctx, refresh=False):
    import pathlib
    info = _ve_settings(ctx)
    if not info["active"]:
        return {"active":False}
    root = pathlib.Path(info["root"])
    checks = []
    def add(label, detail, good):
        checks.append({"label":label, "text":detail, "state":"ok" if good else "note" if good is None else "warn"})
    # The card, its memory, the driver and the recommendation: the one account of this PC (hardware.pc, made by
    # backend/machine.py), the same every page shows. Never the card's name alone, never a profile of another card.
    hardware = ctx.module("hardware")
    facts = (hardware.facts(ctx) or {}) if hardware else {}
    pc = hardware.pc(ctx, refresh=refresh) if hardware and hasattr(hardware, "pc") else {}
    gpu = pc.get("adapter") or {}
    ram = (pc.get("ram") or {}).get("total_gb") or facts.get("ram_gb")
    vram = gpu.get("vram_gb")
    shared = gpu.get("shared_mb")
    add("Видеокарта", (f"{gpu['name']} · {gpu['kind_name']} · {vram if vram is not None else '—'} ГБ собственной памяти"
                       + (f" · общая память {round(shared / 1024, 1)} ГБ (не видеопамять)" if shared else "")) if gpu
        else "Нет данных", (vram >= 8 if vram is not None else None) if gpu.get("kind") != "integrated" else False)
    used = pc.get("used") or {}
    add("Адаптер последнего запуска", (used["name"] + (" · совпадает с выбранным" if gpu.get("id") in (used.get("matches") or [])
                                                        else " · не тот, для которого идёт расчёт"))
        if used.get("known") else "неизвестно · " + str(used.get("why") or "запустите игру"),
        (gpu.get("id") in (used.get("matches") or [])) if used.get("known") else None)
    driver = gpu.get("driver")
    add("Драйвер видеокарты", f"Версия {driver}" if driver else "Версия не определена", True if driver else None)
    page = facts.get("page_mode")
    add("Файл подкачки Windows", {"auto":"Размер выбирает Windows", "system":"Системный размер",
        "custom":"Задан диапазон", "fixed":"Фиксированный размер", "none":"Файл подкачки не обнаружен"}.get(page,"Нет данных")
        + f" · лимит выделения {facts.get('commit_limit_gb') or '—'} ГБ", page in ("auto","system","custom") if page else None)
    try:
        import winreg
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers") as k:
            mode = winreg.QueryValueEx(k, "HwSchMode")[0]
    except (OSError, ImportError):
        mode = None
    add("Аппаратное планирование GPU", {1:"Выключено в Windows",2:"Включено в Windows"}.get(mode,
        "Windows использует системный выбор. Точное состояние неизвестно."), True if mode == 2 else None)
    title = pathlib.Path(info["game"])/"game_scarlett_master.exe"
    ok = bool(info["game"]) and title.is_file() and title.stat().st_size > 0
    add("Файлы игры", str(title) if ok else "Укажите папку с game_scarlett_master.exe в настройках.", ok)
    missing = [v for v in ("bin/Cognac.exe","bin/launch.ps1","bin/D3D12/D3D12Core.dll",
        "tools/presets/settings-city-v2.ini","tools/presets/settings-city-clear.ini","cognac-settings.json") if not (root/v).is_file()]
    add("Cognac", "Не найдены " + ", ".join(missing) if missing else "EXE, Direct3D 12 и профили на месте", not missing)
    file = info["file"]
    if file["state"] == "unreadable":
        add("Файл настроек", f"{file['name']} не читается ({file['why']}): запуск остановится. Лаунчер файл не заменяет.", False)
    elif file["refused"]:
        add("Файл настроек", "Значения не из списка: " + ", ".join(f"{r['key']}={r['value']}" for r in file["refused"])
            + " — запуск с ними остановится; выберите значение на странице «Графика».", False)
    declared_state = info["features_file"]["state"]
    add("Возможности рантайма", {"ok": "cognac-features.json: " + (", ".join(info["features"]) or "список пуст"),
                                  "missing": "Файла cognac-features.json нет: дополнительные функции выключены",
                                  "broken": "cognac-features.json не читается: дополнительные функции выключены"}[declared_state],
        True if declared_state == "ok" else None if declared_state == "missing" else False)
    manifest = common.read_json_file(str(root/"tools/cognac-shaders.json"), {})
    if not isinstance(manifest, dict): manifest = {}
    matched = 0
    for name, digest in manifest.items():
        if not re.fullmatch(r"[0-9a-zA-Z_.-]+",name): continue
        try:
            path = root/"bin/shader-replace"/name
            if path.is_file() and path.stat().st_size < 32*1024*1024 and hashlib.sha256(path.read_bytes()).hexdigest()==digest:
                matched += 1
        except OSError: pass
    add("Замены шейдеров", f"SHA-256 совпадает у {matched} из {len(manifest)} файлов" if manifest else "Нет контрольного списка",
        bool(manifest) and matched == len(manifest))
    cache = root/"cache/pipelines"
    ready = all((cache/name).is_file() and (cache/name).stat().st_size>0 for name in ("created-pipelines.bin","created-shaders.bin"))
    add("Кэш пайплайнов", ("Индексы на месте" if ready else "Прогрейте кэш на вкладке «Шейдеры»") +
        (" · прогрев при запуске включён" if info["values"]["warm"]=="1" else " · прогрев выключен"),ready)
    for row in pc.get("checks") or []:
        if row["id"] in ("d3d12", "dlss", "fsr", "xess", "reflex", "fg"):
            add(row["label"] + " в рантайме" if row["id"] != "d3d12" else row["label"],
                row["state_text"] + " · " + row["text"],
                True if row["state"] == "yes" else None)
    if gpu.get("vendor")=="nvidia":
        heap = None
        logs = [root/"logs/play.log",root/"logs/city-v2-validation/play.log"]
        for log in sorted([v for v in logs if v.is_file()],key=lambda k:k.stat().st_mtime,reverse=True):
            with log.open("rb") as f: head = f.read(32768).decode("utf8","replace")
            if "Cognac.exe" not in head: continue
            match = re.search(r"shader heap: (\d+) MiB",head)
            if match:
                heap=int(match[1])
                break
        add("Профиль NVIDIA при последнем запуске", (f"Память шейдеров {heap} МиБ" if heap else "Запустите игру для проверки") +
            (" — мало. Если профиля драйвера NVIDIA для Cognac.exe ещё нет, Windows при запуске игры спросит права "
             "администратора: согласитесь, и станет 2048 МиБ" if heap and heap<1024 else ""),
            heap>=1024 if heap else None)
    code, procs = common.quiet_run([os.path.join(os.environ.get("SystemRoot",r"C:\Windows"),"System32","tasklist.exe"),"/FO","CSV","/NH"],timeout=4) if ctx.can_run else (None, "")
    overlap = [n for n in ("DS4Windows.exe","reWASD.exe","InputMapper.exe","JoyToKey.exe","x360ce.exe")
               if '"'+n.lower()+'"' in procs.lower()]
    add("Переназначение геймпада", ", ".join(overlap) if overlap else "Известные программы не обнаружены" if code==0 else "Нет данных",
        not overlap if code==0 else None)
    free = round(shutil.disk_usage(root).free/2**30,1)
    add("Оперативная память и диск", f"{ram or '—'} ГБ ОЗУ · свободно {free} ГБ на диске кэша", free>=10 and ram>=15 if ram else None)
    # The recommendation is the one of this PC's account: for the selected adapter, by its class and its own
    # memory, with its own label ("Рекомендуется для RTX 4060 · 8 ГБ"), and for the output the settings hold NOW
    # (until 2026-12-15 a button "Профиль RTX 3060" wrote 1920x1080 for any card); an unknown adapter gets the
    # general conservative values and is asked to name its configuration.
    advice = pc.get("recommendation") or {}
    values = {k: v for k, v in (advice.get("values") or {}).items()
              if k in info["choices"] and v in info["choices"][k]}
    if values:
        values["warm"] = "1"
    names = {"profile": "Профиль графики", "console": "Профиль консоли", "output": "Разрешение", "scale": "Масштаб рендера",
             "upscaler": "Масштабирование", "preset": "Модель DLSS", "sharp": "Резкость", "af": "Фильтрация текстур",
             "fg": "Генерация кадров", "cap": "Лимит FPS", "mips": "Кэш текстур, МиБ", "warm": "Прогрев по индексу",
             "texture_detail": "Детализация текстур"}
    changes = [{"key": k, "label": names.get(k, k), "old": info["values"].get(k), "new": v}
               for k, v in values.items() if info["values"].get(k) != v]
    return {"active": True, "checks": checks, "recommended": {c["key"]: c["new"] for c in changes},
            "recommendation": {key: advice.get(key) for key in (
                "label", "basis", "measured", "summary", "reasons", "warnings", "prompt", "output_name", "model",
                "vram_gb", "adapter")},
            "changes": changes, "alerts": pc.get("alerts") or [],
            "adapters": [{"id": a["id"], "name": a["name"], "kind_name": a["kind_name"], "vram_gb": a["vram_gb"]}
                         for a in pc.get("adapters") or []],
            "selected": pc.get("selected"), "fixture": pc.get("fixture")}


class CognacRuntime:
    """The bundled Cognac integration. The package owns its profiles, cache and saves. Several such packages may
    stand side by side (the project's own runtime, a new build to try, the experimental Cognac Next): each is its
    folder, with its own cognac-settings.json, cache, data and logs, and says what it can do in
    cognac-features.json."""

    id = "cognac-package"
    name = "Cognac"
    family = "cognac-engine"
    features = ("prepare", "process-mark")
    safe_start = True                # command(..., safe=True): a start with the experimental features off
    EXE = os.path.join("bin", "Cognac.exe")
    SCRIPT = os.path.join("bin", "launch.ps1")
    PRESET = os.path.join("tools", "presets", "settings-city-v2.ini")
    MANIFEST = "cognac-runtime.json"
    BRAND = b"Cognac build"

    def kind(self, record: dict):
        """The package's own name where its cognac-features.json gives one ("Cognac Next"), else "Cognac"."""
        return record.get("runtime_label") or self.name

    def detect(self, root):
        # {"format": 1, "runtime": "Cognac"}, and from runtime 1.4.0.0 its "version" as well. Nothing else: the
        # released launchers take the file only so, and what a runtime can do is said in cognac-features.json.
        data = common.read_json_file(os.path.join(root, self.MANIFEST), None)
        if (not isinstance(data, dict) or data.get("format") != 1 or data.get("runtime") != "Cognac"
                or set(data) - {"format", "runtime", "version"}
                or ("version" in data and not isinstance(data["version"], str))):
            return []
        return [{"adapter": self.id, "path": root}]

    def inspect(self, record):
        root = record["path"]
        exe = os.path.join(root, self.EXE)
        check = check_cli_exe(exe)
        problems = list(check["problems"])
        notes = []
        if not self.detect(root):
            problems.append(_problem(Msg('The Cognac runtime manifest is missing or invalid.'), path=root))
        declared = features.read_features(root)
        branded = bool(find_markers(exe, (self.BRAND,))[self.BRAND]) if not problems else False
        if not problems and check["prefix"] not in {"COGNAC", "LARP"}:
            problems.append(_problem(Msg('The executable is not a Cognac runtime build.'), path=exe))
        elif not problems and not branded:
            # A package that names itself in cognac-features.json (a label) is taken by that word and its command
            # line: an experimental runtime built on another code base need not carry the build's mark.
            if declared["state"] == "ok" and declared["label"]:
                notes.append(tr('The executable does not carry the Cognac build mark: the package is taken by its cognac-features.json ("{0}").', declared["label"]))
            else:
                problems.append(_problem(Msg('The executable is not a Cognac runtime build.'), path=exe))
        if declared["state"] == "broken":
            notes.append(Msg('cognac-features.json does not read: no optional feature of this runtime is offered.'))
        for rel in (self.SCRIPT, self.PRESET):
            path = os.path.join(root, rel)
            if not os.path.isfile(path):
                problems.append(_problem(tr('A Cognac runtime file is missing: {0}.', rel), path=path))
        identity = _exe_identity(exe, record.get("identity"))
        identity.update(package_identity(root, exe, identity.get("sha256"), notes))
        identity.update(starter=self.SCRIPT, starters=[self.SCRIPT], settings_file=self.PRESET, exe_rel=self.EXE)
        record.update(exe=exe, prefix=check["prefix"], family=self.family, roles=check["roles"],
                      identity=identity, problems=problems, notes=notes,
                      version=identity.get("version"), build=self.build_name(root), sha256=identity.get("sha256"),
                      runtime_features=declared["features"], runtime_label=declared["label"],
                      experimental=declared["experimental"],
                      consoles={mode: {"file": self.SCRIPT} for mode in CONSOLES},
                      mapped=[Msg('Uses the Cognac profile and the package’s own cache, saves and logs.'),
                              Msg('Known pipelines are warmed automatically at startup. Prepare builds cached pipelines and exits.')],
                      limits=[])
        return record

    def build_name(self, root):
        """What the package is a build of, in its own words: BUILD.txt's first line ("Cognac v1.4.0.0 - City ..."),
        else "City". Never a graphics card's name: the package is the same on every card."""
        try:
            with open(os.path.join(root, "BUILD.txt"), encoding="utf-8", errors="replace") as f:
                line = f.readline().strip()
        except OSError:
            line = ""
        found = re.search(r"-\s*(.+)$", line)
        return (found.group(1).strip() if found else "City")[:60]

    def command(self, ctx, record, prepare, safe=False, label=None):
        """The start through the package's own bin\\launch.ps1, always in its profile mode (-CognacMode: the script
        then reads cognac-settings.json itself and those settings win over user.env; without it a start would take
        user.env as it is). `-Set` is added only for what that script would not do (backend/features.py set_words):
        the optional variables an older script does not know, and a safe start (`safe`: COGNAC_SAFE_MODE=1 and the
        experimental features off for this start; nothing is written). `label`: the session's name in logs\\runs
        (letters, digits, _ . -)."""
        root = record["path"]
        script = os.path.join(root, self.SCRIPT)
        shell = os.path.join(os.environ.get("SystemRoot", r"C:\Windows"), "System32", "WindowsPowerShell",
                             "v1.0", "powershell.exe")
        if label is not None and not re.fullmatch(r"[A-Za-z0-9_.-]{1,40}", str(label)):
            raise ApiError("Метка сеанса: латинские буквы, цифры, _ . - (не больше 40).", status=400)
        args = [shell, "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script,
                "-GameDirectory", ctx.game_dir(), "-CognacMode", "clear", "-Launcher",
                "-Label", label or ("cognac-prewarm" if prepare else "cognac-safe" if safe else "cognac-play")]
        file = _ve_file(root)
        raw = dict(file["raw"])                 # the file's own content: what the script will read
        declared = _ve_declared(root)
        cfg = _ve_values(raw, declared)
        if cfg["console"] == "series-s":
            args.append("-SeriesS")
        if prepare:
            args.append("-WarmCache")
        script_text = _ve_script(root)
        if safe and features.script_safe(script_text):
            args.append("-SafeMode")            # the script leaves the experimental rows out itself, lines too
        words, notes = features.set_words(raw, declared, script_text, safe=bool(safe), root=root)
        requests = {}
        if "city-warp-direct" in declared and cfg["frame_warp"] == "1" and not (safe or prepare):
            module = ctx.module("components") if hasattr(ctx, "module") else None
            verified = module.city_warp_hash(root, fresh=True) if module else None
            if verified and cfg["upscaler"] == "dlss" and cfg["fg"] == "off":
                requests["COGNAC_FRAME_WARP_SHA256"] = verified
            else:
                requests["COGNAC_FRAME_WARP"] = "0"
                notes.append("Frame Warp отключён. Проверьте модель, DLSS и генерацию кадров.")
        if "city-streamline" in declared:
            requests["COGNAC_MFG_UNLOCKER"] = "0"
            if cfg["fg_gen"] == "dlss" and cfg["fg"] != "off":
                module = ctx.module("components") if hasattr(ctx, "module") else None
                gpu = module.city_gpu(ctx, {"features": declared}) if module else None
                compat = (gpu == "rtx30" and "city-ampere-fg" in declared and "mfg-unlocker" in declared
                          and cfg["mfg_unlocker"] == "1")
                if (safe or prepare or not (compat or gpu in ("rtx40", "rtx50")) or
                        not module.city_fg_ready(root, "mfg" if compat else "sl")):
                    requests["COGNAC_FRAME_GENERATION"] = "off"
                    notes.append("Генерация DLSS отключена для этого запуска. Проверьте видеокарту и компоненты.")
                else:
                    requests["COGNAC_FG_BACKEND"] = "streamline"
                    requests["COGNAC_MFG_UNLOCKER"] = "1" if compat else "0"
        if "city-store" in declared:
            prefs = ctx.read_json("city-store", {}) if hasattr(ctx, "read_json") else {}
            for key, name in (("ultimateEdition", "ULTIMATE"), ("viceCityPack", "VICE_CITY")):
                enabled = not (safe or prepare) and isinstance(prefs, dict) and prefs.get(key) is True
                requests["COGNAC_REQUEST_" + name] = "1" if enabled else "0"
        if requests:
            words = [w for w in words if w.partition("=")[0] not in requests]
            words.extend(name + "=" + value for name, value in requests.items())
        if words:
            args += ["-Set", ",".join(words)]
        expected = features.predict(raw, declared, bool(safe), root)
        expected["env"].update(requests)
        return {"argv": args, "cwd": root, "env": {}, "dropped": [], "notes": notes,
                "starter": self.SCRIPT, "describe": self.describe(record, safe, expected), "set": words,
                "expected": expected}

    def describe(self, record, safe=False, expected=None) -> dict:
        """What a start of this package gives the runtime, in the fields the pages show: the first page before a
        start and the run's own record are this one answer, made of the same prediction as the command
        (backend/features.py predict). A size is [width, height]; `render` is None where the title picks its own
        (the upscaler is off), and so is `output` at a size no runtime has. `summary`: the first page's line, part
        by part, and the other words of a page (`upscaler_text`, `smoothing`) in Russian, as all a Cognac package
        says."""
        root = record["path"]
        raw = dict(_ve_file(root)["raw"])
        declared = _ve_declared(root)
        expected = expected or features.predict(raw, declared, bool(safe), root)
        cfg = _ve_values(features.safe_settings(raw) if safe else raw, declared)
        passed = expected["env"]
        multiplier = passed.get("COGNAC_FRAME_GENERATION", "off")
        generated = int(multiplier[:-1]) if multiplier != "off" else 0
        generator = passed.get("COGNAC_FRAME_GENERATOR")
        known = cfg["output"] not in _machine().NEAREST_OUTPUT
        output = [int(side) for side in cfg["output"].split("x")] if known else None
        size = features.render_size(cfg["output"], cfg["scale"]) if known and cfg["upscaler"] != "off" else None
        render = [int(side) for side in size.split("x")] if size else None
        upscaler = {"dlss": f"DLSS, пресет {cfg['preset']}", "fsr": "FSR"}.get(cfg["upscaler"], "апскейлер игры")
        console_name = {"series-s": "Series S", "series-x": "Series X", "ps5-pro": "PS5 Pro"}[cfg["console"]]
        custom_console = cfg["console"] == "ps5-pro" or cfg["profile"] == "console"
        profile_name = console_name if custom_console else _ve_profile_name(cfg["profile"])
        words = [console_name, f"профиль «{profile_name}»",
                 f"{upscaler}: {render[0]}×{render[1]} → {output[0]}×{output[1]}" if render
                 else f"{upscaler}, вывод " + (f"{output[0]}×{output[1]}" if output else "выберет игра")]
        if custom_console:
            words.pop(1)
        if generated:
            words.append(f"генерация кадров {generated}×"
                         + (f" ({features.VALUE_NAMES['fg_gen'].get(generator, generator)})" if generator else ""))
        words += [f"до {cfg['cap']} кадров/с", "без рамки, во весь экран" if cfg["mode"] == "borderless" else "в окне"]
        if safe:
            words.append("безопасный запуск: экспериментальные функции выключены")
        return {"runtime": self.id, "profile_id": "cognac-" + cfg["profile"],
                "profile_name": "Cognac: " + profile_name,
                "console_profile": cfg["console"],
                "console": "series-x" if cfg["console"] == "ps5-pro" else cfg["console"], "upscaler": cfg["upscaler"], "upscaler_text": upscaler,
                "output": output, "render": render, "render_scale": float(cfg["scale"]) if render else None,
                "anisotropy": cfg["af"], "fullscreen": cfg["mode"] == "borderless",
                "frame_gen": generated, "frame_generator": generator, "fps_cap": int(cfg["cap"]),
                "smoothing": {"dlss": "Сглаживание: DLSS (игра рисует со сдвигом кадра и отдаёт сглаживание апскейлеру)",
                              "fsr": "Сглаживание: FSR (игра рисует со сдвигом кадра и отдаёт сглаживание апскейлеру)"}.get(
                                  cfg["upscaler"], "Сглаживание: собственный апскейлер игры"),
                "summary": words, "warnings": [],
                "rays": features.preset_rays(features.safe_settings(raw) if safe else cfg, root),
                "dlss_preset": cfg["preset"] if cfg["upscaler"] == "dlss" else None,
                "neural": passed.get("COGNAC_NEURAL_RENDERING") == "1",
                "experimental": features.experimental_on(expected), "safe": bool(safe)}


def _package_runtime(root: str):
    """(exe, starters running it) of a package whose executable is not where it was remembered, or None."""
    for exe in package_exes(root):
        if not has_cli_help(exe):
            continue
        runs = starters_running(root, exe, settings_prefix(exe)[0])
        if runs:
            return exe, runs
    return None


def _package_records(folder: str) -> list[dict]:
    """The runtime records a folder holds as a package (not inspected): a fork package for each executable a starter at
    its top runs with --execute (one per folder), a VIctory release for a VIctory executable its .cmd beside it runs,
    an executable alone otherwise."""
    folder = os.path.abspath(folder)
    out, package = [], None
    for exe in package_exes(folder):
        if not has_cli_help(exe):
            continue
        prefix, _roles = settings_prefix(exe)
        family = family_of_prefix(prefix)
        runs = starters_running(folder, exe, prefix)
        if runs and _victory_release(family, folder, exe, runs):
            out.append({"adapter": "victory-cli", "path": exe})
        elif runs and package is None:
            package = {"adapter": "fork-package", "path": folder, "exe": exe, "family": family}
            out.append(package)
        elif not runs:
            out.append({"adapter": family + "-cli", "path": exe})
    return out


def _victory_release(family: str, root: str, exe: str, runs: list) -> bool:
    """A VIctory release: its executable at the top, run straight by the .cmd beside it (Play-VIctory.cmd). Its own
    adapter (victory-cli) knows it; any other layout of any family is a fork package."""
    return family == "victory" and os.path.normcase(os.path.dirname(exe)) == os.path.normcase(root) and all(
        r.get("how") == "cmd" for r in runs)


ADAPTERS = {a.id: a for a in (LeonidaScript(), VictoryScript(), CliRuntime("victory"), CliRuntime("leonida"),
                              CliRuntime("larp"), ForkPackage(), CognacRuntime())}


def adapter_of(adapter_id: str | None):
    """The adapter of a record: a fixed one, or "<family>-cli" for any family named by a settings prefix."""
    if not adapter_id:
        return None
    adapter = ADAPTERS.get(adapter_id)
    if adapter is None and adapter_id.endswith("-cli") and re.fullmatch(r"[a-z][a-z0-9]{1,31}-cli", adapter_id):
        adapter = CliRuntime(adapter_id[:-4])
    return adapter


def _kind(adapter, record: dict):
    if adapter is None:
        return record.get("adapter", "?")
    kind = getattr(adapter, "kind", None)
    return kind(record) if callable(kind) else adapter.name




def _console(ctx) -> str:
    config = ctx.module("config")
    try:
        console = config.describe(ctx).get("console") if config is not None else None
    except Exception:   # noqa: BLE001 (config is another module: its failure falls back to the default)
        console = None
    return console if console in CONSOLES else "series-s"


# ---------------------------------------------------------------- identifying what a path holds

def runtime_id(adapter: str, path: str) -> str:
    return hashlib.sha1(f"{adapter}|{os.path.normcase(os.path.abspath(path))}".encode("utf-8")).hexdigest()[:12]


def _status(record: dict) -> str:
    """"unsupported" when something stops a start, "partial" when it starts but something does not reach it or was
    not verified (each one is listed), "supported" when nothing is left: never decided by a file's name."""
    if record.get("problems") or adapter_of(record.get("adapter")) is None:
        return "unsupported"
    return "partial" if record.get("limits") else "supported"


def _label(record: dict) -> str:
    adapter = adapter_of(record.get("adapter"))
    name = str(common.localize(_kind(adapter, record))) if adapter else record.get("adapter", "?")
    parts = [name]
    if record.get("version"):
        parts.append("v" + str(record["version"]).lstrip("vV"))
    build = record.get("build")
    if build:
        parts.append(build)
    identity = record.get("identity") or {}
    if identity.get("branch"):
        parts.append(identity["branch"])
    commit = identity.get("commit")
    if commit:
        parts.append(commit)
    sha = record.get("sha256")
    if sha:
        parts.append("#" + sha[:8])
    return " · ".join(parts)


def inspect(record: dict) -> dict:
    """Checks a runtime record again (files, build, compatibility) and returns it with status and label."""
    adapter = adapter_of(record.get("adapter"))
    record = dict(record)
    if adapter is None:
        record.update(problems=[_problem(tr('Unknown runtime kind "{0}".', record.get("adapter")))], limits=[])
    else:
        try:
            record = adapter.inspect(record)
        except Exception as err:   # noqa: BLE001 (a file that cannot be read must not stop the launcher)
            traceback.print_exc()
            record.update(problems=[_problem(tr('The runtime could not be checked: {0}: {1}', type(err).__name__, err))],
                          limits=[])
    if record.get("problems"):
        record["limits"] = []       # what would not apply matters only to a runtime that starts the game
    # Stored as said now (a text read back from runtimes.json is no longer a Msg); _in_language checks again in
    # another language.
    record["problems"] = common.localize(record.get("problems") or [])
    record["limits"] = common.localize(record.get("limits") or [])
    record["notes"] = common.localize(record.get("notes") or [])
    record["mapped"] = common.localize(record.get("mapped") or [])
    record["status"] = _status(record)
    record["label"] = _label(record)
    record["kind"] = str(common.localize(_kind(adapter, record))) if adapter else record.get("adapter")
    record["checked"] = time.time()
    record["checks"] = CHECKS
    record["language"] = _checked_as()          # its texts are in this language: checked again in another
    record["id"] = runtime_id(record["adapter"], record["path"])
    return record


def identify(path: str) -> list[dict]:
    """The runtimes `path` holds (a runtime folder, a package, a checkout, or one executable), each inspected. A folder
    is looked at with its executables at its top, in bin\\ and in target\\<build>\\; an executable a package's starter
    runs is that package's runtime. Decided by the files' contents only."""
    path = os.path.abspath(path)
    found: list[dict] = []
    if os.path.isfile(path):
        if not path.lower().endswith(".exe"):
            return []
        # An executable inside a Leonida checkout is that checkout's runtime.
        root = _checkout_of(path)
        if root:
            return [inspect({"adapter": "leonida-script", "path": root})]
        prefix, _roles = settings_prefix(path)
        family = family_of_prefix(prefix)
        if has_cli_help(path):
            for root in package_roots(path):
                cognac = ADAPTERS["cognac-package"]
                if os.path.normcase(path) == os.path.normcase(os.path.join(root, cognac.EXE)):
                    branded = cognac.detect(root)
                    if branded:
                        return [inspect(branded[0])]
                runs = starters_running(root, path, prefix)
                if not runs:
                    continue
                if _victory_release(family, root, path, runs):
                    return [inspect({"adapter": "victory-cli", "path": path})]
                # The executable of a package with a starter: the record is the package's.
                return [inspect({"adapter": "fork-package", "path": root, "exe": path, "family": family})]
        # Not a runtime by its contents (or one alone): inspected anyway so that the user sees what it is and why.
        return [inspect({"adapter": family + "-cli", "path": path})]
    if not os.path.isdir(path):
        return []
    for adapter in (ADAPTERS["cognac-package"], ADAPTERS["leonida-script"], ADAPTERS["victory-script"]):
        for record in adapter.detect(path):
            found.append(inspect(record))
    if found:
        return found
    for record in _package_records(path):
        found.append(inspect(record))
    return found


def identify_folder_or_below(path: str) -> list[dict]:
    """identify() of a path the user names (or one of the launcher's own places): a folder that holds no runtime in a
    layout of its own is looked into one level down, so that a package keeping its runtime in a folder of its own
    (Launcher\\ beside Game\\, Larp\\ inside the folder it was extracted to) is found from its outer folder."""
    records = identify(path)
    if records or not os.path.isdir(path):
        return records
    try:
        names = sorted(os.listdir(path), key=str.lower)
    except OSError:
        return []
    for name in names[:64]:
        sub = os.path.join(path, name)
        if name.lower() in SKIP_DIRS or not os.path.isdir(sub):
            continue
        records += identify(sub)
    return records


def _checkout_of(exe: str) -> str | None:
    parts = os.path.normpath(exe).split(os.sep)
    low = [p.lower() for p in parts]
    if len(parts) >= 5 and low[-4:-2] == ["d3d12", "target"] and low[-1] == "leonida.exe":
        root = os.sep.join(parts[:-4])
        if os.path.isfile(os.path.join(root, LeonidaScript.SCRIPT)):
            return root
    return None


def _candidate_exes(folder: str) -> list[str]:
    """The executables of a folder that may be runtimes: by size (MIN_EXE_BYTES..MAX_EXE_MB) and by not being the
    game, an uninstaller or a known helper (unins*, vc_redist*, crashpad*, dxsetup*)."""
    out = []
    try:
        with os.scandir(folder) as found:
            entries = list(found)
    except OSError:
        return out
    for entry in entries:
        name = entry.name.lower()
        if not name.endswith(".exe") or name == GAME_EXE or name.startswith(SKIP_EXES):
            continue
        try:
            if not entry.is_file():
                continue
            size = entry.stat().st_size
        except OSError:
            continue
        if MIN_EXE_BYTES <= size <= MAX_EXE_MB * 1024 * 1024:
            out.append(entry.path)
    return sorted(out, key=str.lower)


def _family_of_exe(exe: str) -> str | None:
    """The family of an executable that has the VIctory family's command line ("leonida", "victory", "larp", a
    fork's prefix in lower case, or "fork" when it names no settings); None for any other program."""
    if not has_cli_help(exe):
        return None
    return family_of_prefix(settings_prefix(exe)[0])


# ---------------------------------------------------------------- scanning

def drive_roots() -> list[str]:
    """The fixed drives of this PC ("C:\\", "D:\\" ...)."""
    if not common.WINDOWS:
        return ["/"]
    roots = []
    try:
        kernel = ctypes.windll.kernel32
        mask = kernel.GetLogicalDrives()
        for i, letter in enumerate(string.ascii_uppercase):
            if mask & (1 << i):
                root = f"{letter}:\\"
                if kernel.GetDriveTypeW(root) == 3:      # DRIVE_FIXED
                    roots.append(root)
    except (AttributeError, OSError):
        pass
    return roots


def _wanted(name: str) -> bool:
    """A hint only (where a drive scan goes): the decision is always the files' contents."""
    low = name.lower()
    return any(word in low for word in RUNTIME_WORDS)


def scan(roots: list[str], drives: bool, progress=None, seconds: float = SCAN_SECONDS) -> dict:
    """Looks for runtimes: in each folder of `roots` (packages down to SCAN_DEPTH_FOLDER levels) and, with `drives`,
    on every fixed drive (its root, then only folders whose names hold one of RUNTIME_WORDS or whose starter runs a
    program with --execute, SCAN_DEPTH_DRIVE levels). A package's executable may sit in its bin\\ or target\\<build>\\
    (that depth is the package's own, not the scan's). Returns {found: [records], looked: folders seen, stopped: why it
    stopped early or ""}."""
    deadline = time.monotonic() + seconds
    found: dict[str, dict] = {}
    seen = 0
    stopped = ""
    queue: list[tuple[str, int, int, bool]] = [(os.path.abspath(r), 0, SCAN_DEPTH_FOLDER, True) for r in roots if r]
    if drives:
        queue += [(root, 0, SCAN_DEPTH_DRIVE, False) for root in drive_roots()]
    visited = set()
    while queue:
        folder, depth, limit, everything = queue.pop(0)
        key = os.path.normcase(folder)
        if key in visited:
            continue
        visited.add(key)
        seen += 1
        if seen > SCAN_DIRS:
            stopped = "folders"
            break
        if time.monotonic() > deadline:
            stopped = "time"
            break
        if progress is not None and seen % 50 == 0:
            progress(None, None, folder)
        try:
            records = []
            if os.path.isfile(os.path.join(folder, LeonidaScript.SCRIPT)) or os.path.isfile(
                    os.path.join(folder, VictoryScript.SCRIPT)):
                records = identify(folder)
            else:
                hinted = starters.mentions_execute(folder)
                named = depth > 0 and _wanted(os.path.basename(folder))
                for record in _package_records(folder) if (hinted or named or _has_wanted_exe(folder)) else []:
                    if record["adapter"] in ("fork-package", "cognac-package") or hinted or named or _wanted(os.path.basename(record["path"])):
                        if _family_of_exe(record.get("exe") or record["path"]) is not None:
                            records.append(inspect(record))
            for record in records:
                found[record["id"]] = record
            if records and any(r["adapter"].endswith("-script") or r["adapter"] in ("fork-package", "cognac-package") for r in records):
                continue        # a checkout or a package: its insides are its own
            if depth >= limit:
                continue
            with os.scandir(folder) as children:
                listed = list(children)
            for entry in listed:
                if not entry.is_dir(follow_symlinks=False):
                    continue
                name = entry.name.lower()
                if name in SKIP_DIRS or name.startswith("."):
                    continue
                if everything or depth > 0 and _wanted(os.path.basename(folder)) or _wanted(name) or (
                        starters.mentions_execute(entry.path)):
                    queue.append((entry.path, depth + 1, limit, everything))
        except OSError:
            continue
    return {"found": list(found.values()), "looked": seen, "stopped": stopped}


def _has_wanted_exe(folder: str) -> bool:
    for exe in package_exes(folder):
        if _wanted(os.path.basename(exe)):
            return True
    return False


def _cmd_runs(folder: str, exe_low: str) -> bool:
    """Whether a .cmd/.bat in the folder runs this executable with --execute (a package's own starter)."""
    try:
        with os.scandir(folder) as entries:
            listed = list(entries)
        for entry in listed:
            if entry.name.lower().endswith((".cmd", ".bat")) and entry.stat().st_size < 65536:
                with open(entry.path, encoding="utf-8", errors="replace") as f:
                    text = f.read().lower()
                if exe_low in text and "--execute" in text:
                    return True
    except OSError:
        pass
    return False


# ---------------------------------------------------------------- the remembered runtimes

def _empty() -> dict:
    return {"format": FORMAT, "active": None, "runtimes": {}}


def load(ctx) -> dict:
    data = ctx.read_json(FILE, _empty())
    if not isinstance(data, dict) or not isinstance(data.get("runtimes"), dict):
        data = _empty()
    data.setdefault("active", None)
    return data


def _save(ctx, data: dict) -> None:
    ctx.write_json(FILE, data)


def remember(ctx, records: list[dict], source: str, activate: bool = False) -> dict:
    """Adds (or refreshes) runtimes; with `activate` the first one that can start the game becomes the active one."""
    with _lock:
        data = load(ctx)
        for record in records:
            old = data["runtimes"].get(record["id"]) or {}
            record = dict(record)
            record["source"] = old.get("source") or source
            record["added"] = old.get("added") or time.time()
            data["runtimes"][record["id"]] = record
        if activate or not data.get("active") or data["active"] not in data["runtimes"]:
            usable = [r for r in records if r["status"] != "unsupported"]
            if usable and (activate or not data.get("active") or data["active"] not in data["runtimes"]):
                data["active"] = usable[0]["id"]
        _save(ctx, data)
    apply(ctx)
    return data


def active(ctx) -> dict | None:
    data = load(ctx)
    record = data["runtimes"].get(data.get("active") or "")
    return record if isinstance(record, dict) else None


def apply(ctx) -> None:
    """Points the launcher at the active runtime: with a Leonida checkout, ctx.repo (where the start scripts, builds,
    DLSS files are looked for) is that checkout; otherwise it is the launcher's own folder."""
    record = active(ctx)
    app_root = getattr(ctx, "app_root", None) or ctx.repo
    ctx.app_root = app_root
    if record and record.get("adapter") == "leonida-script" and os.path.isdir(record.get("path", "")):
        ctx.repo = record["path"]
    else:
        ctx.repo = app_root


def own_places(ctx) -> list[tuple[str, str]]:
    """The launcher's own places a runtime may be in: (path, source). `runtime` beside the launcher is the stable
    package and comes first; `runtime-next` beside it is the experimental one (Cognac Next), listed with it and
    never chosen by itself while the first can start the game."""
    app_root = getattr(ctx, "app_root", None) or ctx.repo
    places = [(os.path.join(app_root, "runtime"), "bundled"), (os.path.join(app_root, "runtime-next"), "bundled")]
    if os.path.isfile(os.path.join(app_root, LeonidaScript.SCRIPT)):
        places.append((app_root, "checkout"))
    return places


def discover_own(ctx) -> None:
    """At start: the runtimes in the launcher's own places, remembered (nothing else is looked at). Both packages
    beside the launcher are listed side by side. Which one is active is the player's: while none is chosen yet the
    first place's (`runtime`) becomes it, and a choice made (kept in the settings folder's runtimes.json) is never
    changed here, whichever folder appears or is updated later. `runtime-next` counts only as a Cognac package
    (its cognac-runtime.json): in a source checkout that name is Cognac Next's source tree, whose build output is
    not a runtime to list."""
    for path, source in own_places(ctx):
        if not os.path.exists(path):
            continue
        if os.path.basename(path) == "runtime-next" and not CognacRuntime().detect(path):
            continue
        records = identify_folder_or_below(path)
        if records:
            remember(ctx, records, source)


# ---------------------------------------------------------------- what the page is told

def view(record: dict, active_id: str | None) -> dict:
    adapter = adapter_of(record.get("adapter"))
    identity = record.get("identity") or {}
    family = record.get("family") or (adapter.family if adapter else None)
    consoles = record.get("consoles") or {}
    return {"id": record["id"], "adapter": record.get("adapter"), "kind": _kind(adapter, record) if adapter else "?",
            "family": family, "family_name": family_title(family, record.get("prefix")) if family else None,
            "prefix": record.get("prefix"), "path": record.get("path"), "exe": record.get("exe"),
            "label": record.get("label"),
            "status": record.get("status"), "status_text": STATUS_NAMES.get(record.get("status"), record.get("status")),
            "version": record.get("version"), "build": record.get("build"), "sha256": record.get("sha256"),
            "commit": identity.get("commit"), "branch": identity.get("branch"),
            "builds": sorted((identity.get("builds") or {}).keys()),
            "settings_file": identity.get("settings_file"), "starter": identity.get("starter"),
            "starters": identity.get("starters") or [],
            "consoles": {c: " → ".join(v.get("chain") or [v.get("file") or ""]) for c, v in consoles.items()},
            "settings": {k: v for k, v in (record.get("env") or {}).items() if isinstance(v, str)},
            "settings_cleared": record.get("env_clear") or [],
            "mapped": record.get("mapped") or [], "notes": record.get("notes") or [],
            "problems": record.get("problems") or [],
            "limits": record.get("limits") or [], "source": record.get("source"), "checked": record.get("checked"),
            "active": record["id"] == active_id, "features": list(adapter.features) if adapter else [],
            # What a Cognac package says of itself in cognac-features.json: its optional features, and whether it
            # is an experimental runtime (the chooser marks it «экспериментальный»). Its data and caches are its own.
            "runtime_features": record.get("runtime_features") or [], "experimental": bool(record.get("experimental")),
            "own_data": (os.path.join(record["path"], "data") if record.get("adapter") == "cognac-package"
                         and record.get("path") else None),
            "own_cache": (os.path.join(record["path"], "cache") if record.get("adapter") == "cognac-package"
                          and record.get("path") else None)}


def _checked_as() -> str:
    return f"{common.language()}/{CHECKS}"


def _checks_of(record: dict) -> int:
    """The version of the checks a remembered record was made by (runtimes.json of an older launcher has only its
    "language" mark, "<lang>/<checks>")."""
    if isinstance(record.get("checks"), int):
        return record["checks"]
    mark = str(record.get("language") or "")
    tail = mark.rpartition("/")[2]
    return int(tail) if tail.isdigit() else 0


def _again(record: dict) -> dict:
    """A remembered record checked again. One made by older checks is identified again first: the same path may now
    be another kind (an executable a package's starter runs is that package's, a fork has its own family)."""
    if _checks_of(record) < CHECKS and record.get("path"):
        target = record.get("exe") if record.get("adapter") == "fork-package" else record["path"]
        try:
            records = identify(target) if target and os.path.exists(target) else []
        except Exception:   # noqa: BLE001 (a path that cannot be read again keeps its old kind)
            traceback.print_exc()
            records = []
        if records:
            same = lambda r: os.path.normcase(r.get("exe") or r["path"]) == os.path.normcase(target)   # noqa: E731
            return (next((r for r in records if r["adapter"] == record.get("adapter")), None)
                    or next((r for r in records if same(r)), None) or records[0])
    return inspect(record)


def _in_language(ctx) -> None:
    """The remembered texts (problems, limits, labels) said in the launcher's language: a runtime checked in another
    one, or by older checks, is checked again (its hash is kept, so that is quick). A record whose kind changed is
    stored under its new id, and stays the active one if it was."""
    now = _checked_as()
    with _lock:
        data = load(ctx)
        stale = [key for key, record in data["runtimes"].items()
                 if isinstance(record, dict) and "id" in record and record.get("language") != now]
        if not stale:
            return
        for key in stale:
            old = data["runtimes"].pop(key)
            fresh = _again(old)
            fresh["source"], fresh["added"] = old.get("source"), old.get("added")
            if fresh["id"] in data["runtimes"] and fresh["id"] != key:
                previous = data["runtimes"][fresh["id"]]
                fresh["source"] = previous.get("source") or fresh["source"]
                fresh["added"] = previous.get("added") or fresh["added"]
            data["runtimes"][fresh["id"]] = fresh
            if data.get("active") == key:
                data["active"] = fresh["id"] if fresh["status"] != "unsupported" else data["active"]
                if data["active"] not in data["runtimes"]:
                    data["active"] = None
        _save(ctx, data)


def _managed_folder(ctx, record):
    """Only City packages installed by Versions are eligible for archival."""
    if (not ctx.can_run or getattr(ctx, "isolated", False) or record.get("source") != "bundled"
            or record.get("adapter") != "cognac-package" or not record.get("path")):
        return None
    folder = Path(record["path"])
    if not re.fullmatch(r"City-[0-9]+(?:[.][0-9]+){3}", folder.name):
        return None
    try:
        expected = Path(getattr(ctx, "app_root", None) or ctx.repo).resolve() / "versions" / folder.name
        if folder.absolute() == expected and folder.resolve(strict=True) == expected and folder.is_dir():
            return folder
    except (OSError, RuntimeError):
        pass
    return None


def listing(ctx) -> dict:
    _in_language(ctx)
    data = load(ctx)
    items = [view(r, data.get("active")) for r in data["runtimes"].values() if isinstance(r, dict) and "id" in r]
    for row in items:
        if not row["active"] and _managed_folder(ctx, row) is not None:
            row["can_archive"] = True
    order = {"supported": 0, "partial": 1, "unsupported": 2}
    items.sort(key=lambda r: (not r["active"], order.get(r["status"], 3), r["label"] or ""))
    return {"runtimes": items, "active": data.get("active"), "statuses": dict(STATUS_NAMES),
            "kinds": {k: a.name for k, a in ADAPTERS.items()}, "families": {k: p["title"] for k, p in PROFILES.items()},
            "can_pick": bool(ctx.can_run)}


def state(ctx) -> dict:
    _in_language(ctx)
    record = active(ctx)
    if record is None:
        return {"active": None}
    return {"active": view(record, record["id"])}


# ---------------------------------------------------------------- a start

def preflight(ctx, prepare: bool = False) -> list[dict]:
    """What stops a start, each {stage, text, fix, path}: the runtime, the game, the data folder. Empty: it can go."""
    out = []
    _in_language(ctx)
    record = active(ctx)
    if record is None:
        out.append({"stage": "runtime", "text": Msg('No runtime is selected.'),
                    "fix": Msg('Settings → Runtime: add the folder or executable of a Leonida, VIctory or LARP runtime (or of a fork of them), or scan for one.'),
                    "path": None})
    else:
        fresh = inspect(record)
        if fresh.get("status") != record.get("status") or fresh.get("sha256") != record.get("sha256"):
            remember(ctx, [fresh], record.get("source") or "manual")
        if fresh["status"] == "unsupported":
            for problem in fresh.get("problems") or []:
                out.append(dict(problem, stage="runtime"))
        elif prepare and "prepare" not in adapter_of(fresh["adapter"]).features:
            out.append({"stage": "runtime", "path": None, "fix": Msg('Choose a Leonida runtime with its launch script for shader preparation.'),
                        "text": Msg('This runtime cannot prepare shaders ahead: it builds them while the game runs.')})
        elif fresh.get("adapter") == "cognac-package":
            # The package's script stops at a settings file it cannot read, and at a value it does not list: said
            # here, before the start, with the key. The launcher replaces neither by itself.
            file = _ve_file(fresh["path"])
            if file["state"] == "unreadable":
                out.append({"stage": "runtime", "path": file["path"],
                            "text": f"{SETTINGS_FILE} не читается ({file['why']}).",
                            "fix": "Исправьте файл или сбросьте его на странице «Графика» (кнопка «Сбросить файл настроек»)."})
            elif file["refused"]:
                out.append({"stage": "runtime", "path": file["path"],
                            "text": f"{SETTINGS_FILE}: значения не из списка: "
                                    + ", ".join(f"{k}={v}" for k, v in file["refused"].items()) + "."
                                    + (" Эта сборка рантайма не принимает: " + ", ".join(file["newer"])
                                       + " (значения более новой сборки): её скрипт запуска остановится на них."
                                       if file["newer"] else ""),
                            "fix": "Выберите значение этих настроек на странице «Графика»: лаунчер не меняет их сам."})
    game = ctx.game_dir()
    if not game:
        out.append({"stage": "game", "text": Msg('The game folder is not selected.'),
                    "fix": tr('Settings → Folders: choose the folder that holds {0}.', GAME_EXE), "path": None})
    elif not os.path.isdir(game):
        out.append({"stage": "game", "text": tr('The game folder does not exist: {0}.', game),
                    "fix": Msg('Choose it again: it may have been moved or its drive is not connected.'), "path": game})
    else:
        exe = os.path.join(game, GAME_EXE)
        if not os.path.isfile(exe):
            out.append({"stage": "game", "text": tr('The game folder has no {0}.', GAME_EXE),
                        "fix": tr('Choose the folder of your copy that holds {0}.', GAME_EXE), "path": game})
        else:
            pe = pe_info(exe)
            if not pe["ok"] or not pe["x64"]:
                out.append({"stage": "game", "text": tr('{0} is not a 64-bit Windows executable ({1}).', GAME_EXE,
                                                        pe["why"] or "machine " + hex(pe["machine"] or 0)),
                            "fix": Msg('Use an unmodified copy of the Xbox Series game.'), "path": exe})
    return out


def preflight_notes(ctx) -> list[dict]:
    """What a start should know but that does not stop it, each {stage, text, path}: the package's own game folder
    (game-dir.txt) naming another folder than the launcher's (the launcher passes its own; the file is left as it is)."""
    out = []
    record = active(ctx)
    game = ctx.game_dir()
    if record and record.get("game_dir_starter") and game:
        theirs = str(record["game_dir_starter"])
        if os.path.normcase(os.path.normpath(theirs)) != os.path.normcase(os.path.normpath(game)):
            out.append({"stage": "game", "path": theirs,
                        "text": tr('{0} of the runtime package names {1}; the launcher starts the game from its own game folder, {2}. The file is left as it is.',
                                   record.get("game_dir_source") or "game-dir.txt", theirs, game)})
    return out


def launch_plan(ctx, prepare: bool = False, safe: bool = False, label: str | None = None) -> dict:
    """The command of a start through the active runtime: {argv, cwd, env, adapter, runtime, dropped, notes}; in
    `env` a None value is a variable taken out of the inherited environment (as the package's starter clears it).
    `safe`: "Безопасный запуск", the experimental features off for this one start (the Cognac package's adapter
    takes it; for any other runtime it changes nothing, and a note says so). `label`: the name of the session in
    the runtime's logs\\runs (a Cognac package; «Сравнить A/B» gives each of its two starts one). ApiError (409)
    naming the stage when something stops it."""
    problems = preflight(ctx, prepare)
    if problems:
        first = problems[0]
        text = tr('Cannot start ({0}): {1}', STAGE_NAMES.get(first["stage"], first["stage"]), first["text"])
        if first.get("fix"):
            text += " " + tr('What to do: {0}', first["fix"])
        raise ApiError(text, status=409, stage=first["stage"], problems=problems)
    record = active(ctx)
    adapter = adapter_of(record["adapter"])
    if getattr(adapter, "safe_start", False):
        plan = adapter.command(ctx, record, prepare, safe=bool(safe), label=label)
    else:
        plan = adapter.command(ctx, record, prepare)
        if safe:
            plan["notes"] = list(plan.get("notes") or []) + [
                "Безопасный запуск: у этого рантайма нет экспериментальных функций лаунчера, запуск обычный."]
    notes = [str(common.localize(n["text"])) for n in preflight_notes(ctx)] + list(plan.get("notes") or [])
    plan.update(adapter=adapter.id, runtime=view(record, record["id"]), notes=notes)
    if not os.path.isdir(plan["cwd"]):
        raise ApiError(tr('Cannot start (runtime): its folder does not exist: {0}', plan["cwd"]), status=409,
                       stage="runtime")
    return plan


STAGE_NAMES = {"runtime": Msg('runtime'), "game": Msg('game'), "data": Msg('data folder'),
               "dependencies": Msg('dependencies'), "start": Msg('start')}


# ---------------------------------------------------------------- routes

def _add(ctx, body: dict) -> dict:
    kind = common.arg_choice(body, "kind", ("folder", "file"))
    if kind == "folder":
        path = ctx.pick_folder(tr('Choose the runtime folder'), "")
    else:
        path = ctx.pick_file(tr('Choose the runtime executable'), "", ((Msg('Programs'), "*.exe"),))
    if not path:
        return dict(listing(ctx), added=[], cancelled=True)
    return _add_path(ctx, path, "manual")


def _add_path(ctx, path: str, source: str) -> dict:
    records = identify_folder_or_below(path)
    if not records:
        raise ApiError(tr('No runtime was found in {0}. Choose the folder of a runtime package (Leonida, VIctory, LARP or a fork of them, with its executable at the top, in bin or in target), a Leonida or VIctory checkout, or a runtime executable.', path),
                       status=404)
    remember(ctx, records, source, activate=any(r["status"] != "unsupported" for r in records) and active(ctx) is None)
    ctx.changed("runtimes")
    return dict(listing(ctx), added=[r["id"] for r in records])


def _scan(ctx, body: dict) -> dict:
    where = body.get("where") if isinstance(body.get("where"), str) else "drives"
    roots = []
    if where == "folder":
        folder = ctx.pick_folder(tr('Choose a folder to look for runtimes in'), "")
        if not folder:
            return {"cancelled": True}
        roots = [folder]
    game = ctx.game_dir()
    if where == "drives" and game:
        roots.append(os.path.dirname(os.path.abspath(game)))
    if not ctx.can_run:
        return common.preview(["scan", *roots, "drives" if where == "drives" else ""])

    def work(progress):
        result = scan(roots, drives=where == "drives", progress=progress)
        if result["found"]:
            remember(ctx, result["found"], "scan")
        ctx.changed("runtimes")
        counts = {s: sum(1 for r in result["found"] if r["status"] == s) for s in STATUSES}
        return {"found": len(result["found"]), "looked": result["looked"], "stopped": result["stopped"],
                "counts": counts,
                "text": tr('Runtimes found: {0} (supported {1}, partially {2}, unsupported {3}); folders looked at: {4}.',
                           len(result["found"]), counts["supported"], counts["partial"], counts["unsupported"],
                           result["looked"])}

    job = ctx.jobs.start("runtimes-scan", work, title=tr('Looking for runtimes'))
    return {"job": job}


def _activate(ctx, body: dict) -> dict:
    runtime = common.arg_str(body, "id", max_len=40)
    with _lock:
        data = load(ctx)
        record = data["runtimes"].get(runtime)
        if record is None:
            raise ApiError(Msg('No such runtime: add it again.'), status=404)
        fresh = inspect(record)
        fresh["source"], fresh["added"] = record.get("source"), record.get("added")
        data["runtimes"][runtime] = fresh
        if fresh["status"] == "unsupported":
            _save(ctx, data)
            reasons = "; ".join(p["text"] for p in fresh.get("problems") or [])
            raise ApiError(tr('This runtime cannot start the game: {0}', reasons), status=409,
                           problems=fresh.get("problems"))
        runner = ctx.module("runner")
        if runner is not None and callable(getattr(runner, "is_running", None)) and runner.is_running():
            raise ApiError(Msg('A start is running: switch the runtime after it ends.'), status=409)
        data["active"] = runtime
        _save(ctx, data)
    apply(ctx)
    ctx.changed()
    return listing(ctx)


def _recheck(ctx, body: dict) -> dict:
    runtime = body.get("id")
    with _lock:
        data = load(ctx)
        for key, record in list(data["runtimes"].items()):
            if runtime and key != runtime:
                continue
            fresh = inspect(record)
            fresh["source"], fresh["added"] = record.get("source"), record.get("added")
            data["runtimes"][key] = fresh
        _save(ctx, data)
    apply(ctx)
    ctx.changed("runtimes")
    return listing(ctx)


def _forget(ctx, body: dict) -> dict:
    runtime = common.arg_str(body, "id", max_len=40)
    archive = common.arg_bool(body, "archive", False)
    moved = None
    if archive:
        ctx.require_no_game(Msg("archive a City version"))
    with _lock:
        data = load(ctx)
        if runtime not in data["runtimes"]:
            raise ApiError(Msg('No such runtime.'), status=404)
        if archive:
            folder = _managed_folder(ctx, data["runtimes"][runtime])
            if folder is None or data.get("active") == runtime or ctx.jobs.running("updates"):
                raise ApiError(tr("Switch to another version first and wait for updates to finish."), status=409)
            # Rename in place. Nothing in an external installation or in the player's data is deleted.
            moved = folder.with_name(f"Archived-{folder.name}-{time.time_ns()}")
            folder.rename(moved)
        del data["runtimes"][runtime]
        if data.get("active") == runtime:
            usable = [r for r in data["runtimes"].values() if r.get("status") != "unsupported"]
            data["active"] = usable[0]["id"] if usable else None
        try:
            _save(ctx, data)
        except Exception:
            if moved is not None:
                moved.rename(folder)
            raise
    apply(ctx)
    ctx.changed()
    answer = listing(ctx)
    if moved is not None:
        answer["archived"] = str(moved)
    return answer


def _open(ctx, body: dict) -> dict:
    runtime = common.arg_str(body, "id", max_len=40)
    record = load(ctx)["runtimes"].get(runtime)
    if record is None:
        raise ApiError(Msg('No such runtime.'), status=404)
    path = record["path"]
    return ctx.open_folder(path if os.path.isdir(path) else os.path.dirname(path))


def routes(ctx) -> dict:
    """(METHOD, "/api/runtimes/<action>") -> handler(body) -> dict."""
    return {
        ("GET", "/api/runtimes/profiles"): lambda q: _profile_history(ctx),
        ("POST", "/api/runtimes/profiles"): lambda body: _profile_history(ctx,body),
        ("GET", "/api/runtimes/cognac"): lambda q: _ve_settings(ctx),
        ("POST", "/api/runtimes/cognac"): lambda body: _ve_settings(ctx, body),
        ("POST", "/api/runtimes/cognac/reset"): lambda body: _ve_reset(ctx, body),
        ("GET", "/api/runtimes/pc"): lambda q: _ve_check(ctx, q.get("refresh") == "1"),
        ("GET", "/api/runtimes/notices"): lambda _query: notices(ctx),
        ("GET", "/api/runtimes/frame"): lambda _query: frame_state(ctx),
        ("GET", "/api/runtimes/list"): lambda _query: listing(ctx),
        ("GET", "/api/runtimes/preflight"): lambda query: {"problems": preflight(ctx, query.get("prepare") == "1"),
                                                          "notes": preflight_notes(ctx)},
        ("POST", "/api/runtimes/add"): lambda body: _add(ctx, body),
        ("POST", "/api/runtimes/scan"): lambda body: _scan(ctx, body),
        ("POST", "/api/runtimes/activate"): lambda body: _activate(ctx, body),
        ("POST", "/api/runtimes/recheck"): lambda body: _recheck(ctx, body),
        ("POST", "/api/runtimes/forget"): lambda body: _forget(ctx, body),
        ("POST", "/api/runtimes/open-folder"): lambda body: _open(ctx, body),
    }


def _settle_active(ctx) -> None:
    """The active Cognac package checked again at the start. The package of the former name (VictoriaEngine, which this
    launcher does not start) and one whose folder was deleted give way to the package beside the launcher when that
    one can start the game. Any other choice stays, a drive that is not connected now included."""
    with _lock:
        data = load(ctx)
        current = data["runtimes"].get(data.get("active") or "")
        if not isinstance(current, dict) or current.get("adapter") != "cognac-package":
            return
        fresh = inspect(current)
        fresh["source"], fresh["added"] = current.get("source") or "local", current.get("added")
        del data["runtimes"][data["active"]]        # under the id of its former name until now
        data["runtimes"][fresh["id"]] = fresh
        data["active"] = fresh["id"]
        path = fresh["path"]
        former = os.path.isfile(os.path.join(path, "victoria-runtime.json"))
        gone = not os.path.isdir(path) and os.path.isdir(os.path.splitdrive(path)[0] + os.sep)
        if fresh["status"] == "unsupported" and (former or gone):
            beside = [r for r in data["runtimes"].values() if r.get("source") == "bundled"
                      and r.get("adapter") == "cognac-package" and r.get("status") != "unsupported" and not r.get("experimental")]
            if beside:
                data["active"] = beside[0]["id"]
        _save(ctx, data)


def start(ctx) -> None:
    """At the launcher's start: the runtimes of its own places are remembered, an explicit one (--runtime / --repo)
    too, and the launcher is pointed at the active one."""
    ctx.app_root = getattr(ctx, "app_root", None) or ctx.repo
    try:
        discover_own(ctx)
        _settle_active(ctx)
        given = getattr(ctx, "runtime_argument", None)
        if given:
            records = identify(given)
            if records:
                remember(ctx, records, "argument", activate=True)
    except Exception:   # noqa: BLE001 (a runtime that cannot be read must not stop the launcher)
        traceback.print_exc()
    apply(ctx)
    ctx.changed()       # a page that asked before this ran (the server answers from its first moment) asks again


def stop(ctx) -> None:
    return None
