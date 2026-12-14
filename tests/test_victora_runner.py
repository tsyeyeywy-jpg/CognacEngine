#!/usr/bin/env python3
"""The VICTORA Engine Launcher's run supervisor (launcher/victora/backend/runner.py).

    python -I tests/test_victora_runner.py

Nothing is started: the "process" is a fake that hands out recorded lines of the start scripts (written here from
the format of their "@leonida" marks, not copied from a run), the windows and pids are fakes, and every file lives in
a settings folder of its own in the temp folder. The real context (common.Context) is used, isolated and with fake
config/hardware modules, so that what is tested is the runner alone.

Covered: the marks drive the stage machine (stages done, skipped, active, failed, stopped; progress with percent and
time left; the picture; the run's files; the game's pid; the verdict); the output decodes as UTF-8 and falls back to
the OEM code page; the verdict mapping (the scripts' words, exit codes without one, a stop); the history is appended
and trimmed to 50; a start is refused while one runs, while a game started elsewhere runs, without a game folder, and
with can_run False nothing is spawned; the gentle stop (window closed, tree left alone), the forced stop after the
grace, a stop before the game; a whole start from spawn to history and the last working profile; the routes.
"""
from __future__ import annotations

import importlib.util
import io
import json
import os
import shutil
import sys
import tempfile
import threading
import time
import types
import unittest

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BACKEND = os.path.join(REPO, "launcher", "victora", "backend")


def _load(name: str, path: str):
    module = sys.modules.get(name)
    if module is not None:
        return module
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


common = _load("victora_common", os.path.join(BACKEND, "common.py"))
runner = _load("victora_runner_under_test", os.path.join(BACKEND, "runner.py"))
core = common.load_core()

GAME_PID = 4242


def mark(text: str) -> str:
    return "@leonida " + text


def recorded_start(status_path: str = "", log_path: str = "", verdict: str = "ok", code: int = 0,
                   build: bool = False) -> list[str]:
    """The output of a start in the format of scripts/play-d3d12.ps1 and d3d12/scripts/play-nvidia.ps1."""
    lines = [mark("stage=check"), "Memory check: 31 GB of commit free, 27 GB needed.", mark("stage=check")]
    if build:
        lines += [mark("stage=build"), "   Compiling leonida-gpu v0.1.0"]
    lines += [
        mark("picture console=series-s output=1920x1080 render=1280x720 scale=0.6667 upscaler=dlss-quality "
             "dynamic=off cap=30 sharpen=0.4 title=performance anisotropy=16 raytracing=off cushion_mb=30720"),
        mark("stage=shaders"),
        "Precompiling shaders (minutes the first time, seconds after; -NoPrecompile skips it) ...",
        "  26514 shaders in the cache",
        mark("progress stage=shaders done=26514"),
        mark("stage=pipelines"),
        "Precompiling the pipelines earlier runs drew with ...",
        mark("progress stage=pipelines done=0 total=472"),
        mark("progress stage=pipelines done=281 total=472 left=65"),
        mark("progress stage=pipelines done=472 total=472 left="),
        mark(f"status={status_path}"),
        mark(f"log={log_path}"),
        mark("stage=start"),
        mark(f"stage=run pid={GAME_PID}"),
        "leonida.exe ended with code 0x00000000 (0).",
        mark(f"stage=end verdict={verdict} code={code}"),
    ]
    return lines


def status_file(pid: int = GAME_PID, scene_seconds: float = 300.0, ended=None, fresh: bool = True) -> dict:
    """A run-status.json in the shape d3d12/crates/leonida-gpu/src/status.rs writes."""
    now_ms = time.time() * 1000.0
    block = {"frames": 6400, "seconds": scene_seconds, "fps_average": 21.4, "fps_median": 23.2,
             "fps_1_percent_low": 7.5, "fps_01_percent_low": 4.1, "fps_least": 0.2, "frame_ms_median": 43.0,
             "frame_ms_99th": 133.0, "frame_ms_longest": 4400.0, "frames_of_250_ms_or_more": 12,
             "frames_over_1_s": 2}
    return {
        "version": 1, "pid": pid, "updated_unix_ms": now_ms if fresh else now_ms - 60000.0, "uptime_ms": 366000,
        "phase": "scene", "phases": {"start": 0, "first_frame": 1561, "scene": 66368}, "exit_code": None,
        "ended": ended, "unhandled_exceptions": 0, "frames": 9000, "last_frame_age_ms": 40,
        "now": {"fps": 21.6, "frame_ms": 46.2, "draws": 3337, "scene": True, "submitting_thread_ms": 32.6,
                "card_wait_ms": 0.0, "card_busy_percent": 86},
        "all": dict(block, frames=9000, fps_average=24.6), "scene": block,
        "long_frames": {"by_cause": {"pipelines": 3, "memory": 1, "submitting_thread": 6, "card": 2, "title": 0},
                        "last": [{"at_ms": 120000, "ms": 4400, "cause": "pipelines"}]},
        "pipelines": {"queued": 0, "made": 472, "loaded": 472, "waited_ms": 900},
        "shaders": {"cached": 26514, "translated": 0},
        "picture": {"window": [2560, 1440], "swap_chain": [2560, 1440], "scene": [1920, 1080],
                    "interface": [3840, 2160], "shown": [2560, 1440], "shown_at": [0, 0], "scaled_by": "presenter",
                    "render": [1280, 720], "colour": [1280, 720], "depth": [1280, 720], "output": [1920, 1080],
                    "render_scale": 0.6667, "upscaler": "dlss-quality"},
        "memory": {"commit_left_mb": 5200, "commit_cushion_mb": 0, "physical_free_mb": 9100, "private_mb": 21000,
                   "working_set_mb": 19400, "page_faults_a_second": 120, "card_used_mb": 9300,
                   "card_budget_mb": 11160},
        "process": {"cores_busy": 2.1, "read_mb_a_second": 3.0},
    }


DESCRIBE = {"console": "series-s", "profile_id": "performance", "profile_name": 'Performance',
            "upscaler": "dlss-quality", "output": [1920, 1080], "render": [1280, 720], "render_scale": 0.6667,
            "dynamic_resolution": False, "fps_cap": 30, "sharpen": 0.4, "title_graphics": "performance",
            "anisotropy": 16, "ray_tracing": False, "fullscreen": True, "warnings": ["Мало свободной памяти."]}


def fake_config(set_log: list | None = None) -> types.SimpleNamespace:
    def play_command(ctx, prepare_only=False):
        command = ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                   os.path.join(ctx.repo, "scripts", "play-d3d12.ps1"), "-Game", ctx.game_dir(), "-SeriesS",
                   "-Dlss", "quality"]
        return command + (["-PrepareOnly"] if prepare_only else [])

    config = types.SimpleNamespace(play_command=play_command, describe=lambda ctx: dict(DESCRIBE),
                                   options=lambda ctx: {"profile": "performance", "fps_cap": 30})
    if set_log is not None:
        config.set_options = lambda ctx, options: set_log.append(options)
    return config


class FakeProcess:
    """A Popen stand-in: its stdout hands out `lines` (as bytes), and wait() returns `code` once they are read.
    With `hold`, the output ends only once release() is called (a game that keeps running)."""

    def __init__(self, lines: list[bytes], code: int = 0, hold: bool = False):
        self.pid = 999001
        self._code = code
        self._done = threading.Event()
        self._gate = threading.Event()
        if not hold:
            self._gate.set()
        self.stdout = self._Out(lines, self)
        self.killed = False

    class _Out:
        def __init__(self, lines, owner):
            self._lines = list(lines)
            self._owner = owner

        def readline(self):
            if self._lines:
                return self._lines.pop(0)
            self._owner._gate.wait(10)
            return b""

    def release(self, code: int | None = None) -> None:
        if code is not None:
            self._code = code
        self._gate.set()

    def poll(self):
        ended = self._done.is_set() or (self._gate.is_set() and not self.stdout._lines)
        return self._code if ended else None

    def wait(self, timeout=None):
        self._gate.wait(10)
        self._done.set()
        return self._code


class FakeClock:
    def __init__(self):
        self.now = 1000.0

    def clock(self):
        return self.now

    def sleep(self, seconds):
        self.now += seconds


class RunnerCase(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="victora-runner-")
        self.ctx = common.Context(settings_dir=os.path.join(self.tmp, "settings"), can_run=False, core=core)
        self.game = os.path.join(self.tmp, "game")
        os.makedirs(self.game)
        with open(os.path.join(self.game, core.EXPECTED_EXE), "wb"):
            pass        # an empty stand-in: the check is only that the file is there
        self.ctx.update_settings(game_dir=self.game)
        self.ctx.modules["config"] = fake_config()
        self.hooks = runner.Hooks(core)
        self.hooks.spawn = self._no_spawn
        self.hooks.oem = lambda: "cp866"
        self.hooks.open_process = lambda pid: None      # never a handle of a real process of this PC in a test
        self.sup = runner.Supervisor(self.hooks)
        self.sup.attach(self.ctx)
        self.listener = self.ctx.bus.subscribe()

    def tearDown(self):
        for _ in range(40):     # a file just written can be held a moment by a scanner on Windows
            shutil.rmtree(self.tmp, ignore_errors=True)
            if not os.path.exists(self.tmp):
                break
            time.sleep(0.05)

    def _no_spawn(self, command, cwd):
        raise AssertionError(f"nothing may be spawned here: {command}")

    def events(self, topic: str) -> list:
        found = []
        while True:
            item = self.listener.get(0)
            if item is None:
                return found
            _seq, name, text = item
            if name == topic:
                found.append(json.loads(text)["data"])


class StateMachine(RunnerCase):
    def test_marks_drive_the_stages(self):
        run = runner.RunState(core, "play", ["powershell"], dict(DESCRIBE))
        self.assertEqual([s["state"] for s in run.stages()], ["pending"] * 6)
        shown = [run.feed(line) for line in recorded_start("C:\\Temp\\run-status.json", "C:\\Temp\\play.log")[:8]]
        self.assertIsNone(shown[0], "a mark is kept out of the log")
        self.assertEqual(shown[1], "Memory check: 31 GB of commit free, 27 GB needed.")
        self.assertEqual(run.stage, "shaders")
        states = {s["id"]: s["state"] for s in run.stages()}
        self.assertEqual(states, {"check": "done", "build": "skipped", "shaders": "active", "pipelines": "pending",
                                  "start": "pending", "run": "pending"})
        self.assertEqual(run.picture["upscaler"], "dlss-quality")
        self.assertEqual(run.picture["render"], "1280x720")
        self.assertEqual(run.picture["cushion_mb"], "30720")
        self.assertEqual(run.progress["done"], 26514)
        self.assertIsNone(run.progress["total"])
        self.assertIsNone(run.progress["percent"])

    def test_progress_left_and_end(self):
        run = runner.RunState(core, "play")
        lines = recorded_start("C:\\Temp\\run status.json", "C:\\Temp\\play-1201.log")
        for line in lines[:12]:
            run.feed(line)
        self.assertEqual(run.stage, "pipelines")
        self.assertEqual(run.progress, {"stage": "pipelines", "done": 281, "total": 472, "left_s": 65,
                                        "percent": 59.5, "text": core.progress_text("pipelines", 281, 472, 65)})
        for line in lines[12:]:
            run.feed(line)
        self.assertEqual(run.status_path, "C:\\Temp\\run status.json", "a path keeps its spaces")
        self.assertEqual(run.log_path, "C:\\Temp\\play-1201.log")
        self.assertEqual(run.pid, GAME_PID)
        self.assertEqual(run.stage, "run")
        self.assertEqual(run.end_mark["verdict"], "ok")
        snap = run.snapshot()
        self.assertTrue(snap["running"])
        self.assertEqual(snap["stage_index"], 5)
        self.assertEqual(snap["stages"][-1]["state"], "active")
        result = run.finish(0, status_file())
        self.assertTrue(result["fine"])
        self.assertEqual(result["tone"], "ok")
        self.assertTrue(result["text"].startswith('Successful launch'))
        self.assertTrue(run.good)
        self.assertEqual([s["state"] for s in run.stages()], ["done", "skipped", "done", "done", "done", "done"])
        self.assertFalse(run.snapshot()["running"])
        self.assertEqual(run.lows["commit_left_mb"], 5200)
        self.assertEqual(run.lows["card_used_mb_most"], 9300)

    def test_build_seen_and_failure_marked(self):
        run = runner.RunState(core, "play")
        for line in recorded_start(build=True)[:6]:
            run.feed(line)
        self.assertEqual(run.stage, "build")
        run.feed("leonida.exe ended with code 0xC0000005.")
        run.feed(mark("stage=end verdict=crashed code=-1073741819"))
        result = run.finish(0xC0000005)
        self.assertFalse(result["fine"])
        self.assertEqual(result["tone"], "bad")
        self.assertIn("0xC0000005", result["text"])
        self.assertEqual([s["state"] for s in run.stages()][:3], ["done", "failed", "pending"])
        self.assertFalse(run.good)

    def test_prepare_only_skips_the_game_stages(self):
        run = runner.RunState(core, "prepare")
        for line in recorded_start()[:13]:
            run.feed(line)
        run.feed(mark("stage=end verdict=prepared code=0"))
        result = run.finish(0)
        self.assertTrue(result["fine"])
        self.assertEqual([s["state"] for s in run.stages()],
                         ["done", "skipped", "done", "done", "skipped", "skipped"])
        self.assertFalse(run.snapshot()["running"], "preparing is not the game running")
        self.assertFalse(run.good, "a preparation is not remembered as a working profile")

    def test_other_runs_status_is_not_taken(self):
        run = runner.RunState(core, "play")
        run.feed(mark(f"stage=run pid={GAME_PID}"))
        self.assertFalse(run.take_status(status_file(pid=GAME_PID + 1)))
        self.assertTrue(run.take_status(status_file()))


class Decoding(unittest.TestCase):
    def test_utf8_first(self):
        self.assertEqual(runner.decode_line("Память: 27 ГБ\r\n".encode("utf-8"), "cp866"), "Память: 27 ГБ")

    def test_oem_fallback(self):
        text = "Отказано в доступе."
        self.assertEqual(runner.decode_line(text.encode("cp866") + b"\r\n", "cp866"), text)

    def test_no_oem_replaces(self):
        decoded = runner.decode_line("Ошибка".encode("cp866"), None)
        self.assertIn("\ufffd", decoded)

    def test_bom_dropped(self):
        self.assertEqual(runner.decode_line(b"\xef\xbb\xbf@leonida stage=check\n"), "@leonida stage=check")

    def test_oem_codepage_names_a_codec(self):
        name = runner.oem_codepage()
        if common.WINDOWS:
            self.assertIsNotNone(name)
            "проверка".encode("utf-8").decode("utf-8")
            import codecs
            codecs.lookup(name)
        else:
            self.assertIsNone(name)


class Verdicts(unittest.TestCase):
    def test_script_words(self):
        status = status_file()
        self.assertEqual(runner.outcome(core, "closed", 0, status)["tone"], "ok")
        self.assertEqual(runner.outcome(core, "early", 76, None)["tone"], "warn")
        self.assertEqual(runner.outcome(core, "fatal-log", 70, None)["tone"], "bad")
        prepared = runner.outcome(core, "prepared", 0, None)
        self.assertTrue(prepared["fine"])
        self.assertEqual(prepared["text"], core.VERDICTS["prepared"])

    def test_codes_without_a_verdict_are_russian(self):
        memory = runner.outcome(core, "", 75, None, lines=["Memory check: 12 GB of commit free, 27 GB needed.",
                                                            "Close programs or enlarge the page file."])
        self.assertEqual(memory["text"], 'Not launched: not enough memory (code 75)')
        self.assertIn("Memory check", memory["memory_report"])
        self.assertEqual(runner.outcome(core, "unknown", 2, None)["tone"], "bad")
        self.assertIn("access violation", runner.outcome(core, "", 0xC0000005, None)["text"])
        self.assertIn("0x80000001", runner.exit_text(0x80000001))
        self.assertEqual(runner.exit_text(0), 'Finished (code 0)')
        # A crash the scripts name: the core's English name of the code is said in Russian, the numbers with commas.
        crashed = runner.outcome(core, "crashed", 0xC0000409, status_file())
        self.assertIn('emergency exit (fast fail)', crashed["text"])
        self.assertNotIn(core.EXIT_NAMES[0xC0000409], crashed["text"])
        self.assertIn("average 21.4 FPS", crashed["text"])

    def test_stops(self):
        status = status_file()
        gentle = runner.outcome(core, "closed", 0, status, {"how": "window"})
        self.assertTrue(gentle["fine"])
        self.assertTrue(gentle["text"].startswith("Stopped: the game window was closed"), gentle["text"])
        # The core writes "21.4"; the launcher's Russian has the decimal comma (runner.russian_text).
        self.assertIn("average 21.4 FPS", gentle["text"])
        self.assertIn("average 21.4 FPS", gentle["text"])
        forced = runner.outcome(core, "crashed", 1, status, {"how": "force"})
        self.assertFalse(forced["fine"])
        self.assertEqual(forced["tone"], "warn")
        self.assertEqual(runner.outcome(core, "", 1, None, {"how": "before-game"})["tone"], "info")

    def test_status_view(self):
        status = status_file()
        view = runner.status_view(status)
        self.assertTrue(view["scene"])
        self.assertEqual(view["scene_fps"], 21.6)
        self.assertIsNone(view["menus_fps"])
        status["now"]["scene"] = False
        view = runner.status_view(status)
        self.assertIsNone(view["scene_fps"])
        self.assertEqual(view["menus_fps"], 21.6)
        self.assertEqual(view["label"], runner.MENUS)
        status["last_frame_age_ms"] = 5800
        self.assertEqual(runner.status_view(status)["frame_stale_s"], 5.8)


class History(RunnerCase):
    def test_append_and_trim(self):
        for index in range(runner.HISTORY_KEPT + 5):
            self.sup.append_history({"id": f"r{index}", "when": index})
        runs = self.ctx.read_json(runner.HISTORY_FILE, [])
        self.assertEqual(len(runs), runner.HISTORY_KEPT)
        self.assertEqual(runs[0]["id"], "r5")
        self.assertEqual(runs[-1]["id"], f"r{runner.HISTORY_KEPT + 4}")
        self.assertEqual(self.sup.last_run()["id"], f"r{runner.HISTORY_KEPT + 4}")
        page = self.sup.history_page({"limit": "3"})
        self.assertEqual([entry["id"] for entry in page["runs"]], ["r54", "r53", "r52"])
        with open(os.path.join(self.ctx.settings_dir, "runs.json"), encoding="utf-8") as f:
            self.assertEqual(len(json.load(f)), runner.HISTORY_KEPT)

    def test_entry_shape(self):
        run = runner.RunState(core, "play", ["x"], dict(DESCRIBE))
        for line in recorded_start():
            run.feed(line)
        run.finish(0, status_file())
        entry = runner.history_entry(run)
        self.assertEqual(entry["profile_id"], "performance")
        self.assertEqual(entry["verdict"], "ok")
        self.assertEqual(entry["scene"]["fps_01_percent_low"], 4.1)
        self.assertEqual(entry["long_frames"]["by_cause"]["submitting_thread"], 6)
        self.assertEqual(entry["picture"]["scaled_by"], "presenter")
        self.assertEqual(entry["picture_mark"]["upscaler"], "dlss-quality")
        self.assertEqual(entry["memory_lows"]["physical_free_mb"], 9100)
        self.assertNotIn("warnings", entry["describe"])
        json.dumps(entry)


class Starting(RunnerCase):
    def test_can_run_false_starts_nothing(self):
        answer = self.sup.play({})
        self.assertTrue(answer["preview"])
        self.assertIn("-SeriesS", answer["would_run"])
        self.assertEqual(answer["describe"]["profile_id"], "performance")
        prepare = self.sup.play({"prepare_only": True})
        self.assertEqual(prepare["would_run"][-1], "-PrepareOnly")
        self.assertIsNone(self.sup.run)
        self.assertFalse(self.sup.busy())

    def test_refused_while_running(self):
        run = runner.RunState(core, "play")
        self.sup.run, self.sup.process = run, FakeProcess([], hold=True)
        self.assertTrue(self.sup.busy())
        with self.assertRaises(common.ApiError) as caught:
            self.sup.play({})
        self.assertEqual(caught.exception.status, 409)
        self.sup.process.release()

    def test_refused_while_a_job_runs(self):
        gate = threading.Event()
        job = self.ctx.jobs.start("verify", lambda progress: gate.wait(5) and None, title='File check')
        try:
            with self.assertRaises(common.ApiError) as caught:
                self.sup.play({})
            self.assertEqual(caught.exception.status, 409)
            self.assertIn('File check', caught.exception.message)
        finally:
            gate.set()
            self.ctx.jobs.wait(job, 5)

    def test_refused_while_a_game_started_elsewhere_runs(self):
        with open(self.sup.status_path(), "w", encoding="utf-8", newline="\n") as f:
            json.dump(status_file(pid=os.getpid()), f)
        other = self.sup.other_game()
        self.assertEqual(other["pid"], os.getpid())
        with self.assertRaises(common.ApiError) as caught:
            self.sup.play({})
        self.assertEqual(caught.exception.status, 409)
        self.assertEqual(self.sup.state()["other_game"]["pid"], os.getpid())
        with open(self.sup.status_path(), "w", encoding="utf-8", newline="\n") as f:
            json.dump(status_file(pid=os.getpid(), fresh=False), f)
        self.assertIsNone(self.sup.other_game(), "a stale file is not a running game")

    def test_refused_without_a_game_folder(self):
        self.ctx.update_settings(game_dir="")
        with self.assertRaises(common.ApiError) as caught:
            self.sup.play({})
        self.assertEqual(caught.exception.details.get("need"), "game_dir")
        os.remove(os.path.join(self.game, core.EXPECTED_EXE))
        self.ctx.update_settings(game_dir=self.game)
        with self.assertRaises(common.ApiError):
            self.sup.play({})

    def test_missing_config_is_said(self):
        del self.ctx.modules["config"]
        with self.assertRaises(common.ApiError) as caught:
            self.sup.play({})
        self.assertEqual(caught.exception.status, 503)


class WholeStart(RunnerCase):
    def setUp(self):
        super().setUp()
        # A fixture's PID may exist on the host. Whole starts only use fake processes.
        self.hooks.process_alive = lambda pid: False
        self.ctx.can_run = True        # spawn is a fake below: still nothing is started
        self.status_path = self.sup.status_path()
        self.process = None

    def spawn(self, lines, code=0, hold=False):
        def fake(command, cwd):
            self.assertEqual(cwd, self.ctx.repo)
            self.process = FakeProcess([(line + "\r\n").encode("utf-8") for line in lines], code, hold)
            return self.process
        self.hooks.spawn = fake

    def wait_idle(self):
        for _ in range(200):
            if not self.sup.busy() and self.sup.run is not None and self.sup.run.settled:
                return
            time.sleep(0.02)
        self.fail("the start did not end")

    def test_start_to_history_and_last_good(self):
        with open(self.status_path, "w", encoding="utf-8", newline="\n") as f:
            json.dump(status_file(), f)
        lines = recorded_start(self.status_path, os.path.join(self.tmp, "play.log"))
        lines.insert(3, "Предупреждение: подкачка".encode("utf-8").decode("utf-8"))
        self.spawn(lines)
        answer = self.sup.play({})
        self.assertTrue(answer["started"])
        self.wait_idle()
        snap = self.sup.snapshot()
        self.assertEqual(snap["verdict"], "ok")
        self.assertTrue(snap["good"])
        self.assertEqual(snap["exit_code"], 0)
        runs = self.ctx.read_json(runner.HISTORY_FILE, [])
        self.assertEqual(len(runs), 1)
        self.assertEqual(runs[0]["scene"]["fps_average"], 21.4)
        self.assertEqual(runs[0]["profile_name"], 'Performance')
        good = self.sup.last_good()
        self.assertEqual(good["source"], "victora")
        self.assertEqual(good["profile_id"], "performance")
        self.assertIn('scene', good["note"])
        core_good = self.ctx.settings()["last_good"]
        self.assertTrue(core_good["options"]["series_s"])
        self.assertEqual(core_good["options"]["dlss_mode"], "quality")
        run_events = self.events("run")
        self.assertTrue(run_events[0]["running"], "the rail hears that the game runs")
        self.assertFalse(run_events[-1]["running"])
        self.assertIn('Successful launch', run_events[-1]["verdict_text"])
        logged = self.ctx.log_tail()["lines"]
        self.assertIn("Memory check: 31 GB of commit free, 27 GB needed.", logged)
        self.assertFalse(any(line.startswith("@leonida") for line in logged), "marks stay out of the log")

    def test_status_published_while_the_game_runs(self):
        with open(self.status_path, "w", encoding="utf-8", newline="\n") as f:
            json.dump(status_file(), f)
        lines = recorded_start(self.status_path)[:-2]       # the game keeps running
        self.spawn(lines, hold=True)
        self.sup.play({})
        published = None
        for _ in range(150):
            published = next(iter(self.events("status")), None) or published
            if published:
                break
            time.sleep(0.02)
        self.assertIsNotNone(published, "the status file is read once the stage is run")
        self.assertTrue(published["view"]["scene"])
        self.assertEqual(published["view"]["scene_fps"], 21.6)
        self.assertTrue(self.sup.busy())
        self.assertTrue(self.sup.state()["running"])
        self.assertEqual(self.sup.state()["status"]["now"]["draws"], 3337)
        self.process.release(0)
        self.wait_idle()

    def test_prepare_only_is_busy_but_not_running(self):
        lines = recorded_start()[:11] + [mark("stage=end verdict=prepared code=0")]
        self.spawn(lines, hold=True)
        answer = self.sup.play({"prepare_only": True})
        self.assertEqual(answer["kind"], "prepare")
        self.assertTrue(self.sup.busy())
        self.assertFalse(self.sup.state()["running"])
        self.process.release(0)
        self.wait_idle()
        self.assertEqual(self.ctx.read_json(runner.HISTORY_FILE, []), [], "only game runs go into the history")


class Stopping(RunnerCase):
    def setUp(self):
        super().setUp()
        self.fake_clock = FakeClock()
        self.hooks.clock = self.fake_clock.clock
        self.hooks.sleep = self.fake_clock.sleep
        self.closed: list = []
        self.trees: list = []
        self.killed: list = []
        self.alive = {GAME_PID: True}
        self.hooks.find_windows = lambda pid, visible_only=True: [0x1234] if pid == GAME_PID and visible_only else []
        self.hooks.close_window = self._close
        self.hooks.process_alive = lambda pid: self.alive.get(pid, False)
        self.hooks.stop_tree = lambda process: self.trees.append(process)
        self.hooks.kill_pid = lambda pid: self.killed.append(pid)
        self.closes_game = True

    def _close(self, hwnd):
        self.closed.append(hwnd)
        if self.closes_game:
            self.alive[GAME_PID] = False
            self.process.release(0)
        return True

    def running(self, stage="run"):
        run = runner.RunState(core, "play")
        run.feed(mark(f"stage={stage}" + (f" pid={GAME_PID}" if stage == "run" else "")))
        self.process = FakeProcess([], hold=True)
        self.sup.run, self.sup.process = run, self.process
        return run

    def test_gentle_stop_leaves_the_tree(self):
        run = self.running()
        run.stop = {"requested_at": 0}
        how = self.sup.stop_sequence(run, self.process)
        self.process.wait()
        self.assertEqual(how, "window")
        self.assertEqual(self.closed, [0x1234])
        self.assertEqual(self.trees, [], "a game that closed its window is not killed")
        self.assertEqual(run.stop["how"], "window")

    def test_forced_after_the_grace(self):
        self.closes_game = False
        run = self.running()
        run.stop = {"requested_at": 0}
        how = self.sup.stop_sequence(run, self.process)
        self.assertEqual(how, "force")
        self.assertEqual(self.closed, [0x1234])
        self.assertEqual(self.trees, [self.process])
        self.assertEqual(self.killed, [GAME_PID], "the game itself is ended when it outlived its tree")
        self.assertGreaterEqual(self.fake_clock.now - 1000.0, runner.STOP_GRACE_S)
        self.process.release(1)
        result = run.finish(1)
        self.assertFalse(result["fine"])
        self.assertFalse(run.good)

    def test_a_game_seen_gone_is_never_killed_by_its_number(self):
        # The window was closed and the game went; the script did not end in time. Its tree is ended, but the
        # game's pid is not killed: a live process of that number now would be another program that took it.
        self.closes_game = False
        run = self.running()
        run.stop = {"requested_at": 0}
        answers = iter([True, False])           # alive when asked first, then gone ...

        def alive(pid):
            return next(answers, True)          # ... and "alive" again: the number taken by another program

        self.hooks.process_alive = alive
        how = self.sup.stop_sequence(run, self.process)
        self.assertEqual(how, "window")
        self.assertEqual(self.trees, [self.process], "the script that did not end is ended")
        self.assertEqual(self.killed, [], "no kill by the number of a game seen gone")
        self.process.release(0)

    def test_the_game_s_pid_is_pinned_while_it_is_stopped(self):
        class Pin:
            def __init__(self):
                self.live, self.closed = True, False

            def alive(self):
                return self.live

            def close(self):
                self.closed = True

        pin = Pin()
        self.hooks.open_process = lambda pid: pin if pid == GAME_PID else None
        self.hooks.process_alive = lambda pid: self.fail("the pinned handle answers, not the pid")
        self.closes_game = False
        run = self.running()
        run.stop = {"requested_at": 0}
        how = self.sup.stop_sequence(run, self.process)
        self.assertEqual(how, "force")
        self.assertEqual(self.killed, [GAME_PID], "a game that would not close is ended while it is pinned")
        self.assertTrue(pin.closed, "the handle is let go at the end")
        self.process.release(1)

    def test_before_the_game(self):
        run = self.running(stage="pipelines")
        run.stop = {"requested_at": 0}
        how = self.sup.stop_sequence(run, self.process)
        self.assertEqual(how, "before-game")
        self.assertEqual(self.closed, [])
        self.assertEqual(self.trees, [self.process])
        self.process.release(1)
        run.finish(1)
        states = {s["id"]: s["state"] for s in run.stages()}
        self.assertEqual(states["pipelines"], "stopped")

    def test_stop_route_and_refusals(self):
        with self.assertRaises(common.ApiError) as caught:
            self.sup.stop({})
        self.assertEqual(caught.exception.status, 409)
        self.running()
        answer = self.sup.stop({})
        self.assertTrue(answer["stopping"])
        self.assertEqual(answer["run"]["stop"]["phase"], "closing")
        again = self.sup.stop({})
        self.assertTrue(again["already"])
        for _ in range(100):
            if self.closed:
                break
            time.sleep(0.02)
        self.assertEqual(self.closed, [0x1234])


class LastGood(RunnerCase):
    def test_restore_through_config(self):
        applied = []
        self.ctx.modules["config"] = fake_config(applied)
        with self.assertRaises(common.ApiError) as caught:
            self.sup.restore_last_good({})
        self.assertEqual(caught.exception.status, 404)
        run = runner.RunState(core, "play", ["x"], dict(DESCRIBE), {"profile": "performance"})
        run.finish(0, status_file())
        self.sup.remember_good(run)
        answer = self.sup.restore_last_good({})
        self.assertTrue(answer["restored"])
        self.assertEqual(applied, [{"profile": "performance"}])

    def test_restore_through_profile_and_options(self):
        """config.py as it is: no whole-set setter, but choose_profile, set_option and full_state."""
        calls = []
        current = {"profile": "balanced", "options": {"console": "series-s", "fps_cap": 30, "ray_tracing": False}}

        def choose_profile(ctx, profile_id):
            calls.append(("profile", profile_id))
            current["profile"] = profile_id

        def set_option(ctx, key, value, confirmed=False):
            if key == "ray_tracing" and value and not confirmed:
                raise common.ApiError('Ray tracing is turned on only with confirmation on the "Graphics" page.',
                                      status=409)
            calls.append((key, value))
            current["options"][key] = value

        config = types.SimpleNamespace(
            play_command=fake_config().play_command, describe=lambda ctx: dict(DESCRIBE),
            choose_profile=choose_profile, set_option=set_option,
            full_state=lambda ctx: {"profile": current["profile"], "options": dict(current["options"])})
        self.ctx.modules["config"] = config
        self.assertEqual(runner.config_snapshot(self.ctx, config),
                         {"profile": "balanced", "values": {"console": "series-s", "fps_cap": 30,
                                                            "ray_tracing": False}})
        snapshot = {"profile": "performance", "values": {"console": "series-s", "fps_cap": 20, "ray_tracing": True}}
        run = runner.RunState(core, "play", ["x"], dict(DESCRIBE), snapshot)
        run.finish(0, status_file())
        self.sup.remember_good(run)
        answer = self.sup.restore_last_good({})
        self.assertTrue(answer["restored"])
        self.assertEqual(calls, [("profile", "performance"), ("fps_cap", 20)])
        self.assertEqual(len(answer["skipped"]), 1)
        self.assertIn("Ray tracing", answer["skipped"][0])

    def test_without_a_setter_it_reports(self):
        run = runner.RunState(core, "play", ["x"], dict(DESCRIBE), {"profile": "performance"})
        run.finish(0, status_file())
        self.sup.remember_good(run)
        answer = self.sup.restore_last_good({})
        self.assertFalse(answer["restored"])
        self.assertIn('Performance', answer["message"])


class Routes(RunnerCase):
    def test_routes_and_state(self):
        saved = runner.SUP
        runner.SUP = self.sup
        try:
            table = runner.routes(self.ctx)
            for key in [("POST", "/api/runner/play"), ("POST", "/api/runner/stop"),
                        ("POST", "/api/runner/restore-last-good"), ("GET", "/api/runner/state"),
                        ("GET", "/api/runner/preflight"), ("GET", "/api/runner/history"),
                        ("GET", "/api/runner/log"), ("POST", "/api/runner/open-log")]:
                self.assertIn(key, table)
            state = runner.state(self.ctx)
            self.assertIs(state["running"], False)
            self.assertEqual(len(state["stages"]), 6)
            self.assertTrue(state["game_exe_present"])
            json.dumps(state)
            preflight = table[("GET", "/api/runner/preflight")]({})
            self.assertEqual(preflight["describe"]["profile_id"], "performance")
            self.assertEqual(preflight["warnings"], [{"text": "Мало свободной памяти.", "source": "config"}])
            self.assertIsNone(preflight["refusal"])
            self.assertEqual(table[("POST", "/api/runner/play")]({})["preview"], True)
            self.assertIsNone(runner.last_run(self.ctx))
            self.assertFalse(runner.is_running())
            self.assertIsNone(runner.busy_kind())
            with self.assertRaises(common.ApiError):
                table[("POST", "/api/runner/open-log")]({})
        finally:
            runner.SUP = saved

    def test_busy_kind_says_what_runs(self):
        """busy_kind(): what common.Context.require_no_game words its refusal by (a shader preparation is not
        "the game")."""
        class Process:
            def poll(self):
                return None

        saved = runner.SUP
        runner.SUP = self.sup
        try:
            for kind in ("prepare", "play"):
                self.sup.run, self.sup.process = runner.RunState(core, kind, ["powershell"]), Process()
                self.assertTrue(runner.is_running())
                self.assertEqual(runner.busy_kind(), kind)
            self.sup.run.finish(0)
            self.assertFalse(runner.is_running())
            self.assertIsNone(runner.busy_kind())
            self.ctx.modules["runner"] = runner
            self.sup.run, self.sup.process = runner.RunState(core, "prepare", ["powershell"]), Process()
            with self.assertRaises(common.ApiError) as refused:
                self.ctx.require_no_game("clear the cache")
            self.assertIn("Shader preparation", refused.exception.message)
        finally:
            self.sup.run, self.sup.process = None, None
            self.ctx.modules.pop("runner", None)
            runner.SUP = saved


if __name__ == "__main__":
    unittest.main(verbosity=1)
