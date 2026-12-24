#!/usr/bin/env python3
"""Leonida Launcher: a desktop window to start the port, set its options and look after it.

Pages: Play (the PLAY button, the launcher's output and the state), Settings (game and data folders, the switches of
scripts/play-d3d12.ps1), Mods (the enabled switches of mods/*/mod.json), Tools (fetch NVIDIA's DLSS files, rebuild the
runtime, open folders) and About. Settings are kept in a JSON file under the user's config folder
(%APPDATA%\\Leonida\\launcher.json, ~/.config/leonida/launcher.json).

Standard library only (Tkinter for the window). It is Leonida's own design: no artwork of the game, no company logos;
the hero picture is the newest screenshot the user has made, read at run time, else a generated gradient.

    python -I tools/leonida_launcher.py           (Windows: Launcher.bat)
    python3 tools/leonida_launcher.py             (Linux)

The pure parts (settings, the command line, the mod list) have no Tkinter in them and are tested without a display
(tests/test_leonida_launcher.py).
"""
from __future__ import annotations

import importlib.util
import json
import os
import queue
import re
import signal
import subprocess
import sys
import threading
import time


EXPECTED_EXE = "game_scarlett_master.exe"
WINDOWS = os.name == "nt"
REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def _i18n():
    """launcher/cognac/backend/i18n.py, the texts the user reads, under the one name "cognac_i18n" that the
    launcher's backend shares (`python -I` leaves that folder off sys.path)."""
    module = sys.modules.get("cognac_i18n")
    if module is None:
        path = os.path.join(REPO, "launcher", "cognac", "backend", "i18n.py")
        spec = importlib.util.spec_from_file_location("cognac_i18n", path)
        module = importlib.util.module_from_spec(spec)
        sys.modules["cognac_i18n"] = module
        try:
            spec.loader.exec_module(module)
        except BaseException:
            sys.modules.pop("cognac_i18n", None)
            raise
    return module


Msg, tr, pl = _i18n().Msg, _i18n().tr, _i18n().pl

# Switches of scripts/play-d3d12.ps1 that the Settings page offers, with the value they have by default.
RESOLUTIONS = ("", "2160", "1440", "1080", "720", "540", "480")
DLSS_MODES = ("", "quality", "balanced", "performance", "ultra")
FRAME_GEN = (0, 2, 3, 4, 5, 6)
PRESENT_SCALES = ("", "fit", "stretch")
ASPECT = re.compile(r"^(auto|\d+(\.\d+)?([:x/]\d+(\.\d+)?)?)$")   # the script's own pattern for -Aspect
ADAPTER = re.compile(r"^[\w #.()+-]{0,64}$")                         # part of a card's name, or #<index>
DEFAULTS: dict = {
    "game_dir": "",
    "data_dir": "",
    "mods_dir": "",
    "dlss": True,            # off = -NoDlss
    "ray_tracing": False,    # -RayTracing
    "smooth_motion": False,  # -SmoothMotion
    "precompile": True,      # off = -NoPrecompile
    "series_x": True,        # -SeriesX, the script's own default; exactly one of the two is set (normalise)
    "quality": False,        # -Quality
    "resolution": "",        # -Resolution <height>, empty = the default path
    "capture": False,        # -Capture
    "log": False,            # -Log
    "series_s": False,       # -SeriesS
    "preset": "",            # -Preset <name>: a set of the switches above for one PC; "" = the switches themselves
    "dlss_mode": "",         # -Dlss <mode>, empty = the profile's own path
    "frame_gen": 0,          # -FrameGen <n>, 0 = off
    "aspect": "",            # -Aspect <shape>, empty = 16:9
    "present_scale": "",     # -PresentScale, with -Aspect; empty = the script's default (fit)
    "adapter": "",           # -Adapter <part of the card's name, or #index>
    "background": "",        # the picture behind PLAY in launcher/; "" = background.* in config_dir()
    "measure": False,        # -Measure: the PC sampled while the game runs, into a folder beside the log
}
# The options with a fixed set of values, and the others whose text has to match a pattern.
CHOICES: dict = {"resolution": RESOLUTIONS, "dlss_mode": DLSS_MODES, "frame_gen": FRAME_GEN,
                 "present_scale": PRESENT_SCALES, "preset": ("", "rtx3060", "rtx3060-stable", "rtx3060-12gb")}
# The presets of scripts/play-d3d12.ps1 as the Settings page names them. A preset sets the console, DLSS, frame
# generation, ray tracing, Smooth Motion, -Quality and the height itself, and the script refuses those beside it.
PRESET_LABELS: dict = {"": "None: the options above",
                       "rtx3060": "RTX 3060 12 GB, 32 GB RAM: Series S, 1080p by DLSS, no ray tracing or frame generation",
                       "rtx3060-stable": "RTX 3060 stable: Series S, 1920x1080 by DLSS quality, the title's lighter "
                                         "graphics set, 30 fps cap, frames do not wait for shaders",
                       "rtx3060-12gb": "RTX 3060 12 GB, sharp picture: Series S, 1280x720 rendered and 1920x1080 made "
                                       "of it by DLSS quality, 30 fps cap, the title's balanced graphics set, no ray "
                                       "tracing or frame generation"}
PRESET_SETS = ("series", "dlss", "frame_gen", "ray_tracing", "smooth_motion", "quality", "resolution")
# The preset the big button of the Play page starts, and its label: the sharp picture of 2026-12-01 (DLSS quality
# in place of the plain stretch of "rtx3060-stable", whose 1280x720 without anti-aliasing looked pixelated).
STABLE_PRESET = "rtx3060-12gb"
STABLE_BUTTON = Msg('RTX 3060 — sharp, stable 20 FPS')

# Exit codes of scripts/play-d3d12.ps1 besides leonida.exe's own (d3d12/scripts/start-checks.ps1).
EXIT_REFUSED = 2              # the start was refused: a missing file, switches that clash
EXIT_LOG_FATAL = 70           # leonida.exe returned 0, but its log names a fatal end (LLVM ERROR, E_OUTOFMEMORY, a panic)
EXIT_NOT_ENOUGH_MEMORY = 75   # the memory check stopped the start; nothing was started
EXIT_ENDED_EARLY = 76         # leonida.exe returned 0, but the run ended before it had got going
# What leonida.exe's own codes mean (NTSTATUS and C runtime codes, as Windows reports them, unsigned).
EXIT_NAMES: dict = {0xC0000409: "fast fail: abort() or a fatal error", 0xC0000005: "access violation",
                    0xC00000FD: "stack overflow", 0xC0000017: "out of memory", 0xC000012D: "commit limit reached",
                    0xC0000374: "heap corruption", 0x80000003: "breakpoint", 0xE06D7363: "unhandled C++ exception",
                    3: "abort()", 101: "panic"}
PATTERNS: dict = {"aspect": ASPECT, "adapter": ADAPTER}


# ---------------------------------------------------------------- settings

def config_dir() -> str:
    if WINDOWS:
        base = os.environ.get("APPDATA") or os.path.join(os.path.expanduser("~"), "AppData", "Roaming")
    else:
        base = os.environ.get("XDG_CONFIG_HOME") or os.path.join(os.path.expanduser("~"), ".config")
    return os.path.join(base, "Leonida")


def config_path() -> str:
    return os.path.join(config_dir(), "launcher.json")


def normalise(data: object) -> dict:
    """The defaults with every valid value of `data` laid over them; anything of the wrong type is dropped."""
    settings = dict(DEFAULTS)
    if not isinstance(data, dict):
        return settings
    for key, default in DEFAULTS.items():
        value = data.get(key, default)
        if key in CHOICES:   # the type is checked too: False == 0 would pass for frame_gen
            settings[key] = value if type(value) is type(default) and value in CHOICES[key] else default
        elif isinstance(default, bool):
            settings[key] = value if isinstance(value, bool) else default
        elif key in PATTERNS:
            settings[key] = value.strip() if isinstance(value, str) and PATTERNS[key].match(value.strip()) else default
        else:
            settings[key] = value if isinstance(value, str) else default
    # One console profile, always named: scripts/play-d3d12.ps1 runs Series X when told neither. Series S wins when
    # both are set. A file with neither was written by the page that had only a "Series X profile" box: left unticked,
    # it read as "not Series X" while the script ran Series X; it is taken as Series S, as it read.
    if settings["series_s"] or not settings["series_x"]:
        settings["series_s"], settings["series_x"] = True, False
    # The options of the last start that got going (remember_good), kept beside the options themselves.
    good = data.get("last_good")
    if isinstance(good, dict) and isinstance(good.get("options"), dict):
        settings["last_good"] = {"options": _options_only(normalise(good["options"])),
                                 "when": good["when"] if isinstance(good.get("when"), str) else "",
                                 "note": good["note"] if isinstance(good.get("note"), str) else ""}
    return settings


# What of the settings is the game's own start (not where the folders are): what a profile that worked is made of.
OPTION_KEYS = ("dlss", "ray_tracing", "smooth_motion", "precompile", "series_x", "series_s", "quality", "resolution",
               "capture", "log", "preset", "dlss_mode", "frame_gen", "aspect", "present_scale", "adapter", "measure")


def _options_only(settings: dict) -> dict:
    return {key: settings[key] for key in OPTION_KEYS if key in settings}


def remember_good(settings: dict, note: str, when: str | None = None) -> dict:
    """`settings` with its own options kept as the last start that got going (`note`: what it reached, for the page)."""
    kept = dict(settings)
    kept["last_good"] = {"options": _options_only(normalise(settings)), "note": note,
                         "when": when if when is not None else time.strftime("%Y-%m-%d %H:%M")}
    return kept


def with_last_good(settings: dict) -> dict | None:
    """`settings` with the options of the last start that got going laid over it; None when there is none."""
    good = settings.get("last_good")
    if not isinstance(good, dict) or not isinstance(good.get("options"), dict):
        return None
    merged = dict(settings)
    merged.update(_options_only(normalise(good["options"])))
    return merged


def load_settings(path: str | None = None) -> dict:
    """launcher.json as settings; the defaults when there is none or it does not read. A byte order mark (Notepad,
    PowerShell) is read over."""
    try:
        with open(path or config_path(), encoding="utf-8-sig") as f:
            return normalise(json.load(f))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError):
        return normalise(None)


def settings_unreadable(path: str | None = None) -> bool:
    """launcher.json is there and gives no settings: it is no JSON (a power cut can leave zeros in its place) or cannot
    be opened. It is not the same as a first start, where there is none."""
    try:
        with open(path or config_path(), encoding="utf-8-sig") as f:
            return not isinstance(json.load(f), dict)
    except FileNotFoundError:
        return False
    except (OSError, ValueError):
        return True


def save_settings(settings: dict, path: str | None = None) -> None:
    """Writes launcher.json whole or not at all: it names the folder with the player's saves, and a power cut or a full
    disk in the middle of the writing must leave the former one. One that did not read is kept as <name>.corrupt."""
    path = path or config_path()
    os.makedirs(os.path.dirname(path), exist_ok=True)
    part = f"{path}.{os.getpid()}-{threading.get_ident()}.part"
    try:
        with open(part, "w", encoding="utf-8", newline="\n") as f:
            json.dump(normalise(settings), f, indent=2, ensure_ascii=False)
            f.write("\n")
            f.flush()
            os.fsync(f.fileno())
        if settings_unreadable(path):
            try:
                os.replace(path, path + ".corrupt")
            except OSError:
                pass
        for attempt in range(40):
            try:
                os.replace(part, path)
                return
            except PermissionError:         # Windows: another program has the file open at this moment
                if attempt == 39:
                    raise
                time.sleep(0.025)
    finally:
        try:
            os.remove(part)
        except OSError:
            pass


def game_exe_present(folder: str) -> bool:
    return bool(folder) and os.path.isfile(os.path.join(folder, EXPECTED_EXE))


def mods_dir_of(settings: dict) -> str:
    return settings.get("mods_dir") or os.path.join(REPO, "mods")


# ---------------------------------------------------------------- the command line

def switch_args(settings: dict) -> list[str]:
    """The PowerShell switches the options stand for (scripts/play-d3d12.ps1)."""
    args: list[str] = []
    preset = settings.get("preset", "")
    if preset:
        # The preset sets the console and the rest of PRESET_SETS; a DLSS mode still picks its mode.
        args += ["-Preset", preset]
        if settings["dlss_mode"]:
            args += ["-Dlss", settings["dlss_mode"]]
    else:
        # Always named: without either switch the script runs Series X, whatever the page showed.
        args.append("-SeriesS" if settings["series_s"] else "-SeriesX")
        if not settings["dlss"]:
            args.append("-NoDlss")
        elif settings["dlss_mode"]:
            args += ["-Dlss", settings["dlss_mode"]]
        if settings["frame_gen"]:
            args += ["-FrameGen", str(settings["frame_gen"])]
        if settings["ray_tracing"]:
            args.append("-RayTracing")
        if settings["smooth_motion"]:
            args.append("-SmoothMotion")
    if not settings["precompile"]:
        args.append("-NoPrecompile")
    if not preset and settings["quality"]:
        args.append("-Quality")
    if not preset and settings["resolution"] and not (settings["dlss"] and settings["dlss_mode"]):
        args += ["-Resolution", settings["resolution"]]   # the script wants it left out with a DLSS mode
    if settings["aspect"]:
        args += ["-Aspect", settings["aspect"]]
        if settings["present_scale"]:
            args += ["-PresentScale", settings["present_scale"]]
    if settings["adapter"]:
        args += ["-Adapter", settings["adapter"]]
    if settings["capture"] and preset != STABLE_PRESET:   # the baseline has no capture, and the script refuses it
        args.append("-Capture")
    if settings["log"]:
        args.append("-Log")
    if settings.get("measure"):
        args.append("-Measure")
    return args


def play_command(settings: dict, repo: str = REPO, windows: bool = WINDOWS) -> list[str]:
    """The command PLAY runs. Raises ValueError when the game folder is not set."""
    game = settings["game_dir"].strip()
    if not game:
        raise ValueError("Choose the game folder in Settings first.")
    if windows:
        command = ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                   os.path.join(repo, "scripts", "play-d3d12.ps1"), "-Game", game]
        if settings["data_dir"].strip():
            command += ["-Data", settings["data_dir"].strip()]
        return command + switch_args(settings)
    # scripts/play-linux.sh takes the executable and --series-x; the other options are Windows launcher switches.
    command = ["sh", os.path.join(repo, "scripts", "play-linux.sh"), os.path.join(game, EXPECTED_EXE)]
    if settings["series_x"]:
        command.append("--series-x")
    return command


def prepare_command(settings: dict, repo: str = REPO, windows: bool = WINDOWS) -> list[str]:
    """The command that does everything a start does before the game's window and stops there (-PrepareOnly): the
    checks, the build, every shader translated and the pipelines earlier runs drew with made. Windows only."""
    if not windows:
        raise ValueError("Preparing the shaders ahead is a Windows script; on Linux see docs/linux.md.")
    prepared = dict(settings, precompile=True, capture=False, measure=False)   # nothing of a run itself
    return play_command(prepared, repo, windows) + ["-PrepareOnly"]


def tool_command(name: str, repo: str = REPO, windows: bool = WINDOWS) -> list[str]:
    """The command of a Tools button: `get_dlss` or `build`. Both are Windows scripts."""
    if not windows:
        raise ValueError("This tool is a Windows script; on Linux see docs/linux.md.")
    runtime = os.path.join(repo, "d3d12")
    if name == "get_dlss":
        return ["cmd", "/c", os.path.join(runtime, "Get-NVIDIA-DLSS.cmd")]
    if name == "build":
        return ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                os.path.join(runtime, "scripts", "build-nvidia.ps1")]
    raise ValueError(f"unknown tool {name}")


def describe_exit(code: int, stopped: bool = False) -> str:
    """The state shown when the game's start ends: what its exit code means, never a bare "code 0" for a run that
    did not end well (scripts/play-d3d12.ps1 passes leonida.exe's code on, or 2, 70 or 75 of its own)."""
    if stopped:
        return "Stopped"
    code &= 0xFFFFFFFF   # Windows reports NTSTATUS codes unsigned; a script may hand them on signed
    if code == 0:
        return "Exited normally (code 0)"
    if code == EXIT_NOT_ENOUGH_MEMORY:
        return "Not started: not enough memory (code 75)"
    if code == EXIT_LOG_FATAL:
        return "Ended with a fatal error in its log (code 70)"
    if code == EXIT_ENDED_EARLY:
        return "Ended before it had got going (code 76)"
    if code == EXIT_REFUSED:
        return "Not started (code 2): see the output"
    if code in EXIT_NAMES:
        return f"Crashed: {EXIT_NAMES[code]} (0x{code:08X})"
    if code >= 0x80000000:
        return f"Crashed (0x{code:08X})"
    return f"Failed with code {code}"


def memory_report(lines: list[str]) -> str:
    """The memory check's report and advice from the start's output (the last "Memory check" on), for a dialog."""
    starts = [i for i, line in enumerate(lines) if line.lstrip().startswith("Memory check")]
    if not starts:
        return "Not enough memory for this start: see the output."
    return "\n".join(line.rstrip() for line in lines[starts[-1]:] if line.strip())


def state_for_line(state: str, line: str) -> str:
    """The state shown after a line of output (a heuristic over the scripts' own messages)."""
    text = line.strip()
    if "Building the layer" in text or text.startswith("Compiling "):
        return "Building the runtime"
    if "Precompiling" in text:
        return "Preparing shaders"
    if state == "Preparing shaders" and text and not line.startswith(" "):
        return "Running"
    if text.startswith("Series ") and "F1 in the game" in text:
        return "Running" if state != "Starting" else state
    return state


# ---------------------------------------------------------------- the stages of a start

# The stages of a start as the Play page shows them, in order, and the stage of the scripts each is
# ("@leonida stage=<name>" lines of scripts/play-d3d12.ps1 and d3d12/scripts/play-nvidia.ps1).
STAGES = (("check", Msg('Check', 1)), ("build", Msg('Build')), ("shaders", Msg('Cache preparation')),
          ("pipelines", Msg('Shader compilation')), ("start", Msg('Launch')), ("run", Msg('Game running', 1)))
STAGE_NAMES = dict(STAGES)
MARK = "@leonida "


def parse_mark(line: str) -> dict | None:
    """The words of a "@leonida name=value ..." line of the start scripts; None for any other line. `status=` and
    `log=` name a path and take the rest of their line (a path may hold spaces)."""
    text = line.strip()
    if not text.startswith(MARK):
        return None
    rest = text[len(MARK):]
    for key in ("status", "log"):
        if rest.startswith(key + "="):
            return {key: rest[len(key) + 1:]}
    words = {}
    for word in rest.split():
        name, equals, value = word.partition("=")
        if equals:
            words[name] = value
    return words


def _whole(text: str) -> int | None:
    return int(text) if text.isdigit() else None


def progress_of(mark: dict) -> tuple[int, int | None, int | None] | None:
    """(done, total, seconds left) of a mark of progress (one with `done=`); None for any other mark. The total and
    the seconds are None where the mark does not say them."""
    done = _whole(mark.get("done", ""))
    if done is None:
        return None
    return done, _whole(mark.get("total", "")), _whole(mark.get("left", ""))


def duration_text(seconds: float) -> str:
    """Seconds as "45 s", "3 min 05 s" or "1 h 02 min"."""
    seconds = max(0, int(round(seconds)))
    if seconds < 60:
        return tr('{0} s', (seconds))
    if seconds < 3600:
        return tr('{0} min {1:02d} s', (seconds // 60), (seconds % 60))
    return tr('{0} h {1:02d} min', (seconds // 3600), (seconds % 3600 // 60))


def progress_text(stage: str, done: int, total: int | None, left: int | None) -> str:
    """What the page says of a precompile stage's progress: done of total, and about how long is left."""
    what = Msg('shaders in cache') if stage == "shaders" else Msg('pipelines (PSO)')
    if not total:
        return f"{done} {what}"
    text = tr('{0} of {1} {2} ({3}%)', (done), (total), (what), (100 * done // total))
    if left is not None and done < total:
        text += tr(', about {0} left', (duration_text(left)))
    return text


def read_status(path: str) -> dict | None:
    """The run's own account of itself (LEONIDA_STATUS_FILE, written by leonida.exe once a second); None when there
    is none or it is being replaced at this moment."""
    if not path:
        return None
    try:
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
    except (OSError, UnicodeDecodeError, json.JSONDecodeError):
        return None
    return data if isinstance(data, dict) and isinstance(data.get("phases"), dict) else None


def _number(value: object, default: float = 0.0) -> float:
    return float(value) if isinstance(value, (int, float)) and not isinstance(value, bool) else default


def live_text(status: dict) -> str:
    """One line of what the game is at now, from its status file: frames a second of real rendered frames (the
    title's logos and films are named as such: they are not the game's frame rate), pipelines queued, memory left."""
    phases = status.get("phases", {})
    if "first_frame" not in phases:
        return tr('The game is starting: stage "{0}", {1}', (status.get('phase', '')), (duration_text(_number(status.get('uptime_ms')) / 1000)))
    now = status.get("now") if isinstance(status.get("now"), dict) else {}
    stale = _number(status.get("last_frame_age_ms"))
    fps, frame_ms = _number(now.get("fps")), _number(now.get("frame_ms"))
    where = Msg('game scene') if now.get("scene") else Msg('cutscenes and menus (this is not game FPS)')
    parts = [tr('{0:.1f} FPS, frame {1:.0f} ms — {2}', (fps), (frame_ms), (where))]
    if stale >= 2000:
        parts = [tr('no new frame for {0}', (duration_text(stale / 1000)))]
    pipelines = status.get("pipelines") if isinstance(status.get("pipelines"), dict) else {}
    queued = int(_number(pipelines.get("queued")))
    if queued:
        parts.append(tr('shaders (PSO) in queue: {0}', (queued)))
    memory = status.get("memory") if isinstance(status.get("memory"), dict) else {}
    commit = _number(memory.get("commit_left_mb"), -1.0)
    if commit >= 0:
        parts.append(tr('free commit {0:.1f} GB', (commit / 1024)) + (Msg(' (low!)') if commit < 1536 else ""))
    card, budget = _number(memory.get("card_used_mb")), _number(memory.get("card_budget_mb"))
    if budget:
        parts.append(tr('VRAM {0:.1f} of {1:.1f} GB', (card / 1024), (budget / 1024)))
    return "; ".join(parts)


def frames_text(status: dict) -> str:
    """The run's frame rates from its status file, for the page's last line: the scene's where it was reached."""
    scene = status.get("scene") if isinstance(status.get("scene"), dict) else {}
    every = status.get("all") if isinstance(status.get("all"), dict) else {}
    times, what = (scene, Msg('scene')) if _number(scene.get("frames")) else (every, Msg('cutscenes and menus'))
    if not _number(times.get("frames")):
        return Msg('not a single frame')
    return (tr('{0}: average {1:.1f} FPS, median {2:.1f}, 1% low {3:.1f}, minimum {4:.2f}; longest frame {5:.0f} ms, frames from 250 ms: {6}', (what), (_number(times.get('fps_average'))), (_number(times.get('fps_median'))), (_number(times.get('fps_1_percent_low'))), (_number(times.get('fps_least'))), (_number(times.get('frame_ms_longest'))), (int(_number(times.get('frames_of_250_ms_or_more'))))))


# How a start ended, by the word the scripts give it (d3d12/scripts/start-checks.ps1, Resolve-LeonidaOutcome).
VERDICTS: dict = {
    "prepared": Msg('Cache prepared: shaders translated, pipelines built; the game was not launched'),
    "ok": Msg('Successful launch'),
    "closed": Msg('Game closed (the player closed the window)'),
    "early": Msg('The game closed early: the launch did not happen'),
    "no-frame": Msg('The game closed before the first frame'),
    "not-started": Msg('The game did not start'),
    "crashed": Msg('Crash'),
    "fatal-log": Msg('Ended with a fatal error in the log'),
}


def verdict_text(verdict: str, code: int, status: dict | None, stopped: bool = False) -> str:
    """The state shown when a start of the game ends: by the scripts' verdict and the run's own status file, never by
    the exit code alone (a window that closed by itself returned 0 more than once)."""
    if stopped:
        return Msg('Stopped')
    code &= 0xFFFFFFFF
    if verdict not in VERDICTS:
        return describe_exit(code)
    text = VERDICTS[verdict]
    if verdict == "crashed":
        named = EXIT_NAMES.get(code)
        text += f": {named} (0x{code:08X})" if named else (f" (0x{code:08X})" if code >= 0x80000000 else tr(' (code {0})', (code)))
    elif verdict in ("early", "no-frame", "not-started", "fatal-log"):
        text += tr(' (code {0})', (code))
    if status:
        phase = status.get("phase", "")
        seconds = _number(status.get("uptime_ms")) / 1000
        text += tr('. Reached stage "{0}" in {1}; {2}', (phase), (duration_text(seconds)), (frames_text(status)))
        ended = status.get("ended")
        if isinstance(ended, str) and ended and verdict not in ("ok", "closed"):
            text += tr('; reason according to the game: {0}', (ended))
    return text


def got_going(verdict: str, status: dict | None) -> bool:
    """Whether a start counts as one that worked, for remembering its options: the scripts' "ok", or a window the
    player closed after the game had drawn its scene for a minute."""
    if verdict == "ok":
        return True
    scene = status.get("scene") if status and isinstance(status.get("scene"), dict) else {}
    return verdict == "closed" and _number(scene.get("seconds")) >= 60


def last_error_line(lines: list[str]) -> str:
    """The scripts' line that names the log's last error, from a start's output; "" when there is none."""
    for line in reversed(lines):
        text = line.strip()
        for lead in ("the log's last error:", "its pools that are full:", "how it ended, by its own account:"):
            if text.startswith(lead):
                return text
    return ""


# ---------------------------------------------------------------- this PC

# One PowerShell command that says what this PC has, as JSON (CIM classes: their names are the same in every language
# of Windows). Nothing is changed and nothing leaves the PC.
FACTS_COMMAND = r"""
$ErrorActionPreference = 'SilentlyContinue'
$os = Get-CimInstance Win32_OperatingSystem
$cs = Get-CimInstance Win32_ComputerSystem
$cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
$vram = [uint64]0
Get-ChildItem 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}' | ForEach-Object {
    $q = (Get-ItemProperty $_.PSPath -Name 'HardwareInformation.qwMemorySize').'HardwareInformation.qwMemorySize'
    if ($q -and [uint64]$q -gt $vram) { $vram = [uint64]$q }
}
$used = @(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUAdapterMemory | ForEach-Object { [double]$_.DedicatedUsage })
@{
    cpu = "$($cpu.Name)".Trim(); cores = [int]$cpu.NumberOfCores; threads = [int]$cpu.NumberOfLogicalProcessors
    ram_gb = [double]$os.TotalVisibleMemorySize / 1MB; ram_free_gb = [double]$os.FreePhysicalMemory / 1MB
    commit_limit_gb = [double]$os.TotalVirtualMemorySize / 1MB; commit_free_gb = [double]$os.FreeVirtualMemory / 1MB
    page_auto = [bool]$cs.AutomaticManagedPagefile
    page_files = @(Get-CimInstance Win32_PageFileUsage | ForEach-Object { @{ path = $_.Name; gb = [double]$_.AllocatedBaseSize / 1KB } })
    gpus = @(Get-CimInstance Win32_VideoController | ForEach-Object { @{ name = $_.Name; driver = $_.DriverVersion } })
    vram_gb = [double]$vram / 1GB
    vram_used_gb = if ($used.Count) { ($used | Measure-Object -Maximum).Maximum / 1GB } else { $null }
    drives = @(Get-CimInstance Win32_LogicalDisk -Filter 'DriveType=3' | ForEach-Object { @{ drive = $_.DeviceID; free_gb = [double]$_.FreeSpace / 1GB; gb = [double]$_.Size / 1GB } })
} | ConvertTo-Json -Depth 4 -Compress
"""

# What the stable profile is for, and what a start of it takes (d3d12/scripts/start-checks.ps1: measured 2026-12-01).
STABLE_CARD = "RTX 3060"
NEED_COMMIT_GB = {"series-s": 27.0, "series-x": 34.0}
NEED_RAM_GB = {"series-s": 17.0, "series-x": 22.0}


def parse_facts(text: str) -> dict | None:
    """What FACTS_COMMAND printed, as a dict; None when it is not that."""
    try:
        data = json.loads(text.strip() or "null")
    except json.JSONDecodeError:
        return None
    return data if isinstance(data, dict) else None


def read_facts() -> dict | None:
    """What this PC has (Windows only): processor, memory, commit, page files, cards and drives."""
    if not WINDOWS:
        return None
    try:
        done = subprocess.run(["powershell", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command",
                               FACTS_COMMAND], capture_output=True, encoding="utf-8", errors="replace", timeout=60,
                              creationflags=subprocess.CREATE_NO_WINDOW, check=False)
    except (OSError, subprocess.SubprocessError):
        return None
    return parse_facts(done.stdout)


def nvidia_driver(version: str) -> str:
    """NVIDIA's own number of a driver from Windows' ("32.0.16.1074" is 610.74); the text itself where it is not one."""
    digits = "".join(version.split(".")[-2:]) if version.count(".") == 3 else ""
    return f"{digits[-5:-2]}.{digits[-2:]}" if len(digits) >= 5 and digits.isdigit() else version


def main_card(facts: dict | None) -> dict:
    """The card a start would use, by name: NVIDIA's first, else the first there is."""
    cards = [c for c in (facts or {}).get("gpus", []) if isinstance(c, dict) and isinstance(c.get("name"), str)]
    nvidia = [c for c in cards if "nvidia" in c["name"].lower() or "geforce" in c["name"].lower()]
    return (nvidia or cards or [{}])[0]


def is_stable_card(facts: dict | None) -> bool:
    """Whether this PC has the card the stable profile was made on."""
    return STABLE_CARD.lower() in str(main_card(facts).get("name", "")).lower()


def _drive_of(path: str) -> str:
    return path[:2].upper() if len(path) >= 2 and path[1] == ":" else ""


def _free_gb(facts: dict, drive: str) -> float | None:
    for entry in facts.get("drives", []):
        if isinstance(entry, dict) and str(entry.get("drive", "")).upper() == drive:
            return _number(entry.get("free_gb"), -1.0)
    return None


def facts_text(facts: dict | None) -> str:
    """One line of what this PC has, for the Play page."""
    if not facts:
        return Msg('System information was not received')
    card = main_card(facts)
    driver = nvidia_driver(str(card.get("driver", "")))
    pages = sum(_number(p.get("gb")) for p in facts.get("page_files", []) if isinstance(p, dict))
    return (tr('{0}, {1:.0f} GB VRAM, driver {2}; {3} ({4} threads); RAM {5:.0f} GB, {6:.1f} free; commit {7:.1f} free of {8:.1f} GB (page file {9:.1f} GB{10})', (card.get('name', Msg('no graphics card found'))), (_number(facts.get('vram_gb'))), (driver), (facts.get('cpu', '')), (int(_number(facts.get('threads')))), (_number(facts.get('ram_gb'))), (_number(facts.get('ram_free_gb'))), (_number(facts.get('commit_free_gb'))), (_number(facts.get('commit_limit_gb'))), (pages), (Msg(', system-managed') if facts.get('page_auto') else '')))


def facts_warnings(facts: dict | None, settings: dict, console: str = "series-s") -> list[str]:
    """What stands in the way of a start on this PC, as the Play page warns of it before one (the start script checks
    again and stops a start that cannot work: d3d12/scripts/start-checks.ps1). Nothing is changed on the PC."""
    if not facts:
        return []
    warnings = []
    # (To the tenth they are shown with: 16.96 GB of 17 wanted is not "17.0 of 17".)
    commit, need = round(_number(facts.get("commit_free_gb")), 1), NEED_COMMIT_GB[console]
    if commit < need:
        warnings.append(tr('Little free commit (RAM + page file): {0:.1f} GB, the game needs about {1:.0f} GB. Close programs using {2:.1f} GB or set a fixed-size page file.', (commit), (need), (need - commit)))
    ram, want = round(_number(facts.get("ram_free_gb")), 1), NEED_RAM_GB[console]
    if ram < 6:
        warnings.append(tr('Only {0:.1f} GB of RAM free: the game alone needs 6–8 GB already in the menu.', (ram)))
    elif ram < want:
        warnings.append(tr('{0:.1f} GB of RAM free of the desirable {1:.0f}: Windows will page memory out, freezes are possible.', (ram), (want)))
    system = _free_gb(facts, _drive_of(local_data_dir()))
    if system is not None and 0 <= system < 8:
        warnings.append(tr('Drive {0} has {1:.1f} GB free: it holds the NVIDIA driver shader cache (3–4 GB) and the growing page file.', (_drive_of(local_data_dir())), (system)))
    data = data_root(settings)
    room = _free_gb(facts, _drive_of(data))
    if room is not None and 0 <= room < 6:
        warnings.append(tr('Drive {0} (cache and saves) has {1:.1f} GB free: the first launch writes 1.5 GB of cache.', (_drive_of(data)), (room)))
    video, used = _number(facts.get("vram_gb")), facts.get("vram_used_gb")
    if video and isinstance(used, (int, float)) and video - used < 6.5:
        warnings.append(tr('{0:.1f} GB of video memory free of {1:.0f}: close browsers and other games.', (video - used), (video)))
    return warnings


def data_dir_problem(path: str) -> str:
    """Why the data folder cannot be used ("" when it can): it must be there or creatable, and writable."""
    try:
        os.makedirs(path, exist_ok=True)
        probe = os.path.join(path, f".leonida-write-test-{os.getpid()}")
        with open(probe, "w", encoding="utf-8", newline="\n") as f:
            f.write("ok")
        os.remove(probe)
    except OSError as exc:
        return tr('The data folder is not available ({0}): {1}', (path), (exc.strerror or exc))
    return ""


# ---------------------------------------------------------------- the caches

def cache_dir(settings: dict) -> str:
    """Where a start keeps its shader and pipeline caches: <data>\\cache-2 (scripts/play-d3d12.ps1)."""
    return os.path.join(data_root(settings), "cache-2")


def damaged_cache_files(folder: str, now: float | None = None, limit: int = 200000) -> list[tuple[str, str]]:
    """The files under the cache folder that are certainly broken, each with why: an empty file (a write that never
    got its bytes), and a file left behind by a write that was cut short (*.tmp, *.tmp-<pid>-<n>, *.new) more than an
    hour ago. Whole entries are never judged here: the runtime translates an entry again by itself when it does not
    read back, and the driver refuses a pipeline library that is not its own."""
    now = time.time() if now is None else now
    found, seen = [], 0
    for root, _dirs, files in os.walk(folder):
        for name in files:
            seen += 1
            if seen > limit:
                return found
            path = os.path.join(root, name)
            try:
                info = os.stat(path)
            except OSError:
                continue
            lower = name.lower()
            leftover = lower.endswith((".tmp", ".new")) or ".tmp-" in lower
            if leftover and now - info.st_mtime > 3600:
                found.append((path, Msg('the remains of an interrupted write')))
            elif info.st_size == 0 and not leftover and now - info.st_mtime > 60:
                found.append((path, Msg('empty file')))
    return found


def quarantine(files: list[str], folder: str, stamp: str | None = None) -> tuple[str, int]:
    """Moves `files` out of the cache `folder` into <data>\\cache-quarantine\\<stamp>, keeping their places under
    it (nothing is erased: a file moved by mistake can be put back). Returns the folder and how many were moved."""
    stamp = stamp or time.strftime("%Y%m%d-%H%M%S")
    target = os.path.join(os.path.dirname(os.path.normpath(folder)), "cache-quarantine", stamp)
    moved = 0
    for path in files:
        relative = os.path.relpath(path, folder)
        if relative.startswith(".."):
            continue   # not under the cache folder: never touched
        place = os.path.join(target, relative)
        try:
            os.makedirs(os.path.dirname(place), exist_ok=True)
            os.replace(path, place)
            moved += 1
        except OSError:
            continue
    return target, moved


def newest_log(folder: str | None = None) -> str | None:
    """The newest play-*.log of the logs folder; None when there is none."""
    folder = folder or logs_dir()
    try:
        logs = [os.path.join(folder, name) for name in os.listdir(folder)
                if name.startswith("play-") and name.endswith(".log")]
    except OSError:
        return None
    return max(logs, key=os.path.getmtime) if logs else None


# ---------------------------------------------------------------- folders

def local_data_dir() -> str:
    if WINDOWS:
        return os.environ.get("LOCALAPPDATA") or os.path.join(os.path.expanduser("~"), "AppData", "Local")
    return os.environ.get("XDG_DATA_HOME") or os.path.join(os.path.expanduser("~"), ".local", "share")


def logs_dir() -> str:
    return os.path.join(local_data_dir(), "Leonida", "logs")


def captures_dir() -> str:
    return os.path.join(local_data_dir(), "Leonida", "captures")


def screenshot_dirs(repo: str = REPO) -> list[str]:
    """Where the runtime saves pictures: the F4 menu's screenshots (next to the exe) and F9 captures."""
    return [os.path.join(repo, "d3d12", "target", "diag", "screenshots"), captures_dir()]


def newest_picture(folders: list[str], limit: int = 2000) -> str | None:
    """The newest PNG under `folders` (read at run time; nothing is copied anywhere)."""
    best, best_time, seen = None, -1.0, 0
    for folder in folders:
        for root, _dirs, files in os.walk(folder):
            for name in files:
                if not name.lower().endswith(".png"):
                    continue
                seen += 1
                if seen > limit:
                    return best
                path = os.path.join(root, name)
                try:
                    stamp = os.path.getmtime(path)
                except OSError:
                    continue
                if stamp > best_time:
                    best, best_time = path, stamp
    return best


# ---------------------------------------------------------------- mods

def _mods_module():
    """tools/leonida_mods.py, loaded by path (`python -I` leaves this folder off sys.path)."""
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "leonida_mods.py")
    spec = importlib.util.spec_from_file_location("leonida_mods", path)
    module = importlib.util.module_from_spec(spec)
    sys.modules.setdefault("leonida_mods", module)
    spec.loader.exec_module(module)
    return module


def list_mods(mods_dir: str) -> tuple[list[dict], list[str]]:
    """Every mods/*/mod.json as {folder, name, enabled, swaps, path}, and the errors of the ones that did not parse."""
    mods_module = _mods_module()
    mods, errors = mods_module.load_mods(mods_dir)
    rows = [{"folder": m.folder, "name": m.name, "enabled": m.enabled, "swaps": len(m.swaps),
             "path": os.path.join(mods_dir, m.folder, mods_module.MANIFEST)} for m in mods]
    return rows, errors


def set_mod_enabled(manifest_path: str, enabled: bool) -> None:
    """Writes `enabled` into the manifest the way the mod manager does (mods.ModsError on failure)."""
    _mods_module().set_enabled_in_manifest(manifest_path, enabled)


# ---------------------------------------------------------------- saves

def _saves_module():
    """tools/leonida_saves.py, loaded by path like the mod manager."""
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "leonida_saves.py")
    spec = importlib.util.spec_from_file_location("leonida_saves", path)
    module = importlib.util.module_from_spec(spec)
    sys.modules.setdefault("leonida_saves", module)
    spec.loader.exec_module(module)
    return module


def data_root(settings: dict) -> str:
    """The data folder in use: the setting, else the default of scripts/play-d3d12.ps1 (<local>/Leonida/d3d12)."""
    return settings.get("data_dir", "").strip() or os.path.join(local_data_dir(), "Leonida", "d3d12")


def game_running(windows: bool = WINDOWS) -> bool:
    """Whether a runtime process (leonida.exe or its Smooth Motion copy) is running, started here or not."""
    try:
        if windows:
            out = subprocess.run(["tasklist", "/FO", "CSV", "/NH"], capture_output=True, text=True,
                                 creationflags=subprocess.CREATE_NO_WINDOW, check=False).stdout.lower()
            return '"leonida.exe"' in out or '"leonida_sm.exe"' in out
        return subprocess.run(["pgrep", "-f", "leonida(_sm)?[.]exe"], capture_output=True, check=False).returncode == 0
    except OSError:
        return False


# ---------------------------------------------------------------- processes

def stop_tree(process: subprocess.Popen) -> None:
    """Ends the process and everything it started."""
    if process.poll() is not None:
        return
    if WINDOWS:
        subprocess.run(["taskkill", "/PID", str(process.pid), "/T", "/F"], capture_output=True, check=False)
    else:
        try:
            os.killpg(os.getpgid(process.pid), signal.SIGTERM)
        except OSError:
            process.terminate()


def spawn(command: list[str], cwd: str, env: dict | None = None) -> subprocess.Popen:
    """Starts `command` in `cwd` with its output (stderr too) on a pipe; `env` adds variables to the launcher's own
    (a None value takes that variable out, as a runtime package's own starter may clear it)."""
    kwargs: dict = {}
    if env:
        merged = dict(os.environ)
        for key, value in env.items():
            if value is None:
                for name in [n for n in merged if n.lower() == str(key).lower()]:
                    del merged[name]
            else:
                merged[str(key)] = str(value)
        kwargs["env"] = merged
    if WINDOWS:
        kwargs["creationflags"] = subprocess.CREATE_NO_WINDOW
    else:
        kwargs["start_new_session"] = True
    return subprocess.Popen(command, cwd=cwd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, **kwargs)


def open_folder(path: str) -> None:
    os.makedirs(path, exist_ok=True)
    if WINDOWS:
        os.startfile(path)  # noqa: S606 (a folder the user asked to see)
    elif sys.platform == "darwin":
        subprocess.Popen(["open", path])
    else:
        subprocess.Popen(["xdg-open", path])


# ---------------------------------------------------------------- the window

BG = "#0e1116"
PANEL = "#151a22"
NAV = "#0a0d12"
LINE = "#232b36"
TEXT = "#e6e9ee"
MUTED = "#8a94a3"
ACCENT = "#22c3b0"
ACCENT_DARK = "#159a8b"
DANGER = "#d9534f"

ABOUT = """Leonida is a compatibility runtime that runs your own copy of the Xbox Series build of GTA VI on a PC: a \
loader that maps the game's executable and a Direct3D 12 layer that draws its frames on your graphics card. It is an \
unofficial, independent project. It is not made, endorsed or supported by the game's publisher, and it contains none of \
the game: you build it from a copy you own, and nothing goes online.

Built on the work of others (full credits in d3d12/README.md):
  - VIctory by Marvisak and its contributors: the loader, the runtime services, the Direct3D 12 back end, the shader \
recompiler
  - avatarmanz/VIctory-7900XTX, the fork this one started from
  - fxceless/victory-fork, DexNom/VIctory, Belobug/VIctory-Belobug-AMD, FQY55kai/ZJOU-VICTORY, myokex/victory-amd, \
and the people named in d3d12/README.md
  - NVIDIA's DLSS and Streamline, which you fetch yourself under NVIDIA's own licences

Licence: GPL-3.0-or-later (the LICENSE file in the repository). The launcher is part of it."""


def run_gui() -> int:
    try:
        import tkinter as tk
        from tkinter import filedialog, messagebox, ttk
    except ImportError:
        print("Tkinter is not installed; on Windows install Python from python.org with Tcl/Tk, "
              "on Linux the python3-tk package.", file=sys.stderr)
        return 1

    class Launcher:
        PAGES = ("Play", "Settings", "Mods", "Saves", "Tools", "About")

        def __init__(self, root):
            self.root = root
            self.settings = load_settings()
            self.process: subprocess.Popen | None = None
            self.what = ""
            self.output: list[str] = []   # the lines of what runs now, for the memory check's dialog
            self.stopping = False
            self.lines: queue.Queue = queue.Queue()
            self.state = "Ready"
            self.hero_image = None
            self.vars: dict = {}
            self.current = ""
            self.nav_buttons: dict = {}
            # A start of the game: the stage it is at (the scripts' "@leonida" lines), the run's own status file and
            # log, the game's process id, how the scripts say it ended, and the options it was started with.
            self.stage = ""
            self.status_path = ""
            self.log_path = ""
            self.game_pid = 0
            self.end_mark: dict = {}
            self.run_settings: dict | None = None
            self.started = 0.0
            # What this PC has (read once at the start and again before a start, on a thread of its own).
            self.facts: dict | None = None
            self.facts_at = 0.0
            root.title("Leonida Launcher")
            root.configure(bg=BG)
            root.geometry("1100x700")
            root.minsize(900, 600)
            root.protocol("WM_DELETE_WINDOW", self.close)
            self.style()
            root.columnconfigure(1, weight=1)
            root.rowconfigure(0, weight=1)
            self.build_nav()
            self.content = tk.Frame(root, bg=BG)
            self.content.grid(row=0, column=1, sticky="nsew")
            self.content.columnconfigure(0, weight=1)
            self.content.rowconfigure(0, weight=1)
            self.pages = {name: tk.Frame(self.content, bg=BG) for name in self.PAGES}
            for page in self.pages.values():
                page.grid(row=0, column=0, sticky="nsew")
            self.build_play()
            self.build_settings()
            self.build_mods()
            self.build_saves()
            self.build_tools()
            self.build_about()
            self.show("Play")
            self.refresh_facts()
            self.pump()
            self.poll_status()

        # ---- look
        def style(self):
            s = ttk.Style(self.root)
            try:
                s.theme_use("clam")
            except tk.TclError:
                pass
            s.configure(".", background=BG, foreground=TEXT, fieldbackground=PANEL, bordercolor=LINE,
                        lightcolor=PANEL, darkcolor=PANEL, troughcolor=PANEL, font=("Segoe UI", 10))
            s.configure("TFrame", background=BG)
            s.configure("TLabel", background=BG, foreground=TEXT)
            s.configure("Muted.TLabel", foreground=MUTED)
            s.configure("TCheckbutton", background=BG, foreground=TEXT)
            s.map("TCheckbutton", background=[("active", BG)], foreground=[("disabled", MUTED)])
            s.configure("TButton", background=PANEL, foreground=TEXT, padding=(14, 7), borderwidth=1)
            s.map("TButton", background=[("active", LINE), ("disabled", NAV)], foreground=[("disabled", MUTED)])
            s.configure("TEntry", insertcolor=TEXT, padding=5)
            s.configure("TCombobox", arrowcolor=TEXT, padding=4)
            s.map("TCombobox", fieldbackground=[("readonly", PANEL)], foreground=[("readonly", TEXT)])
            s.configure("Treeview", background=PANEL, fieldbackground=PANEL, foreground=TEXT, rowheight=28,
                        borderwidth=0)
            s.configure("Treeview.Heading", background=NAV, foreground=MUTED, relief="flat")
            s.map("Treeview", background=[("selected", ACCENT_DARK)])
            s.configure("Play.TButton", background=ACCENT, foreground="#04201c", font=("Segoe UI", 18, "bold"),
                        padding=(52, 14))
            s.map("Play.TButton", background=[("active", "#3ad8c5"), ("disabled", LINE)],
                  foreground=[("disabled", MUTED)])
            s.configure("Stop.TButton", background=DANGER, foreground="white", font=("Segoe UI", 12, "bold"),
                        padding=(24, 10))
            s.map("Stop.TButton", background=[("active", "#e2706c")])
            # The one-button start of the stable profile, beside PLAY and as tall.
            s.configure("Stable.TButton", background=PANEL, foreground=ACCENT, font=("Segoe UI", 12, "bold"),
                        padding=(22, 20), bordercolor=ACCENT)
            s.map("Stable.TButton", background=[("active", LINE), ("disabled", NAV)],
                  foreground=[("disabled", MUTED)])
            s.configure("Stage.Horizontal.TProgressbar", background=ACCENT, troughcolor=PANEL, bordercolor=LINE,
                        lightcolor=ACCENT, darkcolor=ACCENT_DARK)

        def build_nav(self):
            nav = tk.Frame(self.root, bg=NAV, width=190)
            nav.grid(row=0, column=0, sticky="ns")
            nav.grid_propagate(False)
            tk.Label(nav, text="LEONIDA", bg=NAV, fg=ACCENT, font=("Segoe UI", 17, "bold"),
                     anchor="w").pack(fill="x", padx=22, pady=(26, 0))
            tk.Label(nav, text="Launcher", bg=NAV, fg=MUTED, font=("Segoe UI", 10),
                     anchor="w").pack(fill="x", padx=22, pady=(0, 24))
            for name in self.PAGES:
                label = tk.Label(nav, text=name, bg=NAV, fg=MUTED, font=("Segoe UI", 12), anchor="w",
                                 padx=22, pady=11, cursor="hand2")
                label.pack(fill="x")
                label.bind("<Button-1>", lambda _e, n=name: self.show(n))
                label.bind("<Enter>", lambda _e, n=name: self.nav_hover(n, True))
                label.bind("<Leave>", lambda _e, n=name: self.nav_hover(n, False))
                self.nav_buttons[name] = label
            tk.Label(nav, text="Unofficial. Runs your own copy.", bg=NAV, fg=MUTED, font=("Segoe UI", 8),
                     anchor="w", wraplength=160, justify="left").pack(side="bottom", fill="x", padx=22, pady=16)

        def nav_hover(self, name, inside):
            if name != self.current:
                self.nav_buttons[name].configure(bg=PANEL if inside else NAV)

        def show(self, name):
            self.current = name
            self.pages[name].tkraise()
            for key, label in self.nav_buttons.items():
                label.configure(bg=PANEL if key == name else NAV, fg=TEXT if key == name else MUTED)
            if name == "Mods":
                self.refresh_mods()
            if name == "Saves":
                self.refresh_saves()
            if name == "Play":
                self.refresh_hero()

        # ---- Play
        def build_play(self):
            page = self.pages["Play"]
            page.columnconfigure(0, weight=1)
            page.rowconfigure(2, weight=1)
            self.hero = tk.Canvas(page, height=250, bg=NAV, highlightthickness=0)
            self.hero.grid(row=0, column=0, sticky="ew")
            self.hero.bind("<Configure>", lambda _e: self.draw_hero())
            self.play_button = ttk.Button(page, text="PLAY", style="Play.TButton", command=self.play)
            self.stop_button = ttk.Button(page, text="Stop", style="Stop.TButton", command=self.stop)
            self.hero_window = self.hero.create_window(40, 210, window=self.play_button, anchor="sw")
            # One button for the profile made for this PC: its options are the preset's, whatever Settings says.
            self.stable_button = ttk.Button(page, text=STABLE_BUTTON, style="Stable.TButton",
                                            command=self.play_stable)
            # (Beside PLAY with a gap, wherever PLAY ends at this font and scaling.)
            self.root.update_idletasks()
            beside = 40 + self.play_button.winfo_reqwidth() + 18
            self.stable_window = self.hero.create_window(beside, 210, window=self.stable_button, anchor="sw")
            self.status_var = tk.StringVar(value="Ready")
            bar = tk.Frame(page, bg=PANEL)
            bar.grid(row=4, column=0, sticky="ew")
            tk.Label(bar, textvariable=self.status_var, bg=PANEL, fg=TEXT, font=("Segoe UI", 10, "bold"),
                     anchor="w", wraplength=840, justify="left").pack(side="left", padx=18, pady=9)
            self.hint_var = tk.StringVar()
            tk.Label(bar, textvariable=self.hint_var, bg=PANEL, fg=MUTED, anchor="e").pack(side="right", padx=18)
            # The stages of a start, the progress of the one it is at, and what the game says of itself.
            steps = tk.Frame(page, bg=BG)
            steps.grid(row=1, column=0, sticky="ew", padx=24, pady=(12, 0))
            steps.columnconfigure(0, weight=1)
            strip = tk.Frame(steps, bg=BG)
            strip.grid(row=0, column=0, sticky="w")
            self.stage_labels: dict = {}
            for number, (name, title) in enumerate(STAGES, start=1):
                label = tk.Label(strip, text=f"{number}. {title}", bg=BG, fg=MUTED, font=("Segoe UI", 10),
                                 padx=10, pady=4)
                label.pack(side="left", padx=(0, 6))
                self.stage_labels[name] = label
            self.progress = ttk.Progressbar(steps, style="Stage.Horizontal.TProgressbar", mode="determinate",
                                            maximum=100)
            self.progress.grid(row=1, column=0, sticky="ew", pady=(6, 0))
            self.progress_var = tk.StringVar()
            tk.Label(steps, textvariable=self.progress_var, bg=BG, fg=TEXT, anchor="w",
                     font=("Segoe UI", 10)).grid(row=2, column=0, sticky="w", pady=(4, 0))
            self.system_var = tk.StringVar(value=Msg('Detecting the system ...'))
            tk.Label(steps, textvariable=self.system_var, bg=BG, fg=MUTED, anchor="w", justify="left",
                     wraplength=840, font=("Segoe UI", 9)).grid(row=3, column=0, sticky="w", pady=(2, 0))
            self.warning_var = tk.StringVar()
            tk.Label(steps, textvariable=self.warning_var, bg=BG, fg="#e0a030", anchor="w", justify="left",
                     wraplength=840, font=("Segoe UI", 9)).grid(row=4, column=0, sticky="w")
            box = tk.Frame(page, bg=BG)
            box.grid(row=2, column=0, sticky="nsew", padx=24, pady=(8, 6))
            box.columnconfigure(0, weight=1)
            box.rowconfigure(1, weight=1)
            ttk.Label(box, text="Output", style="Muted.TLabel").grid(row=0, column=0, sticky="w")
            self.log = tk.Text(box, bg=NAV, fg=TEXT, insertbackground=TEXT, relief="flat", wrap="word",
                               font=("Consolas" if WINDOWS else "monospace", 9), state="disabled", height=6,
                               highlightthickness=1, highlightbackground=LINE)
            scroll = ttk.Scrollbar(box, orient="vertical", command=self.log.yview)
            self.log.configure(yscrollcommand=scroll.set)
            self.log.grid(row=1, column=0, sticky="nsew", pady=(4, 0))
            scroll.grid(row=1, column=1, sticky="ns", pady=(4, 0))
            actions = tk.Frame(page, bg=BG)
            actions.grid(row=3, column=0, sticky="ew", padx=24, pady=(0, 10))
            ttk.Button(actions, text=Msg('Open the last log'), command=self.open_last_log).pack(side="left")
            ttk.Button(actions, text=Msg('Clear damaged cache'),
                       command=self.clean_cache).pack(side="left", padx=8)
            self.good_button = ttk.Button(actions, text=Msg('Last working profile'), command=self.play_last_good)
            self.good_button.pack(side="left")
            self.good_var = tk.StringVar()
            tk.Label(actions, textvariable=self.good_var, bg=BG, fg=MUTED, anchor="w",
                     font=("Segoe UI", 9)).pack(side="left", padx=10)
            self.refresh_hint()
            self.refresh_good()
            self.show_stage("")

        def refresh_hero(self):
            self.hero_image = None
            path = newest_picture(screenshot_dirs())
            if path:
                try:
                    image = tk.PhotoImage(file=path)
                    factor = max(1, image.width() // max(1, self.hero.winfo_width() or 1100))
                    self.hero_image = image.subsample(factor, factor) if factor > 1 else image
                except tk.TclError:
                    self.hero_image = None
            self.draw_hero()

        def draw_hero(self):
            canvas = self.hero
            canvas.delete("art")
            width = max(canvas.winfo_width(), 200)
            height = int(canvas["height"])
            if self.hero_image is not None:
                canvas.create_image(width // 2, height // 2, image=self.hero_image, tags="art")
                canvas.create_rectangle(0, 0, width, height, fill=NAV, stipple="gray50", outline="", tags="art")
            else:
                top, bottom = (0x0a, 0x2a, 0x33), (0x0e, 0x11, 0x16)
                for y in range(0, height, 3):
                    t = y / height
                    colour = "#%02x%02x%02x" % tuple(int(a + (b - a) * t) for a, b in zip(top, bottom))
                    canvas.create_rectangle(0, y, width, y + 3, fill=colour, outline="", tags="art")
            canvas.create_text(40, 56, text="GTA VI", fill=TEXT, anchor="w", font=("Segoe UI", 44, "bold"),
                               tags="art")
            canvas.create_text(42, 112, text="on Leonida, an unofficial compatibility runtime", fill=MUTED,
                               anchor="w", font=("Segoe UI", 12), tags="art")
            canvas.tag_lower("art")

        def refresh_hint(self):
            # (No hint beside a long state: how a start ended takes the bar's whole width.)
            if self.process is not None or len(self.state) > 60:
                self.hint_var.set("")
            elif not game_exe_present(self.settings["game_dir"]):
                self.hint_var.set("Choose your game folder in Settings")
            else:
                self.hint_var.set(self.settings["game_dir"])

        def append(self, text):
            self.log.configure(state="normal")
            self.log.insert("end", text)
            self.log.see("end")
            self.log.configure(state="disabled")

        def set_state(self, state):
            self.state = state
            self.status_var.set(state)

        def play(self):
            self.collect_settings()
            self.start_game(self.settings)

        def play_stable(self):
            """One button: the stable profile's own options (the preset's), whatever the Settings page has."""
            self.collect_settings()
            self.start_game(normalise(dict(self.settings, preset=STABLE_PRESET, dlss_mode="", capture=False,
                                           precompile=True)))

        def prepare(self):
            """Everything of a start before the game's window, and no game: the next start finds it done."""
            if self.process is not None:
                messagebox.showinfo("Leonida", "Something is already running. Stop it first.")
                return
            self.collect_settings()
            if not game_exe_present(self.settings["game_dir"]):
                messagebox.showwarning("Game folder", f"{EXPECTED_EXE} is not in the game folder.\n"
                                       "Choose the folder of your own copy in Settings.")
                self.show("Settings")
                return
            try:
                # (With the stable profile's settings: the shaders' translations are the same for every profile.)
                command = prepare_command(normalise(dict(self.settings, preset=STABLE_PRESET, dlss_mode="")))
            except ValueError as exc:
                messagebox.showinfo("Leonida", str(exc))
                return
            self.show("Play")
            self.run_settings = None
            self.run(command, "the game", "Starting")

        def play_last_good(self):
            self.collect_settings()
            options = with_last_good(self.settings)
            if options is None:
                messagebox.showinfo("Leonida", Msg('There is no profile the game has launched successfully with yet.'))
                return
            self.start_game(normalise(options))

        def start_game(self, options):
            # (A second press while something runs does nothing: the buttons are off then, and this is the guard.)
            if self.process is not None:
                return
            if not game_exe_present(options["game_dir"]):
                messagebox.showwarning("Game folder", f"{EXPECTED_EXE} is not in the game folder.\n"
                                       "Choose the folder of your own copy in Settings.")
                self.show("Settings")
                return
            problem = data_dir_problem(data_root(options))
            if problem:
                messagebox.showwarning(Msg('Data folder'), problem + Msg('\n\nChoose another data folder in Settings.'))
                self.show("Settings")
                return
            try:
                command = play_command(options)
            except ValueError as exc:
                messagebox.showwarning("Play", str(exc))
                return
            self.run_settings = options
            self.run(command, "the game", "Starting")
            self.refresh_facts()

        def run(self, command, what, state):
            if self.process is not None:
                messagebox.showinfo("Leonida", "Something is already running. Stop it first.")
                return
            self.log.configure(state="normal")
            self.log.delete("1.0", "end")
            self.log.configure(state="disabled")
            self.append("> " + " ".join(f'"{c}"' if " " in c else c for c in command) + "\n")
            try:
                self.process = spawn(command, REPO)
            except OSError as exc:
                self.append(f"Could not start: {exc}\n")
                self.set_state("Could not start")
                return
            self.what = what
            self.output = []
            self.stopping = False
            self.stage, self.status_path, self.log_path, self.game_pid, self.end_mark = "", "", "", 0, {}
            self.started = time.time()
            self.set_state(state)
            self.progress_var.set("")
            self.show_stage("check" if what == "the game" else "")
            # Nothing can be started twice: the start buttons are off and out of the way until this one has ended.
            for button in (self.play_button, self.stable_button, self.good_button):
                button.state(["disabled"])
            self.hero.itemconfigure(self.stable_window, state="hidden")
            self.hero.itemconfigure(self.hero_window, window=self.stop_button)
            self.hint_var.set("")
            process = self.process
            threading.Thread(target=self.read_output, args=(process,), daemon=True).start()

        def read_output(self, process):
            for raw in iter(process.stdout.readline, b""):
                self.lines.put(("line", process, raw.decode("utf-8", errors="replace")))
            code = process.wait()
            self.lines.put(("exit", process, code))

        def show_stage(self, stage, done=None, total=None, failed=False):
            """The strip of stages (those before `stage` done, `stage` itself lit, red where the start ended there
            badly) and the bar under it: how far a stage is where it says, else moving to say it is at work."""
            names = [name for name, _title in STAGES]
            at = names.index(stage) if stage in names else (len(names) if stage == "end" else -1)
            for index, name in enumerate(names):
                label = self.stage_labels[name]
                if index < at:
                    label.configure(fg=ACCENT, bg=BG, font=("Segoe UI", 10))
                elif index == at:
                    label.configure(fg="white" if failed else "#04201c", bg=DANGER if failed else ACCENT,
                                    font=("Segoe UI", 10, "bold"))
                else:
                    label.configure(fg=MUTED, bg=BG, font=("Segoe UI", 10))
            self.progress.stop()
            if stage in ("", "end") or failed:
                self.progress.configure(mode="determinate", value=100 if stage == "end" else 0)
            elif done is not None and total:
                self.progress.configure(mode="determinate", value=100 * min(done, total) / total)
            elif stage == "run":
                self.progress.configure(mode="determinate", value=100)
            else:
                self.progress.configure(mode="indeterminate")
                self.progress.start(40)

        STAGE_NOTES = {"check": Msg('Checking game files, memory and drive space ...'),
                       "build": Msg('Building the runtime (cargo; several minutes the first time) ...'),
                       "shaders": Msg('Checking the cache of translated shaders ...'),
                       "pipelines": Msg('Compiling shaders (PSO) before the game window appears ...'),
                       "start": Msg('Launching the game ...'),
                       "run": Msg('The game is running, waiting for the first frame ...')}

        def marked(self, mark):
            """A "@leonida" line of the start scripts: the stage, a stage's progress, the run's files, its end."""
            if "status" in mark:
                self.status_path = mark["status"]
                return
            if "log" in mark:
                self.log_path = mark["log"]
                return
            stage = mark.get("stage", "")
            progress = progress_of(mark)
            if progress is not None and stage in STAGE_NAMES:
                done, total, left = progress
                self.show_stage(stage, done, total)
                self.progress_var.set(progress_text(stage, done, total, left))
            elif stage == "end":
                self.end_mark = mark
            elif stage in STAGE_NAMES and stage != self.stage:
                if stage == "run":
                    self.game_pid = _whole(mark.get("pid", "")) or 0
                self.stage = stage
                self.show_stage(stage)
                self.set_state(STAGE_NAMES[stage])
                self.progress_var.set(self.STAGE_NOTES[stage])

        def run_status(self):
            """The status file of the game started here; None when there is none (yet) or it is another run's."""
            status = read_status(self.status_path)
            if status is not None and self.game_pid and status.get("pid") != self.game_pid:
                return None
            return status

        def poll_status(self):
            """Once a second while the game runs: what it says of itself, in the line under the stages."""
            if self.process is not None and self.what == "the game" and self.stage == "run":
                status = self.run_status()
                if status is not None:
                    self.progress_var.set(live_text(status))
            self.root.after(1000, self.poll_status)

        def game_ended(self, code):
            """The game's start ended with `code`: what the page says is the scripts' verdict and the run's own
            status file, never the code alone; a start that got going is kept as the last working profile."""
            status = self.run_status()
            verdict = self.end_mark.get("verdict", "")
            text = verdict_text(verdict, code, status, self.stopping)
            good = not self.stopping and got_going(verdict, status)
            fine = good or verdict in ("closed", "prepared") or self.stopping
            self.show_stage("end" if fine else (self.stage or "check"), failed=not fine)
            error = "" if fine else last_error_line(self.output)
            self.progress_var.set(error or ("" if status is None else frames_text(status)))
            if good and self.run_settings is not None:
                # The options this start ran with (the stable button's, say), not what the Settings page has now.
                kept = remember_good(self.run_settings, frames_text(status) if status else "")
                self.settings["last_good"] = kept["last_good"]
                try:
                    save_settings(self.settings)
                except OSError:
                    pass
            return text

        def pump(self):
            try:
                while True:
                    kind, process, value = self.lines.get_nowait()
                    if kind == "facts":
                        self.facts, self.facts_at = value, time.time()
                        self.show_facts()
                        continue
                    if process is not self.process:
                        continue
                    if kind == "line":
                        mark = parse_mark(value) if self.what == "the game" else None
                        if mark is not None:
                            self.marked(mark)
                            continue
                        self.append(value)
                        self.output.append(value)
                        if self.what == "the game" and not self.stage:
                            self.set_state(state_for_line(self.state, value))
                    else:
                        game = self.what == "the game"
                        text = self.game_ended(value) if game else f"Exited with code {value}"
                        if not game:
                            self.show_stage("")
                        self.append(f"\n{text}.\n")
                        self.set_state(text)
                        self.process = None
                        if game and (value & 0xFFFFFFFF) == EXIT_NOT_ENOUGH_MEMORY:
                            messagebox.showwarning("Not enough memory", memory_report(self.output))
                        for button in (self.play_button, self.stable_button):
                            button.state(["!disabled"])
                        self.hero.itemconfigure(self.hero_window, window=self.play_button)
                        self.hero.itemconfigure(self.stable_window, state="normal")
                        self.refresh_good()
                        self.refresh_hint()
                        self.refresh_hero()
                        self.refresh_facts()
            except queue.Empty:
                pass
            self.root.after(100, self.pump)

        # ---- this PC, the log and the caches
        def refresh_facts(self):
            """Reads what this PC has on a thread of its own (a second or two of PowerShell); shown when it is in."""
            if not WINDOWS:
                self.system_var.set("")
                return

            def work():
                self.lines.put(("facts", None, read_facts()))
            threading.Thread(target=work, daemon=True).start()

        def show_facts(self):
            text = facts_text(self.facts)
            if self.facts and not is_stable_card(self.facts):
                text += tr('. The stable profile is designed for a {0} 12 GB; it will run on this card too.', (STABLE_CARD))
            self.system_var.set(text)
            console = "series-s" if self.settings["preset"] or self.settings["series_s"] else "series-x"
            self.warning_var.set("\n".join("⚠ " + line for line in facts_warnings(self.facts, self.settings, console)[:4]))

        def refresh_good(self):
            good = self.settings.get("last_good")
            if isinstance(good, dict) and self.process is None:
                self.good_button.state(["!disabled"])
                options = good.get("options", {})
                name = options.get("preset") or ("Series S" if options.get("series_s") else "Series X")
                self.good_var.set(f"{name}, {good.get('when', '')}")
            else:
                self.good_button.state(["disabled"])
                if not isinstance(good, dict):
                    self.good_var.set(Msg('no successful launch yet'))

        def open_last_log(self):
            path = self.log_path if self.log_path and os.path.isfile(self.log_path) else newest_log()
            if not path:
                messagebox.showinfo(Msg('Log', 1), tr('No logs in {0} yet.\nThey are written when the game launches.', (logs_dir())))
                return
            try:
                if WINDOWS:
                    os.startfile(path)  # noqa: S606 (the user's own log, in the program Windows opens it with)
                else:
                    subprocess.Popen(["xdg-open", path])
            except OSError as exc:
                messagebox.showerror(Msg('Log', 1), tr('Could not open {0}: {1}', (path), (exc)))

        def clean_cache(self):
            """Moves the cache's certainly broken files aside (never erased), after showing which and asking."""
            if self.process is not None or game_running():
                messagebox.showwarning(Msg('Cache'), Msg('The game or a build is running now. Wait for it to finish.'))
                return
            self.collect_settings()
            folder = cache_dir(self.settings)
            found = damaged_cache_files(folder)
            if not found:
                messagebox.showinfo(Msg('Cache'), tr('No damaged files were found in\n{0}\n\nThe runtime translates unreadable records again itself; an intact cache is not touched.', (folder)))
                return
            shown = "\n".join(f"{os.path.relpath(path, folder)} — {why}" for path, why in found[:12])
            more = tr('\n… and {0} more', (len(found) - 12)) if len(found) > 12 else ""
            if not messagebox.askyesno(Msg('Cache'), tr('Damaged files found: {0}\n\n{1}{2}\n\nMove them to the cache-quarantine folder next to the cache? Nothing is deleted; intact shaders and pipelines stay in place.', (len(found)), (shown), (more))):
                return
            target, moved = quarantine([path for path, _why in found], folder)
            messagebox.showinfo(Msg('Cache'), tr('Files moved: {0}\n{1}', (moved), (target)))

        def stop(self):
            if self.process is None:
                return
            if messagebox.askyesno("Stop", f"Stop {self.what}? Everything it started is ended."):
                self.stopping = True
                stop_tree(self.process)
                self.append("\nStopping ...\n")

        def close(self):
            if self.process is not None:
                if not messagebox.askyesno("Leonida", f"{self.what.capitalize()} is still running. "
                                           "Stop it and close the launcher?"):
                    return
                stop_tree(self.process)
            self.collect_settings()
            self.root.destroy()

        # ---- Settings
        def folder_row(self, parent, row, title, key, note):
            ttk.Label(parent, text=title).grid(row=row, column=0, sticky="w", pady=(10, 0))
            var = tk.StringVar(value=self.settings[key])
            self.vars[key] = var
            ttk.Entry(parent, textvariable=var).grid(row=row, column=1, sticky="ew", padx=8, pady=(10, 0))
            ttk.Button(parent, text="Browse ...",
                       command=lambda: self.browse(var)).grid(row=row, column=2, pady=(10, 0))
            ttk.Label(parent, text=note, style="Muted.TLabel", wraplength=640).grid(
                row=row + 1, column=1, sticky="w", padx=8)

        def build_settings(self):
            page = self.pages["Settings"]
            page.columnconfigure(0, weight=1)
            inner = ttk.Frame(page, padding=(28, 22))
            inner.grid(row=0, column=0, sticky="nsew")
            inner.columnconfigure(1, weight=1)
            ttk.Label(inner, text="Settings", font=("Segoe UI", 20, "bold")).grid(row=0, column=0, columnspan=3,
                                                                                    sticky="w")
            self.folder_row(inner, 1, "Game folder", "game_dir",
                            f"The folder of your own copy, the one with {EXPECTED_EXE}.")
            self.game_check = tk.StringVar()
            ttk.Label(inner, textvariable=self.game_check).grid(row=3, column=1, sticky="w", padx=8)
            self.vars["game_dir"].trace_add("write", lambda *_: self.check_game())
            self.folder_row(inner, 4, "Data folder", "data_dir",
                            "Shader caches and saves. Empty: the default (%LOCALAPPDATA%\\Leonida\\d3d12).")
            self.folder_row(inner, 6, "Mods folder", "mods_dir", "Empty: the mods folder of this repository.")
            options = ttk.LabelFrame(inner, text="Options (the switches of scripts\\play-d3d12.ps1)", padding=12)
            options.grid(row=8, column=0, columnspan=3, sticky="ew", pady=(20, 0))
            options.columnconfigure(0, weight=1)
            options.columnconfigure(1, weight=1)
            checks = (("dlss", "DLSS (off = -NoDlss: the picture is stretched)"),
                      ("ray_tracing", "Ray tracing (-RayTracing, slower)"),
                      ("smooth_motion", "Smooth Motion (-SmoothMotion, RTX 40 and 50)"),
                      ("precompile", "Prepare shaders before starting (off = -NoPrecompile)"),
                      ("quality", "Quality (-Quality, slower)"),
                      ("capture", "Capture: F9 saves a frame (-Capture)"),
                      ("log", "Full log to a file (-Log; the stable preset writes a short one without it)"),
                      ("measure", "Measure the PC while the game runs (-Measure: cores, card, memory, disk)"))
            self.preset_widgets = []   # what a preset sets itself: greyed while one is chosen
            for index, (key, text) in enumerate(checks):
                var = tk.BooleanVar(value=self.settings[key])
                self.vars[key] = var
                check = ttk.Checkbutton(options, text=text, variable=var)
                check.grid(row=index // 2, column=index % 2, sticky="w", pady=3)
                if key in PRESET_SETS:
                    self.preset_widgets.append(check)
            ttk.Label(options, text="Resolution (-Resolution)").grid(row=4, column=0, sticky="w", pady=(10, 0))
            res = tk.StringVar(value=self.settings["resolution"] or "default")
            self.vars["resolution"] = res
            box = ttk.Combobox(options, textvariable=res, state="readonly", width=12,
                               values=["default"] + [r for r in RESOLUTIONS if r])
            box.grid(row=4, column=1, sticky="w", pady=(10, 0))
            self.preset_widgets.append(box)
            # One console profile or the other, always one: the script runs Series X when told neither.
            ttk.Label(options, text="Console profile").grid(row=5, column=0, sticky="nw", pady=(10, 0))
            console = tk.StringVar(value="series-s" if self.settings["series_s"] else "series-x")
            self.vars["console"] = console
            radios = ttk.Frame(options)
            radios.grid(row=5, column=1, sticky="w", pady=(10, 0))
            for value, text in (("series-s", "Series S (-SeriesS): 1920x1080 output, lighter, less memory"),
                                ("series-x", "Series X (-SeriesX): 2560x1440 output, much slower, more memory")):
                radio = ttk.Radiobutton(radios, text=text, value=value, variable=console)
                radio.pack(anchor="w")
                self.preset_widgets.append(radio)
            ttk.Label(options, text="Preset (-Preset)").grid(row=6, column=0, sticky="w", pady=(10, 0))
            preset = tk.StringVar(value=PRESET_LABELS[self.settings["preset"]])
            self.vars["preset"] = preset
            ttk.Combobox(options, textvariable=preset, state="readonly", width=76,
                         values=list(PRESET_LABELS.values())).grid(row=6, column=1, sticky="w", pady=(10, 0))
            self.preset_note = tk.StringVar()
            ttk.Label(options, textvariable=self.preset_note, style="Muted.TLabel", wraplength=640).grid(
                row=7, column=0, columnspan=2, sticky="w")
            preset.trace_add("write", lambda *_: self.preset_changed())
            self.preset_changed()
            if not WINDOWS:
                ttk.Label(inner, text="On Linux the launcher starts scripts/play-linux.sh, which takes the "
                          "game folder and the Series X profile; the other options are for Windows.",
                          style="Muted.TLabel", wraplength=720).grid(row=9, column=0, columnspan=3, sticky="w",
                                                                     pady=(10, 0))
            buttons = ttk.Frame(inner)
            buttons.grid(row=10, column=0, columnspan=3, sticky="w", pady=(18, 0))
            ttk.Button(buttons, text="Save", command=self.save).pack(side="left")
            self.saved_var = tk.StringVar()
            ttk.Label(buttons, textvariable=self.saved_var, style="Muted.TLabel").pack(side="left", padx=12)
            self.check_game()

        def preset_changed(self):
            chosen = self.vars["preset"].get() != PRESET_LABELS[""]
            for widget in self.preset_widgets:
                widget.state(["disabled"] if chosen else ["!disabled"])
            if chosen:
                # The preset runs Series S: the page says so instead of keeping another choice in view.
                self.vars["console"].set("series-s")
                self.preset_note.set("The preset sets the console, DLSS, ray tracing, frame generation, Smooth Motion, "
                                     "Quality and the resolution itself (greyed above).")
            else:
                self.preset_note.set("")

        def browse(self, var):
            chosen = filedialog.askdirectory(initialdir=var.get() or os.path.expanduser("~"))
            if chosen:
                var.set(os.path.normpath(chosen))

        def check_game(self):
            folder = self.vars["game_dir"].get().strip()
            if not folder:
                self.game_check.set("")
            elif game_exe_present(folder):
                self.game_check.set(f"Found {EXPECTED_EXE}.")
            else:
                self.game_check.set(f"{EXPECTED_EXE} is not in this folder.")

        def collect_settings(self):
            for key, var in self.vars.items():
                value = var.get()
                if key == "resolution":
                    value = "" if value == "default" else value
                elif key == "console":
                    self.settings["series_s"], self.settings["series_x"] = value == "series-s", value == "series-x"
                    continue
                elif key == "preset":
                    value = next((name for name, label in PRESET_LABELS.items() if label == value), "")
                self.settings[key] = value.strip() if isinstance(value, str) else value
            self.settings = normalise(self.settings)

        def save(self):
            self.collect_settings()
            try:
                save_settings(self.settings)
                self.saved_var.set("Saved to " + config_path())
            except OSError as exc:
                self.saved_var.set(f"Could not save: {exc}")
            self.refresh_hint()

        # ---- Mods
        def build_mods(self):
            page = self.pages["Mods"]
            page.columnconfigure(0, weight=1)
            page.rowconfigure(0, weight=1)
            inner = ttk.Frame(page, padding=(28, 22))
            inner.grid(row=0, column=0, sticky="nsew")
            inner.columnconfigure(0, weight=1)
            inner.rowconfigure(2, weight=1)
            ttk.Label(inner, text="Mods", font=("Segoe UI", 20, "bold")).grid(row=0, column=0, sticky="w")
            self.mods_note = tk.StringVar()
            ttk.Label(inner, textvariable=self.mods_note, style="Muted.TLabel").grid(row=1, column=0, sticky="w",
                                                                                      pady=(2, 10))
            self.tree = ttk.Treeview(inner, columns=("on", "folder", "name", "swaps"), show="headings",
                                     selectmode="browse")
            for column, title, width in (("on", "Enabled", 80), ("folder", "Folder", 200), ("name", "Name", 300),
                                         ("swaps", "Swaps", 70)):
                self.tree.heading(column, text=title)
                self.tree.column(column, width=width, anchor="w")
            self.tree.grid(row=2, column=0, sticky="nsew")
            self.tree.bind("<Double-1>", lambda _e: self.toggle_mod())
            row = ttk.Frame(inner)
            row.grid(row=3, column=0, sticky="w", pady=(12, 0))
            ttk.Button(row, text="Enable / disable", command=self.toggle_mod).pack(side="left")
            ttk.Button(row, text="Refresh", command=self.refresh_mods).pack(side="left", padx=8)
            ttk.Button(row, text="Open the mod manager", command=self.open_mod_manager).pack(side="left")
            self.mod_paths: dict = {}

        def refresh_mods(self):
            mods_dir = mods_dir_of(self.settings)
            self.tree.delete(*self.tree.get_children())
            self.mod_paths.clear()
            try:
                rows, errors = list_mods(mods_dir)
            except Exception as exc:  # a broken folder is shown, not raised
                rows, errors = [], [str(exc)]
            for index, mod in enumerate(rows):
                self.tree.insert("", "end", iid=str(index), values=("yes" if mod["enabled"] else "no",
                                 mod["folder"], mod["name"], mod["swaps"]))
                self.mod_paths[str(index)] = (mod["path"], mod["enabled"])
            note = f"{len(rows)} mod(s) in {mods_dir}"
            self.mods_note.set(note + (f"; {len(errors)} could not be read: " + errors[0] if errors else ""))

        def toggle_mod(self):
            selected = self.tree.selection()
            if not selected:
                return
            path, enabled = self.mod_paths[selected[0]]
            try:
                set_mod_enabled(path, not enabled)
            except Exception as exc:
                messagebox.showerror("Mods", str(exc))
            self.refresh_mods()

        def open_mod_manager(self):
            command = [sys.executable, "-I", os.path.join(REPO, "tools", "leonida_mods.py"),
                       "--dir", mods_dir_of(self.settings), "gui"]
            try:
                subprocess.Popen(command, cwd=REPO)
            except OSError as exc:
                messagebox.showerror("Mods", f"Could not open the mod manager: {exc}")

        # ---- Saves
        def build_saves(self):
            self.saves = _saves_module()
            page = self.pages["Saves"]
            page.columnconfigure(0, weight=1)
            page.rowconfigure(0, weight=1)
            inner = ttk.Frame(page, padding=(28, 22))
            inner.grid(row=0, column=0, sticky="nsew")
            inner.columnconfigure(0, weight=1)
            inner.rowconfigure(2, weight=1)
            ttk.Label(inner, text="Saves", font=("Segoe UI", 20, "bold")).grid(row=0, column=0, sticky="w")
            self.saves_note = tk.StringVar()
            ttk.Label(inner, textvariable=self.saves_note, style="Muted.TLabel", wraplength=800).grid(
                row=1, column=0, sticky="w", pady=(2, 10))
            self.stree = ttk.Treeview(inner, columns=("size", "modified", "version"), selectmode="browse")
            self.stree.heading("#0", text="Container / blob")
            self.stree.column("#0", width=330)
            for column, title, width in (("size", "Size", 90), ("modified", "Modified", 160),
                                         ("version", "Version", 70)):
                self.stree.heading(column, text=title)
                self.stree.column(column, width=width, anchor="w")
            self.stree.grid(row=2, column=0, sticky="nsew")
            self.stree.bind("<<TreeviewSelect>>", lambda _e: self.describe_selection())
            self.save_info = tk.StringVar()
            ttk.Label(inner, textvariable=self.save_info, style="Muted.TLabel", wraplength=800).grid(
                row=3, column=0, sticky="w", pady=(8, 0))
            rows = ((("Back up all", self.save_backup_all), ("Back up selected", self.save_backup_one),
                     ("Restore ...", self.save_restore), ("Duplicate ...", self.save_duplicate),
                     ("Delete", self.save_delete)),
                    (("Export blob ...", self.save_export), ("Import blob ...", self.save_import),
                     ("View bytes", self.save_view), ("Backups folder", self.save_open_backups),
                     ("Refresh", self.refresh_saves)))
            for number, buttons in enumerate(rows):
                row = ttk.Frame(inner)
                row.grid(row=4 + number, column=0, sticky="w", pady=(10 if number == 0 else 6, 0))
                for text, command in buttons:
                    ttk.Button(row, text=text, command=command).pack(side="left", padx=(0, 6))
            self.save_items: dict = {}

        def saves_paths(self):
            data = data_root(self.settings)
            return data, self.saves.saves_root(data), self.saves.backups_dir(data)

        def refresh_saves(self):
            _data, root, _backups = self.saves_paths()
            self.stree.delete(*self.stree.get_children())
            self.save_items.clear()
            containers = self.saves.scan(root)
            for index, c in enumerate(containers):
                iid = f"c{index}"
                self.save_items[iid] = (c, None)
                self.stree.insert("", "end", iid=iid, open=True, text=c.name or c.folder,
                                  values=(self.fmt_size(c.size), self.fmt_time(c.modified),
                                          f"v{c.version}" if c.version else c.problem))
                for blob in c.blobs:
                    bid = f"{iid}b{blob.index}"
                    self.save_items[bid] = (c, blob)
                    self.stree.insert(iid, "end", iid=bid, text=blob.name,
                                      values=(self.fmt_size(blob.size), self.fmt_time(blob.modified),
                                              f"v{c.version}"))
            self.saves_note.set(f"{len(containers)} container(s) in {root}" if containers else
                                f"No saves found in {root}. They appear after the game has saved once.")
            self.save_info.set("")

        @staticmethod
        def fmt_size(n):
            return f"{n / 1024:.1f} KB" if n >= 1024 else f"{n} B"

        @staticmethod
        def fmt_time(t):
            return time.strftime("%Y-%m-%d %H:%M:%S", time.localtime(t)) if t else ""

        def selected(self, want_blob=False):
            chosen = self.stree.selection()
            if not chosen:
                messagebox.showinfo("Saves", "Select a container or a blob first.")
                return None
            container, blob = self.save_items[chosen[0]]
            if want_blob and blob is None:
                messagebox.showinfo("Saves", "Select a blob (a row under a container).")
                return None
            return container, blob

        def describe_selection(self):
            chosen = self.stree.selection()
            if not chosen or chosen[0] not in self.save_items:
                return
            container, blob = self.save_items[chosen[0]]
            if blob is None:
                self.save_info.set(f"{container.name}: {len(container.blobs)} blob(s), newest version "
                                   f"v{container.version}, folder {container.folder}")
                return
            try:
                with open(blob.path, "rb") as f:
                    self.save_info.set(self.saves.explain(self.saves.describe(f.read())))
            except OSError as exc:
                self.save_info.set(str(exc))

        def guarded(self, action):
            """Runs a save action unless the game (or anything started here) is running."""
            if self.process is not None or game_running():
                messagebox.showwarning("Saves", "The game is running. Close it before changing saves.")
                return
            try:
                action()
            except (self.saves.SaveError, OSError) as exc:
                messagebox.showerror("Saves", str(exc))
            self.refresh_saves()

        def save_backup_all(self):
            def go():
                _d, root, backups = self.saves_paths()
                messagebox.showinfo("Saves", "Backed up to " + self.saves.backup(root, backups))
            self.guarded(go)

        def save_backup_one(self):
            def go():
                got = self.selected()
                if got:
                    _d, root, backups = self.saves_paths()
                    messagebox.showinfo("Saves", "Backed up to " + self.saves.backup(root, backups, [got[0]]))
            self.guarded(go)

        def save_restore(self):
            def go():
                _d, root, backups = self.saves_paths()
                zip_path = filedialog.askopenfilename(title="Restore from a backup",
                                                      initialdir=backups if os.path.isdir(backups) else None,
                                                      filetypes=[("Save backups", "*.zip")])
                if not zip_path:
                    return
                names = sorted(self.saves.zip_containers(zip_path))
                if not messagebox.askyesno("Restore", f"Restore {len(names)} container(s) from\n{zip_path}?\n\n"
                                           "The same containers now in your saves are replaced. The current "
                                           "saves are backed up first."):
                    return
                before = self.saves.restore(root, backups, zip_path)
                messagebox.showinfo("Saves", "Restored." + (f"\nPrevious state: {before}" if before else ""))
            self.guarded(go)

        def save_duplicate(self):
            def go():
                got = self.selected()
                if not got:
                    return
                from tkinter import simpledialog
                name = simpledialog.askstring("Duplicate", "Name of the copy (letters, digits, _ . -):",
                                              initialvalue=got[0].name + "_copy")
                if name:
                    self.saves.duplicate(self.saves_paths()[1], got[0], name.strip())
            self.guarded(go)

        def save_delete(self):
            def go():
                got = self.selected()
                if got and messagebox.askyesno(
                        "Delete", f"Delete {got[0].name}?\n\nIt is moved to the backups folder "
                        "(save-backups, deleted), not erased."):
                    messagebox.showinfo("Saves", "Moved to " + self.saves.delete(got[0], self.saves_paths()[2]))
            self.guarded(go)

        def save_export(self):
            def go():
                got = self.selected(want_blob=True)
                if got:
                    target = filedialog.asksaveasfilename(
                        initialfile=f"{got[0].name}-{got[1].name}.bin".replace(" ", "_"))
                    if target:
                        self.saves.export_blob(got[1], target)
            self.guarded(go)

        def save_import(self):
            def go():
                got = self.selected(want_blob=True)
                if not got:
                    return
                source = filedialog.askopenfilename(title="Blob file to import")
                if source and messagebox.askyesno(
                        "Import", f"Replace '{got[1].name}' of {got[0].name} with this file?\n\nThe container is "
                        "backed up first and the change is written as a new version. The header blob is not "
                        "changed: a size that no longer matches it can make the title reject the save."):
                    _d, root, backups = self.saves_paths()
                    number, _saved = self.saves.import_blob(root, backups, got[0], got[1], source)
                    messagebox.showinfo("Saves", f"Written as v{number}.")
            self.guarded(go)

        def save_view(self):
            got = self.selected(want_blob=True)
            if not got:
                return
            try:
                with open(got[1].path, "rb") as f:
                    data = f.read()
            except OSError as exc:
                messagebox.showerror("Saves", str(exc))
                return
            window = tk.Toplevel(self.root)
            window.title(f"{got[0].name} / {got[1].name} (read only)")
            window.configure(bg=BG)
            window.geometry("820x560")
            ttk.Label(window, text=self.saves.explain(self.saves.describe(data)), wraplength=780).pack(
                anchor="w", padx=12, pady=8)
            box = tk.Text(window, bg=NAV, fg=TEXT, relief="flat", font=("Consolas" if WINDOWS else "monospace", 9))
            box.pack(fill="both", expand=True, padx=12, pady=(0, 12))
            box.insert("end", self.saves.hexdump(data) + "\n\nStrings:\n" + "\n".join(self.saves.strings(data)))
            box.configure(state="disabled")

        def save_open_backups(self):
            self.open(self.saves_paths()[2])

        # ---- Tools
        def build_tools(self):
            page = self.pages["Tools"]
            inner = ttk.Frame(page, padding=(28, 22))
            inner.grid(row=0, column=0, sticky="nsew")
            ttk.Label(inner, text="Tools", font=("Segoe UI", 20, "bold")).grid(row=0, column=0, columnspan=2,
                                                                                sticky="w", pady=(0, 10))
            items = ((Msg('Prepare shaders in advance'), Msg('Checks, shader translation and pipeline build (PSO) without launching the game: the next start will find everything ready.'), self.prepare),
                     ("Fetch NVIDIA DLSS files", "Downloads about 70 MB from NVIDIA's GitHub, once.",
                      self.fetch_dlss),
                     ("Rebuild the runtime", "d3d12\\scripts\\build-nvidia.ps1 (a few minutes).", self.rebuild),
                     ("Open the logs folder", logs_dir(), lambda: self.open(logs_dir())),
                     ("Open the screenshots folder", "The F4 menu's screenshots, else the F9 captures.",
                      self.open_screenshots))
            for row, (title, note, command) in enumerate(items, start=1):
                ttk.Button(inner, text=title, command=command, width=28).grid(row=row, column=0, sticky="w",
                                                                              pady=6)
                ttk.Label(inner, text=note, style="Muted.TLabel").grid(row=row, column=1, sticky="w", padx=14)

        def fetch_dlss(self):
            if not messagebox.askokcancel("Fetch NVIDIA DLSS files",
                                          "This downloads about 70 MB from NVIDIA's GitHub "
                                          "(DLSS and Streamline, under NVIDIA's own licences).\n\nContinue?"):
                return
            self.run_tool("get_dlss", "the DLSS download")

        def rebuild(self):
            self.run_tool("build", "the runtime build")

        def run_tool(self, name, what):
            try:
                command = tool_command(name)
            except ValueError as exc:
                messagebox.showinfo("Tools", str(exc))
                return
            self.show("Play")
            self.run(command, what, what.capitalize())

        def open(self, path):
            try:
                open_folder(path)
            except OSError as exc:
                messagebox.showerror("Leonida", f"Could not open {path}: {exc}")

        def open_screenshots(self):
            shots = [d for d in screenshot_dirs() if os.path.isdir(d)]
            self.open(shots[0] if shots else screenshot_dirs()[-1])

        # ---- About
        def build_about(self):
            page = self.pages["About"]
            inner = ttk.Frame(page, padding=(28, 22))
            inner.grid(row=0, column=0, sticky="nsew")
            ttk.Label(inner, text="About", font=("Segoe UI", 20, "bold")).pack(anchor="w")
            ttk.Label(inner, text=ABOUT, wraplength=760, justify="left").pack(anchor="w", pady=(14, 0))

    root = tk.Tk()
    root.launcher = Launcher(root)   # (kept on the window: a test that drives the window finds it there)
    root.mainloop()
    return 0


def main() -> int:
    return run_gui()


if __name__ == "__main__":
    sys.stdout.reconfigure(errors="replace")
    raise SystemExit(main())
