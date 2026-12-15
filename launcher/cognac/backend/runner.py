"""Cognac Launcher backend: starting, stopping and watching a run of the game; run history (owner: HOME).

Only this module starts the game and only it stops it. A start is scripts/play-d3d12.ps1 with the switches config.py
builds (config.play_command); its output is read line by line on a thread of its own:

    "@leonida ..." lines   drive the state machine (RunState): the stage (check, build, shaders, pipelines, start,
                           run, end), the progress of the two precompile stages, the picture the run will make, the
                           status file and the log the run writes, the game's pid and the verdict the scripts give
    every other line       goes to the launcher's output (ctx.log: GET /api/log and the topic "log")

While the stage is "run" the run's own status file (%LOCALAPPDATA%\\Leonida\\run-status.json, core.read_status) is
read once a second and published as the topic "status" (the whole dict, plus "view": what the Play page needs to tell
the scene's frame rate from the logos' and menus'). When the start ends, the verdict is told in Russian
(core.verdict_text), the run goes into the history (ctx.write_json "runs": the last 50 game runs) and, when it got
going (core.got_going), its options are remembered as the last working profile.

Stop is gentle first: the game's window (EnumWindows by the pid of "@leonida stage=run pid=<pid>") is asked to close
(WM_SYSCOMMAND/SC_CLOSE), as from its own close button, which lets the runtime save its pipeline cache; only when the
game is still there after 20 seconds is the whole tree ended (core.stop_tree: taskkill /T /F). (The first launcher's
taskkill lost 281 of 472 pipelines compiled in a session.)

Routes:
    POST /api/runner/play               {prepare_only?: bool, safe?: bool, label?: str}: start (refused while a game
                                        or a job runs). `safe`: the experimental features off for this one start;
                                        `label`: the session's name in the runtime's logs\\runs (letters, digits,
                                        _ . -, at most 40). Both are the active runtime's adapter's to take
                                        (runtimes.launch_plan); without them the start is what it always was
    POST /api/runner/stop               the gentle stop above
    POST /api/runner/restore-last-good  the options of the last start that got going, back into the graphics options
                                        (config's own setters: choose_profile, then set_option for what differs;
                                        what config refuses, such as ray tracing without its page's confirmation,
                                        is listed in "skipped")
    POST /api/runner/open-log           the run's log file (the "@leonida log=" path) in the text editor
    GET  /api/runner/state              what state(ctx) says, with the last status
    GET  /api/runner/preflight          what will run and what stands in the way: config.describe (with a Cognac
                                        package active the description of its own start, runtimes.package_describe),
                                        the warnings of hardware and config, the memory now, this PC's facts
    GET  /api/runner/history?limit=N    the run history, newest first
    GET  /api/runner/log?limit=N        the output of the current (or last) start of this session

Nothing here shells out on a request thread: whether a game runs is the liveness of a pid this launcher started, or
for a game started elsewhere the freshness of the status file and its pid's liveness (common.process_alive).
"""
from __future__ import annotations

import collections
import ctypes
import importlib.util
import os
import re
import subprocess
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

# The stages of a start as the Play page shows them, in order: the scripts' "@leonida stage=<id>".
STAGES = (("check", Msg('Check', 1)), ("build", Msg('Build')), ("shaders", Msg('Shader cache')),
          ("pipelines", Msg('Shader build')), ("start", Msg('Launch')), ("run", Msg('Game')))
STAGE_IDS = tuple(stage for stage, _title in STAGES)
STAGE_TITLES = dict(STAGES)
STAGE_NOTES = {
    "check": Msg('Checking game files, memory and drive space.'),
    "build": Msg('Runtime build: several minutes the first time.'),
    "shaders": Msg('Checking the cache of translated shaders.'),
    "pipelines": Msg('Building shaders (PSO pipelines) before the game window appears.'),
    "start": Msg('Launching the game.'),
    "run": Msg('The game is running.'),
}
MARK = "@leonida "
LINES_KEPT = 4000           # lines of a start's own output kept (for the memory report and the last error)
HISTORY_KEPT = 50           # game runs kept in the history file
HISTORY_FILE = "runs"
LAST_GOOD_FILE = "runner-last-good"
STOP_GRACE_S = 20.0         # seconds the game is given to close its window before the tree is ended
AFTER_GAME_S = 15.0         # seconds the script is given to read the run's end once the game itself has gone
STATUS_EVERY_S = 1.0        # how often the status file is read while the game runs
STATUS_FRESH_S = 10.0       # a status file not rewritten for this long is not a running game's
STALE_FRAME_S = 2.0         # no new frame for this long: the page says so
MENUS = Msg('cutscenes and menus (not game FPS)')
SESSION_LABEL = re.compile(r"[A-Za-z0-9_.-]{1,40}")      # what bin\launch.ps1 takes for -Label

# Russian words for leonida.exe's own exit codes (core.EXIT_NAMES has them in English).
EXIT_WORDS = {0xC0000409: Msg('emergency exit (fast fail)'), 0xC0000005: Msg('memory access violation'),
              0xC00000FD: Msg('stack overflow'), 0xC0000017: Msg('out of memory'),
              0xC000012D: Msg('the commit limit was reached'), 0xC0000374: Msg('heap corruption'),
              0x80000003: Msg('breakpoint'), 0xE06D7363: Msg('unhandled C++ exception'),
              3: Msg('abnormal termination (abort)'), 101: Msg('runtime panic')}
# Codes that say the runtime did not start at all, and why.
START_CODES = {
    0xFFFD0000: Msg('PowerShell could not open the launch script: the script path is wrong or the file is missing. Choose the runtime again in Settings → Runtime'),
    0xC0000135: Msg('A DLL the runtime needs is missing: install the Microsoft Visual C++ Redistributable (x64) or put the runtime package\'s DLLs next to its executable'),
    0xC000007B: Msg('The runtime or one of its DLLs is not a 64-bit program'),
    0xC0000139: Msg('A DLL beside the runtime is of another version than the runtime expects'),
    0xC0000142: Msg('Windows could not initialise the runtime (a DLL failed to load)'),
}
TONES = {"ok": "ok", "closed": "ok", "prepared": "ok", "early": "warn", "no-frame": "warn", "not-started": "bad",
         "crashed": "bad", "fatal-log": "bad"}
# What a long frame stood for (the status file's long_frames.by_cause), for the page.
CAUSES = {"pipelines": Msg('Shader build'), "memory": Msg('Memory (page file)'),
          "submitting_thread": Msg('Submit thread (CPU)'), "card": Msg('Graphics card'), "title": Msg('The game itself')}


# ---------------------------------------------------------------- small helpers

def _number(value: object) -> float | None:
    """A finite number, or None (bool is not a number here)."""
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    value = float(value)
    return value if value == value and value not in (float("inf"), float("-inf")) else None


def _dict(value: object) -> dict:
    return value if isinstance(value, dict) else {}


# A line of the script's output: UTF-8, else the console's OEM code page (backend/common.py: the tools' commands
# read their output the same way).
oem_codepage = common.oem_codepage
decode_line = common.decode_line


def mark_kind(line: str) -> str | None:
    """The first word of a "@leonida" line when it is a bare word ("picture", "progress"); None otherwise."""
    rest = line.strip()[len(MARK):]
    first = rest.split(None, 1)[0] if rest.strip() else ""
    return first if first and "=" not in first else None


def parse_size(text: object) -> list[int] | None:
    """"1920x1080" -> [1920, 1080]; None for anything else."""
    if not isinstance(text, str):
        return None
    width, cross, height = text.partition("x")
    if cross and width.isdigit() and height.isdigit():
        return [int(width), int(height)]
    return None


def exit_text(code: int) -> str:
    """What an exit code means when the scripts gave no verdict (core.describe_exit says it in English)."""
    code &= 0xFFFFFFFF
    if code == 0:
        return Msg('Finished (code 0)')
    if code in START_CODES:
        return tr('{0} (0x{1:08X})', START_CODES[code], code)
    if code == 75:
        return Msg('Not launched: not enough memory (code 75)')
    if code == 70:
        return Msg('Ended with a fatal error in the log (code 70)')
    if code == 76:
        return Msg('The game closed early: the launch did not happen (code 76)')
    if code == 2:
        return Msg('Launch rejected (code 2): the reason is in the launch log')
    if code in EXIT_WORDS:
        return tr('Crashed: {0} (0x{1:08X})', (EXIT_WORDS[code]), (code))
    if code >= 0x80000000:
        return tr('Crashed (0x{0:08X})', (code))
    return tr('Finished with code {0}', (code))


def russian_text(text: str, core=None, code: int | None = None) -> str:
    """A line of the core's in the launcher's Russian: the decimal point between digits as a comma ("21.0 FPS" ->
    "21,0 FPS": core.frames_text and core.verdict_text write points) and, with `code`, the core's English name of that
    exit code (core.EXIT_NAMES) in Russian (EXIT_WORDS). The core itself is the first launcher's and stays as it is."""
    if not isinstance(text, str):
        return text
    if code is not None and core is not None:
        english = (getattr(core, "EXIT_NAMES", None) or {}).get(code & 0xFFFFFFFF)
        words = EXIT_WORDS.get(code & 0xFFFFFFFF)
        if english and words and english in text:
            text = text.replace(english, words)
    return re.sub(r"(?<=\d)\.(?=\d)", ",", text) if common.language() == "ru" else text


def output_tail(lines: list[str], count: int = 3, limit: int = 400) -> str:
    """The last lines a runtime wrote (its stderr is in its output), for a start that ended badly without the
    scripts naming an error."""
    kept = [line.strip() for line in lines if isinstance(line, str) and line.strip()][-count:]
    text = " | ".join(kept)
    return text if len(text) <= limit else "…" + text[-limit:]


def outcome(core, verdict: str, code: int, status: dict | None, stop: dict | None = None,
            lines: list[str] | None = None) -> dict:
    """How a start ended, for the page and the history: {verdict, text, tone ("ok"|"warn"|"bad"|"info"), fine,
    error_line, memory_report}. By the scripts' verdict and the run's own status file (core.verdict_text), never by
    the exit code alone; a start the player stopped from here says how it was stopped."""
    lines = lines or []
    code = int(code) & 0xFFFFFFFF
    verdict = verdict or ""
    error_line = ""
    report = ""
    frames = russian_text(core.frames_text(status)) if status else ""
    if stop:
        how = stop.get("how")
        if how == "force":
            text, tone = (tr('Stopped forcibly: the game window did not close within {0} s, the process was ended (some compiled pipelines may not have been saved)', (int(STOP_GRACE_S)))), "warn"
        elif how == "before-game":
            text, tone = Msg('Stopped before the game launched'), "info"
        elif how == "no-window":
            text, tone = Msg('Stopped: no game window was found, the process was ended'), "warn"
        else:
            text, tone = Msg('Stopped: the game window was closed from the launcher'), "ok"
        if frames:
            text += f"; {frames}"
        fine = how != "force"
    elif verdict in core.VERDICTS:
        text = russian_text(core.verdict_text(verdict, code, status), core, code)
        tone = TONES.get(verdict, "info")
        fine = tone == "ok"
    else:
        text = exit_text(code)
        tone = "info" if code == 0 else ("warn" if code == 75 else "bad")
        fine = code == 0
    if not fine:
        error_line = core.last_error_line(lines) or output_tail(lines)
    if code == 75 and not stop:
        report = core.memory_report(lines)
    return {"verdict": verdict or None, "text": text, "tone": tone, "fine": fine, "error_line": error_line,
            "memory_report": report}


def status_view(status: dict, now_ms: float | None = None) -> dict:
    """What the Play page needs beside the status file itself: whether the frames now are the scene's (the game's
    FPS) or the logos' and menus' (not the game's), how old the file and the last frame are."""
    now = _dict(status.get("now"))
    scene = bool(now.get("scene"))
    fps = _number(now.get("fps"))
    phases = _dict(status.get("phases"))
    updated = _number(status.get("updated_unix_ms"))
    now_ms = time.time() * 1000.0 if now_ms is None else now_ms
    age = (now_ms - updated) / 1000.0 if updated is not None else None
    frame_age = _number(status.get("last_frame_age_ms"))
    return {
        "scene": scene,
        "first_frame": "first_frame" in phases,
        "fps": fps,
        "scene_fps": fps if scene else None,
        "menus_fps": None if scene else fps,
        "label": Msg('scene') if scene else MENUS,
        "age_s": round(age, 1) if age is not None else None,
        "stale": age is not None and age > 5.0,
        "frame_stale_s": round(frame_age / 1000.0, 1) if frame_age is not None and frame_age >= STALE_FRAME_S * 1000
        else None,
    }


# ---------------------------------------------------------------- the state machine of one start

class RunState:
    """One start of the script, driven by its output lines (feed) and ended by its exit code (finish). Pure: it
    starts nothing and reads no file, so a test feeds it recorded lines."""

    def __init__(self, core, kind: str = "play", command: list | None = None, describe: dict | None = None,
                 options: dict | None = None, now: float | None = None):
        self.core = core
        self.kind = kind                    # "play" | "prepare"
        self.command = [str(word) for word in (command or [])]
        self.describe = describe if isinstance(describe, dict) else None
        self.options = options if isinstance(options, dict) else None
        self.active = True
        self.stage = ""
        self.seen: list[str] = []
        self.progress: dict | None = None
        self.picture: dict | None = None
        self.pid: int | None = None
        self.started_at = time.time() if now is None else now
        self.ended_at: float | None = None
        self.status_path = ""
        self.log_path = ""
        self.end_mark: dict = {}
        self.result: dict | None = None
        self.exit_code: int | None = None
        self.stop: dict | None = None
        self.good = False
        self.lines: collections.deque = collections.deque(maxlen=LINES_KEPT)
        self.status: dict | None = None     # the last status file of this run
        self.lows: dict = {}                # the lowest (and highest) memory the status file reported
        self.dirty = False
        self.polling = False                # the status file is being read (from the stage "run" on)
        self.settled = False                # the end is written down (history, last working profile) and told
        self.after = None                   # called once when the start has ended (Supervisor.play's `after`)

    # ---- the lines

    def feed(self, line: str) -> str | None:
        """Takes one line of output. Returns it for the log, or None when it was a "@leonida" mark (kept out of the
        log: it moved the state instead, and self.dirty says so)."""
        mark = self.core.parse_mark(line)
        if mark is None:
            self.lines.append(line)
            return line
        self._marked(mark, mark_kind(line))
        return None

    def _marked(self, mark: dict, kind: str | None) -> None:
        if "status" in mark and len(mark) == 1:
            self.status_path = mark["status"].strip()
            self.dirty = True
            return
        if "log" in mark and len(mark) == 1:
            self.log_path = mark["log"].strip()
            self.dirty = True
            return
        if kind == "picture":
            self.picture = {key: value for key, value in mark.items()}
            self.dirty = True
            return
        stage = mark.get("stage", "")
        progress = self.core.progress_of(mark)
        if progress is not None and stage in STAGE_IDS:
            done, total, left = progress
            self._enter(stage)
            self.progress = {"stage": stage, "done": done, "total": total, "left_s": left,
                             "percent": round(100.0 * min(done, total) / total, 1) if total else None,
                             "text": self.core.progress_text(stage, done, total, left)}
            self.dirty = True
        elif stage == "end":
            self.end_mark = dict(mark)
            self.dirty = True
        elif stage in STAGE_IDS:
            self._enter(stage)
            if stage == "run":
                pid = mark.get("pid", "")
                self.pid = int(pid) if pid.isdigit() and int(pid) > 0 else None
            self.dirty = True

    def _enter(self, stage: str) -> None:
        if stage != self.stage:
            self.stage = stage
            self.progress = None
        if stage not in self.seen:
            self.seen.append(stage)

    # ---- the status file

    def take_status(self, status: dict) -> bool:
        """Keeps the run's status (when it is this run's: same pid) and the memory lows seen; False when it is
        another run's file."""
        if not isinstance(status, dict):
            return False
        if self.pid is not None and status.get("pid") not in (None, self.pid):
            return False
        self.status = status
        memory = _dict(status.get("memory"))
        for key in ("commit_left_mb", "physical_free_mb"):
            value = _number(memory.get(key))
            if value is not None:
                self.lows[key] = value if key not in self.lows else min(self.lows[key], value)
        for key in ("card_used_mb", "private_mb", "working_set_mb", "page_faults_a_second"):
            value = _number(memory.get(key))
            if value is not None:
                name = key + "_most"
                self.lows[name] = value if name not in self.lows else max(self.lows[name], value)
        for key in ("card_budget_mb", "commit_cushion_mb"):
            value = _number(memory.get(key))
            if value is not None:
                self.lows[key] = value
        return True

    # ---- the end

    def finish(self, code: int, status: dict | None = None, now: float | None = None) -> dict:
        """The start ended with `code`: the verdict, the stages' last states, whether it got going."""
        if status is not None:
            self.take_status(status)
        status = self.status
        self.active = False
        self.ended_at = time.time() if now is None else now
        self.exit_code = int(code)
        verdict = self.end_mark.get("verdict", "")
        self.result = outcome(self.core, verdict, code, status, self.stop, list(self.lines))
        forced = bool(self.stop and self.stop.get("how") in ("force", "no-window"))
        self.good = self.kind == "play" and not forced and bool(self.core.got_going(verdict, status))
        self.dirty = True
        return self.result

    # ---- what the page sees

    def stages(self) -> list[dict]:
        """[{id, title, state}]: state "done", "active", "pending", "skipped" (a stage the start did not need: the
        runtime was built already, shaders not precompiled), "failed" (where a start that ended badly stood) or
        "stopped"."""
        at = STAGE_IDS.index(self.stage) if self.stage in STAGE_IDS else -1
        ended = not self.active
        fine = bool(self.result and self.result["fine"])
        stopped = self.stop is not None
        out = []
        for index, stage in enumerate(STAGE_IDS):
            if index < at:
                state = "done" if stage in self.seen else "skipped"
            elif index == at:
                if not ended:
                    state = "active"
                elif stopped and stage != "run":
                    state = "stopped"
                elif fine or (stopped and stage == "run"):
                    state = "done"
                else:
                    state = "failed"
            else:
                state = "skipped" if ended and fine and self.kind == "prepare" else "pending"
            out.append({"id": stage, "title": STAGE_TITLES[stage], "state": state})
        if ended and at < 0 and not fine and out:
            out[0]["state"] = "stopped" if stopped else "failed"
        return out

    def snapshot(self, now: float | None = None) -> dict:
        now = time.time() if now is None else now
        at = STAGE_IDS.index(self.stage) if self.stage in STAGE_IDS else -1
        result = self.result or {}
        profile = self.describe or {}
        return {
            "running": self.active and self.kind == "play",
            "busy": self.active,
            "kind": self.kind,
            "stage": self.stage or None,
            "stage_index": at,
            "stage_title": STAGE_TITLES.get(self.stage),
            "stage_note": STAGE_NOTES.get(self.stage) if self.active else None,
            "stages": self.stages(),
            "progress": dict(self.progress) if self.progress else None,
            "picture": dict(self.picture) if self.picture else None,
            "pid": self.pid,
            "started_at": self.started_at,
            "ended_at": self.ended_at,
            "elapsed_s": round((self.ended_at or now) - self.started_at, 1),
            "status_path": self.status_path or None,
            "log_path": self.log_path or None,
            "verdict": result.get("verdict"),
            "verdict_text": result.get("text"),
            "tone": result.get("tone"),
            "fine": result.get("fine"),
            "error_line": result.get("error_line") or None,
            "memory_report": result.get("memory_report") or None,
            "exit_code": self.exit_code,
            "stop": dict(self.stop) if self.stop else None,
            "good": self.good,
            "settled": self.settled,
            "command": list(self.command),
            "profile": {"id": profile.get("profile_id"), "name": profile.get("profile_name")},
            "describe": self.describe,
        }


def history_entry(run: RunState) -> dict:
    """What the history keeps of a game run: when, which profile, how it ended, and the run's own numbers (the
    status file's "scene" and "all" blocks, what the long frames stood for, the picture, the memory lows)."""
    status = run.status or {}
    describe = run.describe or {}
    result = run.result or {}
    keep = ("console", "profile_id", "profile_name", "upscaler", "output", "render", "render_scale",
            "dynamic_resolution", "fps_cap", "sharpen", "title_graphics", "anisotropy", "ray_tracing", "fullscreen")
    long_frames = _dict(status.get("long_frames"))
    return {
        "id": "r" + time.strftime("%Y%m%d-%H%M%S", time.localtime(run.started_at)),
        "when": run.started_at,
        "ended": run.ended_at,
        "kind": run.kind,
        "profile_id": describe.get("profile_id"),
        "profile_name": describe.get("profile_name"),
        "console": describe.get("console") or (run.picture or {}).get("console"),
        "describe": {key: describe.get(key) for key in keep if key in describe} or None,
        "verdict": result.get("verdict"),
        "verdict_text": result.get("text"),
        "tone": result.get("tone"),
        "exit_code": run.exit_code,
        "stopped": (run.stop or {}).get("how"),
        "good": run.good,
        "uptime_ms": status.get("uptime_ms"),
        "phase": status.get("phase"),
        "phases": status.get("phases") if isinstance(status.get("phases"), dict) else None,
        "frames": status.get("frames"),
        "scene": status.get("scene") if isinstance(status.get("scene"), dict) else None,
        "all": status.get("all") if isinstance(status.get("all"), dict) else None,
        "long_frames": {"by_cause": long_frames.get("by_cause")} if isinstance(long_frames.get("by_cause"), dict)
        else None,
        "pipelines": status.get("pipelines") if isinstance(status.get("pipelines"), dict) else None,
        "shaders": status.get("shaders") if isinstance(status.get("shaders"), dict) else None,
        "picture": status.get("picture") if isinstance(status.get("picture"), dict) else None,
        "picture_mark": dict(run.picture) if run.picture else None,
        "memory_lows": dict(run.lows) or None,
        "log_path": run.log_path or None,
    }


def core_options(settings: dict, describe: dict | None) -> dict:
    """The core's settings with the options a run of this launcher used, in the core's own words (series_s, dlss,
    dlss_mode, ray_tracing): what core.remember_good keeps for the first launcher's "Последний рабочий профиль"."""
    options = dict(settings)
    describe = describe or {}
    console = describe.get("console")
    if console in ("series-s", "series-x"):
        options["series_s"], options["series_x"] = console == "series-s", console == "series-x"
    upscaler = describe.get("upscaler")
    if isinstance(upscaler, str) and upscaler.startswith("dlss-"):
        options["dlss"], options["dlss_mode"] = True, upscaler[len("dlss-"):]
    elif upscaler == "stretch":
        options["dlss"], options["dlss_mode"] = False, ""
    if isinstance(describe.get("ray_tracing"), bool):
        options["ray_tracing"] = describe["ray_tracing"]
    options.update(preset="", frame_gen=0, smooth_motion=False, precompile=True, capture=False, measure=False)
    return options


# ---------------------------------------------------------------- the supervisor

def _taskkill(pid: int) -> None:
    """Ends a process and its children by pid (the stop's last resort, on the stop's own thread)."""
    if not pid:
        return
    if common.WINDOWS:
        subprocess.run(["taskkill", "/PID", str(pid), "/T", "/F"], capture_output=True, check=False,
                       stdin=subprocess.DEVNULL, creationflags=common.NO_WINDOW)
    else:
        try:
            os.kill(pid, 9)
        except OSError:
            pass


def start_error(command: list, cwd: str, err: OSError) -> str:
    """Why Windows did not start the runtime's command, in words, with what to do."""
    program = str(command[0]) if command else "?"
    code = getattr(err, "winerror", None)
    if code == 267 or (not os.path.isdir(cwd or "")):
        return tr('Could not start the runtime: its folder does not exist ({0}). Choose the runtime again in Settings → Runtime.', cwd)
    if code == 2 or isinstance(err, FileNotFoundError):
        return tr('Could not start the runtime: {0} was not found. Check that the file exists, or choose the runtime again in Settings → Runtime.', program)
    if code == 5 or isinstance(err, PermissionError):
        return tr('Could not start the runtime: access to {0} was denied (an antivirus or the file\'s permissions). Allow the file, then try again.', program)
    if code == 193:
        return tr('Could not start the runtime: {0} is not a 64-bit Windows program.', program)
    return tr('Could not start the runtime ({0}): {1}', program, err.strerror or err)


class Hooks:
    """What the supervisor does to the PC, replaceable in a test: start a process, find and close a window, ask
    whether a pid lives, end a tree, wait."""

    def __init__(self, core=None):
        self.spawn = (lambda command, cwd, env=None: core.spawn(command, cwd, env)) if core is not None else None
        self.stop_tree = (lambda process: core.stop_tree(process)) if core is not None else None
        self.find_windows = common.find_windows
        self.close_window = common.close_window
        self.process_alive = common.process_alive
        self.open_process = common.open_process     # a handle that pins the game's pid (None: not pinned)
        self.kill_pid = _taskkill
        self.sleep = time.sleep
        self.clock = time.monotonic
        self.oem = oem_codepage


class Supervisor:
    """The one start this launcher watches (and the last one of this session), the history and the stop."""

    def __init__(self, hooks: Hooks | None = None):
        self.lock = threading.RLock()
        self.ctx = None
        self.hooks = hooks
        self.run: RunState | None = None
        self.process = None
        self.poll_stop = threading.Event()
        self.history: list | None = None

    def attach(self, ctx) -> None:
        self.ctx = ctx
        if self.hooks is None:
            self.hooks = Hooks(ctx.core)
        else:
            if self.hooks.spawn is None:
                self.hooks.spawn = lambda command, cwd: ctx.core.spawn(command, cwd)
            if self.hooks.stop_tree is None:
                self.hooks.stop_tree = lambda process: ctx.core.stop_tree(process)

    # ---- what other modules ask

    def busy(self) -> bool:
        """Whether a start of this launcher runs (the game or its shader preparation)."""
        with self.lock:
            run, process = self.run, self.process
        if run is None or not run.active:
            return False
        return process is None or process.poll() is None

    def game_running(self) -> bool:
        with self.lock:
            return self.busy() and self.run is not None and self.run.kind == "play"

    # ---- history

    def load_history(self) -> list:
        with self.lock:
            if self.history is None:
                runs = self.ctx.read_json(HISTORY_FILE, [])
                self.history = [entry for entry in runs if isinstance(entry, dict)][-HISTORY_KEPT:]
            return list(self.history)

    def append_history(self, entry: dict) -> list:
        def change(runs: list) -> list:
            runs = [item for item in runs if isinstance(item, dict)]
            runs.append(entry)
            return runs[-HISTORY_KEPT:]

        with self.lock:
            self.history = self.ctx.update_json(HISTORY_FILE, [], change)
            return list(self.history)

    def last_run(self) -> dict | None:
        history = self.load_history()
        return history[-1] if history else None

    def last_good(self) -> dict | None:
        """The last start that got going: this launcher's own note of it, else the first launcher's (launcher.json
        "last_good")."""
        mine = self.ctx.read_json(LAST_GOOD_FILE, {})
        if mine.get("when"):
            return {"source": "cognac", "when": mine.get("when"), "when_text": mine.get("when_text"),
                    "note": russian_text(mine.get("note")), "profile_id": mine.get("profile_id"),
                    "profile_name": mine.get("profile_name"), "describe": mine.get("describe"),
                    "has_options": isinstance(mine.get("options"), dict)}
        good = self.ctx.settings().get("last_good")
        if isinstance(good, dict) and isinstance(good.get("options"), dict):
            return {"source": "core", "when": None, "when_text": good.get("when"),
                    "note": russian_text(good.get("note")), "profile_id": None, "profile_name": None,
                    "describe": None, "has_options": True, "core_options": good["options"]}
        return None

    # ---- a game started elsewhere

    def status_path(self) -> str:
        """Where a run writes its status file: the scripts' default (in a test's own settings folder: there)."""
        if self.ctx.isolated:
            return os.path.join(self.ctx.settings_dir, "run-status.json")
        base = os.environ.get("LOCALAPPDATA") or os.path.join(os.path.expanduser("~"), "AppData", "Local")
        return os.path.join(base, "Leonida", "run-status.json")

    def other_game(self) -> dict | None:
        """A game that runs but was not started by this launcher (another launcher, a script, an earlier launcher
        window): its status file is fresh, it has not ended and its pid lives. None otherwise. No tasklist."""
        status = self.ctx.core.read_status(self.status_path())
        if not status or status.get("ended"):
            return None
        pid = status.get("pid")
        if not isinstance(pid, int) or isinstance(pid, bool) or pid <= 0:
            return None
        with self.lock:
            if self.run is not None and self.run.active and self.run.pid == pid:
                return None
        updated = _number(status.get("updated_unix_ms"))
        if updated is None:
            return None
        age = time.time() - updated / 1000.0
        if age > STATUS_FRESH_S or not self.hooks.process_alive(pid):
            return None
        return {"pid": pid, "phase": status.get("phase"), "age_s": round(age, 1),
                "uptime_ms": status.get("uptime_ms"), "status": status, "view": status_view(status)}

    # ---- start

    def busy_job(self) -> dict | None:
        """A job the user sees (not a quiet one) that runs now: nothing is started beside it."""
        for job in self.ctx.jobs.list():
            if job.get("state") == "running" and not job.get("quiet"):
                return job
        return None

    def play(self, body: dict, after=None) -> dict:
        """Starts the game (or its shader preparation) through the active runtime. `after(run)`, for a caller in the
        launcher itself (backend/compare.py gives the settings file back with it), is called once when that start has
        ended, however it ended, before the pages are told; it is not called when nothing was started."""
        ctx = self.ctx
        prepare = common.arg_bool(body, "prepare_only", False)
        extra = {}
        if common.arg_bool(body, "safe", False):
            extra["safe"] = True
        label = common.arg_str(body, "label", "", max_len=40)
        if label:
            if not SESSION_LABEL.fullmatch(label):
                raise ApiError(Msg('The session name may hold letters, digits, _ . - only (at most 40).'), status=400)
            extra["label"] = label
        with self.lock:
            if self.busy():
                raise ApiError(Msg('Shader preparation is already running: wait for it to end or stop it.')
                               if self.run.kind == "prepare" else
                               Msg('The game is already running: close it or stop it from the launcher.'), status=409)
        job = self.busy_job()
        if job is not None:
            raise ApiError(tr('First wait for the job "{0}" to end or cancel it.', (job.get('title') or job.get('name'))), status=409, job=job.get("id"))
        other = self.other_game()
        if other is not None:
            raise ApiError(tr('The game is already running, not from this launcher window (process {0}). Close it before launching again.', (other['pid'])), status=409, pid=other["pid"])
        game = ctx.game_dir()
        if not game:
            raise ApiError(Msg('The game folder is not selected: set it in the launcher settings.'), status=400, need="game_dir")
        if not os.path.isdir(game):
            raise ApiError(tr('The game folder does not exist: {0}. Set it again.', (game)), status=400, need="game_dir")
        if not ctx.core.game_exe_present(game):
            raise ApiError(tr('The game folder has no {0}: {1}. Choose the folder where it is.', (ctx.core.EXPECTED_EXE), (game)),
                           status=400, need="game_dir")
        config = ctx.module("config")
        if config is None:
            reason = ctx.module_errors.get("config", Msg('not loaded'))
            raise ApiError(tr('The "Graphics" section did not load ({0}): there is nothing to build the launch command from.', (reason)),
                           status=503)
        runtimes = ctx.module("runtimes")
        runtime_describe = None
        if runtimes is not None:
            # The active runtime's adapter builds the command (backend/runtimes.py); its preflight names the stage
            # that stops a start (runtime, game) with what to do.
            plan = runtimes.launch_plan(ctx, prepare, **extra)
            runtime_describe = plan.get("describe")
            command, cwd, env = plan["argv"], plan["cwd"], plan["env"]
            if plan.get("dropped"):
                ctx.log(tr('This runtime\'s launch script does not take {0}: left out.', " ".join(plan["dropped"])))
            for note in plan.get("notes") or ():
                ctx.log(str(note))
        else:
            command, cwd, env = config.play_command(ctx, prepare_only=prepare), ctx.repo, {}
        problems = install_problems(ctx, "-SkipMemoryCheck" in command)
        if problems:
            raise ApiError(" ".join(problems), status=400, problems=problems)
        describe = runtime_describe or _try(lambda: config.describe(ctx))
        options = config_snapshot(ctx, config)
        if not ctx.can_run:
            answer = common.preview(command)
            answer.update(kind="prepare" if prepare else "play", describe=describe)
            return answer
        with self.lock:
            if self.busy():
                raise ApiError(Msg('A launch is already running.'), status=409)
            run = RunState(ctx.core, "prepare" if prepare else "play", command, describe, options)
            run.after = after
            try:
                words = [str(word) for word in command]
                process = self.hooks.spawn(words, cwd, env) if env else self.hooks.spawn(words, cwd)
            except OSError as err:
                raise ApiError(start_error(command, cwd, err), status=500, stage="start",
                               program=str(command[0]) if command else "", cwd=cwd) from None
            if runtimes is not None and not {"status", "process-mark"}.intersection(plan["runtime"].get("features") or ()):
                # A runtime without the launch script's marks is the game itself: its process is the game's.
                run.pid = getattr(process, "pid", None)
                run._enter("run")
            self.run, self.process = run, process
            self.poll_stop = threading.Event()
        ctx.log("", "> " + " ".join(f'"{word}"' if " " in word else word for word in run.command))
        self.publish(run)
        threading.Thread(target=self._read, args=(run, process), name="cognac-runner-read", daemon=True).start()
        return {"started": True, "kind": run.kind, "run": run.snapshot()}

    # ---- the output

    def _read(self, run: RunState, process) -> None:
        oem = self.hooks.oem() if callable(self.hooks.oem) else None
        code = None
        try:
            for raw in iter(process.stdout.readline, b""):
                self.take_line(run, decode_line(raw, oem))
        except (OSError, ValueError):
            traceback.print_exc()
        finally:
            try:
                code = process.wait()
            except OSError:
                code = 1
            self.ended(run, code)

    def take_line(self, run: RunState, line: str) -> None:
        """One line of the run's output: a mark moves the state (and is published), any other goes to the log."""
        with self.lock:
            shown = run.feed(line)
            changed, run.dirty = run.dirty, False
            start_poll = run.stage == "run" and not run.polling
            if start_poll:
                run.polling = True
        if shown is not None:
            self.ctx.log(shown)
        if changed:
            self.publish(run)
        if start_poll:
            threading.Thread(target=self._poll, args=(run, self.poll_stop), name="cognac-runner-status",
                             daemon=True).start()

    def publish(self, run: RunState) -> None:
        if run is self.run:
            self.ctx.bus.publish("run", run.snapshot())

    # ---- the status file

    def read_status(self, run: RunState) -> dict | None:
        path = run.status_path or self.status_path()
        status = self.ctx.core.read_status(path)
        if status is None:
            return None
        if run.pid is not None and status.get("pid") != run.pid:
            return None
        return status

    def poll_once(self, run: RunState) -> dict | None:
        status = self.read_status(run)
        if status is None:
            return None
        with self.lock:
            if not run.take_status(status):
                return None
        published = dict(status)
        published["view"] = status_view(status)
        self.ctx.bus.publish("status", published)
        return published

    def _poll(self, run: RunState, stop: threading.Event) -> None:
        while run.active and not stop.is_set():
            try:
                self.poll_once(run)
            except Exception:   # a status file read badly must not end the watching
                traceback.print_exc()
            stop.wait(STATUS_EVERY_S)

    # ---- the end

    def ended(self, run: RunState, code: int) -> None:
        ctx = self.ctx
        status = None
        if run.stage == "run":
            try:
                status = self.read_status(run)
            except Exception:
                traceback.print_exc()
        with self.lock:
            result = run.finish(code, status)
            run.dirty = False
            if run is self.run:
                self.process = None
                self.poll_stop.set()
        ctx.log(result["text"] + ".")
        if result.get("error_line"):
            ctx.log(result["error_line"])
        if run.kind == "play":
            try:
                self.append_history(history_entry(run))
            except Exception:   # the history is a convenience: a file that does not write must not lose the end
                traceback.print_exc()
            if run.good:
                try:
                    self.remember_good(run)
                except Exception:
                    traceback.print_exc()
        if callable(run.after):
            try:
                run.after(run)
            except Exception:   # the caller's own follow-up: the end is told all the same
                traceback.print_exc()
        run.settled = True
        self.publish(run)
        ctx.changed("runner")
        ctx.toast(result["text"], {"ok": "ok", "warn": "warn", "bad": "bad"}.get(result["tone"], "info"))

    def remember_good(self, run: RunState) -> None:
        """Keeps the options of a start that got going: this launcher's own note (config's options when it gives
        them) and the first launcher's last_good (core.remember_good) in its own words."""
        ctx = self.ctx
        note = ctx.core.frames_text(run.status) if run.status else ""
        describe = run.describe or {}
        ctx.write_json(LAST_GOOD_FILE, {
            "when": run.started_at, "when_text": time.strftime("%Y-%m-%d %H:%M", time.localtime(run.started_at)),
            "note": russian_text(note), "profile_id": describe.get("profile_id"),
            "profile_name": describe.get("profile_name"), "describe": run.describe, "options": run.options})
        kept = ctx.core.remember_good(core_options(ctx.settings(), run.describe), note)
        ctx.update_settings(last_good=kept["last_good"])

    # ---- stop

    def stop(self, body: dict) -> dict:
        with self.lock:
            run, process = self.run, self.process
            if run is None or not run.active or process is None:
                raise ApiError(Msg('Nothing is running now.'), status=409)
            if run.stop is not None:
                return {"stopping": True, "already": True, "run": run.snapshot()}
            game = run.stage == "run" and run.pid is not None
            run.stop = {"requested_at": time.time(), "phase": "closing" if game else "ending",
                        "grace_s": STOP_GRACE_S if game else 0, "how": None}
            snapshot = run.snapshot()
        self.ctx.bus.publish("run", snapshot)
        threading.Thread(target=self.stop_sequence, args=(run, process), name="cognac-runner-stop",
                         daemon=True).start()
        return {"stopping": True, "run": snapshot}

    def stop_sequence(self, run: RunState, process) -> str:
        """Closes the game's window and waits; ends the tree when that did not end it. Returns how it ended:
        "window" (closed by its window), "force" (ended after the grace), "before-game" (no game yet: the script was
        ended), "no-window" (a game without a window that could be asked)."""
        hooks, ctx = self.hooks, self.ctx
        pid = run.pid if run.stage == "run" else None
        # The game's pid is pinned by a handle while the stop runs (common.open_process): Windows gives the number
        # of an ended process to no other while the handle is open, so "alive" always means the game, and the kill
        # by pid at the end can never reach a program that took its number.
        opener = getattr(hooks, "open_process", None)
        pinned = None
        if pid and callable(opener):
            try:
                pinned = opener(pid)
            except Exception:
                traceback.print_exc()

        def game_alive() -> bool:
            if not pid:
                return False
            return pinned.alive() if pinned is not None else bool(hooks.process_alive(pid))

        try:
            asked = False
            if game_alive():
                windows = hooks.find_windows(pid) or hooks.find_windows(pid, visible_only=False)
                for hwnd in windows:
                    asked = bool(hooks.close_window(hwnd)) or asked
            if asked:
                ctx.log(Msg('The game window was told to close: the game saves the pipeline cache and exits.'))
                deadline = hooks.clock() + STOP_GRACE_S
                game_gone_at = None
                while True:
                    if process.poll() is not None:
                        self._set_how(run, "window")
                        return "window"
                    now = hooks.clock()
                    if game_gone_at is None and not game_alive():
                        game_gone_at = now
                    if game_gone_at is not None and now - game_gone_at >= AFTER_GAME_S:
                        break          # the game is gone but the script did not end: it is ended below
                    if game_gone_at is None and now >= deadline:
                        break
                    hooks.sleep(0.25)
                how = "window" if game_gone_at is not None else "force"
            else:
                how = "no-window" if game_alive() else "before-game"
            if how != "window":
                ctx.log(Msg('The game did not close in the allotted time: the process was ended forcibly.') if how == "force"
                        else Msg('The launch process was stopped.'))
            self._set_how(run, how, phase="forcing")
            try:
                hooks.stop_tree(process)
            except Exception:
                traceback.print_exc()
            # Only a game that would not close (or had no window) is ended by its pid, and only while it is still
            # the game: once it was seen gone, a live pid of that number would be another program's.
            if how in ("force", "no-window") and game_alive():
                try:
                    hooks.kill_pid(pid)
                except Exception:
                    traceback.print_exc()
            return how
        finally:
            if pinned is not None:
                pinned.close()

    def _set_how(self, run: RunState, how: str, phase: str | None = None) -> None:
        with self.lock:
            if run.stop is None:
                run.stop = {"requested_at": time.time()}
            run.stop["how"] = how
            if phase:
                run.stop["phase"] = phase
            snapshot = run.snapshot() if run.active else None
        if snapshot is not None and run is self.run:
            self.ctx.bus.publish("run", snapshot)

    # ---- the last working profile

    def restore_last_good(self, body: dict) -> dict:
        ctx = self.ctx
        if self.busy():
            raise ApiError(Msg('The game is running: the settings can be restored when it closes.'), status=409)
        good = self.last_good()
        if good is None:
            raise ApiError(Msg('No working profile is remembered yet: it appears after a launch that reached the game.'),
                           status=404)
        config = ctx.module("config")
        setter = None
        if config is not None:
            for name in ("restore_options", "set_options", "apply_options"):
                if callable(getattr(config, name, None)):
                    setter = getattr(config, name)
                    break
        mine = ctx.read_json(LAST_GOOD_FILE, {}) if good["source"] == "cognac" else {}
        snapshot = mine.get("options")
        if setter is not None and isinstance(snapshot, dict):
            setter(ctx, snapshot)
            ctx.changed("config")
            return {"restored": True, "skipped": [], "last_good": good, "describe": _try(lambda: config.describe(ctx))}
        if (config is not None and isinstance(snapshot, dict) and isinstance(snapshot.get("profile"), str)
                and callable(getattr(config, "choose_profile", None))):
            skipped = restore_piecewise(ctx, config, snapshot)
            return {"restored": True, "skipped": skipped, "last_good": good,
                    "describe": _try(lambda: config.describe(ctx))}
        merged = ctx.core.with_last_good(ctx.settings())
        if merged is None and good["source"] == "core":
            raise ApiError(Msg('The remembered profile cannot be read.'), status=404)
        return {"restored": False, "last_good": good,
                "message": tr('The "Graphics" section cannot take settings back: select the "{0}" profile by hand.', (good.get('profile_name') or Msg('from the record'))) if good["source"] == "cognac"
                else Msg('The profile was remembered by the previous launcher in its settings: select the profile by hand in this launcher.')}

    # ---- what the page reads

    def snapshot(self) -> dict | None:
        with self.lock:
            return self.run.snapshot() if self.run is not None else None

    def state(self) -> dict:
        ctx = self.ctx
        with self.lock:
            run = self.run
            snapshot = run.snapshot() if run is not None else None
            status = run.status if run is not None and run.active and run.kind == "play" else None
        settings = ctx.settings()
        game = settings.get("game_dir", "").strip()
        history = self.load_history()
        other = None
        if snapshot is None or not snapshot["busy"]:
            try:
                other = self.other_game()
            except Exception:
                traceback.print_exc()
        if other is not None:
            other = {key: value for key, value in other.items() if key != "status"}
        published = None
        if status is not None:
            published = dict(status)
            published["view"] = status_view(status)
        return {
            "running": bool(snapshot and snapshot["running"]),
            "busy": bool(snapshot and snapshot["busy"]),
            "run": snapshot,
            "status": published,
            "last_run": history[-1] if history else None,
            "history_count": len(history),
            "last_good": _try(self.last_good),
            "other_game": other,
            "game_dir_set": bool(game),
            "game_exe_present": bool(game) and ctx.core.game_exe_present(game),
            "can_run": ctx.can_run,
            "stages": [{"id": stage, "title": title} for stage, title in STAGES],
            "causes": CAUSES,
            "stop_grace_s": STOP_GRACE_S,
        }

    def preflight(self) -> dict:
        """What a start would run and what stands in the way of it, for the Play page."""
        ctx = self.ctx
        config = ctx.module("config")
        hardware = ctx.module("hardware")
        # A Cognac package keeps its settings itself: what its start gives the runtime is told by its own adapter
        # (the words of launch_plan), never by the settings of the script runtime, which that start does not read.
        look = getattr(ctx.module("runtimes"), "package_describe", None)
        package = look(ctx) if callable(look) else None
        describe, describe_error = package, None
        if package is None and config is None:
            describe_error = Msg('The "Graphics" section did not load.')
        elif package is None:
            try:
                describe = config.describe(ctx)
            except ApiError as err:
                describe_error = err.message
        console = (describe or {}).get("console") or "series-s"
        warnings: list[dict] = []
        facts = None
        if hardware is not None:
            facts = _try(lambda: hardware.facts(ctx))
            for text in _try(lambda: hardware.warnings(ctx, console)) or []:
                warnings.append({"text": str(text), "source": "hardware"})
        for text in (describe or {}).get("warnings") or []:
            if not any(item["text"] == str(text) for item in warnings):
                warnings.append({"text": str(text), "source": "config"})
        settings = ctx.settings()
        game = settings.get("game_dir", "").strip()
        refusal = None
        if self.busy():
            refusal = Msg('A launch is already running.')
        elif not game:
            refusal = Msg('The game folder is not selected.')
        elif not ctx.core.game_exe_present(game):
            refusal = tr('The game folder has no {0}.', (ctx.core.EXPECTED_EXE))
        elif config is None:
            refusal = Msg('The "Graphics" section did not load.')
        else:
            skip = package is None and bool(_try(lambda: "-SkipMemoryCheck" in config.play_command(ctx)))
            problems = install_problems(ctx, skip)
            if problems:
                refusal = " ".join(problems)
        return {
            "describe": describe,
            "describe_error": describe_error,
            "warnings": warnings,
            "memory": common.memory_status(),
            "facts": facts,
            "latest": _try(hardware.latest) if hardware is not None else None,
            "game_dir": game or None,
            "game_exe_present": bool(game) and ctx.core.game_exe_present(game),
            "refusal": refusal,
            "can_run": ctx.can_run,
        }

    def history_page(self, query: dict) -> dict:
        limit = common.arg_int(query, "limit", HISTORY_KEPT, lo=1, hi=HISTORY_KEPT)
        history = self.load_history()
        return {"runs": list(reversed(history))[:limit], "count": len(history)}

    def log_page(self, query: dict) -> dict:
        limit = common.arg_int(query, "limit", LINES_KEPT, lo=1, hi=LINES_KEPT)
        with self.lock:
            lines = list(self.run.lines) if self.run is not None else []
        return {"lines": lines[-limit:], "count": len(lines)}

    def open_log(self, body: dict) -> dict:
        with self.lock:
            path = self.run.log_path if self.run is not None else ""
        if not path:
            last = self.last_run() or {}
            path = last.get("log_path") or ""
        if not path:
            raise ApiError(Msg('The game log has not been written yet: it will appear after a launch.'), status=404)
        return self.ctx.open_file(path)


def config_snapshot(ctx, config) -> dict | None:
    """The graphics options a start runs with, to give them back later: config.options(ctx) when the module has it,
    else {"profile", "values"} from its full state (config.full_state: the profile and every settable option)."""
    if callable(getattr(config, "options", None)):
        got = _try(lambda: config.options(ctx))
        return got if isinstance(got, dict) else None
    if callable(getattr(config, "full_state", None)):
        state_now = _try(lambda: config.full_state(ctx))
        if isinstance(state_now, dict) and isinstance(state_now.get("options"), dict):
            return {"profile": state_now.get("profile"), "values": dict(state_now["options"])}
    return None


# Options whose change moves others (config's _adjust): set first.
_FIRST = ("console", "upscaler", "dlss_mode")


def restore_piecewise(ctx, config, snapshot: dict) -> list[str]:
    """Gives the graphics options of `snapshot` back through config's own setters: the profile first
    (choose_profile), then every option that differs (set_option, unconfirmed: ray tracing stays for its own page).
    Returns what could not be set, as config said why."""
    skipped: list[str] = []
    config.choose_profile(ctx, snapshot["profile"])
    values = snapshot.get("values") if isinstance(snapshot.get("values"), dict) else {}
    if not values or not callable(getattr(config, "set_option", None)):
        return skipped
    keys = [key for key in _FIRST if key in values] + sorted(key for key in values if key not in _FIRST)
    for key in keys:
        now = _try(lambda: config.full_state(ctx)) if callable(getattr(config, "full_state", None)) else None
        current = (now or {}).get("options") if isinstance(now, dict) else None
        if isinstance(current, dict) and current.get(key) == values[key]:
            continue
        try:
            config.set_option(ctx, key, values[key])
        except ApiError as err:
            skipped.append(err.message)
    return skipped


def install_problems(ctx, skip_disk: bool = False) -> list[str]:
    """What the install module says stands in the way of a start (install.launch_problems: the game folder, the
    data folder, the room for the caches); [] when the module did not load (its page says why)."""
    install = ctx.module("install")
    check = getattr(install, "launch_problems", None) if install is not None else None
    if not callable(check):
        return []
    found = _try(lambda: check(ctx, skip_disk=skip_disk))
    return [str(text) for text in found] if isinstance(found, list) else []


def _try(fn):
    """fn() or None when it raises (another module's function: its failure is not this page's error)."""
    try:
        return fn()
    except ApiError:
        return None
    except Exception:
        traceback.print_exc()
        return None


SUP = Supervisor()


def _sup(ctx) -> Supervisor:
    if SUP.ctx is not ctx:
        SUP.attach(ctx)
    return SUP


# ---------------------------------------------------------------- the module's contract

def routes(ctx) -> dict:
    """(METHOD, "/api/runner/<action>") -> handler(body: dict) -> dict. GET handlers get the query as the dict."""
    _sup(ctx)
    return {
        ("POST", "/api/runner/play"): lambda body: _sup(ctx).play(body),
        ("POST", "/api/runner/stop"): lambda body: _sup(ctx).stop(body),
        ("POST", "/api/runner/restore-last-good"): lambda body: _sup(ctx).restore_last_good(body),
        ("POST", "/api/runner/open-log"): lambda body: _sup(ctx).open_log(body),
        ("GET", "/api/runner/state"): lambda _query: _sup(ctx).state(),
        ("GET", "/api/runner/preflight"): lambda _query: _sup(ctx).preflight(),
        ("GET", "/api/runner/history"): lambda query: _sup(ctx).history_page(query),
        ("GET", "/api/runner/log"): lambda query: _sup(ctx).log_page(query),
    }


def state(ctx) -> dict:
    """This module's part of GET /api/state (under "runner"). Cheap: memory, one small JSON file, one pid check."""
    return _sup(ctx).state()


def start(ctx) -> None:
    _sup(ctx).load_history()


def stop(ctx) -> None:
    """The launcher ends: the watching threads stop. A game started from it goes on (it is never ended by that)."""
    if SUP.ctx is ctx:
        SUP.poll_stop.set()


def play(ctx, body: dict, after=None) -> dict:
    """POST /api/runner/play for another module of the launcher (backend/compare.py), with Supervisor.play's `after`."""
    return _sup(ctx).play(body, after=after)


def is_running() -> bool:
    """Whether a start of this launcher runs now: the game, or its shader preparation (-PrepareOnly), during which
    the caches must not be touched either. state.runner.running is True for the game only."""
    return SUP.busy()


def busy_kind() -> str | None:
    """What a start of this launcher is doing now: "play" (the game, or the stages before its window), "prepare"
    (-PrepareOnly: the shaders only), or None. common.Context.require_no_game words its refusal by it."""
    with SUP.lock:
        run = SUP.run
    return run.kind if run is not None and SUP.busy() else None


def last_run(ctx) -> dict | None:
    """The newest entry of the run history; None when there was none."""
    return _sup(ctx).last_run()


def history(ctx) -> list[dict]:
    """The run history, oldest first (the last 50 game runs): what config's profile cards read their measured
    numbers from (each entry has profile_id, when, ended and the status file's "scene" block)."""
    return _sup(ctx).load_history()
