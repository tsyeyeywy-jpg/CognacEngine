"""Cognac Launcher backend: the active Cognac package and its own places (a helper, no routes: maintenance.py,
library.py and appearance.py load it by path).

A Cognac runtime is one folder that holds everything of its own:

    bin\\Cognac.exe, bin\\launch.ps1     the program and its start script; bin\\dlss, bin\\fsr: the upscaler libraries
    cognac-settings.json               its settings
    data\\                              the game's saves (data\\7952987A\\saves) and settings
    cache\\                             translated shaders, pipelines and pictures
    logs\\                              play.log of the last start (written anew each time), prewarm.log of the last
                                       shader preparation, runs\\<time>_<name>\\ of each saved session
    mods\\                              the .dll and .asi files Cognac.exe loads
    backup\\                            what an update of the runtime replaced, and copies made by hand

The folders of tools/leonida_launcher.py (core) belong to the other project's D3D12 runtime. A page that shows a path
asks `active` first: None means the active runtime is no Cognac package, and core's folders are the right ones.

    active(ctx)      what the package is: {root, name, version, build, exe, built, bytes, experimental}
    places(root)     its folders by name
    logs(root)       its logs, newest first, in the form maintenance.list_logs gives the other runtime's
    libraries(root)  the upscaler libraries beside its program
    plugins(ctx, root) the mods the program loads at its start
    sources(ctx)     Cognac's source folder beside the launcher, where Cognac.exe can be built

Reads names and sizes only. Standard library only.
"""
from __future__ import annotations

import os
import re
import traceback

ADAPTER = "cognac-package"
EXE = os.path.join("bin", "Cognac.exe")
SOURCE_FOLDER = "runtime-src"
BUILD_SCRIPT = "build-city.ps1"
SESSIONS_LISTED = 60            # saved sessions a list of logs shows, the newest
LOG_FILE = re.compile(r"(?:play|prewarm)(?:-[A-Za-z0-9_.-]{1,80})?\.log")
SESSION = re.compile(r"\d{4}-\d\d-\d\d_\d\d-\d\d-\d\d_[A-Za-z0-9_.-]{1,40}")
BUILT_VERSION = re.compile(r"""COGNAC_BUILD\s*=\s*['"]v?([0-9]+(?:\.[0-9]+){1,3})""")


def active(ctx) -> dict | None:
    """The active runtime when it is a Cognac package (None for any other, or none chosen)."""
    runtimes = ctx.module("runtimes")
    try:
        record = runtimes.active(ctx) if runtimes is not None else None
    except Exception:   # another module's mistake must not take a page with it
        traceback.print_exc()
        record = None
    if not isinstance(record, dict) or record.get("adapter") != ADAPTER or not record.get("path"):
        return None
    root = os.path.abspath(str(record["path"]))
    out = {"root": root, "name": str(record.get("runtime_label") or "Cognac"),
           "version": str(record.get("version") or "").lstrip("vV") or None, "build": record.get("build") or None,
           "exe": os.path.join(root, EXE), "built": None, "bytes": None,
           "experimental": bool(record.get("experimental"))}
    try:
        info = os.stat(out["exe"])
        out["built"], out["bytes"] = info.st_mtime, info.st_size
    except OSError:
        pass
    return out


def places(root: str) -> dict:
    """The package's folders. The saves are tools/leonida_saves.saves_root(root): the same <data>\\7952987A\\saves and
    the same containers as the other runtime's (runtime-src/crates/larp-hle/src/modules/xgamesave.rs)."""
    logs = os.path.join(root, "logs")
    return {"data": os.path.join(root, "data"), "cache": os.path.join(root, "cache"), "logs": logs,
            "runs": os.path.join(logs, "runs"), "mods": os.path.join(root, "mods"),
            "backups": os.path.join(root, "data", "save-backups"), "former": os.path.join(root, "backup")}


def _names(folder: str) -> list[str]:
    try:
        return os.listdir(folder)
    except OSError:
        return []


def logs(root: str, sessions: int = SESSIONS_LISTED) -> list[dict]:
    """The logs, newest first: {id, name, kept, path, bytes, modified, session}. `kept`: the play.log of a session the
    start script saved under its name (`session`: that folder); no later start writes over it."""
    place = places(root)
    wanted = [(name, name, False, os.path.join(place["logs"], name), None) for name in _names(place["logs"])
              if LOG_FILE.fullmatch(name)]
    saved = sorted((name for name in _names(place["runs"]) if SESSION.fullmatch(name)), reverse=True)
    wanted += [("runs/" + name, name, True, os.path.join(place["runs"], name, "play.log"),
                os.path.join(place["runs"], name)) for name in saved[:sessions]]
    found = []
    for ident, name, kept, path, session in wanted:
        try:
            info = os.stat(path)
        except OSError:
            continue
        if os.path.isfile(path) and not os.path.islink(path):
            found.append({"id": ident, "name": name, "kept": kept, "path": path, "bytes": info.st_size,
                          "modified": info.st_mtime, "session": session})
    found.sort(key=lambda item: item["modified"], reverse=True)
    return found


def libraries(root: str) -> dict:
    """NVIDIA's and AMD's upscaler files of the package: {dlss: {path, present, bytes}, fsr: {path, present}}. Their
    SHA-256 check and their installation are the Components page's."""
    dlss = os.path.join(root, "bin", "dlss", "nvngx_dlss.dll")
    try:
        size = os.path.getsize(dlss)
    except OSError:
        size = None
    fsr = os.path.join(root, "bin", "fsr")
    return {"dlss": {"path": dlss, "present": size is not None, "bytes": size},
            "fsr": {"path": fsr, "present": any(name.lower().startswith("amd_fidelityfx") and name.lower().endswith(".dll")
                                                for name in _names(fsr))}}


def plugins(ctx, root: str) -> list[dict]:
    """What Cognac.exe loads at its start, by name: {name, folder, bytes, modified} of every .dll and .asi file of
    <root>\\mods, <root>\\bin\\mods and %LOCALAPPDATA%\\larp\\mods, a name met twice taken from the first
    (runtime-src/apps/larp/src/mods.rs). It looks into no folder below them."""
    found: dict = {}
    for folder in (places(root)["mods"], os.path.join(root, "bin", "mods"),
                   os.path.join(ctx.core.local_data_dir(), "larp", "mods")):
        for name in _names(folder):
            path = os.path.join(folder, name)
            if name.lower().endswith((".dll", ".asi")) and name.lower() not in found and os.path.isfile(path):
                info = os.stat(path)
                found[name.lower()] = {"name": name, "folder": folder, "bytes": info.st_size, "modified": info.st_mtime}
    return [found[key] for key in sorted(found)]


def sources(ctx) -> dict:
    """Cognac's source folder beside the launcher: {folder, script, present, version, exe, built, bytes}. Only a
    checkout of the CognacEngine repository has one; a release holds the ready-made package. `version`: what its
    build script makes; `exe`: the last program built there (the installed package is another file)."""
    folder = os.path.join(getattr(ctx, "app_root", None) or ctx.repo, SOURCE_FOLDER)
    script = os.path.join(folder, BUILD_SCRIPT)
    exe = os.path.join(folder, "target", "release", "Cognac.exe")
    out = {"folder": folder, "script": script, "version": None, "exe": exe, "built": None, "bytes": None,
           "present": os.path.isfile(script) and os.path.isfile(os.path.join(folder, "Cargo.toml"))}
    if not out["present"]:
        return out
    try:
        with open(script, encoding="utf-8-sig", errors="replace") as f:
            named = BUILT_VERSION.search(f.read(64 * 1024))
        out["version"] = named.group(1) if named else None
    except OSError:
        pass
    try:
        info = os.stat(exe)
        out["built"], out["bytes"] = info.st_mtime, info.st_size
    except OSError:
        pass
    return out
