"""Cognac Launcher backend: mods and saves (owner: LIBRARY).

A window over two tested tools of the repository, never a second copy of them:

    tools/leonida_mods.py    mods/<folder>/mod.json: load_mods, swap_conflicts, set_enabled_in_manifest
    tools/leonida_saves.py   the D3D12 runtime's save containers: scan, backup, restore, duplicate, delete,
                             export_blob, import_blob, describe, hexdump, strings

Each tool is loaded once, by path, and the sys.modules entry is reused: the core's _mods_module/_saves_module run the
file again at every call, which gives every call its own ModsError/SaveError class (an `except` of the first one
never catches the second). So this module calls the tools directly and not core.list_mods/core.set_mod_enabled.

What the page names is looked up, never used as a path: a mod by its folder name in the listing of the mods folder,
a save container by "<user>/<configuration>/<folder>" in a fresh scan, a backup by its file name in the backups
folder. A path only ever comes from the PC's own file dialog (ctx.pick_file), for exporting and importing a blob.

Every change to the saves is refused while the game runs, as the first launcher refuses them: the runner's
busy_kind() (its game, or its shader preparation), else the run's own status file (%LOCALAPPDATA%\\Leonida\\
run-status.json, rewritten once a second by leonida.exe) naming a live process, else (outside tests) a leonida.exe in
the process list (ctx.game_running: one NtQuerySystemInformation call; tasklist only when that cannot be asked).
Toggling a mod is allowed meanwhile: the runtime reads the manifests when it starts (and at F4 > Mods > Reload Lua
mods).

What the D3D12 runtime does with a mod (checked in d3d12/crates, 2026-12-02): leonida.exe reads mod.json for its Lua
mods only ("script", "enabled", "name": crates/leonida-lua/src/manifest.rs). "archetype_swaps" and "camera" are the
format of the PE-loader runtime gta6rt (docs/modding.md), where a swap is not applied until the archetype lookup's
address is known. A swap names models, not files: "conflict" here is two enabled mods swapping the same model, the
mod manager's own swap_conflicts, and the mod check looks at the files a manifest does name (its Lua script).

A Cognac package as the active runtime (backend/cognac_package.py) keeps its saves in its own folder, in the same
containers: the saves' page works on those, with the backups in <package>\\data\\save-backups. It loads .dll and .asi
files from its mods folder and reads no mod.json: survey() then gives them as "plugins", a list only (nothing of them is
installed, changed or checked here).
"""
from __future__ import annotations

import contextlib
import hashlib
import importlib.util
import os
import re
import secrets
import stat
import sys
import threading
import time
import traceback
import urllib.parse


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
package = common.load_by_path("cognac_package", os.path.join(os.path.dirname(os.path.abspath(__file__)), "cognac_package.py"))

MAX_SCRIPT = 1 << 20            # the largest Lua script the runtime reads (MAX_SCRIPT, leonida-lua manifest.rs)
DESCRIBE_PREFIX = 1 << 20       # bytes of a blob read to tell packed from plain in the list
VIEW_LIMIT = 64 << 20           # bytes of a blob read for the viewer (beyond: the first part only)
IMPORT_LIMIT = 256 << 20        # a file bigger than this is not taken as a blob
STATUS_FRESH_S = 600            # a status file older than this does not count as a running game
JOB_NAME = "library-saves"      # one save job at a time (Jobs.start(unique=True))
RESERVED = {"CON", "PRN", "AUX", "NUL", *(f"COM{i}" for i in range(1, 10)), *(f"LPT{i}" for i in range(1, 10))}
DOCS = {"lua": ("docs/lua-modding.md", Msg('Lua mods')), "format": ("docs/modding.md", Msg('mod.json format'))}

_saves_busy = threading.Lock()      # one change of the saves at a time (a job and a request alike)
_mods_lock = threading.Lock()       # one manifest write at a time
_cache_lock = threading.Lock()
_describe_cache: dict = {}          # (path, size, mtime) -> describe() of the blob's first bytes


# ---------------------------------------------------------------- the tools, loaded once

def _tool(ctx, name: str):
    """tools/<name>.py beside the core, loaded once under its own name (the sys.modules entry is reused)."""
    folder = os.path.dirname(os.path.abspath(ctx.core.__file__))
    return common.load_by_path(name, os.path.join(folder, name + ".py"))


def mods_tool(ctx):
    return _tool(ctx, "leonida_mods")


def saves_tool(ctx):
    return _tool(ctx, "leonida_saves")


# ---------------------------------------------------------------- is the game running?

def status_file(ctx) -> str:
    """The file leonida.exe rewrites once a second while it runs (LEONIDA_STATUS_FILE of play-nvidia.ps1). In an
    isolated context (tests) one inside its own settings folder, so a test never reads the PC's real run."""
    if ctx.isolated:
        return os.path.join(ctx.settings_dir, "run-status.json")
    return os.path.join(ctx.core.local_data_dir(), "Leonida", "run-status.json")


def _status_says_running(ctx) -> bool:
    """Whether the run's status file names a live process that has not ended and wrote the file lately."""
    try:
        status = ctx.core.read_status(status_file(ctx))
    except Exception:
        traceback.print_exc()
        status = None
    if not status or status.get("ended") is not None or status.get("exit_code") is not None:
        return False
    pid = status.get("pid")
    updated = status.get("updated_unix_ms")
    if not isinstance(pid, int) or isinstance(pid, bool) or not isinstance(updated, (int, float)):
        return False
    if time.time() * 1000 - updated > STATUS_FRESH_S * 1000:
        return False
    return common.process_alive(pid)


def running_reason(ctx) -> str | None:
    """Why the saves may not be changed now: "prepare" while this launcher's shader preparation (-PrepareOnly) runs,
    "runner" while a game this launcher started runs, "status" when the run's status file names a live process,
    "process" when (outside tests) a leonida.exe runs that says nothing of itself: a direct `leonida.exe run`
    without LEONIDA_STATUS_FILE, or a scripted start in the seconds before its first status write (ctx.game_running:
    one process-list call, NtQuerySystemInformation; tasklist only when that cannot be asked, as the first launcher's
    core.game_running). None when nothing runs."""
    runner = ctx.module("runner")
    if runner is not None:
        try:
            kind = runner.busy_kind() if callable(getattr(runner, "busy_kind", None)) else None
            if kind == "prepare":
                return "prepare"
            if kind == "play" or runner.is_running():
                return "runner"
        except Exception:   # another agent's module: its mistake must not hide a running game or break this page
            traceback.print_exc()
    if _status_says_running(ctx):
        return "status"
    if not ctx.isolated:    # (a test's context never looks at the PC's own processes)
        try:
            if ctx.game_running():
                return "process"
        except Exception:
            traceback.print_exc()
    return None


def running_answer(reason: str | None) -> dict:
    """What the pages are told of it: {game_running (the game itself, not the shader preparation), busy (the saves
    may not be changed: either of them), running_reason}."""
    return {"game_running": reason not in (None, "prepare"), "busy": reason is not None, "running_reason": reason}


def _refuse_while_running(ctx, what: str) -> None:
    """ApiError (409) while the game or this launcher's shader preparation runs: the words of
    ctx.require_no_game, with the reason in the details."""
    reason = running_reason(ctx)
    if reason == "prepare":
        raise ApiError(tr('Shader preparation is running: wait for it to end or stop it to {0}.', (what)), status=409,
                       game_running=False, running_reason=reason)
    if reason:
        raise ApiError(tr('The game is running: close it to {0}.', (what)), status=409, game_running=True,
                       running_reason=reason)


@contextlib.contextmanager
def _saves_exclusive():
    if not _saves_busy.acquire(blocking=False):
        raise ApiError(Msg('Another action is already running on the saves: wait for it to end.'), status=409)
    try:
        yield
    finally:
        _saves_busy.release()


# ---------------------------------------------------------------- mods: Russian words for the tool's messages

_MOD_ERRORS = (
    (r"mod\.json is UTF-16; save it as UTF-8", Msg('mod.json is saved in UTF-16: save it again in UTF-8.')),
    (r"mod\.json is not UTF-8.*", Msg('mod.json is not in UTF-8 encoding.')),
    (r"mod\.json is not valid JSON \(.* at line (\d+), column (\d+)\)",
     Msg('mod.json is not JSON: error at line {0}, column {1}.')),
    (r"cannot read mod\.json: (.*)", Msg('mod.json cannot be read: {0}')),
    (r"mod\.json is not a JSON object", Msg('mod.json must be a JSON object: {{ ... }}.')),
    (r'"enabled" must be true or false', Msg('"enabled" must be true or false.')),
    (r'"archetype_swaps" must be a list', Msg('"archetype_swaps" must be a list.')),
    (r'(archetype_swaps\[\d+\]) needs "from" and "to" model names', Msg('{0}: the model names "from" and "to" are needed.')),
    (r'(archetype_swaps\[\d+\]) "when" can only be "always".*',
     Msg('{0}: "when" can only be "always" while the game does not report which mission is running.')),
    (r"(archetype_swaps\[\d+\]) swaps a model with itself", Msg('{0} replaces a model with itself.')),
    (r"(archetype_swaps\[\d+\]) (.*) -> (.*?): (.*)", Msg('{0} {1} → {2}: invalid model name ({3}).')),
    (r'"camera" must be an object', Msg('"camera" must be an object.')),
    (r'"camera": "view_mode" must be .*', Msg('camera: "view_mode" is "first_person" or "default".')),
    (r'"camera": "first_person_value" must be .*', Msg('camera: "first_person_value" is an integer from 0 to 255.')),
    (r'"camera": "contexts" must be .*', Msg('camera: "contexts" is a list of integers from 0 to 4294967295.')),
)

_MOD_WARNINGS = (
    (r'"name" is not a string; the folder name is shown instead', Msg('"name" is not a string: the folder name is shown.')),
    (r'"game_version" is not a string; gta6rt ignores it', Msg('"game_version" is not a string: the runtime does not read it.')),
    (r"(archetype_swaps\[\d+\]) repeats (archetype_swaps\[\d+\]); the later swap wins",
     Msg('{0} repeats {1}: the last replacement wins.')),
)

_SAVE_ERRORS = (
    (r"There are no saves to back up\.?", Msg('No saves: nothing to copy.')),
    (r"Not a save backup: unexpected entry (.*)\.", Msg('This is not a save backup: the archive has an extra entry {0}.')),
    (r"Not a ZIP file: (.*)", Msg('The backup file is damaged: it is not a ZIP archive ({0}).')),
    (r"The backup is empty\.?", Msg('The backup is empty.')),
    (r"This container has no readable version\.?", Msg('This save has no readable version.')),
    (r"A container named (.*) already exists\.?", Msg('A save named "{0}" already exists.')),
    (r"A container name has .*", Msg('Name: Latin letters, digits and _ . - , no longer than 256 characters.')),
    (r"The file is empty\.?", Msg('The file is empty: the block was not replaced.')),
)

_PROBLEMS = {
    "no version has a readable manifest": Msg('no version has a readable manifest'),
    "no version folder": Msg('there is no version folder'),
}


def _matched(text: str, table) -> str | None:
    for pattern, words in table:
        match = re.fullmatch(pattern, text, flags=re.S)
        if match:
            return tr(words, *match.groups())
    return None


def _mod_error(text: str, folders: set) -> dict:
    """One line of load_mods' errors ("<folder>: <why>") as {folder, text, original}."""
    folder, _sep, rest = text.partition(": ")
    if folder not in folders:
        folder, rest = None, text
    words = _matched(rest, _MOD_ERRORS)
    return {"folder": folder, "text": words or tr('mod.json not accepted: {0}', (rest)), "original": text}


def _save_error(err: Exception) -> str:
    text = str(err)
    return _matched(text, _SAVE_ERRORS) or tr('Saves error: {0}', (text))


def _os_error(err: OSError) -> str:
    return err.strerror or str(err)


# ---------------------------------------------------------------- mods

def mods_folder(ctx) -> str:
    return os.path.abspath(ctx.mods_dir())


def runtime_mods_folder(ctx) -> str | None:
    """The folder leonida.exe takes its mods from when LEONIDA_MODS is not set: the first "mods" folder beside the
    executable (d3d12\\target\\<build>) or up to five folders above it (leonida-lua manifest.rs mods_dir); None
    when there is none."""
    at = os.path.join(ctx.repo, "d3d12", "target", "play")
    for _ in range(6):
        candidate = os.path.join(at, "mods")
        if os.path.isdir(candidate):
            return os.path.abspath(candidate)
        parent = os.path.dirname(at)
        if parent == at:
            break
        at = parent
    return None


def _same_path(a: str | None, b: str | None) -> bool:
    return bool(a) and bool(b) and os.path.normcase(os.path.abspath(a)) == os.path.normcase(os.path.abspath(b))


def more_text(ctx) -> list[str]:
    """Cross-module (config.play_command merges these words into its one -MoreText): LEONIDA_MODS=<the mods folder>
    when the folder in use is not the one leonida.exe finds by itself (runtime_mods_folder), so that a start loads
    the mods this page lists. [] when the runtime finds that folder anyway, when the folder does not exist yet, or
    when its path cannot be passed that way (a ";" separates -MoreText's pairs)."""
    folder = mods_folder(ctx)
    if not os.path.isdir(folder) or ";" in folder or _same_path(runtime_mods_folder(ctx), folder):
        return []
    return [f"LEONIDA_MODS={folder}"]


def _inside(path: str, folder: str) -> bool:
    try:
        path, folder = os.path.normcase(os.path.abspath(path)), os.path.normcase(os.path.abspath(folder))
        return os.path.commonpath([path, folder]) == folder
    except ValueError:
        return False


def _mod_folders(folder: str) -> list[str]:
    """The subfolders that have a mod.json, by name (as the runtime's folders() and load_mods take them)."""
    try:
        names = sorted(os.listdir(folder))
    except OSError:
        return []
    return [n for n in names if os.path.isdir(os.path.join(folder, n)) and
            os.path.isfile(os.path.join(folder, n, "mod.json"))]


def _safe_script(path: str) -> bool:
    """The runtime's rule for "script" (check_script_path in leonida-lua manifest.rs): a plain relative path of
    ordinary names, "/" between them, ending in .lua."""
    if not path or len(path) > 200 or any(c in path for c in '\0:\\*?"<>|'):
        return False
    for part in path.split("/"):
        if part in ("", ".", ".."):
            return False
        stem = part.split(".", 1)[0].upper()
        if stem in RESERVED or part.endswith((".", " ")):
            return False
    return path.lower().endswith(".lua")


def _script_info(mod_path: str, raw: dict) -> dict | None:
    """The Lua script a manifest names, as the runtime will look for it; None when it names none."""
    if "script" not in raw:
        return None
    value = raw.get("script")
    info = {"path": value if isinstance(value, str) else None, "exists": False, "size": None, "problem": None}
    if not isinstance(value, str) or not _safe_script(value):
        info["problem"] = (Msg('"script" must be the path of a .lua file inside the mod folder (no "..", "\\", drive or device names): the runtime will not load this mod.'))
        return info
    full = os.path.join(mod_path, *value.split("/"))
    try:
        st = os.stat(full)
    except OSError:
        info["problem"] = tr('The script {0} is not in the mod folder: the runtime will not load this mod.', (value))
        return info
    if not stat.S_ISREG(st.st_mode):
        info["problem"] = tr('{0} is not a file: the runtime will not load this mod.', (value))
        return info
    info.update(exists=True, size=st.st_size)
    if st.st_size == 0:
        info["problem"] = tr('The script {0} is empty: the mod will do nothing.', (value))
    elif st.st_size > MAX_SCRIPT:
        info["problem"] = tr('The script {0} is larger than 1 MB: the runtime reads a script of at most 1 MB.', (value))
    return info


def _text_field(raw: dict, key: str) -> str | None:
    value = raw.get(key)
    if isinstance(value, (int, float)) and not isinstance(value, bool) and key == "version":
        value = str(value)
    return value.strip()[:500] if isinstance(value, str) and value.strip() else None


def plugins(ctx) -> dict | None:
    """What an active Cognac package loads when the game starts: {folder, exists, on (its setting `mods`), files
    [{name, folder, bytes, modified}]}; None for another runtime."""
    own = package.active(ctx)
    if own is None:
        return None
    folder = package.places(own["root"])["mods"]
    try:
        on = str(ctx.module("runtimes")._ve_read(own["root"]).get("mods", "1")) != "0"
    except Exception:   # another module's mistake, or a settings file that does not read: the page still opens
        traceback.print_exc()
        on = True
    return {"folder": folder, "exists": os.path.isdir(folder), "on": on, "files": package.plugins(ctx, own["root"])}


def survey(ctx) -> dict:
    """Everything the Mods page shows: the mods with their swaps, script and camera, the manifests that did not read,
    the swap and camera conflicts and the counts. Reads only the small mod.json files and stats the scripts."""
    tool = mods_tool(ctx)
    folder = mods_folder(ctx)
    try:
        mods, errors = tool.load_mods(folder)
    except tool.ModsError as err:
        raise ApiError(tr('The mods folder cannot be read: {0}', (err)), status=500) from None
    overrides, conflicts = tool.swap_conflicts(mods)
    names = {m.folder: m.name for m in mods}
    rows = []
    camera_owner = None
    camera_conflicts = []
    for mod in mods:
        raw = mod.raw if isinstance(mod.raw, dict) else {}
        script = _script_info(os.path.join(folder, mod.folder), raw)
        warnings = []
        for warning in mod.warnings:
            if "changes nothing" in warning:
                if script is None:
                    warnings.append(Msg('The mod changes nothing: it has no script, no model replacements and no camera.'))
                continue
            warnings.append(_matched(warning, _MOD_WARNINGS) or warning)
        swaps = []
        for index, swap in enumerate(mod.swaps):
            entry = {"from": swap.from_name, "to": swap.to_name, "from_hash": f"0x{swap.from_id:08X}",
                     "to_hash": f"0x{swap.to_id:08X}", "overrides": overrides.get((mod.folder, index))}
            swaps.append(entry)
        camera = None
        if mod.camera is not None:
            camera = {"view_mode": mod.camera.view_mode, "first_person_value": mod.camera.first_person_value,
                      "contexts": list(mod.camera.contexts), "overrides": None}
            if mod.enabled:
                if camera_owner is not None:
                    camera["overrides"] = camera_owner
                    camera_conflicts.append({"winner": mod.folder, "winner_name": mod.name,
                                             "overrides": camera_owner, "overrides_name": names.get(camera_owner)})
                camera_owner = mod.folder
        kinds = [kind for kind, present in (("lua", script is not None), ("swaps", bool(swaps)),
                                            ("camera", camera is not None)) if present]
        rows.append({
            "id": mod.folder, "folder": mod.folder, "name": mod.name, "enabled": bool(mod.enabled),
            "description": _text_field(raw, "description"), "author": _text_field(raw, "author"),
            "version": _text_field(raw, "version"), "game_version": mod.game_version or None,
            "swaps": swaps, "swap_count": len(swaps), "script": script, "camera": camera, "kinds": kinds,
            "warnings": warnings, "conflict": any(s["overrides"] for s in swaps) or bool(camera and camera["overrides"]),
            "overridden": False, "manifest": os.path.join(folder, mod.folder, tool.MANIFEST),
        })
    losers = {c["overrides"] for c in conflicts} | {c["overrides"] for c in camera_conflicts}
    for row in rows:
        row["overridden"] = row["folder"] in losers
        row["conflict"] = row["conflict"] or row["overridden"]
    pairs = [{"model": c["from"], "model_hash": c["from_hash"], "winner": c["winner"],
              "winner_name": names.get(c["winner"], c["winner"]), "overrides": c["overrides"],
              "overrides_name": names.get(c["overrides"], c["overrides"])} for c in conflicts]
    listed = _mod_folders(folder)
    runtime = runtime_mods_folder(ctx)
    enabled = [r for r in rows if r["enabled"]]
    passed = bool(more_text(ctx))
    return {
        "plugins": plugins(ctx),
        "folder": folder,
        "exists": os.path.isdir(folder),
        "runtime_folder": runtime,
        # Whether leonida.exe finds this folder by itself, and whether a start from this launcher passes it as
        # LEONIDA_MODS (more_text) because it does not: with either, a start loads this folder's mods.
        "runtime_reads_this": _same_path(runtime, folder),
        "passed_as_env": passed,
        "mods": rows,
        "errors": [_mod_error(text, set(listed)) for text in errors],
        "conflicts": pairs,
        "camera_conflicts": camera_conflicts,
        "counts": {
            "total": len(rows), "enabled": len(enabled), "broken": len(errors),
            "lua": sum(1 for r in rows if r["script"] is not None),
            "lua_enabled": sum(1 for r in enabled if r["script"] is not None),
            "swaps_active": len(tool.active_swaps(mods)),
            "conflicts": len(pairs) + len(camera_conflicts),
        },
    }


def check_mods(ctx) -> dict:
    """"Проверить моды": every manifest reads by the runtime's rules, every script it names is there, inside the
    folder, not empty and not over the runtime's 1 MiB, and no two enabled mods change the same model or camera."""
    data = survey(ctx)
    problems = []
    for error in data["errors"]:
        problems.append({"folder": error["folder"], "level": "bad", "text": error["text"]})
    for row in data["mods"]:
        script = row["script"]
        if script and script["problem"]:
            problems.append({"folder": row["folder"], "level": "bad" if row["enabled"] else "warn",
                             "text": script["problem"]})
        for warning in row["warnings"]:
            problems.append({"folder": row["folder"], "level": "warn", "text": warning})
    for pair in data["conflicts"]:
        problems.append({"folder": pair["winner"], "level": "warn",
                         "text": tr('"{0}" and "{1}" change the same model {2}: "{3}" wins (folders load by name).', (pair['winner_name']), (pair['overrides_name']), (pair['model']), (pair['winner_name']))})
    for pair in data["camera_conflicts"]:
        problems.append({"folder": pair["winner"], "level": "warn",
                         "text": tr('"{0}" and "{1}" both set the camera: "{2}" wins.', (pair['winner_name']), (pair['overrides_name']), (pair['winner_name']))})
    bad = sum(1 for p in problems if p["level"] == "bad")
    return {"checked": data["counts"]["total"] + data["counts"]["broken"], "problems": problems, "bad": bad,
            "warn": len(problems) - bad, "ok": not problems, "checked_at": time.time()}


def _find_mod(ctx, folder_name: str):
    data = survey(ctx)
    for row in data["mods"]:
        if row["folder"] == folder_name:
            return data, row
    raise ApiError(Msg('There is no such mod in the list: reload the page.'), status=404)


def set_mod_enabled(ctx, folder_name: str, enabled: bool) -> dict:
    """Writes "enabled" into the listed mod's mod.json the way the mod manager does; returns the mod as it is now."""
    tool = mods_tool(ctx)
    _data, row = _find_mod(ctx, folder_name)
    with _mods_lock:
        try:
            tool.set_enabled_in_manifest(row["manifest"], bool(enabled))
        except tool.ModsError as err:
            raise ApiError(tr('mod.json was not written: {0}', (err)), status=500) from None
        except OSError as err:
            raise ApiError(tr('mod.json was not written: {0}', (_os_error(err))), status=500) from None
    ctx.changed("library")
    _data, row = _find_mod(ctx, folder_name)
    return row


def read_doc(ctx, key: str) -> dict:
    relative, title = DOCS[key]
    # the guides are the launcher's own documents: beside it first, then in the active runtime's checkout
    places = [getattr(ctx, "app_root", None) or ctx.repo, ctx.repo]
    names = [relative, os.path.splitext(relative)[0] + ".txt"]
    paths = (os.path.join(place, *name.split("/")) for place in places for name in names)
    path = next((p for p in paths if os.path.isfile(p)), os.path.join(places[0], *relative.split("/")))
    try:
        with open(path, encoding="utf-8") as f:
            text = f.read(512 * 1024)
    except OSError as err:
        raise ApiError(tr('Guide not found ({0}): {1}', (relative), (_os_error(err))), status=404) from None
    return {"doc": key, "title": title, "file": relative, "text": text}


# ---------------------------------------------------------------- saves

def _save_paths(ctx):
    """(the tool, the folder the saves belong to, the saves, their backups): the active Cognac package's own, else
    the launcher's data folder, which is the other project's runtime's."""
    tool = saves_tool(ctx)
    own = package.active(ctx)
    if own is not None:
        place = package.places(own["root"])
        return tool, place["data"], tool.saves_root(own["root"]), place["backups"]
    data = os.path.abspath(ctx.data_root())
    return tool, data, tool.saves_root(data), tool.backups_dir(data)


# Where another build keeps its saves, from the folder it was unpacked to.
_BUILD_SAVES = ("runtime/data/7952987A/saves", "data/7952987A/saves", "7952987A/saves")
_BUILD_LIMIT = 12


def build_places(ctx) -> list[str]:
    """The folders whose direct subfolders may be other builds: beside this one, the roots of the PC's drives and the
    usual places of an unpacked archive. Looked at one level deep, never searched. Nothing in a preview."""
    if not ctx.can_run or ctx.isolated:
        return []
    home = os.path.expanduser("~")
    places = [os.path.dirname(os.path.abspath(ctx.repo))]
    places += [f"{letter}:\\" for letter in "CDEFGHIJKLMNOPQRSTUVWXYZ"
               if os.name == "nt" and _fixed_drive(f"{letter}:\\")]
    places += [os.path.join(place, "Games") for place in list(places)]
    places += [os.path.join(home, name) for name in ("Downloads", "Desktop", "Documents")]
    return list(dict.fromkeys(os.path.normpath(p) for p in places if os.path.isdir(p)))


def _fixed_drive(root: str) -> bool:
    import ctypes
    return ctypes.windll.kernel32.GetDriveTypeW(root) == 3      # DRIVE_FIXED: no network share, no empty card reader


def find_builds(ctx, tool, root: str) -> list[dict]:
    """Other builds on this PC with saves this runtime can take, newest save first: {folder, source, slots, saved}.
    A build whose saves cannot be read is left out here; choosing its folder by hand says why."""
    own, found = os.path.normcase(os.path.realpath(root)), {}
    for place in build_places(ctx):
        try:
            with os.scandir(place) as entries:
                folders = [e.path for e in entries if not e.name.startswith("$") and e.is_dir(follow_symlinks=False)]
        except OSError:
            continue
        for folder in folders:
            direct = ("saves",) if os.path.basename(folder).upper() == "7952987A" else _BUILD_SAVES
            for relative in direct:
                source = os.path.join(folder, *relative.split("/"))
                if not os.path.isdir(source):
                    continue
                with contextlib.suppress(OSError):      # a folder of Windows' own may refuse to be resolved
                    key = os.path.normcase(os.path.realpath(source))
                    if key != own:
                        found.setdefault(key, (folder, source))
    builds = []
    for folder, source in found.values():
        try:
            slots = tool.read_transfers(source).values()
        except (tool.SaveError, OSError):
            continue
        story = [s for s in slots if s.name.startswith("SARC")]
        if story:
            builds.append({"folder": folder, "source": source, "slots": len(story),
                           "saved": max(s.saved for s in story)})
    return sorted(builds, key=lambda b: -b["saved"])[:_BUILD_LIMIT]


def _scan(tool, root: str) -> list:
    try:
        return tool.scan(root)
    except OSError as err:
        raise ApiError(tr('The saves folder cannot be read: {0}', (_os_error(err))), status=500) from None


def container_id(c) -> str:
    return f"{c.user}/{c.config}/{c.folder}"


def _find_container(tool, root: str, ident: str):
    for c in _scan(tool, root):
        if container_id(c) == ident:
            return c
    raise ApiError(Msg('This save no longer exists: refresh the list.'), status=404)


def _find_blob(c, index: int):
    for blob in c.blobs:
        if blob.index == index:
            if not os.path.isfile(blob.path):
                raise ApiError(tr('The file of block "{0}" is not on disk.', (blob.name)), status=404)
            return blob
    raise ApiError(Msg('This save has no such block: refresh the list.'), status=404)


def _blob_info(tool, blob) -> dict | None:
    """describe() of the blob's first MiB (enough to tell a packed body from a plain one), kept while the file is
    unchanged."""
    key = (blob.path, blob.size, blob.modified)
    with _cache_lock:
        hit = _describe_cache.get(key)
    if hit is not None:
        return hit
    try:
        with open(blob.path, "rb") as f:
            head = f.read(DESCRIBE_PREFIX)
    except OSError:
        return None
    info = tool.describe(head)
    info["size"] = blob.size
    with _cache_lock:
        if len(_describe_cache) > 512:
            _describe_cache.clear()
        _describe_cache[key] = info
    return info


def explain(info: dict) -> str:
    """tools/leonida_saves.explain in Russian (docs/launcher.md, "Saves: what the bytes are")."""
    if info.get("kind") == "asav" and info.get("packed"):
        return (tr('The save body is packed (entropy {0:.2f} of 8): compressed or encrypted, and the launcher does not try to decode it. Editing is not supported; backup, restore, duplication and export work.', (info.get('payload_entropy', info['entropy']))))
    if info.get("kind") == "asav":
        return (tr('An open ASAV container (kind {0}). Its header has a checksum with an unknown algorithm (docs/saves.md), so values are not edited here: export the block, change it with your own tool and import it — a backup will be made and a new version written.', (info.get('asav_kind'))))
    if info.get("packed"):
        return (tr('The bytes look compressed or encrypted (entropy {0:.2f} of 8). Editing is not supported.', (info['entropy'])))
    if info.get("kind") == "text":
        return Msg('A text block. View only; export and import replace the whole block.')
    return Msg('Unknown format. View only; export and import replace the whole block.')


def _container_row(tool, c) -> dict:
    blobs = []
    packed = False
    plain_asav = False
    missing = []
    for blob in c.blobs:
        present = os.path.isfile(blob.path)
        info = _blob_info(tool, blob) if present else None
        if not present:
            missing.append(blob.name)
        if info:
            packed = packed or bool(info.get("packed"))
            plain_asav = plain_asav or (info.get("kind") == "asav" and not info.get("packed"))
        blobs.append({"index": blob.index, "name": blob.name, "size": blob.size if present else None,
                      "modified": blob.modified or None, "present": present,
                      "kind": info.get("kind") if info else None, "packed": bool(info and info.get("packed")),
                      "entropy": info.get("entropy") if info else None,
                      "payload_entropy": info.get("payload_entropy") if info else None})
    if c.problem:
        status, note = "broken", tr('Cannot be read: {0}.', (_PROBLEMS.get(c.problem, c.problem)))
    elif missing:
        status, note = "broken", Msg('No block file: ') + ", ".join(missing) + "."
    elif packed:
        status, note = "packed", Msg('Packed (compressed or encrypted): editing is not supported.')
    elif plain_asav:
        status, note = "plain", Msg('Open ASAV format.')
    else:
        status, note = "unknown", Msg('Unknown format.')
    return {"id": container_id(c), "name": c.name or None, "display": c.display or None, "folder": c.folder,
            "user": c.user, "config": c.config, "version": c.version or None, "highest": c.highest or None,
            "size": c.size, "modified": c.modified or None, "blobs": blobs, "status": status, "note": note}


def _folder_label(folder: str) -> str:
    """A container's name as its folder writes it: the part before "~", the %XX escapes decoded."""
    return urllib.parse.unquote(folder.rsplit("~", 1)[0], errors="replace")


def _backup_kind(name: str) -> str:
    label = re.sub(r"^\d{8}-\d{6}-?", "", name[:-4] if name.lower().endswith(".zip") else name)
    if label.startswith("before-restore"):
        return "before-restore"
    if label.startswith("before-import"):
        return "before-import"
    return "manual"


def _backup_rows(tool, backups: str) -> list[dict]:
    rows = []
    for path in tool.list_backups(backups):
        name = os.path.basename(path)
        try:
            st = os.stat(path)
        except OSError:
            continue
        row = {"name": name, "size": st.st_size, "modified": st.st_mtime, "kind": _backup_kind(name),
               "containers": [], "error": None}
        try:
            prefixes = sorted(tool.zip_containers(path))
            row["containers"] = [{"id": p, "name": _folder_label(p.rsplit("/", 1)[-1])} for p in prefixes]
        except tool.SaveError as err:
            row["error"] = _save_error(err)
        except OSError as err:
            row["error"] = tr('Cannot be read: {0}', (_os_error(err)))
        rows.append(row)
    return rows


def _deleted_count(backups: str) -> int:
    try:
        return len(os.listdir(os.path.join(backups, "deleted")))
    except OSError:
        return 0


def list_saves(ctx) -> dict:
    tool, data, root, backups = _save_paths(ctx)
    containers = [_container_row(tool, c) for c in _scan(tool, root)]
    reason = running_reason(ctx)
    return {"data_dir": data, "root": root, "root_exists": os.path.isdir(root), "backups_dir": backups,
            "package": package.active(ctx) is not None,
            "containers": containers, "backups": _backup_rows(tool, backups),
            "deleted": _deleted_count(backups), **running_answer(reason),
            "total_size": sum(c["size"] for c in containers),
            "newest": max((c["modified"] or 0 for c in containers), default=0) or None}


def _label(text: str) -> str:
    """A container name made fit for a backup's file name ("Slot 1/a" -> "Slot_1_a"), at most 40 characters."""
    return re.sub(r"[^A-Za-z0-9_-]+", "_", text).strip("_")[:40]


def _find_backup(tool, backups: str, name: str) -> str:
    for path in tool.list_backups(backups):
        if os.path.basename(path) == name:
            return path
    raise ApiError(Msg('There is no such backup: refresh the list.'), status=404)


def check_copy_name(tool, name: str) -> None:
    """The name of a duplicate: the runtime's rule for container names (valid_container_name) and, on top of it, no
    separators, no "..", no leading dot and no Windows device name."""
    if not name:
        raise ApiError(Msg('Enter a name for the copy.'))
    if "/" in name or "\\" in name:
        raise ApiError(Msg('The copy name cannot contain "/" or "\\".'))
    if ".." in name:
        raise ApiError(Msg('The copy name cannot contain "..".'))
    if name.startswith(".") or name.endswith("."):
        raise ApiError(Msg('The copy name cannot start or end with a period.'))
    if name.split(".", 1)[0].upper() in RESERVED:
        raise ApiError(tr('The name "{0}" is reserved by Windows: choose another.', (name)))
    if not tool.valid_container_name(name):
        raise ApiError(Msg('Copy name: Latin letters, digits, "_", "." and "-", no spaces, no longer than 256 characters.'))


def start_backup(ctx, ident: str = "") -> dict:
    """A ZIP of one container (by id) or of all of them in <data>\\save-backups, as a job."""
    tool, _data, root, backups = _save_paths(ctx)
    _refuse_while_running(ctx, Msg('back up the saves'))
    if ident:
        chosen = [_find_container(tool, root, ident)]
        title = tr('Backup "{0}"', (chosen[0].name or chosen[0].folder))
    else:
        chosen = None
        if not _scan(tool, root):
            raise ApiError(Msg('No saves: nothing to copy.'), status=404)
        title = Msg('Backup of all saves')

    def work(progress):
        progress(None, None, Msg('Packing into ZIP…'))
        with _saves_exclusive():
            _refuse_while_running(ctx, Msg('back up the saves'))
            containers = chosen if chosen is not None else _scan(tool, root)
            label = _label(containers[0].name or containers[0].folder) if chosen is not None else ""
            try:
                path = tool.backup(root, backups, containers, label=label)
            except tool.SaveError as err:
                raise ApiError(_save_error(err), status=409) from None
            except OSError as err:
                raise ApiError(tr('The backup was not written: {0}', (_os_error(err))), status=500) from None
        ctx.changed("library")
        progress(1, 1, tr('Written: {0}', (os.path.basename(path))))
        return {"backup": os.path.basename(path), "size": os.path.getsize(path), "containers": len(containers)}

    return {"job": ctx.jobs.start(JOB_NAME, work, title=title)}


def start_restore(ctx, name: str) -> dict:
    """Puts the containers of a listed backup back (the current saves are backed up first), as a job."""
    tool, _data, root, backups = _save_paths(ctx)
    _refuse_while_running(ctx, Msg('restore the saves'))
    path = _find_backup(tool, backups, name)
    try:
        prefixes = sorted(tool.zip_containers(path))
    except tool.SaveError as err:
        raise ApiError(_save_error(err), status=400) from None
    except OSError as err:
        raise ApiError(tr('The backup cannot be read: {0}', (_os_error(err))), status=500) from None
    names = [_folder_label(p.rsplit("/", 1)[-1]) for p in prefixes]

    def work(progress):
        progress(None, None, Msg('Copying the current saves and restoring…'))
        with _saves_exclusive():
            _refuse_while_running(ctx, Msg('restore the saves'))
            try:
                before = tool.restore(root, backups, path)
            except tool.SaveError as err:
                raise ApiError(_save_error(err), status=409) from None
            except OSError as err:
                raise ApiError(tr('The restore was interrupted: {0}. The saves from before it are in save-backups (the before-restore copy).', (_os_error(err))), status=500) from None
        ctx.changed("library")
        progress(1, 1, Msg('Restored: ') + ", ".join(names[:3]) + (Msg(' and others') if len(names) > 3 else ""))
        return {"restored": names, "before": os.path.basename(before) if before else ""}

    job = ctx.jobs.start(JOB_NAME, work, title=tr('Restore from "{0}"', (name)))
    return {"job": job, "containers": names}


def duplicate(ctx, ident: str, new_name: str) -> dict:
    tool, _data, root, _backups = _save_paths(ctx)
    check_copy_name(tool, new_name)
    _refuse_while_running(ctx, Msg('duplicate a save'))
    with _saves_exclusive():
        found = _scan(tool, root)
        source = next((c for c in found if container_id(c) == ident), None)
        if source is None:
            raise ApiError(Msg('This save no longer exists: refresh the list.'), status=404)
        if any(c.name == new_name and c.user == source.user and c.config == source.config for c in found):
            raise ApiError(tr('A save named "{0}" already exists.', (new_name)), status=409)
        try:
            target = tool.duplicate(root, source, new_name)
        except tool.SaveError as err:
            raise ApiError(_save_error(err), status=409) from None
        except OSError as err:
            raise ApiError(tr('The copy was not written: {0}', (_os_error(err))), status=500) from None
    ctx.changed("library")
    return {"id": f"{source.user}/{source.config}/{os.path.basename(target)}", "name": new_name}


def delete(ctx, ident: str) -> dict:
    tool, data, root, backups = _save_paths(ctx)
    _refuse_while_running(ctx, Msg('delete a save'))
    with _saves_exclusive():
        c = _find_container(tool, root, ident)
        try:
            moved = tool.delete(c, backups)
        except OSError as err:
            raise ApiError(tr('The save was not moved: {0}', (_os_error(err))), status=500) from None
    ctx.changed("library")
    return {"name": c.name or c.folder, "moved_to": os.path.relpath(moved, data)}


def view_blob(ctx, ident: str, index: int) -> dict:
    """The read-only viewer: what the bytes are, the first 4 KiB as hex and the readable strings."""
    tool, _data, root, _backups = _save_paths(ctx)
    c = _find_container(tool, root, ident)
    blob = _find_blob(c, index)
    try:
        with open(blob.path, "rb") as f:
            data = f.read(VIEW_LIMIT)
            whole = not f.read(1)
    except OSError as err:
        raise ApiError(tr('The block cannot be read: {0}', (_os_error(err))), status=500) from None
    info = tool.describe(data)
    info["size"] = os.path.getsize(blob.path)
    fields = {key: info.get(key) for key in ("version", "asav_kind", "mode", "payload_offset", "time", "title", "slot")
              if key in info}
    return {"container": c.name or c.folder, "blob": blob.name, "index": blob.index, "size": info["size"],
            "kind": info["kind"], "packed": info["packed"], "entropy": info["entropy"],
            "payload_entropy": info.get("payload_entropy"), "fields": fields, "explanation": explain(info),
            "hexdump": tool.hexdump(data, 4096), "strings": tool.strings(data[:DESCRIBE_PREFIX], 6, 200),
            "whole": whole, "editable": False}


def _download_name(text: str) -> str:
    cleaned = re.sub(r'[<>:"/\\|?*\x00-\x1f]+', "_", text).strip(" .") or "blob"
    return cleaned[:120]


def export_blob(ctx, ident: str, index: int) -> dict:
    tool, _data, root, _backups = _save_paths(ctx)
    _refuse_while_running(ctx, Msg('export a save block'))
    c = _find_container(tool, root, ident)
    blob = _find_blob(c, index)
    target = ctx.pick_file(Msg('Where to save the save block'), os.path.expanduser("~"),
                           ((Msg('Save block'), "*.bin"), (Msg('All files'), "*.*")), save=True,
                           name=_download_name(f"{c.name or c.folder}-{blob.name}.bin"))
    if not target:
        return {"cancelled": True}
    if _inside(target, root):
        raise ApiError(Msg('Choose a place outside the saves folder: the launcher does not write there.'))
    _refuse_while_running(ctx, Msg('export a save block'))
    try:
        tool.export_blob(blob, target)
    except OSError as err:
        raise ApiError(tr('The block was not saved: {0}', (_os_error(err))), status=500) from None
    return {"saved": target, "size": blob.size}


def import_blob(ctx, ident: str, index: int) -> dict:
    tool, _data, root, backups = _save_paths(ctx)
    _refuse_while_running(ctx, Msg('import a save block'))
    c = _find_container(tool, root, ident)
    blob = _find_blob(c, index)
    source = ctx.pick_file(tr('File for block "{0}"', (blob.name)), os.path.expanduser("~"),
                           ((Msg('Save block'), "*.bin"), (Msg('All files'), "*.*")))
    if not source:
        return {"cancelled": True}
    try:
        size = os.path.getsize(source)
    except OSError as err:
        raise ApiError(tr('The file cannot be read: {0}', (_os_error(err))), status=400) from None
    if size > IMPORT_LIMIT:
        raise ApiError(Msg('The file is larger than 256 MB: it is not a save block.'))
    _refuse_while_running(ctx, Msg('import a save block'))
    with _saves_exclusive():
        c = _find_container(tool, root, ident)
        blob = _find_blob(c, index)
        old_size = blob.size
        try:
            number, saved = tool.import_blob(root, backups, c, blob, source)
        except tool.SaveError as err:
            raise ApiError(_save_error(err), status=409) from None
        except OSError as err:
            raise ApiError(tr('The block was not replaced: {0}', (_os_error(err))), status=500) from None
    ctx.changed("library")
    return {"version": number, "backup": os.path.basename(saved), "size": size, "size_changed": size != old_size}


# ---------------------------------------------------------------- routes

def routes(ctx) -> dict:
    """(METHOD, "/api/library/<action>") -> handler(body: dict) -> dict. GET handlers get the query as the dict."""

    def mods_enable(body):
        return {"mod": set_mod_enabled(ctx, common.arg_str(body, "folder", max_len=255),
                                       common.arg_bool(body, "enabled"))}

    def mods_open(body):
        name = common.arg_str(body, "folder", "", max_len=255)
        folder = mods_folder(ctx)
        own = plugins(ctx)
        if own is not None and not name:
            return ctx.open_folder(own["folder"])
        if name:
            if name not in _mod_folders(folder):
                raise ApiError(Msg('There is no such mod in the list: reload the page.'), status=404)
            return ctx.open_folder(os.path.join(folder, name))
        return ctx.open_folder(folder)

    def mods_guide(query):
        return read_doc(ctx, common.arg_choice(query, "doc", tuple(DOCS), "lua"))

    # The browser receives a short-lived key, never permission to read arbitrary
    # paths. Re-read the selected files before committing and compare both sides.
    preview = None
    builds: dict[str, dict] = {}

    def saves_builds(_query):
        nonlocal builds
        tool, _, root, _ = _save_paths(ctx)
        builds = {secrets.token_urlsafe(12): b for b in find_builds(ctx, tool, root)}
        return {"builds": [{"id": key, "name": os.path.basename(b["folder"]) or b["folder"], "folder": b["folder"],
                            "slots": b["slots"], "saved": b["saved"]} for key, b in builds.items()]}

    def transfer(body, *, apply=False):
        nonlocal preview
        tool, _, root, backups = _save_paths(ctx)
        action = Msg("import saves")
        _refuse_while_running(ctx, action)
        if not apply:
            kind = common.arg_choice(body, "kind", ("folder", "file", "build"))
            if kind == "build":
                chosen = builds.get(common.arg_str(body, "id", max_len=40))
                if chosen is None:
                    raise ApiError(Msg("This build is no longer in the list. Search again."), status=404)
            source = (chosen["source"] if kind == "build" else
                      ctx.pick_folder(Msg("Choose a build or saves folder"), os.path.dirname(root))
                      if kind == "folder" else
                      ctx.pick_file(Msg("Choose a save ZIP or manifest"), os.path.expanduser("~"),
                                    ((Msg("Saves"), "*.zip manifest 0 1"), (Msg("All files"), "*.*"))))
            if not source:
                return {"cancelled": True}
        with _saves_exclusive():
            _refuse_while_running(ctx, action)
            if apply:
                if (not preview or body.get("token") != preview["token"] or root != preview["root"]
                        or time.monotonic() > preview["until"]):
                    raise ApiError(Msg("Choose the source again to refresh the preview."), status=409)
                source = preview["source"]
                names = body.get("names")
                if (body.get("confirm") is not True or not isinstance(names, list) or not names
                        or any(not isinstance(n, str) or n not in preview["digests"] for n in names)
                        or len(set(names)) != len(names)):
                    raise ApiError(Msg("Select saves and confirm the import."))
            try:
                slots = tool.read_transfers(source)
                digests = {n: hashlib.sha256(s.data + s.header + s.display.encode()).digest() for n, s in slots.items()}
                if not apply:
                    targets = tool.transfer_targets(root, slots)
                    preview = dict(token=secrets.token_urlsafe(24), root=root, source=source, digests=digests,
                                   targets=targets, until=time.monotonic() + 600)
                    return {"token": preview["token"], "source": source, "slots": [
                        {"name": s.name, "title": s.title, "saved": s.saved, "size": len(s.data) + len(s.header),
                         "replaces": bool(targets[s.name][0])}
                        for s in sorted(slots.values(), key=lambda s: (not s.name.startswith("SARC"), -s.saved))]}
                if any(digests.get(n) != preview["digests"][n] for n in names):
                    raise ApiError(Msg("The save changed while being read. Choose it again."), status=409)
                _refuse_while_running(ctx, action)
                before = tool.install_transfers(root, backups, [slots[n] for n in names], preview["targets"])
                preview = None
            except tool.SaveError as err:
                raise ApiError(Msg(str(err)), status=409) from None
            except OSError as err:
                raise ApiError(tr("Cannot transfer saves. {0}", _os_error(err)), status=409) from None
        ctx.changed("library")
        return {"imported": names, "backup": os.path.basename(before)}

    def saves_backup(body):
        return start_backup(ctx, common.arg_str(body, "id", "", max_len=600))

    def saves_restore(body):
        name = common.arg_str(body, "name", max_len=260)
        if body.get("confirm") is not True:
            raise ApiError(Msg('The restore must be confirmed: the current saves with the same names will be replaced.'))
        return start_restore(ctx, name)

    def saves_duplicate(body):
        return duplicate(ctx, common.arg_str(body, "id", max_len=600), common.arg_str(body, "name", max_len=300))

    def saves_delete(body):
        ident = common.arg_str(body, "id", max_len=600)
        if body.get("confirm") is not True:
            raise ApiError(Msg('The deletion must be confirmed.'))
        return delete(ctx, ident)

    def saves_blob(query):
        return view_blob(ctx, common.arg_str(query, "id", max_len=600), common.arg_int(query, "index", lo=0, hi=9999))

    def saves_export(body):
        return export_blob(ctx, common.arg_str(body, "id", max_len=600), common.arg_int(body, "index", lo=0, hi=9999))

    def saves_import(body):
        ident = common.arg_str(body, "id", max_len=600)
        index = common.arg_int(body, "index", lo=0, hi=9999)
        if body.get("confirm") is not True:
            raise ApiError(Msg('The block replacement must be confirmed.'))
        return import_blob(ctx, ident, index)

    def saves_open(body):
        _tool_module, _data, root, backups = _save_paths(ctx)
        if common.arg_choice(body, "what", ("backups", "saves"), "backups") == "saves":
            if not os.path.isdir(root):
                raise ApiError(Msg('There is no saves folder yet: it will appear when the game saves for the first time.'),
                               status=404)
            return ctx.open_folder(root)
        return ctx.open_folder(backups)

    def status(_query):
        return running_answer(running_reason(ctx))

    return {
        ("GET", "/api/library/status"): status,
        ("GET", "/api/library/mods/list"): lambda _query: survey(ctx),
        ("GET", "/api/library/mods/check"): lambda _query: check_mods(ctx),
        ("GET", "/api/library/mods/guide"): mods_guide,
        ("POST", "/api/library/mods/enable"): mods_enable,
        ("POST", "/api/library/mods/open"): mods_open,
        ("GET", "/api/library/saves/list"): lambda _query: list_saves(ctx),
        ("GET", "/api/library/saves/blob"): saves_blob,
        ("POST", "/api/library/saves/backup"): saves_backup,
        ("POST", "/api/library/saves/restore"): saves_restore,
        ("POST", "/api/library/saves/duplicate"): saves_duplicate,
        ("POST", "/api/library/saves/delete"): saves_delete,
        ("POST", "/api/library/saves/export"): saves_export,
        ("POST", "/api/library/saves/import"): saves_import,
        ("GET", "/api/library/saves/builds"): saves_builds,
        ("POST", "/api/library/saves/preview"): transfer,
        ("POST", "/api/library/saves/transfer"): lambda body: transfer(body, apply=True),
        ("POST", "/api/library/saves/open"): saves_open,
    }


def state(ctx) -> dict:
    """This module's part of GET /api/state (under "library"): the folders, the mod counts and whether the game runs.
    Cheap: small manifests and one status file, no save scan."""
    out: dict = {"mods_dir": None, "data_dir": None, "game_running": False, "mods": None}
    try:
        out.update(running_answer(running_reason(ctx)))
        out["data_dir"] = _save_paths(ctx)[1]
        out["mods_dir"] = mods_folder(ctx)
        counts = survey(ctx)["counts"]
        out["mods"] = {key: counts[key] for key in ("total", "enabled", "conflicts", "broken")}
    except ApiError as err:
        out["error"] = err.message
    return out
