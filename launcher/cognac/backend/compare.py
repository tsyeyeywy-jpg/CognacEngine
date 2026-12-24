"""Cognac Launcher backend: "Compare A/B" of the tools page, two runtimes or two profiles judged by numbers (owner:
TOOLS). Not a module of common.MODULES: backend/maintenance.py loads it by path and registers its routes.

    GET  /api/maintenance/compare          ?id= an earlier comparison: what can be compared, the comparison prepared
                                           now, its sessions and the figures side by side
    POST /api/maintenance/compare/new      {kind: "runtimes", a, b, settings_from: "A"|"B"} or
                                           {kind: "profiles", runtime, a, b}: prepares two labelled starts
    POST /api/maintenance/compare/start    {side: "A"|"B"}: starts one of them through the runner (in preview mode the
                                           command and the settings only)
    POST /api/maintenance/compare/skip     {session, skip}: a session the player does not want counted
    POST /api/maintenance/compare/restore  {}: gives the settings back now, when that could not be done by itself
    GET  /api/maintenance/last-session     the last measured session of the active Cognac runtime and its hitches

Both sides start with the same settings, decided when the comparison is prepared; only the sharpness of two profiles is
each side's own, as choosing that profile on the Graphics page gives it (with_profile). A start writes them into that side's
cognac-settings.json, makes that runtime the active one and goes through runner.play with the session's label
(bin\\launch.ps1 -Label); when the game has ended the settings file gets its earlier bytes back and the earlier runtime
is the active one again. What was there before is written down first (<settings>\\compare.json, "touched"), so a power
cut in the middle is made good at the launcher's next start.

The figures come from the sessions the runtime itself saves (<runtime>\\logs\\runs\\<time>_<label>\\: run.txt,
frames.csv) and are computed by tools\\compare_ab.py and tools\\analyze_frames.py (method tz-1), not here. A figure is
never shown without its session. Sessions whose picture settings differ are not compared, a crashed or a broken one is
not counted, and a verdict needs two counted sessions a side.

hitches() is the launcher's one rule for calling a frame a hitch: longer than 100 ms AND longer than twice the median
frame of its scene. Standard library only.
"""
from __future__ import annotations

import base64
import hashlib
import importlib.util
import json
import os
import pathlib
import re
import statistics
import sys
import threading
import time
import traceback
import types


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
Msg, tr = common.Msg, common.tr

FILE = "compare"                # <settings folder>\compare.json
FORMAT = 1
SIDES = ("A", "B")
PAST_KEPT = 10                  # earlier comparisons that can still be looked at
MIN_DRAWS = 3000                # a frame of the world: tools/analyze_frames.py, method tz-1
ENOUGH, WANTED = 2, 3           # counted sessions a side: a verdict needs two, a confirmation three
SHORT_S = 150                   # a shorter session's low figures cannot be relied on (tools/compare_ab.py)
HITCH_MS, HITCH_TIMES = 100.0, 2.0      # hitches(): the rule
START_SLACK_S = 5               # a session's folder is named by the script's own clock, seconds after the click
RECOVER_EVERY_S = 5.0
ADAPTER = "cognac-package"      # the runtimes that save a named session with frame times
SCRIPT = os.path.join("bin", "launch.ps1")

SCENES = (("world", Msg('World: every frame')), ("dense", Msg('World without the map and the pause menu')))
# (key of a scene's figures, title, digits, whether more is better)
FIGURES = (("fps", Msg('FPS'), 1, True), ("low1", Msg('1% low, FPS'), 1, True), ("p95", Msg('p95, ms'), 1, False),
           ("p99", Msg('p99, ms'), 1, False), ("over100", Msg('Frames over 100 ms a minute'), 1, False),
           ("over250", Msg('Frames over 250 ms a minute'), 1, False))
# tools/compare_ab.py's words for a difference -> (the page's, tone)
VERDICTS = {"лучше": (Msg('better'), "ok"), "хуже": (Msg('worse'), "bad"),
            "в пределах разброса": (Msg('within the spread'), None)}
# The settings shown beside a comparison, and the variables run.txt records of them.
SETTING_NAMES = {"output": Msg('Output'), "scale": Msg('Render scale'), "upscaler": Msg('Upscaler'),
                 "preset": Msg('DLSS preset'), "sharp": Msg('Sharpness'), "af": Msg('Anisotropic filtering'),
                 "fg": Msg('Frame generation'), "cap": Msg('Frame rate limit'), "console": Msg('Console profile'),
                 "hdr": Msg('HDR')}
SWITCH_NAMES = {"RESOLUTION": "output", "UPSCALER_SCALE": "scale", "UPSCALER": "upscaler", "DLSS_PRESET": "preset",
                "SHARPENING": "sharp", "ANISOTROPY": "af", "FRAME_GENERATION": "fg", "FRAME_RATE": "cap", "HDR": "hdr"}
# Switches that change the picture or the world's conditions besides compare_ab's own list.
PICTURE_MORE = ("CITY_DETAIL", "CITY_NATIVE_MATH", "HDR", "NEURAL_RENDERING", "FRAME_WARP", "WEATHER", "TIME_OF_DAY")
PROFILE_NAMES = {"metro-plus": "Metro+ 2К"}     # where backend/machine.py has no name of its own
SHARPENER = "upscaler_sharpener"                # the optional key of DLSS's sharpening filter, and the filters' names
FILTERS = {"nis": "NIS", "rcas": "RCAS", "cas": "CAS"}
# A start script's own default filter: its row of the `cognac-features` table (Cognac Next called the key `sharpener`).
SHARPENER_ROW = re.compile(r"key = '(?:upscaler_)?sharpener'[^\n}]*?\bdefault = '(\w+)'")
BROKEN = {"empty file": Msg('the file is empty'), "no required columns": Msg('the columns of frame times are not there'),
          "cut-off or malformed row": Msg('cut-off rows'), "unparsable number": Msg('rows without numbers'),
          "csv error": Msg('the file is not a table')}

_lock = threading.RLock()       # one change of compare.json and of a runtime's settings file at a time
_cache: dict = {}               # {(path, language): (the stamps of its files, what was read from them)}


# ---------------------------------------------------------------- the tools

def tool():
    """tools\\compare_ab.py (which loads tools\\analyze_frames.py beside it), from the folder the launcher runs from:
    the checkout's, or a release's (tools/build_release.py ships both)."""
    folder = os.path.join(common.REPO, "tools")
    for name in ("compare_ab.py", "analyze_frames.py"):
        if not os.path.isfile(os.path.join(folder, name)):
            raise ApiError(tr('The comparison needs {0}: the file is not there.', os.path.join(folder, name)), status=503)
    return common.load_by_path("cognac_compare_ab", os.path.join(folder, "compare_ab.py"))


def _runtimes(ctx):
    module = ctx.module("runtimes")
    if module is None:
        raise ApiError(tr('The "{0}" section did not load ({1}).', tr('Runtime'),
                          ctx.module_errors.get("runtimes", Msg('not loaded'))), status=503)
    return module


def profile_name(profile: str) -> str:
    """A profile by the name the Graphics page gives it."""
    here = os.path.dirname(os.path.abspath(__file__))
    machine = common.load_by_path("cognac_machine", os.path.join(here, "machine.py"))
    return machine.PROFILE_NAMES.get(profile) or PROFILE_NAMES.get(profile, profile)


def _decimal(text: str) -> str:
    """"0.667" as the page's language writes it ("0,667")."""
    return re.sub(r"(?<=\d)\.(?=\d)", ",", text) if common.language() == "ru" else text


# ---------------------------------------------------------------- the rule of a hitch

def hitch_limit(median_ms: float) -> float:
    """From how many milliseconds a frame of a scene with this median is a hitch."""
    return max(HITCH_MS, HITCH_TIMES * median_ms)


def hitches(intervals_ms: list[float], median_ms: float) -> dict:
    """The hitches among one scene's frames: {median, limit, count, per_minute, longest, frames, seconds}. A frame is
    one when it is longer than hitch_limit of the scene's median: at a steady 15 FPS (66.7 ms) a frame of 120 ms is
    none, at 30 FPS it is. The median is tools/analyze_frames.py's p50 of the same scene."""
    limit = hitch_limit(median_ms)
    long = [value for value in intervals_ms if value > limit]
    seconds = sum(intervals_ms) / 1000.0
    return {"median": median_ms, "limit": limit, "count": len(long), "frames": len(intervals_ms), "seconds": seconds,
            "per_minute": len(long) * 60.0 / seconds if seconds > 0 else 0.0, "longest": max(intervals_ms, default=0.0)}


# ---------------------------------------------------------------- one saved session

def _kept(path: str, files: tuple, read):
    """read() of what `path` holds, kept while `files` (beside it, or the path itself) stay as they are: a session's
    frame times take a tenth of a second or two to read, and the page asks for all of them each time."""
    stamps = []
    for name in files:
        try:
            info = os.stat(os.path.join(path, name) if name else path)
            stamps.append((info.st_mtime_ns, info.st_size))
        except OSError:
            stamps.append(None)
    key = (os.path.normcase(path), common.language())
    held = _cache.get(key)
    if held is None or held[0] != stamps:
        if len(_cache) > 200:
            _cache.clear()
        held = _cache[key] = (stamps, read())
    return held[1]


def _scene(af, rows) -> dict:
    m = af.scene_metrics(rows)
    return {"frames": m["frames"], "seconds": m["seconds"], "fps": m["fps"], "low1": m["low1"], "p50": m["p50"],
            "p95": m["p95"], "p99": m["p99"], "over100": m["over_per_minute"][100.0],
            "over250": m["over_per_minute"][250.0], "max": m["max"], "weak": m["weak_tail"],
            "hitches": hitches([row.interval_us / 1000.0 for row in rows], m["p50"])}


def frames_of(path: str) -> tuple[dict | None, str | None]:
    """({"world": figures, "dense": figures}, None) of a frames.csv, or (None, why there are none). Columns are read
    by name (tools/analyze_frames.py); "world" is every frame from five seconds after the first one in the world to
    the last, "dense" the frames of it with at least 3000 draws."""
    if not os.path.isfile(path):
        return None, Msg('The session has no frames.csv: the game ended before its first frame, or this runtime does not save frame times.')
    af = tool().analyzer()
    loaded = af.load_rows(pathlib.Path(path))
    world = af.auto_scenes(loaded.rows, MIN_DRAWS).get("world") or []
    if not world:
        why = [BROKEN.get(reason) or (tr('not readable ({0})', reason.partition(": ")[2])
                                      if reason.startswith("unreadable") else None) for reason in loaded.excluded]
        why = [str(common.localize(text)) for text in why if text]
        if why and not loaded.rows:
            return None, tr('frames.csv cannot be used: {0}.', ", ".join(why))
        return None, Msg('There are no frames of the world in frames.csv: the session did not get past the menu and the loading.')
    return {"world": _scene(af, world), "dense": _scene(af, [row for row in world if row.draws >= MIN_DRAWS])}, None


def _exit_text(code: int) -> str:
    runner = sys.modules.get("cognac_runner")
    words = getattr(runner, "exit_text", None)
    return words(code) if callable(words) else tr('Finished with code {0}', code)


def session_time(name: str, path: str | None = None) -> float:
    """When a session began, by its folder's name (<yyyy-MM-dd_HH-mm-ss>_<label>, the PC's own clock)."""
    try:
        return time.mktime(time.strptime(name[:19], "%Y-%m-%d_%H-%M-%S"))
    except ValueError:
        try:
            return os.path.getmtime(path or name)
        except OSError:
            return 0.0


def session_of(folder: str) -> dict:
    """What one folder of logs\\runs holds: {session, path, when, state, why, exit, exe, scenes, measured}. `state`:
    "ok", "crashed" (the game did not end by itself with code 0), "broken" (no usable frame times) or "unfinished"
    (no run.txt: the script was ended while it saved). `measured`: the switches and the options file it ran with, as
    tools/compare_ab.py reads them."""
    return _kept(folder, ("run.txt", "frames.csv", "options.ini"), lambda: _read_session(folder))


def _read_session(folder: str) -> dict:
    ab, run = tool(), pathlib.Path(folder)
    identity = ab.identity(run)
    out = {"session": run.name, "path": folder, "when": session_time(run.name, folder), "state": "ok", "why": None,
           "exit": None, "exe": identity.get("exe"), "scenes": None, "measured": None}
    try:
        out["exit"] = int(identity.get("exit", ""))
    except ValueError:
        pass
    scenes, why = frames_of(os.path.join(folder, "frames.csv"))
    out["scenes"] = scenes
    if out["exit"] is None:
        out.update(state="unfinished", why=Msg('The session was not saved to the end (no exit code in run.txt): the launch was cut off.'))
    elif out["exit"] != 0:
        out.update(state="crashed", why=_exit_text(out["exit"]))
    elif scenes is None:
        out.update(state="broken", why=why)
    else:
        measured = ab.measure(run, MIN_DRAWS)
        # An empty value is a switch taken away (bin\launch.ps1 -Set NAME=): the same as one never set.
        out["measured"] = {"switches": {k: v for k, v in measured["switches"].items() if v != ""},
                           "options": measured["options"]}
    return out


def session_folders(root: str, label: str) -> list[str]:
    """The saved sessions of one label, the oldest first."""
    runs = os.path.join(root, "logs", "runs")
    try:
        names = sorted(name for name in os.listdir(runs) if name.endswith("_" + label) and len(name) == 20 + len(label))
    except OSError:
        return []
    return [os.path.join(runs, name) for name in names if os.path.isdir(os.path.join(runs, name))]


# ---------------------------------------------------------------- what a runtime package takes

def script_table(text: str) -> dict:
    """{key: [values]} of the `$allowed` table by which a package's bin\\launch.ps1 checks cognac-settings.json; {}
    for a script without one (it then decides by itself at the start)."""
    found = re.search(r"\$allowed\s*=\s*@\{(.*?)\n\s*\}", text, re.S)
    return {key: values.split("|") for key, values in re.findall(r"(\w+)\s*=\s*'([^']*)'", found.group(1))} if found else {}


def facts_of(ctx, record: dict) -> dict:
    """What a start through this package can do: {root, declared (cognac-features.json), table (script_table), handled
    (the optional keys its script takes from the file), sharpener (the filter DLSS's sharpness goes to when the
    settings name none), profiles, why (None, or why it cannot be a side)}."""
    runtimes = _runtimes(ctx)
    root = str(record.get("path") or "")
    out = {"root": root, "declared": [], "table": {}, "handled": set(), "profiles": [], "why": None,
           "sharpener": runtimes.features.ROWS[SHARPENER]["default"]}
    if record.get("adapter") != ADAPTER:
        out["why"] = Msg('Only a Cognac runtime saves a named session with its frame times: this one cannot be compared by numbers.')
        return out
    if record.get("status") == "unsupported" or not os.path.isdir(root):
        problem = next(iter(record.get("problems") or ()), {}).get("text") or tr('the folder is gone: {0}', root)
        out["why"] = tr('This runtime cannot start the game: {0}', problem)
        return out
    try:
        with open(os.path.join(root, SCRIPT), encoding="utf-8-sig", errors="replace") as f:
            script = f.read()
    except OSError:
        script = ""
    out.update(declared=runtimes._ve_declared(root), table=script_table(script), handled=runtimes.features.script_keys(script))
    named = SHARPENER_ROW.search(script)
    out["sharpener"] = named.group(1) if named else out["sharpener"]
    allowed = out["table"].get("profile")
    out["profiles"] = [p for p in runtimes._ve_profiles(root) if allowed is None or p in allowed]
    file = runtimes._ve_file(root)
    if file["state"] == "unreadable":
        out["why"] = tr('{0} cannot be read ({1}): correct it on the Graphics page first.', file["path"], file["why"])
    elif not re.search(r"\[string\]\s*\$Label\b", script):
        out["why"] = Msg('The start script of this runtime cannot name a session (-Label).')
    elif "frames.csv" not in script:
        out["why"] = Msg('This runtime does not save frame times (logs\\frames.csv): it cannot be compared by numbers.')
    return out


def _folder(record: dict) -> str:
    return os.path.basename(os.path.normpath(str(record.get("path") or ""))) or str(record.get("path") or "")


def runtime_name(record: dict) -> str:
    """"Cognac v1.5.0.0 · CognacEngine-3060": the folder tells two packages of one version apart."""
    name = str(record.get("runtime_label") or record.get("kind") or "Cognac")
    version = str(record.get("version") or "").lstrip("vV")
    return " · ".join(part for part in (name + (f" v{version}" if version else ""), _folder(record)) if part)


def _records(ctx) -> dict:
    found = _runtimes(ctx).load(ctx)["runtimes"]
    return {key: record for key, record in found.items() if isinstance(record, dict) and record.get("id")}


def choices(ctx) -> list[dict]:
    """The remembered runtimes as the page offers them, the active one first, those that cannot be a side last with
    the reason."""
    runtimes = _runtimes(ctx)
    active = runtimes.load(ctx).get("active")
    out = []
    for key, record in _records(ctx).items():
        facts = facts_of(ctx, record)
        profile = None
        if record.get("adapter") == ADAPTER and facts["root"]:
            profile = runtimes._ve_read(facts["root"]).get("profile")
        out.append({"id": key, "name": runtime_name(record), "version": str(record.get("version") or "").lstrip("vV") or None,
                    "path": record.get("path"), "active": key == active,
                    "experimental": bool(record.get("experimental")), "ready": facts["why"] is None,
                    "why": facts["why"], "profile": profile, "profile_name": profile_name(profile) if profile else None,
                    "profiles": [{"id": p, "name": profile_name(p)} for p in facts["profiles"]]})
    out.sort(key=lambda r: (not r["ready"], not r["active"], r["name"]))
    return out


# ---------------------------------------------------------------- the settings of the two sides

def source_settings(ctx, root: str) -> dict:
    """The settings both sides get: those of one runtime's cognac-settings.json as a start takes them, so with the
    switches its profile turns on by itself where the file says nothing of them (Metro+ written by hand)."""
    runtimes = _runtimes(ctx)
    file = runtimes._ve_file(root)
    if file["state"] != "ok":
        raise ApiError(tr('{0} cannot be read ({1}): correct it on the Graphics page first.', file["path"], file["why"]), status=409)
    if file["refused"]:
        raise ApiError(tr('{0} holds values that are not in the lists ({1}): choose them anew on the Graphics page first.',
                          file["path"], ", ".join(f"{key} = {value}" for key, value in file["refused"].items())), status=409)
    values = {**{key: runtimes._VE_DEFAULTS[key] for key in runtimes._VE_BASE_KEYS}, **file["raw"]}
    own = runtimes.features.profile_extras(values["profile"], runtimes._ve_declared(root))
    return {**own, **values}


def _takes(features, facts: dict, values: dict, key: str) -> bool:
    """Whether a start through this package does what the settings say under the optional key `key`."""
    row = features.ROWS[key]
    found = features.availability(facts["declared"], values, {"root": facts["root"]})[key]
    if not found["available"] or found["values"].get(values[key]):
        return False
    # A script of before the table gets a variable from the launcher (-Set); a line of the options file it cannot.
    return key in facts["handled"] or (row["kind"] in ("flag", "choice") and not row["lines"])


def common_settings(features, values: dict, facts: list[dict]) -> tuple[dict, list[dict]]:
    """(the settings without every optional switch one of the two packages does not take, [{key, value}] of those
    that were on): identical settings means identical effect, not only an identical file."""
    out, dropped = dict(values), []
    extras = features.PROFILE_EXTRAS.get(values.get("profile"), {})
    for key in features.KEYS:
        if key not in values or all(_takes(features, f, values, key) for f in facts):
            continue
        default = features.ROWS[key]["default"]
        if features.ROWS[key]["required"]:
            out[key] = default
        else:
            del out[key]
        if values[key] != extras.get(key, default):
            dropped.append({"key": key, "value": values[key]})
    return out, dropped


def with_profile(runtimes, values: dict, profile: str, facts: dict) -> dict:
    """`values` with another profile, as choosing it on the Graphics page gives them: its own switches on, those of the
    profile left off again, and the sharpness that goes with its filter, of those this package's script takes (the
    page's own rule, runtimes._ve_profile_sharp: RCAS at 1 is about NIS at 0.4, RCAS at 0.4 is softer). The scale, the
    DLSS preset and the rest stay as they are: the two sides are to differ in the profile alone."""
    if profile == values["profile"]:
        return dict(values)
    out = {**values, "profile": profile,
           **runtimes.features.profile_extras(profile, facts["declared"], values["profile"])}
    choices = runtimes._ve_choices(facts["root"])
    usual = runtimes._VE_PROFILE_SETS.get(profile, {}).get("sharp")
    if usual in choices["sharp"]:
        out["sharp"] = usual
    out["sharp"] = runtimes._ve_profile_sharp(out, choices, values["profile"]) or out["sharp"]
    return out


def sharpener_of(features, values: dict, facts: dict) -> str | None:
    """The filter that reads a side's `sharp`: the one its settings name, the one its profile turns on, else the
    default of the package's own start script. None without DLSS (the filter is DLSS's)."""
    if values.get("upscaler") != "dlss":
        return None
    own = features.profile_extras(values["profile"], facts["declared"])
    return values.get(SHARPENER) or own.get(SHARPENER) or facts["sharpener"]


def sharpness(current: dict, side: str) -> tuple:
    """(the number, the filter's name or None) of one side."""
    own = current["sides"][side]
    name = own.get("sharpener")
    return str(own["values"].get("sharp")), FILTERS.get(name, name)


def _sharpness_text(current: dict, side: str) -> str:
    number, name = sharpness(current, side)
    return f"{_decimal(number)} ({name})" if name else _decimal(number)


def sharpness_note(features, current: dict) -> str | None:
    """One plain line when the two sides do not sharpen alike (another number, another filter or both), else None."""
    own = {side: sharpness(current, side) for side in SIDES}
    if own["A"] == own["B"]:
        return None
    words = [part for side in SIDES for part in (current["sides"][side]["name"], _sharpness_text(current, side))]
    numbers = {name: number for number, name in own.values()}
    if set(numbers) == {"NIS", "RCAS"}:
        if (numbers["NIS"], numbers["RCAS"]) in features.SHARP_MEASURED:
            return tr('Each side has its own sharpness: "{0}" has {1}, "{2}" has {3}; to the eye they are about equal.', *words)
        if numbers["NIS"] == numbers["RCAS"]:
            return tr('Each side has its own sharpening filter: "{0}" has {1}, "{2}" has {3}. At the same number RCAS is softer than NIS.', *words)
    return tr('Each side has its own sharpness: "{0}" has {1}, "{2}" has {3}.', *words)


def _value_text(features, key: str, value: str) -> str:
    names = features.VALUE_NAMES.get(key) or (features.ON_OFF if key in features.ROWS or key == "hdr" else {})
    if key == "profile":
        return profile_name(value)
    if key == "console":
        return {"series-s": "Xbox Series S", "series-x": "Xbox Series X", "ps5-pro": "PS5 Pro"}.get(value, value)
    if key == "upscaler":
        return {"dlss": "DLSS", "fsr": "FSR"}.get(value) or tr('off')
    if key in ("output", "af"):
        return value.replace("x", "×")
    return names.get(value) or _decimal(value)


def _setting_name(features, key: str) -> str:
    return SETTING_NAMES.get(key) or (features.ROWS[key]["label"] if key in features.ROWS else key)


def ini_rows(*path: str) -> dict:
    """{row: value} of an options file (a later line of a row wins, as in the runtime); {} without the file."""
    rows = {}
    try:
        with open(os.path.join(*path), encoding="utf-8-sig", errors="replace") as f:
            for line in f:
                line = line.strip()
                name, separator, value = line.partition("=")
                if separator and line[0] not in "#;[":
                    rows[name.strip().lower()] = re.sub(r"\s[;#].*$", "", value).strip()
    except OSError:
        pass
    return rows


def preset_differences(features, sides: dict) -> list[dict]:
    """[{row, a, b, picture}]: the rows in which the two sides' profile files differ, as they are on the disk now."""
    rows = {side: ini_rows(own["root"], "tools", "presets", features.preset_file({"profile": own["profile"]}))
            for side, own in sides.items()}
    quiet = tool().NOT_PICTURE
    return [{"row": row, "a": rows["A"].get(row), "b": rows["B"].get(row), "picture": row not in quiet}
            for row in sorted(set(rows["A"]) | set(rows["B"])) if rows["A"].get(row) != rows["B"].get(row)]


# ---------------------------------------------------------------- preparing a comparison

def _load(ctx) -> dict:
    data = ctx.read_json(FILE, {})
    if not isinstance(data, dict) or data.get("format") != FORMAT:
        data = {"format": FORMAT}
    for key in ("current", "touched"):
        if not isinstance(data.get(key), dict):
            data[key] = None
    data["past"] = [item for item in data.get("past") or [] if isinstance(item, dict) and isinstance(item.get("sides"), dict)]
    return data


def _save(ctx, data: dict) -> None:
    ctx.write_json(FILE, data)


def _side(ctx, records: dict, ident: str) -> dict:
    record = records.get(ident)
    if record is None:
        raise ApiError(Msg('No such runtime: add it again.'), status=404)
    return record


def new(ctx, body: dict) -> dict:
    """Prepares a comparison: the two sides, their labels and the settings both will start with. Writes only
    <settings>\\compare.json; nothing of a runtime is changed before a start."""
    runtimes = _runtimes(ctx)
    features = runtimes.features
    kind = common.arg_choice(body, "kind", ("runtimes", "profiles"))
    a, b = common.arg_str(body, "a", max_len=40), common.arg_str(body, "b", max_len=40)
    if a == b:
        raise ApiError(Msg('Choose two different sides: there is nothing to compare otherwise.'))
    records = _records(ctx)
    source = "A"
    if kind == "runtimes":
        source = common.arg_choice(body, "settings_from", SIDES, "A")
        chosen = {"A": _side(ctx, records, a), "B": _side(ctx, records, b)}
    else:
        record = _side(ctx, records, common.arg_str(body, "runtime", max_len=40))
        chosen = {"A": record, "B": record}
    facts = {side: facts_of(ctx, chosen[side]) for side in SIDES}
    for side in SIDES:
        if facts[side]["why"]:
            raise ApiError(f"{runtime_name(chosen[side])}: {common.localize(facts[side]['why'])}", status=409)
    values = source_settings(ctx, facts[source]["root"])
    dropped: list[dict] = []
    if kind == "runtimes":
        values, dropped = common_settings(features, values, [facts["A"], facts["B"]])
        planned = {side: dict(values) for side in SIDES}
    else:
        planned = {side: with_profile(runtimes, values, profile, facts[side]) for side, profile in (("A", a), ("B", b))}
    data = _load(ctx)
    taken = {item.get("id") for item in data["past"] + [data["current"] or {}]}
    made = time.time()
    while (ident := time.strftime("ab-%y%m%d-%H%M%S", time.localtime(made))) in taken:
        made += 1               # two comparisons prepared in one second: each its own sessions
    sides = {}
    for side in SIDES:
        own, record = planned[side], chosen[side]
        if own["profile"] not in facts[side]["profiles"]:
            raise ApiError(tr('{0} has no profile "{1}": choose a profile both sides have on the Graphics page, or take the settings of the other side.',
                              runtime_name(record), profile_name(own["profile"])), status=409)
        for key, allowed in facts[side]["table"].items():
            if own.get(key) not in allowed:
                raise ApiError(tr('{0}: its start script does not take {1} = {2}.', runtime_name(record), key, own.get(key)),
                               status=409)
        word = own["profile"] if kind == "profiles" else str(record.get("version") or own["profile"])
        sides[side] = {"runtime": record["id"], "root": facts[side]["root"], "runtime_name": runtime_name(record),
                       "name": profile_name(own["profile"]) if kind == "profiles" else runtime_name(record),
                       "profile": own["profile"], "values": own, "sharpener": sharpener_of(features, own, facts[side]),
                       "label": f"{ident}-{side}-{re.sub(r'[^A-Za-z0-9_.]+', '-', word)}"[:40].rstrip("-.")}
    with _lock:
        data = _load(ctx)
        if data["touched"]:
            raise ApiError(Msg('A start of the present comparison has not ended yet: close the game first.'), status=409)
        old = data["current"]
        if old and old.get("starts"):
            data["past"] = (data["past"] + [old])[-PAST_KEPT:]
        data["current"] = {"id": ident, "created": made, "kind": kind, "source": source,
                           "base_profile": values["profile"], "sides": sides, "dropped": dropped,
                           "presets": preset_differences(features, sides), "starts": [], "skipped": []}
        _save(ctx, data)
    return state(ctx, {})


def notes_of(ctx, current: dict) -> list[dict]:
    """What the player should know before he plays, each {text, kind ("info" | "warn")}."""
    runtimes = _runtimes(ctx)
    features, sides, out = runtimes.features, current["sides"], []

    def say(text, kind="info"):
        out.append({"text": str(common.localize(text)), "kind": kind})

    for item in current.get("dropped") or []:
        say(tr('"{0}" ({1}) does not work on both sides: it is off on both for the comparison.',
               _setting_name(features, item["key"]), _value_text(features, item["key"], item["value"])), "warn")
    line = sharpness_note(features, current)
    if line:
        say(line, "warn" if current["kind"] == "runtimes" else "info")
    rows = [row for row in current.get("presets") or [] if row["picture"]]
    if current["kind"] == "runtimes":
        if rows:
            say(tr('The two runtimes have different files of the profile "{0}" ({1} rows of the picture): the picture is not the same, so the figures will not be compared. Choose a profile whose file is the same in both, for example Metro.',
                   profile_name(current["base_profile"]), len(rows)), "warn")
        own = {side: features.user_env(sides[side]["root"]) for side in SIDES}
        names = sorted(name for name in set(own["A"]) | set(own["B"]) if own["A"].get(name) != own["B"].get(name))
        if names:
            say(tr('user.env of the two runtimes differs: {0}. These lines are yours and stay in effect.', "; ".join(
                f"{name}: A = {own['A'].get(name) or '—'}, B = {own['B'].get(name) or '—'}" for name in names)), "warn")
        budget = {side: ini_rows(sides[side]["root"], "options.ini").get("stream_budget", "default") for side in SIDES}
        if budget["A"] != budget["B"]:
            say(tr('options.ini of the two runtimes sets another stream_budget: A = {0}, B = {1}.', budget["A"], budget["B"]), "warn")
        if any(os.path.isfile(os.path.join(sides[side]["root"], "user.ps1")) for side in SIDES):
            say(Msg('One of the runtimes has a user.ps1: what it changes the launcher cannot read ahead.'), "warn")
        saves = {side: os.path.join(sides[side]["root"], "data", "7952987A", "saves") for side in SIDES}
        empty = [side for side in SIDES if not _has_files(saves[side])]
        if len(empty) == 1:
            say(tr('Runtime {0} has no saves in {1}: copy the save you will play there first.', empty[0], saves[empty[0]]), "warn")
        elif not empty:
            say(tr('Each runtime has saves of its own: the same save must be in both ({0} and {1}).', saves["A"], saves["B"]))
    else:
        usual = runtimes._VE_PROFILE_SETS
        kept = []
        for side in SIDES:
            values = sides[side]["values"]
            for key, value in usual.get(sides[side]["profile"], {}).items():
                if key in SETTING_NAMES and key != "sharp" and values.get(key) != value:
                    kept.append(tr('{0} (usually {1} with {2})', f"{common.localize(SETTING_NAMES[key])} {values.get(key)}",
                                   value, sides[side]["name"]))
        if kept:
            say(tr('Kept the same on both sides although a profile sets its own value: {0}.', ", ".join(kept)))
        say(Msg('Two profiles draw a different picture. The figures say what a profile costs, not that the same picture became faster.'))
    return out


def _has_files(folder: str) -> bool:
    try:
        with os.scandir(folder) as listing:
            return next(listing, None) is not None
    except OSError:
        return False


# ---------------------------------------------------------------- a start, and the settings given back after it

def _read_bytes(path: str) -> bytes | None:
    try:
        with open(path, "rb") as f:
            return f.read()
    except FileNotFoundError:
        return None


def _write_bytes(path: str, data: bytes) -> None:
    """`data` into `path` whole or not at all, on the disk before this returns (common.write_json_file's way)."""
    part = f"{path}.{os.getpid()}-{threading.get_ident()}.part"
    try:
        with open(part, "wb") as f:
            f.write(data)
            f.flush()
            os.fsync(f.fileno())
        for attempt in range(40):
            try:
                os.replace(part, path)
                return
            except PermissionError:      # Windows: another program has the file open at this moment
                if attempt == 39:
                    raise
                time.sleep(0.025)
    finally:
        try:
            os.remove(part)
        except OSError:
            pass


def script_runs(root: str) -> bool:
    """Whether a start script of this package runs now: it holds logs\\runtime.lock open for itself alone from its
    first line to the saved session."""
    try:
        with open(os.path.join(root, "logs", "runtime.lock"), "rb"):
            return False
    except PermissionError:
        return True
    except OSError:
        return False


def _busy(ctx, touched: dict) -> bool:
    return bool(ctx.game_running()) or script_runs(touched["root"])


def preview_of(ctx, record: dict, own: dict) -> dict:
    """What a start of one side would run and write: the adapter's own command, with the two words that depend on the
    settings file (-SeriesS, -Set) as they are once that file holds this side's settings."""
    runtimes = _runtimes(ctx)
    plan = runtimes.adapter_of(record["adapter"]).command(ctx, record, False, label=own["label"])
    words = [str(word) for word in plan["argv"]]
    if "-Set" in words:
        at = words.index("-Set")
        del words[at:at + 2]
    words = [word for word in words if word != "-SeriesS"] + (["-SeriesS"] if own["values"]["console"] == "series-s" else [])
    script = os.path.join(own["root"], SCRIPT)
    with open(script, encoding="utf-8", errors="replace") as f:
        extra, _notes = runtimes.features.set_words(own["values"], runtimes._ve_declared(own["root"]), f.read(), root=own["root"])
    answer = common.preview(words + (["-Set", ",".join(extra)] if extra else []))
    answer.update(label=own["label"], runtime=own["runtime_name"], settings=own["values"],
                  writes=os.path.join(own["root"], runtimes.SETTINGS_FILE))
    return answer


def start(ctx, body: dict) -> dict:
    """Starts one side: its settings into its runtime's file, its runtime active, the game through runner.play with
    the session's label. Everything is given back when that start has ended, and at once when it was refused."""
    side = common.arg_choice(body, "side", SIDES)
    runtimes, runner = _runtimes(ctx), ctx.module("runner")
    if runner is None:
        raise ApiError(tr('The "{0}" section did not load ({1}).', tr('Play'), ctx.module_errors.get("runner", Msg('not loaded'))), status=503)
    with _lock:
        data = _load(ctx)
        current = data["current"]
        if current is None:
            raise ApiError(Msg('Prepare a comparison first.'), status=409)
        own = current["sides"][side]
        record = _side(ctx, _records(ctx), own["runtime"])
        why = facts_of(ctx, record)["why"]
        if why:
            raise ApiError(f"{own['runtime_name']}: {common.localize(why)}", status=409)
        if not ctx.can_run:
            return preview_of(ctx, record, own)
        if ctx.isolated:
            raise ApiError(Msg('Preview mode: the settings of a runtime are not changed.'), status=409)
        ctx.require_no_game(tr('start the comparison'))
        if data["touched"]:
            if _busy(ctx, data["touched"]):
                raise ApiError(Msg('The previous start has not ended yet: wait until its session is saved.'), status=409)
            given = give_back(ctx)
            if not given["restored"]:
                # The player's own settings are in `touched` alone while their file cannot be written: another start
                # would put this comparison's in their place, and they would be gone for good.
                raise ApiError(given["text"], status=409)
            data = _load(ctx)
            current = data["current"]
        path = os.path.join(own["root"], runtimes.SETTINGS_FILE)
        before = _read_bytes(path)
        wrote = (common.to_json(own["values"], indent=2) + "\n").encode("utf-8")
        at = time.time()
        data["touched"] = {"comparison": current["id"], "side": side, "at": at, "runtime": own["runtime"], "root": own["root"],
                           "name": own["runtime_name"], "active": runtimes.load(ctx).get("active"),
                           "before": None if before is None else base64.b64encode(before).decode("ascii"),
                           "wrote": hashlib.sha256(wrote).hexdigest(), "values": own["values"]}
        _save(ctx, data)            # first what has to come back, then the change itself
        try:
            _write_bytes(path, wrote)
            if data["touched"]["active"] != own["runtime"]:
                runtimes._activate(ctx, {"id": own["runtime"]})
            answer = runner.play(ctx, {"label": own["label"]}, after=lambda _run: give_back(ctx))
        except BaseException:
            give_back(ctx)
            raise
        data = _load(ctx)
        data["current"]["starts"].append({"side": side, "at": at})
        _save(ctx, data)
    ctx.log(tr('Comparison, side {0}: {1}. The session will be saved as {2}.', side, own["name"], own["label"]))
    ctx.changed("maintenance")
    return {"started": True, "side": side, "label": own["label"], "run": answer.get("run")}


def give_back(ctx) -> dict:
    """The settings file and the active runtime as they were before the comparison's start: {restored, text}. What
    the player changed in the file meanwhile stays (those keys alone). A file that cannot be written now is tried
    again at the launcher's next start, and the page says so."""
    with _lock:
        data = _load(ctx)
        touched = data["touched"]
        if not touched:
            return {"restored": False, "text": None}
        runtimes = _runtimes(ctx)
        path = os.path.join(touched["root"], runtimes.SETTINGS_FILE)
        before = None if touched.get("before") is None else base64.b64decode(touched["before"])
        changed: dict = {}
        try:
            now = _read_bytes(path)
            if now is not None and now != before and hashlib.sha256(now).hexdigest() != touched["wrote"]:
                changed = _changed(now, touched["values"], runtimes._VE_DEFAULTS)
            if changed is None:         # his file does not read: it stays, the earlier one is put beside it
                _write_bytes(path + time.strftime(".before-comparison-%Y%m%d-%H%M%S"), before or b"")
            elif changed:
                earlier = json.loads(before.decode("utf-8-sig")) if before else {}
                common.write_json_file(path, {**earlier, **changed})
            elif before is None:
                if now is not None:
                    os.remove(path)
            elif now != before:
                _write_bytes(path, before)
        except (OSError, ValueError) as err:
            traceback.print_exc()
            text = tr('The settings of {0} could not be given back ({1}). The launcher tries again at its next start; or press "Give the settings back" under Tools, Compare A/B.',
                      touched["name"], err)
            ctx.toast(text, "bad")
            ctx.changed("maintenance")
            return {"restored": False, "text": text}
        data["touched"] = None
        _save(ctx, data)
        text = tr('The settings of {0} are as they were before the comparison.', touched["name"])
        if changed is None:
            text = tr('{0} was changed by hand during the comparison and does not read: it was left, the earlier settings are beside it.', path)
        elif changed:
            text = tr('The settings of {0} are as they were before the comparison, with what you changed meanwhile: {1}.',
                      touched["name"], ", ".join(f"{key} = {value}" for key, value in changed.items()))
        ctx.log(text)
        if changed or changed is None:
            ctx.toast(text, "info")
        earlier_id = touched.get("active")
        if earlier_id and earlier_id != touched["runtime"] and runtimes.load(ctx).get("active") == touched["runtime"]:
            try:
                runtimes._activate(ctx, {"id": earlier_id})
            except ApiError as err:     # gone or broken meanwhile: the comparison's runtime stays the active one
                ctx.toast(tr('The earlier runtime was not chosen again: {0}', err.message), "warn")
    ctx.changed("maintenance")
    return {"restored": True, "text": text}


def _changed(now: bytes, wrote: dict, defaults: dict) -> dict | None:
    """The keys of a settings file that are not as the comparison wrote them (a key it did not write counts only when
    it is not at its default: the Graphics page writes every key it knows). None when the file does not read."""
    try:
        data = json.loads(now.decode("utf-8-sig"))
    except ValueError:
        return None
    if not isinstance(data, dict):
        return None
    return {key: value for key, value in data.items() if wrote.get(key, defaults.get(key)) != value}


def restore(ctx, _body: dict) -> dict:
    data = _load(ctx)
    if not data["touched"]:
        return dict(state(ctx, {}), text=None)
    if not ctx.can_run or ctx.isolated:
        raise ApiError(Msg('Preview mode: the settings of a runtime are not changed.'), status=409)
    if _busy(ctx, data["touched"]):
        raise ApiError(Msg('The game is still running: the settings come back by themselves when it ends.'), status=409)
    text = give_back(ctx)["text"]
    return dict(state(ctx, {}), text=text)


def recover(ctx, wait=time.sleep) -> None:
    """Gives the settings back after a start nobody followed to its end: a power cut, or a launcher closed while the
    game ran. Waits while that game (or its script) still runs."""
    while True:
        touched = _load(ctx)["touched"]
        if not touched:
            return
        if not _busy(ctx, touched):
            give_back(ctx)
            return
        wait(RECOVER_EVERY_S)


def begin(ctx) -> None:
    """At the launcher's start (maintenance.start): recover() on a thread of its own, when there is something to do."""
    if ctx.can_run and not ctx.isolated and _load(ctx)["touched"]:
        threading.Thread(target=recover, args=(ctx,), name="cognac-compare-recover", daemon=True).start()


# ---------------------------------------------------------------- the figures side by side

def skip(ctx, body: dict) -> dict:
    """Leaves a session out of the comparison (it stays in the list, marked), or counts it again."""
    name, leave_out = common.arg_str(body, "session", max_len=80), common.arg_bool(body, "skip", True)
    with _lock:
        data = _load(ctx)
        current = data["current"]
        known = [s["session"] for s in sessions_of(current)] if current else []
        if name not in known:
            raise ApiError(Msg('There is no such session: refresh the page.'), status=404)
        current["skipped"] = sorted((set(current.get("skipped") or ()) - {name}) | ({name} if leave_out else set()))
        _save(ctx, data)
    return state(ctx, {})


def sessions_of(current: dict) -> list[dict]:
    """Every saved session of a comparison, in the order played: session_of's account with its side and a short name
    ("A1", "B2": the side and its turn, so that a figure can name the session it comes from)."""
    out = []
    for side in SIDES:
        own = current["sides"][side]
        for turn, folder in enumerate(session_folders(own["root"], own["label"]), 1):
            found = dict(session_of(folder), side=side, code=f"{side}{turn}")
            if found["state"] == "ok" and found["session"] in (current.get("skipped") or ()):
                found["state"] = "skipped"
            found["counted"] = found["state"] == "ok"
            found["short"] = found["counted"] and found["scenes"]["world"]["seconds"] < SHORT_S
            out.append(found)
    return sorted(out, key=lambda s: (s["when"], s["side"]))


def lost_starts(current: dict, sessions: list[dict], running: bool) -> list[dict]:
    """The starts that left no session: [{side, at}] (the script was ended by force, or the game did not start)."""
    starts = sorted(current.get("starts") or [], key=lambda s: s["at"])
    out = []
    for index, item in enumerate(starts):
        until = starts[index + 1]["at"] if index + 1 < len(starts) else float("inf")
        if index + 1 == len(starts) and running:
            continue
        if not any(s["side"] == item["side"] and item["at"] - START_SLACK_S <= s["when"] < until for s in sessions):
            out.append({"side": item["side"], "at": item["at"]})
    return out


def _in_words(line: str) -> str:
    """A line of compare_ab's, "UPSCALER_SCALE: A1 = 0.667, B1 = 0.5", with the setting's own name in front."""
    name, _colon, rest = line.partition(":")
    key = SWITCH_NAMES.get(name)
    line = f"{common.localize(SETTING_NAMES[key])} ({name}):{rest}" if key else line
    return line.replace("= не задано", f"= {tr('not set')}")


def _own_sharpness(current: dict, counted: list[dict]) -> str | None:
    """Two profiles with a sharpness of their own each: "" when every counted session ran with its side's (that
    difference belongs to what is being compared), else the line that says which did not (another picture). None when
    both sides have the same one, or no session recorded it: compare_ab's own comparison stands."""
    given = {side: current["sides"][side]["values"].get("sharp") for side in SIDES}
    ran = {s["code"]: s["measured"]["switches"].get("SHARPENING") for s in counted}
    if current["kind"] != "profiles" or given["A"] == given["B"] or not any(ran.values()):
        return None
    if all(ran[s["code"]] == given[s["side"]] for s in counted):
        return ""
    return "SHARPENING: " + ", ".join(f"{code} = {value or 'не задано'}" for code, value in ran.items()) \
        + tr(' (prepared: A = {0}, B = {1})', given["A"], given["B"])


def differences(current: dict, counted: list[dict]) -> dict:
    """What the counted sessions did not have in common, by tools/compare_ab.py's own comparison: {picture: what makes
    their figures incomparable, profile: what the two profiles differ in (that is what is being compared), other}."""
    ab = tool()
    sessions = [{"run": types.SimpleNamespace(name=s["code"]), **s["measured"]} for s in counted]
    switch_picture, switch_other = ab.differences([dict(s, options=None) for s in sessions])
    all_picture, all_other = ab.differences(sessions)
    more = [line for line in switch_other if line.partition(":")[0] in PICTURE_MORE]
    rows = [line for line in all_picture if line not in switch_picture]
    other = [line for line in all_other if line not in more]
    astray = _own_sharpness(current, counted)
    if astray is not None:
        own = [line for line in switch_picture if line.startswith("SHARPENING:")]
        switch_picture = [line for line in switch_picture if line not in own] + ([astray] if astray else [])
        rows = ([] if astray else own) + rows
    if any(s["options"] is None for s in sessions):
        # A script of before 1.5 keeps no copy of the options file: the two runtimes' profile files as they were when
        # the comparison was prepared say what the sessions cannot.
        for row in current.get("presets") or []:
            values = ", ".join(f"{side} = {row[side.lower()] or '—'}" for side in SIDES)
            (rows if row["picture"] else other).append(f"{ab.OPTIONS}, {row['row']}: {values}")
    picture, rows, other = ([_in_words(line) for line in lines] for lines in (switch_picture + more, rows, other))
    if current["kind"] == "runtimes":
        picture, rows = picture + rows, []
    return {"picture": picture, "profile": rows, "other": other}


def _spread(values: list[tuple]) -> dict | None:
    """The median of one side's sessions with the lowest, the highest and the sessions it is made of."""
    found = [(code, value) for code, value in values if value == value]
    if not found:
        return None
    numbers = [value for _code, value in found]
    return {"median": statistics.median(numbers), "low": min(numbers), "high": max(numbers),
            "sessions": [code for code, _value in found]}


def table_of(scene: str, counted: dict, comparable: bool) -> list[dict]:
    """One row a figure: both sides, the difference B − A, and compare_ab's verdict when each side has enough."""
    ab, out = tool(), []
    enough = all(len(counted[side]) >= ENOUGH for side in SIDES)
    for key, title, digits, more in FIGURES:
        values = {side: [(s["code"], s["scenes"][scene][key]) for s in counted[side]] for side in SIDES}
        row = {"key": key, "title": title, "digits": digits, "a": _spread(values["A"]), "b": _spread(values["B"]),
               "delta": None, "percent": None, "verdict": None, "tone": None}
        if comparable and row["a"] and row["b"]:
            row["delta"], words = ab.verdict([v for _c, v in values["A"]], [v for _c, v in values["B"]], more)
            if row["a"]["median"]:
                row["percent"] = 100.0 * row["delta"] / row["a"]["median"]
            if enough:
                if not round(row["delta"], digits):
                    words = "в пределах разброса"       # "0,0, better" says nothing: what the figures do not show is none
                row["verdict"], row["tone"] = VERDICTS.get(words, (words, None))
        out.append(row)
    return out


def _headline(current: dict, counts: dict, found: dict, tables: dict) -> dict:
    """The one sentence over the figures: {text, kind}."""
    if found["picture"]:
        return {"kind": "bad", "text": Msg('The picture settings of the sessions differ: their figures do not compare.')}
    if not counts["A"] or not counts["B"]:
        return {"kind": "info", "text": tr('Sessions counted: A {0}, B {1}. The comparison appears when each side has one.', counts["A"], counts["B"])}
    if min(counts.values()) < ENOUGH:
        return {"kind": "info", "text": tr('Sessions counted: A {0}, B {1}. That is too few for a conclusion: play at least {2} a side, better {3}.',
                                           counts["A"], counts["B"], ENOUGH, WANTED)}
    fps = tables["world"][0]
    a, b = (_decimal(f"{fps[side]['median']:.1f}") for side in ("a", "b"))
    if fps["tone"] is None:
        return {"kind": "info", "text": tr('FPS in the world: A {0}, B {1}. The difference is within the spread between sessions of one side: no gain is shown.', a, b)}
    share = f"{abs(fps['percent']):.0f}"
    if fps["tone"] == "ok":
        return {"kind": "ok", "text": tr('B is faster: {1} FPS in the world against {0} (by {2}%), more than the spread between sessions.', a, b, share)}
    return {"kind": "warn", "text": tr('B is slower: {1} FPS in the world against {0} (by {2}%), more than the spread between sessions.', a, b, share)}


def results(current: dict, running: bool = False) -> dict:
    """The sessions of a comparison and their figures side by side (the page draws exactly this)."""
    sessions = sessions_of(current)
    counted = {side: [s for s in sessions if s["side"] == side and s["counted"]] for side in SIDES}
    counts = {side: len(counted[side]) for side in SIDES}
    found = differences(current, counted["A"] + counted["B"])
    tables = {scene: table_of(scene, counted, not found["picture"]) for scene, _title in SCENES}
    exes = {side: sorted({s["exe"] for s in counted[side] if s["exe"]}) for side in SIDES}
    remarks = []
    short = [s["code"] for s in sessions if s["short"]]
    if short:
        remarks.append(tr('Shorter than 2.5 minutes in the world: {0}. Their low figures are not reliable.', ", ".join(short)))
    for side in SIDES:
        if len(exes[side]) > 1:
            remarks.append(tr('The sessions of side {0} were made by different builds of Cognac.exe.', side))
    if current["kind"] == "runtimes" and exes["A"] and exes["A"] == exes["B"]:
        remarks.append(Msg('Both sides ran the same Cognac.exe (by its SHA-256): the difference is not in the program.'))
    if min(counts.values()) >= ENOUGH and min(counts.values()) < WANTED:
        remarks.append(tr('To confirm the result play at least {0} comparable sessions a side.', WANTED))
    for session in sessions:
        session.pop("measured", None)
    a, b = counts["A"], counts["B"]
    return {"sessions": sessions, "lost": lost_starts(current, sessions, running), "counts": counts,
            "next": ("A" if a % 2 == 0 else "B") if a == b else ("A" if a < b else "B"),       # A B B A A B B A
            "comparable": not found["picture"], "differences": found, "tables": tables, "remarks": remarks,
            "headline": _headline(current, counts, found, tables)}


def _shown(ctx, current: dict, running: bool) -> dict:
    """A comparison as the page shows it: the sides, the settings both start with, the notes and the results."""
    features = _runtimes(ctx).features
    values = {side: current["sides"][side]["values"] for side in SIDES}
    unlike = sharpness(current, "A") != sharpness(current, "B")
    same = [{"name": name, "value": _value_text(features, key, values["A"][key])} for key, name in SETTING_NAMES.items()
            if key in values["A"] and values["A"][key] == values["B"].get(key) and not (key == "sharp" and unlike)]
    differ = [{"name": SETTING_NAMES["sharp"], "a": _sharpness_text(current, "A"), "b": _sharpness_text(current, "B")}] if unlike else []
    differ += [{"name": _setting_name(features, key), "a": _value_text(features, key, values["A"].get(key, features.ROWS[key]["default"])),
                "b": _value_text(features, key, values["B"].get(key, features.ROWS[key]["default"]))}
               for key in features.KEYS
               if values["A"].get(key, features.ROWS[key]["default"]) != values["B"].get(key, features.ROWS[key]["default"])]
    return {"id": current["id"], "created": current["created"], "kind": current["kind"], "source": current["source"],
            "profile": profile_name(current["base_profile"]) if current["kind"] == "runtimes" else None,
            "sides": {side: {key: own[key] for key in ("name", "runtime_name", "runtime", "root", "profile", "label")}
                      for side, own in current["sides"].items()},
            "settings": same, "differ": differ, "presets": current.get("presets") or [],
            "notes": notes_of(ctx, current), "results": results(current, running)}


def state(ctx, query: dict) -> dict:
    """GET /api/maintenance/compare."""
    data = _load(ctx)
    wanted = common.arg_str(query, "id", "", max_len=40)
    shown = data["current"]
    if wanted and (shown is None or wanted != shown["id"]):
        shown = next((item for item in data["past"] if item.get("id") == wanted), None)
        if shown is None:
            raise ApiError(Msg('This comparison is no longer remembered.'), status=404)
    touched = data["touched"]
    running = bool(touched) and ctx.can_run and _busy(ctx, touched)
    return {"can_run": ctx.can_run, "runtimes": choices(ctx),
            "current": _shown(ctx, shown, running and shown is data["current"]) if shown else None,
            "is_current": bool(shown) and shown is data["current"],
            "running": touched["side"] if running else None,
            "left_changed": {"name": touched["name"], "side": touched["side"]} if touched and not running else None,
            "past": [{"id": item["id"], "created": item["created"], "a": item["sides"]["A"]["name"], "b": item["sides"]["B"]["name"]}
                     for item in reversed(data["past"])],
            "scenes": [{"id": key, "title": title} for key, title in SCENES], "enough": ENOUGH, "wanted": WANTED}


# ---------------------------------------------------------------- the last session (the monitoring page)

def last_session(ctx, _query: dict | None = None) -> dict:
    """The last measured session of the active Cognac runtime and its hitches: the newest folder of logs\\runs, or
    logs\\frames.csv itself when it is newer (a start without a label, or one ended by force). {active, found, name,
    when, exit, exit_text, why, scenes}. {"active": False} for another runtime; nothing is read while a game runs."""
    runtimes = ctx.module("runtimes")
    record = runtimes.active(ctx) if runtimes is not None else None
    if not record or record.get("adapter") != ADAPTER:
        return {"active": False}
    root = str(record.get("path") or "")
    out = {"active": True, "found": False, "running": bool(ctx.can_run and (ctx.game_running() or script_runs(root))),
           "runtime": runtime_name(record), "rule": {"floor_ms": HITCH_MS, "times": HITCH_TIMES},
           "scenes_named": [{"id": key, "title": title} for key, title in SCENES]}
    runs = os.path.join(root, "logs", "runs")
    try:
        names = sorted(name for name in os.listdir(runs) if os.path.isfile(os.path.join(runs, name, "frames.csv")))
    except OSError:
        names = []
    newest = os.path.join(runs, names[-1]) if names else None
    loose = os.path.join(root, "logs", "frames.csv")
    try:
        # The script copies the file it saves: the copy keeps the time, so only a later run's file is newer.
        loose_at = os.path.getmtime(loose)
        if not out["running"] and (newest is None or loose_at > os.path.getmtime(os.path.join(newest, "frames.csv")) + 2):
            scenes, why = _kept(loose, ("",), lambda: frames_of(loose))
            return dict(out, found=True, name="logs\\frames.csv", when=loose_at, exit=None, exit_text=None, why=why, scenes=scenes)
    except OSError:
        pass
    if newest is None:
        return out
    found = session_of(newest)
    why = None if found["scenes"] else found["why"]
    return dict(out, found=True, name=found["session"], when=found["when"], exit=found["exit"],
                exit_text=_exit_text(found["exit"]) if found["exit"] else None, why=why, scenes=found["scenes"])


def routes(ctx) -> dict:
    """The routes maintenance.routes adds to its own."""
    return {
        ("GET", "/api/maintenance/compare"): lambda query: state(ctx, query),
        ("POST", "/api/maintenance/compare/new"): lambda body: new(ctx, body),
        ("POST", "/api/maintenance/compare/start"): lambda body: start(ctx, body),
        ("POST", "/api/maintenance/compare/skip"): lambda body: skip(ctx, body),
        ("POST", "/api/maintenance/compare/restore"): lambda body: restore(ctx, body),
        ("GET", "/api/maintenance/last-session"): lambda query: last_session(ctx, query),
    }
