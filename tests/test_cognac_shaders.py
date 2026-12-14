#!/usr/bin/env python3
"""The Cognac Launcher's Shader Center backend (launcher/cognac/backend/shaders.py, package SC-L2).

    python -I tests/test_cognac_shaders.py

Everything runs on small trees in the temp folder with a settings folder of its own; the other backend modules
(config, hardware, runner, maintenance) are stand-ins written here, and the runtime's status files are the
hand-written fixtures of tests/fixtures/shader_center (the shapes the runtime packages SC-1, SC-6, SC-7, SC-8 and SC-9
write). Nothing is started: a job's "process" is a stand-in that prints lines, nothing of the user's settings, caches
or games is read or written, nothing goes to the internet.

Covered: the overview's numbers are the files' numbers (plan sums over the kinds and the derived pipelines, the
translation, the build, the integrity check, the library's envelope, the parts' sizes, the drawn list, the Tools
page's scan); every missing part says why and a bad status file is never renamed; the gate's numbers, and None (never
0) without a plan; stale detection for each reason (driver, runtime, profile, settings) and none for what is unknown;
the governor's decisions on synthetic sample sequences (commit, RAM, GPU temperature, both drives, cancel); the
control file's contents for pause, resume, jobs and cancel, the drain before the runner is stopped, and a play start
that is never stopped; the refusals during a game and a preparation; confirm required for repair and prune; preview
mode answers would_run; the 503 while play_command has no cache_action (and no mode, no ray_tracing); a cache action's
job and its result; the session opened, updated, closed (done, interrupted) and the control file reset afterwards; the
run comparison keeps SC-8's pipeline fields.
"""
from __future__ import annotations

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
BACKEND = os.path.join(REPO, "launcher", "cognac", "backend")
FIXTURES = os.path.join(REPO, "tests", "fixtures", "shader_center")


def _load(name: str, path: str):
    import importlib.util
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


common = sys.modules.get("cognac_common") or _load("cognac_common", os.path.join(BACKEND, "common.py"))
m = common.load_by_path("cognac_shaders", os.path.join(BACKEND, "shaders.py"))
ApiError = common.ApiError


def fixture(name: str) -> dict:
    with open(os.path.join(FIXTURES, name + ".json"), encoding="utf-8") as f:
        return json.load(f)


def write(path: str, data, mtime: float | None = None) -> str:
    os.makedirs(os.path.dirname(path), exist_ok=True)
    if isinstance(data, (dict, list)):
        data = json.dumps(data).encode("utf-8")
    elif isinstance(data, str):
        data = data.encode("utf-8")
    with open(path, "wb") as f:
        f.write(data)
    if mtime is not None:
        os.utime(path, (mtime, mtime))
    return path


class CoreView:
    """The real core with some of its folders and its process functions replaced (tests never touch the user's)."""

    def __init__(self, real, **override):
        self._real = real
        self.__dict__.update(override)

    def __getattr__(self, name):
        return getattr(self._real, name)


class FakeProcess:
    """What core.spawn gives run_process: stdout lines (bytes) and an exit code."""

    def __init__(self, lines: list[str], code: int = 0):
        self.stdout = [(line + "\r\n").encode("utf-8") for line in lines]
        self.code = code

    def wait(self):
        return self.code

    def poll(self):
        return self.code


class FakeRunner:
    """runner.py's contract: busy_kind, is_running, state(ctx)["run"], history, and its play/stop routes."""

    def __init__(self):
        self.kind = None
        self.stage = None
        self.started_at = time.time()
        self.command = ["powershell", "-File", "play-d3d12.ps1", "-SeriesS", "-PrepareOnly"]
        self.plays: list = []
        self.stops = 0
        self.entries: list = []
        self.preview = True
        self.last = {}

    def busy_kind(self):
        return self.kind

    def is_running(self):
        return self.kind is not None

    def state(self, ctx):
        run = {"busy": self.kind is not None, "kind": self.kind or self.last.get("kind"), "stage": self.stage,
               "started_at": self.started_at, "command": list(self.command)}
        if self.kind is None:
            run.update(self.last)
        return {"run": run}

    def history(self, ctx):
        return list(self.entries)

    def routes(self, ctx):
        return {("POST", "/api/runner/play"): self.play, ("POST", "/api/runner/stop"): self.stop}

    def play(self, body):
        self.plays.append(dict(body))
        command = list(self.command)
        if body.get("mode") == "full":
            command += ["-Precompile", "full"]
        if self.preview:
            return {"preview": True, "would_run": command, "kind": "prepare"}
        self.kind, self.stage, self.started_at, self.command = "prepare", "check", time.time(), command
        return {"started": True, "kind": "prepare", "run": {"started_at": self.started_at, "command": command}}

    def stop(self, body):
        self.stops += 1
        self.last = {"kind": self.kind, "stop": {"how": "before-game"}, "fine": False, "ended_at": time.time()}
        self.kind, self.stage = None, None
        return {"stopping": True}


def make_config(cache_action: bool = True, keywords: tuple = (), describe: dict | None = None, argv_extra=(),
                refuse_prepare: bool = False):
    """A config.py stand-in whose play_command takes exactly the keywords named (and cache_action when asked);
    with refuse_prepare it refuses a -PrepareOnly command as Quick launch does (SC-L4). A play command adds the
    words of a run that config adds (-NoPrecompile, -Measure)."""
    look = {"console": "series-s", "ray_tracing": False, "build": "diag", "profile_id": "rtx3060",
            "profile_name": "RTX 3060"}
    look.update(describe or {})
    config = types.SimpleNamespace(calls=[], extra=list(argv_extra))

    def build(ctx, prepare_only=False, **kw):
        config.calls.append(dict(kw, prepare_only=prepare_only))
        if prepare_only and refuse_prepare:
            raise ApiError("A quick start does not prepare shaders: choose another launch mode.", status=409)
        argv = ["powershell", "-NoProfile", "-File", "play-d3d12.ps1", "-Game", "G:\\game",
                "-SeriesS" if config.look["console"] == "series-s" else "-SeriesX"] + config.extra
        if prepare_only:
            argv.append("-PrepareOnly")
        else:
            argv += ["-NoPrecompile", "-Measure"]
        if kw.get("cache_action"):
            argv += ["-CacheAction", kw["cache_action"]]
        if kw.get("mode"):
            argv += ["-Precompile", {"precompile": "used", "full": "full"}[kw["mode"]]]
        return argv

    names = (["cache_action"] if cache_action else []) + list(keywords)
    params = "".join(f", {name}=None" for name in names)
    scope = {"build": build}
    exec(f"def play_command(ctx, prepare_only=False{params}):\n"
         f"    kw = {{{', '.join(repr(n) + ': ' + n for n in names)}}}\n"
         f"    return build(ctx, prepare_only, **{{k: v for k, v in kw.items() if v is not None}})\n", scope)
    config.play_command = scope["play_command"]
    config.look = look
    config.describe = lambda ctx: dict(config.look)
    return config


def make_hardware(driver: str = "610.88", sample: dict | None = None):
    facts = {"nvidia": {"index": 0, "name": "NVIDIA GeForce RTX 3060", "driver": driver, "memory_mb": 12288},
             "gpus": [{"name": "NVIDIA GeForce RTX 3060", "driver": "32.0.16.1088", "vendor": "nvidia"}]}
    hardware = types.SimpleNamespace(facts_value=facts, sample=sample)
    hardware.facts = lambda ctx: hardware.facts_value
    hardware.state = lambda ctx: {"facts": hardware.facts_value}
    hardware.latest = lambda: hardware.sample
    return hardware


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="cognac-shaders-")
        self.repo = os.path.join(self.tmp, "repo")
        self.local = os.path.join(self.tmp, "local")
        os.makedirs(self.repo)
        self.spawned: list = []
        self.next_process = FakeProcess([], 0)
        self.on_spawn = None
        real = common.load_core()
        self.core = CoreView(real, local_data_dir=lambda: self.local, game_running=lambda *a, **k: False,
                             spawn=self.spawn)
        self.ctx = self.make_ctx(can_run=False)
        self.runner = FakeRunner()
        self.config = make_config()
        self.hardware = make_hardware()
        self.ctx.modules.update(runner=self.runner, config=self.config, hardware=self.hardware)
        self.cache = self.ctx.core.cache_dir(self.ctx.settings())
        self.status = os.path.join(self.cache, "status")
        self.events: list = []
        real_publish = self.ctx.bus.publish
        self.ctx.bus.publish = lambda topic, data=None: (self.events.append((topic, data)),
                                                          real_publish(topic, data))[1]

    def spawn(self, command, cwd=None):
        self.spawned.append(list(command))
        if self.on_spawn is not None:
            self.on_spawn(command)
        return self.next_process

    def make_ctx(self, can_run: bool):
        return common.Context(repo=self.repo, settings_dir=os.path.join(self.tmp, "settings"), can_run=can_run,
                              core=self.core)

    def tearDown(self):
        m.stop(self.ctx)
        m._st(self.ctx).stopping.set()
        shutil.rmtree(self.tmp, ignore_errors=True)

    # ---- the runtime's files

    def put(self, name: str, data: dict | None = None, **changes) -> dict:
        data = dict(data if data is not None else fixture(name))
        data.update(changes)
        write(os.path.join(self.status, name + ".json"), data)
        return data

    def put_all(self) -> None:
        for name in ("shaders", "plan", "warm", "check"):
            self.put(name)

    def live_warm(self, **changes) -> dict:
        return self.put("warm", None, pid=os.getpid(), updated_unix=time.time(), **changes)

    def exe(self, size: int = 4096, mtime: float = 1796000000) -> dict:
        write(os.path.join(self.repo, "d3d12", "target", "diag", "leonida.exe"), b"x" * size, mtime=mtime)
        return {"size": size, "mtime": mtime}

    def control_file(self) -> dict | None:
        try:
            with open(os.path.join(self.status, "warm-control.json"), encoding="utf-8") as f:
                return json.load(f)
        except FileNotFoundError:
            return None


# ---------------------------------------------------------------- the overview and the gate

class OverviewTest(Base):
    def test_the_overview_numbers_are_the_files_numbers(self):
        self.put_all()
        warm = self.live_warm()
        write(os.path.join(self.cache, "pipelines", "host-pipelines.bin"), b"L" * 3000)
        write(os.path.join(self.cache, "pipelines", "host-pipelines.meta.json"),
              {"bytes": 3000, "blake3": "00" * 32, "driver": "610.88", "adapter": "10de:2504", "sdk": 615})
        parts = os.path.join(self.cache, "pipelines", "warm-parts")
        write(os.path.join(parts, "a1.bin"), b"p" * 100)
        write(os.path.join(parts, "a2.bin"), b"p" * 50)
        write(os.path.join(parts, "a3.bin.tmp"), b"p" * 999)
        write(os.path.join(parts, "session-77-1.bin"), b"s" * 30)
        write(os.path.join(self.cache, "pipelines", "early-pipelines.txt"),
              "00aa 12\n00bb 3\n00aa 15\n\n00cc\n")
        write(os.path.join(self.ctx.settings_dir, "maintenance.json"),
              {"cache": {"folder": self.cache, "at": 1796000500, "parts": {"shaders": {"bytes": 777, "files": 7}},
                         "dxcache": {"folder": "x", "exists": True, "bytes": 999, "files": 3}}})
        view = m.overview(self.ctx)
        self.assertTrue(view["available"])
        self.assertEqual(view["plan"], fixture("plan"))
        plan = view["plan_summary"]
        self.assertEqual((plan["recorded"], plan["needed"], plan["ready"], plan["todo"]), (985, 508, 465, 37))
        self.assertEqual((plan["refused"], plan["crashed"], plan["unlisted"], plan["no_translation"]), (2, 2, 1, 1))
        self.assertEqual(plan["percent"], 91.5)
        self.assertEqual((plan["left_s"], plan["left_basis"], plan["driver"]), (74, "warm-times", "610.88"))
        shaders = view["shaders_summary"]
        self.assertEqual((shaders["total"], shaders["looked"], shaders["cached"], shaders["failed"]),
                         (1200, 1200, 1120, 30))
        self.assertEqual(shaders["percent"], 100.0)
        self.assertFalse(shaders["active"])
        w = view["warm_summary"]
        self.assertEqual((w["done"], w["made"], w["todo"], w["percent"]), (21, 20, 37, 56.7))
        self.assertTrue(w["active"])
        self.assertEqual(w["processes"], warm["processes"])
        check = view["check_summary"]
        self.assertEqual((check["files"], check["ok"], check["damaged"], check["outdated"], check["torn_bytes"]),
                         (1161, 1149, 2, 10, 512))
        self.assertIsNone(check["deep"])
        library = view["library"]
        self.assertEqual((library["driver"], library["bytes"], library["file_bytes"], library["matches"]),
                         ("610.88", 3000, 3000, True))
        sizes = view["sizes"]
        self.assertEqual(sizes["parts"], {"files": 2, "bytes": 150})
        self.assertEqual(sizes["session_parts"], {"files": 1, "bytes": 30})
        self.assertEqual(sizes["library"], {"files": 1, "bytes": 3000})
        self.assertEqual(sizes["lists"], {"created": 985, "drawn": 3})
        self.assertEqual(sizes["translations"], {"bytes": 777, "files": 7})
        self.assertEqual(sizes["dxcache"], {"bytes": 999, "files": 3})
        self.assertEqual(sizes["scanned_unix"], 1796000500)
        self.assertNotIn("sizes", view["why_of"])
        self.assertIsNotNone(view["resources"]["cache_disk"]["free_mb"])
        self.assertEqual(view["identity"]["now"]["driver"], "610.88")
        self.assertEqual(view["identity"]["plan"]["driver"], "610.88")
        json.dumps(view)

    def test_every_missing_part_says_why(self):
        view = m.overview(self.ctx)
        self.assertFalse(view["available"])
        self.assertRegex(view["why"], "[a-z]{3}")
        for part in ("shaders", "plan", "warm", "check", "library", "sizes", "parts", "session_parts", "drawn"):
            self.assertRegex(view["why_of"].get(part, ""), "[a-z]{3}", part)
        for part in ("plan", "warm", "shaders", "check", "library", "plan_summary", "warm_summary"):
            self.assertIsNone(view[part], part)
        sizes = view["sizes"]
        for part in ("translations", "library", "parts", "session_parts", "dxcache"):
            self.assertIsNone(sizes[part], part)
        self.assertIsNone(sizes["lists"]["drawn"])
        # Every size that is None has its reason (translations and the driver cache under "sizes").
        reasons = {"translations": "sizes", "dxcache": "sizes", "library": "library", "parts": "parts",
                   "session_parts": "session_parts"}
        for part, reason in reasons.items():
            self.assertIn(reason, view["why_of"], part)
        # An empty warm-parts folder is a measured 0, not a missing number.
        os.makedirs(os.path.join(self.cache, "pipelines", "warm-parts"))
        view = m.overview(self.ctx)
        self.assertEqual(view["sizes"]["parts"], {"files": 0, "bytes": 0})
        self.assertNotIn("parts", view["why_of"])
        self.assertEqual(view["stale"], [])
        json.dumps(view)

    def test_a_library_file_gone_with_its_envelope_left_says_why(self):
        write(os.path.join(self.cache, "pipelines", "host-pipelines.meta.json"),
              {"bytes": 3000, "driver": "610.88", "adapter": "10de:2504", "sdk": 615})
        view = m.overview(self.ctx)
        self.assertIsNone(view["sizes"]["library"])
        self.assertIsNone(view["library"]["file_bytes"])
        self.assertEqual(view["why_of"]["library"], m.LIBRARY_FILE_WHY)

    def test_a_scan_without_the_driver_cache_says_why(self):
        scan = {"folder": self.cache, "at": 1796000500, "parts": {"shaders": {"bytes": 777, "files": 7}},
                "dxcache": {"folder": "x", "exists": False, "bytes": 0, "files": 0}}
        write(os.path.join(self.ctx.settings_dir, "maintenance.json"), {"cache": scan})
        view = m.overview(self.ctx)
        self.assertEqual(view["sizes"]["translations"], {"bytes": 777, "files": 7})
        self.assertIsNone(view["sizes"]["dxcache"])
        self.assertNotIn("sizes", view["why_of"])
        self.assertEqual(view["why_of"]["dxcache"], m.DXCACHE_NONE_WHY)
        del scan["dxcache"]                             # a scan that did not measure the driver cache
        write(os.path.join(self.ctx.settings_dir, "maintenance.json"), {"cache": scan})
        view = m.overview(self.ctx)
        self.assertIsNone(view["sizes"]["dxcache"])
        self.assertEqual(view["why_of"]["dxcache"], m.DXCACHE_UNMEASURED_WHY)

    def test_a_bad_status_file_says_why_and_is_left_as_it_is(self):
        path = write(os.path.join(self.status, "plan.json"), "{ not json")
        big = write(os.path.join(self.status, "check.json"), "{" + " " * (70 * 1024) + "}")
        view = m.overview(self.ctx)
        self.assertIsNone(view["plan"])
        self.assertIn("plan.json", view["why_of"]["plan"])
        self.assertIn("64", view["why_of"]["check"])
        self.assertTrue(os.path.isfile(path) and os.path.isfile(big))
        self.assertFalse(os.path.exists(path + ".corrupt"))
        self.assertIsNone(m.gate(self.ctx)["needed"])

    def test_a_scan_of_another_data_folder_is_not_used(self):
        write(os.path.join(self.ctx.settings_dir, "maintenance.json"),
              {"cache": {"folder": os.path.join(self.tmp, "elsewhere"),
                         "parts": {"shaders": {"bytes": 1, "files": 1}}}})
        view = m.overview(self.ctx)
        self.assertIsNone(view["sizes"]["translations"])
        self.assertIn("sizes", view["why_of"])

    def test_state_is_cheap_and_has_its_shape(self):
        state = m.state(self.ctx)
        self.assertEqual({"available", "why", "plan_summary", "warm_summary", "shaders_summary", "check_summary",
                          "stale", "governor"}, set(state))
        self.assertFalse(state["available"])
        self.put_all()
        state = m.state(self.ctx)
        self.assertTrue(state["available"])
        self.assertEqual(state["plan_summary"]["needed"], 508)
        json.dumps(state)
        bare = common.Context(repo=self.repo, settings_dir=os.path.join(self.tmp, "bare"), can_run=False,
                              core=self.core)       # a folder of its own, no other module loaded at all
        self.assertFalse(m.state(bare)["available"])
        self.assertIsNone(m.gate(bare)["needed"])


class GateTest(Base):
    def setUp(self):
        super().setUp()
        exe = self.exe()
        self.plan = self.put("plan", None, exe=exe)

    def test_the_gate_numbers(self):
        gate = m.gate(self.ctx)
        self.assertLessEqual(set(m.GATE_KEYS), set(gate))
        self.assertEqual((gate["ready"], gate["needed"], gate["percent"], gate["checked_unix"]),
                         (465, 508, 91.5, 1796000200))
        self.assertEqual(gate["profile"], {"console": "series-s", "ray_tracing": False})
        self.assertEqual(gate["stale"], [])

    def test_no_plan_no_number(self):
        with_plan = set(m.gate(self.ctx))
        os.remove(os.path.join(self.status, "plan.json"))
        gate = m.gate(self.ctx)
        for key in ("ready", "needed", "percent", "checked_unix", "profile", "todo", "set"):
            self.assertIsNone(gate[key], key)
        self.assertEqual(gate["stale"], [])
        self.assertEqual(set(gate), with_plan, "the gate has one shape with and without a plan")

    def test_stale_driver(self):
        self.hardware.facts_value["nvidia"]["driver"] = "611.02"
        self.assertEqual(m.gate(self.ctx)["stale"], ["driver"])

    def test_windows_driver_numbers_compare_as_nvidia_numbers(self):
        self.hardware.facts_value["nvidia"] = None
        self.assertEqual(m.gate(self.ctx)["stale"], [])     # 32.0.16.1088 is 610.88
        self.hardware.facts_value["gpus"][0]["driver"] = "32.0.16.1102"
        self.assertEqual(m.gate(self.ctx)["stale"], ["driver"])

    def test_stale_runtime(self):
        self.exe(size=4097)
        self.assertEqual(m.gate(self.ctx)["stale"], ["runtime"])
        self.exe(size=4096, mtime=1796000000 + 60)
        self.assertEqual(m.gate(self.ctx)["stale"], ["runtime"])

    def test_stale_profile(self):
        self.config.look["console"] = "series-x"
        self.assertEqual(m.gate(self.ctx)["stale"], ["profile"])
        self.config.look.update(console="series-s", ray_tracing=True)
        self.assertEqual(m.gate(self.ctx)["stale"], ["profile"])

    def test_stale_settings(self):
        self.assertEqual(m.gate(self.ctx)["stale"], [])     # no command noted for this plan: not called stale
        argv = self.config.play_command(self.ctx, prepare_only=True)
        m.remember_command(self.ctx, argv, self.plan["at"] - 30, "plan")
        m._st(self.ctx).argv = (0.0, None)
        self.assertEqual(m.gate(self.ctx)["stale"], [])
        self.config.extra = ["-FpsCap", "60"]
        m._st(self.ctx).argv = (0.0, None)
        self.assertEqual(m.gate(self.ctx)["stale"], ["settings"])
        # The words of a start that change no pipeline do not count.
        self.config.extra = ["-NoPrecompile", "-Measure", "-WarmJobs", "4"]
        m._st(self.ctx).argv = (0.0, None)
        self.assertEqual(m.gate(self.ctx)["stale"], [])

    def test_stale_settings_in_quick_launch(self):
        # Quick launch: config refuses a -PrepareOnly command (SC-L4); the play command is compared instead.
        quick = make_config(refuse_prepare=True)
        self.ctx.modules["config"] = quick
        with self.assertRaises(ApiError):
            quick.play_command(self.ctx, prepare_only=True)
        planned = make_config().play_command(self.ctx, prepare_only=True, cache_action="plan")
        m.remember_command(self.ctx, planned, self.plan["at"] - 30, "plan")
        m._st(self.ctx).argv = (0.0, None)
        self.assertIsNotNone(m.argv_hash_now(self.ctx))
        self.assertEqual(m.gate(self.ctx)["stale"], [])
        quick.extra = ["-FpsCap", "60"]
        m._st(self.ctx).argv = (0.0, None)
        self.assertEqual(m.gate(self.ctx)["stale"], ["settings"])

    def test_a_command_noted_after_the_plan_does_not_judge_it(self):
        m.remember_command(self.ctx, ["other", "command"], self.plan["at"] + 600, "prepare")
        self.assertEqual(m.gate(self.ctx)["stale"], [])

    def test_what_is_unknown_is_never_stale(self):
        for name in ("hardware", "config"):
            self.ctx.modules.pop(name)
        os.remove(os.path.join(self.repo, "d3d12", "target", "diag", "leonida.exe"))
        self.assertEqual(m.gate(self.ctx)["stale"], [])

    def test_all_four_at_once(self):
        m.remember_command(self.ctx, ["old"], self.plan["at"] - 1, "plan")
        self.hardware.facts_value["nvidia"]["driver"] = "611.02"
        self.exe(size=1)
        self.config.look["ray_tracing"] = True
        self.assertEqual(m.gate(self.ctx)["stale"], ["driver", "runtime", "profile", "settings"])


# ---------------------------------------------------------------- the governor (pure)

class GovernorTest(unittest.TestCase):
    PLENTY = {"commit_free_mb": 20000, "ram_free_mb": 8000, "gpu_temp_c": 60, "cache_free_mb": 200000,
              "dxcache_free_mb": 50000}

    def sample(self, **changes):
        out = dict(self.PLENTY)
        out.update(changes)
        return out

    def test_plenty_runs_with_the_choice(self):
        g = m.Governor(10)
        d = g.step(0, self.sample())
        self.assertEqual((d["request"], d["jobs"], d["state"], d["why"]), ("run", 10, "running", None))

    def test_unknown_measurements_change_nothing(self):
        g = m.Governor(10)
        d = g.step(0, {key: None for key in self.PLENTY})
        self.assertEqual((d["request"], d["jobs"]), ("run", 10))

    def test_commit_under_4_gb_fewer_processes_and_back_one_by_one(self):
        g = m.Governor(10)
        d = g.step(0, self.sample(commit_free_mb=3500))
        self.assertEqual((d["request"], d["jobs"], d["limited_by"], d["state"]), ("run", 1, "commit", "limited"))
        self.assertIn("1 processes instead of 10", d["why"])
        self.assertIn("3.4", d["why"])
        self.assertEqual(g.step(5, self.sample(commit_free_mb=4500))["jobs"], 1)    # between 4 and 5 GB: held
        self.assertEqual(g.step(11, self.sample(commit_free_mb=6000))["jobs"], 2)
        self.assertEqual(g.step(15, self.sample(commit_free_mb=6000))["jobs"], 2)
        self.assertEqual(g.step(21, self.sample(commit_free_mb=6000))["jobs"], 3)
        t = 21
        for _ in range(10):
            t += 10
            d = g.step(t, self.sample(commit_free_mb=6000))
        self.assertEqual((d["jobs"], d["limited_by"], d["why"]), (10, None, None))

    def test_commit_under_2_gb_for_10_s_pauses_and_resumes_above_4_gb_for_10_s(self):
        g = m.Governor(6)
        self.assertEqual(g.step(0, self.sample(commit_free_mb=1900))["request"], "run")
        self.assertEqual(g.step(9, self.sample(commit_free_mb=1900))["request"], "run")
        d = g.step(10, self.sample(commit_free_mb=1900))
        self.assertEqual((d["request"], d["state"], d["reasons"]), ("pause", "paused", ["commit"]))
        self.assertIn("more than 10 s", d["why"])
        self.assertEqual(g.step(12, self.sample(commit_free_mb=4100))["request"], "pause")
        self.assertEqual(g.step(21, self.sample(commit_free_mb=4100))["request"], "pause")
        self.assertEqual(g.step(22, self.sample(commit_free_mb=4100))["request"], "run")
        # a dip under 2 GB that does not last 10 s does not pause
        g = m.Governor(6)
        g.step(0, self.sample(commit_free_mb=1900))
        g.step(5, self.sample(commit_free_mb=3000))
        self.assertEqual(g.step(11, self.sample(commit_free_mb=1900))["request"], "run")

    def test_commit_under_1_2_gb_cancels_for_good(self):
        g = m.Governor(6)
        d = g.step(0, self.sample(commit_free_mb=1200))
        self.assertEqual((d["request"], d["state"]), ("cancel", "cancelling"))
        self.assertIn("stopped", d["why"])
        self.assertEqual(g.step(5, self.sample())["request"], "cancel")

    def test_low_ram_one_process_fewer_every_5_s(self):
        g = m.Governor(4)
        jobs = [g.step(t, self.sample(ram_free_mb=1200))["jobs"] for t in (0, 1, 5, 10, 15, 20)]
        self.assertEqual(jobs, [3, 3, 2, 1, 1, 1])
        d = g.step(21, self.sample(ram_free_mb=1200))
        self.assertEqual(d["limited_by"], "ram")
        self.assertIn('RAM', d["why"])
        self.assertEqual(g.step(23, self.sample(ram_free_mb=1700))["jobs"], 1)      # 1.5..2 GB: held
        jobs = [g.step(t, self.sample(ram_free_mb=3000))["jobs"] for t in (25, 30, 35, 40)]
        self.assertEqual(jobs, [2, 3, 4, 4])

    def test_hot_gpu_pauses_until_80(self):
        g = m.Governor(4)
        self.assertEqual(g.step(0, self.sample(gpu_temp_c=86))["request"], "run")
        d = g.step(1, self.sample(gpu_temp_c=87))
        self.assertEqual((d["request"], d["reasons"]), ("pause", ["gpu"]))
        self.assertIn("launcher's threshold", d["why"])
        self.assertEqual(g.step(2, self.sample(gpu_temp_c=81))["request"], "pause")
        self.assertEqual(g.step(3, self.sample(gpu_temp_c=80))["request"], "run")

    def test_drives(self):
        g = m.Governor(4)
        d = g.step(0, self.sample(cache_free_mb=2900))
        self.assertEqual((d["request"], d["reasons"]), ("pause", ["cache"]))
        self.assertIn('the cache drive', d["why"])
        self.assertEqual(g.step(5, self.sample(cache_free_mb=3100))["request"], "pause")
        self.assertEqual(g.step(15, self.sample(cache_free_mb=3100))["request"], "run")
        d = g.step(16, self.sample(dxcache_free_mb=5000))
        self.assertEqual((d["request"], d["reasons"]), ("pause", ["dxcache"]))
        self.assertIn('the driver cache', d["why"])
        d = g.step(17, self.sample(cache_free_mb=900))
        self.assertEqual(d["request"], "cancel")

    def test_a_new_choice_lowers_the_count(self):
        g = m.Governor(10)
        g.set_chosen(3)
        d = g.step(0, self.sample())
        self.assertEqual((d["jobs"], d["chosen"], d["limited_by"]), (3, 3, None))


# ---------------------------------------------------------------- control

class ControlTest(Base):
    def setUp(self):
        super().setUp()
        self.ctx.can_run = True

    def test_nothing_runs_nothing_is_asked(self):
        for request, jobs in (("pause", None), ("resume", None), ("cancel", None), ("jobs", 4)):
            with self.assertRaises(ApiError) as refused:
                m.control(self.ctx, request, jobs)
            self.assertEqual(refused.exception.status, 409, request)
            self.assertRegex(refused.exception.message, "[a-z]{3}")
        for request, jobs in (("nosuch", None), ("jobs", 0), ("jobs", 15), ("jobs", None)):
            with self.assertRaises(ApiError) as refused:
                m.control(self.ctx, request, jobs)
            self.assertEqual(refused.exception.status, 400, request)
        self.assertIsNone(self.control_file())

    def test_pause_resume_jobs_write_the_control_file(self):
        self.runner.kind, self.runner.stage = "prepare", "pipelines"
        self.live_warm()
        m.write_control(self.ctx, "run", jobs=6, until_unix=1796009999)
        answer = m.control(self.ctx, "pause")
        self.assertEqual(answer["written"], {"v": 1, "request": "pause", "jobs": 6, "until_unix": 1796009999})
        self.assertEqual(self.control_file(), answer["written"])
        m.control(self.ctx, "resume")
        self.assertEqual(self.control_file(), {"v": 1, "request": "run", "jobs": 6, "until_unix": 1796009999})
        m.control(self.ctx, "pause")
        m.control(self.ctx, "jobs", 3)
        self.assertEqual(self.control_file(), {"v": 1, "request": "pause", "jobs": 3, "until_unix": 1796009999})
        m.control(self.ctx, "resume")
        self.assertEqual(self.control_file(), {"v": 1, "request": "run", "jobs": 3, "until_unix": 1796009999})
        self.assertTrue(any(topic == "shaders" for topic, _data in self.events))

    def test_cancel_drains_then_stops_the_prepare_start(self):
        self.runner.kind, self.runner.stage = "prepare", "pipelines"
        self.live_warm()
        answer = m.control(self.ctx, "cancel")
        self.assertEqual(self.control_file()["request"], "cancel")
        self.assertEqual(answer["stopping"], "after-drain")
        time.sleep(0.8)
        self.assertEqual(self.runner.stops, 0, "the runner is stopped only once the drain ended")
        self.live_warm(state="cancelled")
        deadline = time.monotonic() + 5
        while self.runner.stops == 0 and time.monotonic() < deadline:
            time.sleep(0.1)
        self.assertEqual(self.runner.stops, 1)

    def test_a_cancel_is_never_undone(self):
        self.runner.kind, self.runner.stage = "prepare", "pipelines"
        self.live_warm()
        m.write_control(self.ctx, "run", jobs=6)
        m.control(self.ctx, "cancel")
        written = self.control_file()
        self.assertEqual(written["request"], "cancel")
        for request, jobs in (("pause", None), ("resume", None), ("jobs", 3)):
            with self.assertRaises(ApiError) as refused:
                m.control(self.ctx, request, jobs)
            self.assertEqual(refused.exception.status, 409, request)
            self.assertEqual(refused.exception.message, m.CANCEL_PENDING)
        self.assertEqual(self.control_file(), written)
        drain = m._st(self.ctx).drain
        m.control(self.ctx, "cancel")               # asked again: the same drain, no second thread
        self.assertIs(m._st(self.ctx).drain, drain)
        self.assertEqual(self.control_file()["request"], "cancel")
        self.assertEqual(self.runner.stops, 0)

    def test_a_cancel_in_the_file_is_never_undone_either(self):
        self.runner.kind, self.runner.stage = "play", "pipelines"
        self.live_warm()
        m.write_control(self.ctx, "cancel", jobs=4)     # asked before this launcher (re)started
        for request, jobs in (("pause", None), ("resume", None), ("jobs", 2)):
            with self.assertRaises(ApiError) as refused:
                m.control(self.ctx, request, jobs)
            self.assertEqual(refused.exception.status, 409, request)
        self.assertEqual(self.control_file(), {"v": 1, "request": "cancel", "jobs": 4})

    def test_a_cancel_is_marked_before_it_is_written_and_unmarked_when_it_is_not(self):
        self.runner.kind, self.runner.stage = "prepare", "pipelines"
        self.live_warm()
        st = m._st(self.ctx)
        seen = []
        real_write = m.write_control

        def write_control(ctx, request, *args, **kwargs):
            seen.append((request, st.cancelling))
            return real_write(ctx, request, *args, **kwargs)

        real_file = common.write_json_file

        def refused(path, data):
            raise PermissionError(13, "in use", path)

        m.write_control = write_control
        try:
            common.write_json_file = refused
            with self.assertRaises(OSError):
                m.control(self.ctx, "cancel")
            self.assertFalse(st.cancelling, "nothing was asked: the governor goes on")
            common.write_json_file = real_file
            m.control(self.ctx, "cancel")
        finally:
            m.write_control, common.write_json_file = real_write, real_file
        self.assertEqual(seen, [("cancel", True), ("cancel", True)])
        self.assertTrue(st.cancelling)
        self.assertEqual(self.control_file()["request"], "cancel")

    def test_cancel_waits_no_longer_than_its_limit(self):
        self.runner.kind, self.runner.stage = "prepare", "pipelines"
        self.live_warm()
        saved = m.CANCEL_WAIT_S
        m.CANCEL_WAIT_S = 0.3
        try:
            m.control(self.ctx, "cancel")
            deadline = time.monotonic() + 5
            while self.runner.stops == 0 and time.monotonic() < deadline:
                self.live_warm()            # a warm that never drains
                time.sleep(0.1)
        finally:
            m.CANCEL_WAIT_S = saved
        self.assertEqual(self.runner.stops, 1)

    def test_a_play_start_is_never_stopped(self):
        self.runner.kind, self.runner.stage = "play", "pipelines"
        self.live_warm()
        answer = m.control(self.ctx, "cancel")
        self.assertIsNone(answer["stopping"])
        self.assertEqual(self.control_file()["request"], "cancel")
        time.sleep(0.3)
        self.assertEqual(self.runner.stops, 0)

    def test_a_play_start_without_a_live_warm_cannot_be_asked(self):
        self.runner.kind, self.runner.stage = "play", "pipelines"
        for request, jobs in (("pause", None), ("cancel", None), ("jobs", 2)):
            with self.assertRaises(ApiError) as refused:
                m.control(self.ctx, request, jobs)
            self.assertEqual(refused.exception.status, 503, request)
        self.assertIsNone(self.control_file())

    def test_a_play_start_running_the_game_is_no_preparation(self):
        self.runner.kind, self.runner.stage = "play", "run"
        with self.assertRaises(ApiError) as refused:
            m.control(self.ctx, "cancel")
        self.assertEqual(refused.exception.status, 409)

    def test_translation_is_not_paused_but_can_be_stopped(self):
        self.runner.kind, self.runner.stage = "prepare", "shaders"
        with self.assertRaises(ApiError) as refused:
            m.control(self.ctx, "pause")
        self.assertEqual(refused.exception.status, 409)
        self.assertIn('Shader translation', refused.exception.message)
        answer = m.control(self.ctx, "cancel")
        self.assertEqual(answer["stopping"], "now")
        self.assertEqual(self.runner.stops, 1)

    def test_routes(self):
        self.runner.kind, self.runner.stage = "prepare", "pipelines"
        self.live_warm()
        routes = m.routes(self.ctx)
        routes[("POST", "/api/shaders/jobs")]({"n": 5})
        self.assertEqual(self.control_file()["jobs"], 5)
        with self.assertRaises(ApiError) as refused:
            routes[("POST", "/api/shaders/jobs")]({})
        self.assertEqual(refused.exception.status, 400)
        routes[("POST", "/api/shaders/pause")]({})
        self.assertEqual(self.control_file()["request"], "pause")


# ---------------------------------------------------------------- refusals, confirm, preview, 503

class ActionTest(Base):
    def test_refused_during_a_game(self):
        self.runner.kind, self.runner.stage = "play", "run"
        routes = m.routes(self.ctx)
        for path, body in (("plan", {}), ("check", {"deep": True}), ("repair", {"confirm": True}),
                           ("prune", {"confirm": True}), ("prepare", {"mode": "precompile"})):
            with self.assertRaises(ApiError) as refused:
                routes[("POST", f"/api/shaders/{path}")](body)
            self.assertEqual(refused.exception.status, 409, path)
            self.assertIn("The game is running", refused.exception.message, path)
        self.assertEqual(self.runner.plays, [])

    def test_refused_during_a_preparation(self):
        self.runner.kind, self.runner.stage = "prepare", "pipelines"
        with self.assertRaises(ApiError) as refused:
            m.cache_action(self.ctx, "plan", {})
        self.assertEqual(refused.exception.status, 409)
        self.assertIn("preparation", refused.exception.message.lower())

    def test_refused_while_the_tools_page_sees_a_preparation(self):
        self.ctx.modules["maintenance"] = types.SimpleNamespace(
            preparation=lambda ctx: {"source": "lock", "why": "Shader preparation is running: the lock is held by process 7."})
        with self.assertRaises(ApiError) as refused:
            m.cache_action(self.ctx, "check", {})
        self.assertEqual(refused.exception.status, 409)
        self.assertIn("lock", refused.exception.message)

    def test_repair_and_prune_need_confirm(self):
        self.config = make_config(cache_action=False)
        self.ctx.modules["config"] = self.config
        for action in ("repair", "prune"):
            for body in ({}, {"confirm": False}, {"confirm": "yes"}):
                with self.assertRaises(ApiError) as refused:
                    m.cache_action(self.ctx, action, body)
                self.assertEqual(refused.exception.status, 400, action)

    def test_503_while_play_command_has_no_cache_action(self):
        self.ctx.modules["config"] = make_config(cache_action=False)
        routes = m.routes(self.ctx)
        for path, body in (("plan", {}), ("check", {}), ("check", {"deep": True}), ("repair", {"confirm": True}),
                           ("prune", {"confirm": True})):
            with self.assertRaises(ApiError) as refused:
                routes[("POST", f"/api/shaders/{path}")](body)
            self.assertEqual(refused.exception.status, 503, path)
            self.assertEqual(refused.exception.message, m.CACHE_ACTION_NOT_YET)
        self.ctx.modules.pop("config")
        with self.assertRaises(ApiError) as refused:
            m.cache_action(self.ctx, "plan", {})
        self.assertEqual(refused.exception.status, 503)

    def test_preview_mode_answers_would_run(self):
        routes = m.routes(self.ctx)
        for path, body, action in (("plan", {}, "plan"), ("check", {}, "check"),
                                   ("check", {"deep": True}, "deep-check"), ("repair", {"confirm": True}, "repair"),
                                   ("prune", {"confirm": True}, "prune")):
            answer = routes[("POST", f"/api/shaders/{path}")](body)
            self.assertTrue(answer["preview"], path)
            self.assertEqual(answer["would_run"][-2:], ["-CacheAction", action])
            self.assertIn("-PrepareOnly", answer["would_run"])
        self.assertEqual(self.spawned, [])
        self.assertEqual(self.ctx.jobs.list(), [])
        answer = routes[("POST", "/api/shaders/prepare")]({"mode": "precompile", "rt": False, "jobs": 4,
                                                           "until_minutes": 0})
        self.assertTrue(answer["preview"])
        self.assertIn("would_run", answer)
        self.assertEqual(self.runner.plays, [{"prepare_only": True}])
        self.assertIsNone(self.control_file(), "preview writes nothing")
        self.assertEqual(m._session(self.ctx), {})

    def test_prepare_checks_its_body(self):
        for body in ({"mode": "nosuch"}, {"jobs": 0}, {"jobs": 15}, {"priority": "high"}, {"until_minutes": -1},
                     {"rt": "maybe"}):
            with self.assertRaises(ApiError) as refused:
                m.prepare(self.ctx, body)
            self.assertEqual(refused.exception.status, 400, body)

    def test_full_and_rt_need_the_command_to_carry_them(self):
        with self.assertRaises(ApiError) as refused:
            m.prepare(self.ctx, {"mode": "full"})
        self.assertEqual(refused.exception.status, 503)
        self.assertIn("Full preparation", refused.exception.message)
        with self.assertRaises(ApiError) as refused:
            m.prepare(self.ctx, {"mode": "precompile", "rt": True})
        self.assertEqual(refused.exception.status, 503)
        self.assertIn("ray tracing", refused.exception.message)
        self.config.look["ray_tracing"] = True      # the profile is the ray-traced one already
        answer = m.prepare(self.ctx, {"mode": "precompile", "rt": True})
        self.assertTrue(answer["preview"])
        self.assertFalse(answer["rt"])
        self.assertTrue(answer["notes"])

    def test_what_the_command_takes_is_passed_to_the_runner(self):
        self.ctx.modules["config"] = make_config(keywords=("mode", "jobs", "priority", "until_minutes"))
        answer = m.prepare(self.ctx, {"mode": "full", "jobs": 6, "priority": "below-normal", "until_minutes": 60})
        self.assertEqual(self.runner.plays[-1], {"prepare_only": True, "mode": "full", "jobs": 6,
                                                  "priority": "below-normal", "until_minutes": 60})
        self.assertEqual(answer["mode"], "full")
        self.assertEqual(answer["notes"], [])

    def test_a_runner_that_drops_the_mode_is_said(self):
        self.ctx.modules["config"] = make_config(keywords=("mode",))
        self.runner.play = lambda body: (self.runner.plays.append(body),
                                         {"preview": True, "would_run": ["powershell", "-PrepareOnly"]})[1]
        answer = m.prepare(self.ctx, {"mode": "full", "priority": "idle"})
        self.assertEqual((answer["mode"], answer["asked_mode"]), ("precompile", "full"))
        self.assertEqual(len(answer["notes"]), 2)

    def test_the_running_mode_is_the_commands_both_ways(self):
        # A runner that builds its command from the saved launch mode runs a full preparation when precompile is asked.
        self.runner.play = lambda body: (self.runner.plays.append(body), {
            "preview": True, "would_run": ["powershell", "-PrepareOnly", "-Precompile", "full"]})[1]
        answer = m.prepare(self.ctx, {"mode": "precompile"})
        self.assertEqual((answer["mode"], answer["asked_mode"]), ("full", "precompile"))
        self.assertEqual(len(answer["notes"]), 1)
        self.assertIn("full preparation", answer["notes"][0])
        self.runner.play = lambda body: {"preview": True, "would_run": ["powershell", "-Precompile", "used"]}
        answer = m.prepare(self.ctx, {"mode": "precompile"})
        self.assertEqual((answer["mode"], answer["notes"]), ("precompile", []))


# ---------------------------------------------------------------- jobs (a stand-in process)

class JobTest(Base):
    def setUp(self):
        super().setUp()
        self.ctx.can_run = True

    def run_job(self, path: str, body: dict) -> dict:
        answer = m.routes(self.ctx)[("POST", f"/api/shaders/{path}")](body)
        self.assertIn("job", answer)
        job = self.ctx.jobs.wait(answer["job"], 10)
        self.assertNotEqual(job["state"], "running")
        return job

    def test_a_plan_job_reads_the_new_plan_and_notes_its_command(self):
        self.exe()
        plan = dict(fixture("plan"), exe={"size": 4096, "mtime": 1796000000})
        self.next_process = FakeProcess(["warm: planning", "plan: 465 of 508 ready, 37 to make",
                                         "@leonida stage=end verdict=prepared code=0"])
        self.on_spawn = lambda command: self.put("plan", plan, at=time.time())
        job = self.run_job("plan", {})
        self.assertEqual(job["state"], "done", job)
        self.assertEqual(job["result"]["plan"]["needed"], 508)
        self.assertIn("465 of 508", job["result"]["text"])
        self.assertIn("91.5", job["result"]["text"])
        self.assertEqual(self.spawned[0][-2:], ["-CacheAction", "plan"])
        lines = self.ctx.log_tail()["lines"]
        self.assertIn("plan: 465 of 508 ready, 37 to make", lines)
        self.assertFalse(any(line.startswith("@leonida") for line in lines))
        m._st(self.ctx).argv = (0.0, None)
        self.assertEqual(m.gate(self.ctx)["stale"], [])
        self.config.extra = ["-FpsCap", "30"]
        m._st(self.ctx).argv = (0.0, None)
        self.assertEqual(m.gate(self.ctx)["stale"], ["settings"])

    def test_a_plan_job_says_its_count_in_good_russian(self):
        for needed, ready, word in ((21, 20, "pipelines"), (508, 465, "pipelines"), (1, 1, "pipeline"),
                                    (11, 3, "pipelines"), (102, 100, "pipelines")):
            plan = {"v": 1, "at": time.time() + 1, "by_kind": {"vs_ps": {"needed": needed, "ready": ready}}}
            self.on_spawn = lambda command, plan=plan: self.put("plan", plan)
            job = self.run_job("plan", {})
            self.assertEqual(job["state"], "done", job)
            self.assertIn(f"Ready to play {m.number(ready)} of {m.number(needed)} {word} (", job["result"]["text"])

    def test_a_plan_job_whose_runtime_wrote_no_plan_says_so(self):
        self.next_process = FakeProcess(["done"])
        job = self.run_job("plan", {})
        self.assertEqual(job["state"], "done")
        self.assertIn("was not updated", job["result"]["text"])

    def test_a_check_job_counts_the_files(self):
        self.on_spawn = lambda command: self.put("check", None, at=time.time())
        job = self.run_job("check", {"deep": False})
        self.assertEqual(job["state"], "done", job)
        self.assertEqual(job["result"]["text"], "Checked 1,161 files: damaged 2, outdated 10.")
        self.assertEqual(self.spawned[0][-2:], ["-CacheAction", "check"])

    def test_a_failed_action_fails_its_job(self):
        self.next_process = FakeProcess(["warm.lock is held by 1234"], code=5)
        job = self.run_job("repair", {"confirm": True})
        self.assertEqual(job["state"], "failed")
        self.assertIn("code 5", job["error"])
        self.assertIn("warm.lock", job["error"])

    def test_a_second_cache_action_waits(self):
        release = threading.Event()

        class Slow(FakeProcess):
            @property
            def stdout(self):
                release.wait(5)
                return []

            @stdout.setter
            def stdout(self, value):
                pass

        self.next_process = Slow([])
        answer = m.cache_action(self.ctx, "check", {})
        try:
            with self.assertRaises(ApiError) as refused:
                m.cache_action(self.ctx, "plan", {})
            self.assertEqual(refused.exception.status, 409)
        finally:
            release.set()
            self.ctx.jobs.wait(answer["job"], 5)


# ---------------------------------------------------------------- the session and the watcher

class SessionTest(Base):
    def setUp(self):
        super().setUp()
        self.ctx.can_run = True
        self.runner.preview = False
        m._st(self.ctx).measure = lambda ctx: dict(GovernorTest.PLENTY)

    def test_a_prepare_writes_a_fresh_control_file_and_the_session(self):
        write(os.path.join(self.status, "warm-control.json"), {"v": 1, "request": "cancel", "until_unix": 5})
        answer = m.prepare(self.ctx, {"mode": "precompile", "jobs": 6, "until_minutes": 60})
        self.assertTrue(answer["started"])
        control = self.control_file()
        self.assertEqual((control["request"], control["jobs"]), ("run", 6))
        self.assertAlmostEqual(control["until_unix"], time.time() + 3600, delta=5)
        session = m._session(self.ctx)
        self.assertEqual((session["mode"], session["jobs"], session["until_minutes"], session["ended"]),
                         ("precompile", 6, 60, None))
        self.assertEqual(len(session["commands"]), 1)

    def test_the_watcher_follows_a_preparation_to_its_end(self):
        m.prepare(self.ctx, {"mode": "precompile", "jobs": 6})
        start = m._session(self.ctx)["started"]
        self.runner.stage = "pipelines"
        self.live_warm(started_unix=start + 1)
        m.tick(self.ctx)
        session = m._session(self.ctx)
        self.assertEqual(session["done"]["pipelines"], 21)
        self.assertEqual(session["totals"]["pipelines"], 37)
        self.assertEqual(m._st(self.ctx).view["state"], "running")
        self.assertEqual(self.control_file()["jobs"], 6, "the governor leaves the start's own choice")
        # Memory runs short: fewer processes, through the control file, said in the log and on the topic.
        m._st(self.ctx).measure = lambda ctx: dict(GovernorTest.PLENTY, commit_free_mb=3600)
        m.tick(self.ctx)
        self.assertEqual(self.control_file(), {"v": 1, "request": "run", "jobs": 1})
        self.assertTrue(any("1 processes instead of 6" in line for line in self.ctx.log_tail()["lines"]))
        shaders_events = [data for topic, data in self.events if topic == "shaders"]
        self.assertEqual(shaders_events[-1]["jobs_allowed"], 1)
        # The start ends: the session says how, the control file asks nothing of the next one.
        self.runner.kind, self.runner.stage = None, None
        self.put("warm", None, pid=os.getpid(), state="done", started_unix=start + 1, updated_unix=time.time())
        m.tick(self.ctx, now=time.time() + 60)
        session = m._session(self.ctx)
        self.assertEqual(session["ended_how"], "done")
        self.assertIsNotNone(session["ended"])
        self.assertEqual(self.control_file(), {"v": 1, "request": "run"})
        self.assertEqual(m._st(self.ctx).view["state"], "idle")

    def test_a_user_pause_is_kept_by_the_governor(self):
        m.prepare(self.ctx, {"mode": "precompile", "jobs": 4})
        self.runner.stage = "pipelines"
        self.live_warm(started_unix=time.time())
        m.tick(self.ctx)
        m.control(self.ctx, "pause")
        m.tick(self.ctx)
        self.assertEqual(self.control_file()["request"], "pause")
        m.control(self.ctx, "resume")
        m.tick(self.ctx)
        self.assertEqual(self.control_file()["request"], "run")

    def test_the_governor_cancels_a_prepare_by_a_drain(self):
        m.prepare(self.ctx, {"mode": "precompile", "jobs": 4})
        self.runner.stage = "pipelines"
        self.live_warm(started_unix=time.time())
        m.tick(self.ctx)
        m._st(self.ctx).measure = lambda ctx: dict(GovernorTest.PLENTY, commit_free_mb=1000)
        m.tick(self.ctx)
        self.assertEqual(self.control_file()["request"], "cancel")
        self.assertEqual(m._st(self.ctx).view["state"], "cancelling")
        self.assertTrue(any("stopped" in line for line in self.ctx.log_tail()["lines"]))

    def test_an_interrupted_session_is_closed_as_such(self):
        m._write_session(self.ctx, {"mode": "full", "started": time.time() - 600, "ended": None,
                                    "ended_how": None, "updated": time.time() - 300})
        write(os.path.join(self.status, "warm-control.json"), {"v": 1, "request": "pause", "jobs": 2})
        m.tick(self.ctx)
        session = m._session(self.ctx)
        self.assertEqual(session["ended_how"], "interrupted")
        self.assertEqual(self.control_file(), {"v": 1, "request": "run"}, "a leftover pause never reaches a start")

    def test_a_preview_launcher_writes_nothing_in_the_runtimes_folder(self):
        preview = self.make_ctx(can_run=False)
        preview.modules.update(runner=self.runner, config=self.config, hardware=self.hardware)
        leftover = {"v": 1, "request": "pause", "jobs": 2}
        path = write(os.path.join(self.status, "warm-control.json"), leftover, mtime=time.time() - 3600)
        before = os.stat(path).st_mtime_ns
        m.tick(preview)
        self.runner.kind, self.runner.stage = "prepare", "pipelines"    # (a runner seen busy by a preview)
        self.live_warm(started_unix=time.time())
        m._st(preview).measure = lambda ctx: dict(GovernorTest.PLENTY, commit_free_mb=3600)
        m.tick(preview)
        m.tick(preview)
        self.assertEqual(self.control_file(), leftover)
        self.assertEqual(os.stat(path).st_mtime_ns, before)
        m.stop(preview)

    def test_a_cancel_in_the_file_is_kept_by_the_governor(self):
        self.runner.kind, self.runner.stage = "play", "pipelines"
        self.live_warm(started_unix=time.time())
        m.tick(self.ctx)
        m.write_control(self.ctx, "cancel", jobs=4)     # (another launcher, or this one before a restart)
        m._st(self.ctx).measure = lambda ctx: dict(GovernorTest.PLENTY, commit_free_mb=3600)
        m.tick(self.ctx)
        m.tick(self.ctx)
        self.assertEqual(self.control_file(), {"v": 1, "request": "cancel", "jobs": 4})
        self.assertEqual(m._st(self.ctx).view["state"], "cancelling")

    def _cancelled_prepare(self) -> float:
        """A prepare start the user cancelled: drained, its runner stopped. Returns the session's start."""
        m.prepare(self.ctx, {"mode": "precompile", "jobs": 4})
        start = m._session(self.ctx)["started"]
        self.runner.stage = "pipelines"
        self.live_warm(started_unix=start + 1)
        m.tick(self.ctx)
        m.control(self.ctx, "cancel")
        self.put("warm", None, pid=os.getpid(), state="cancelled", started_unix=start + 1, updated_unix=time.time())
        deadline = time.monotonic() + 5
        while self.runner.stops == 0 and time.monotonic() < deadline:
            time.sleep(0.05)
        self.assertEqual(self.runner.stops, 1)
        return start

    def _play_start(self) -> None:
        self.runner.kind, self.runner.stage, self.runner.started_at = "play", "shaders", time.time()
        self.runner.command = ["powershell", "-File", "play-d3d12.ps1", "-SeriesS"]

    def test_a_cancel_never_reaches_a_play_start_begun_within_30_s(self):
        self._cancelled_prepare()
        m.tick(self.ctx)                                    # an idle second: the cancel is a leftover at once
        self.assertEqual(self.control_file(), {"v": 1, "request": "run"})
        time.sleep(0.02)
        self._play_start()                                  # the user clicks Play a few seconds later
        m.tick(self.ctx)
        self.assertEqual(self.control_file(), {"v": 1, "request": "run"})
        self.runner.stage = "pipelines"
        self.live_warm(started_unix=time.time())
        m.tick(self.ctx)
        self.assertEqual(self.control_file()["request"], "run")
        self.assertNotEqual(m._st(self.ctx).view["state"], "cancelling")
        self.assertFalse(m._st(self.ctx).cancelling)

    def test_a_play_start_resets_a_cancel_left_from_before_it_without_an_idle_second(self):
        m.write_control(self.ctx, "cancel", jobs=4)         # this launcher's own write, a moment ago
        time.sleep(0.02)
        self._play_start()
        m.tick(self.ctx)
        self.assertEqual(self.control_file(), {"v": 1, "request": "run"})
        # A cancel asked of this play start (after it began) is its own and is kept.
        self.runner.stage = "pipelines"
        self.live_warm(started_unix=time.time())
        m.tick(self.ctx)
        m.control(self.ctx, "cancel")
        m.tick(self.ctx)
        self.assertEqual(self.control_file()["request"], "cancel")

    def test_a_prepare_start_resets_a_pause_left_from_before_it(self):
        write(os.path.join(self.status, "warm-control.json"), {"v": 1, "request": "pause", "jobs": 2})
        time.sleep(0.02)
        self.runner.kind, self.runner.stage, self.runner.started_at = "prepare", "shaders", time.time()
        m.tick(self.ctx)
        self.assertEqual(self.control_file(), {"v": 1, "request": "run"})

    def test_a_pause_left_by_a_prepare_is_reset_once_it_ended(self):
        m.prepare(self.ctx, {"mode": "precompile", "jobs": 4})
        self.runner.stage = "pipelines"
        self.live_warm(started_unix=time.time())
        m.tick(self.ctx)
        m.control(self.ctx, "pause")
        self.runner.kind, self.runner.stage = None, None
        self.put("warm", None, pid=os.getpid(), state="done", started_unix=time.time(), updated_unix=time.time())
        m.tick(self.ctx)                                    # within 30 s of the pause: still reset
        self.assertEqual(self.control_file(), {"v": 1, "request": "run"})

    def test_the_watchers_reset_yields_to_a_newer_write(self):
        m.write_control(self.ctx, "cancel", jobs=4)
        st = m._st(self.ctx)
        m._reset_control(self.ctx, since=st.writes - 1)     # written after the watcher looked at the runner
        self.assertEqual(self.control_file(), {"v": 1, "request": "cancel", "jobs": 4})
        m._reset_control(self.ctx, since=st.writes)
        self.assertEqual(self.control_file(), {"v": 1, "request": "run"})

    def test_prepares_own_run_is_kept_for_its_start(self):
        m.write_control(self.ctx, "run", jobs=4, until_unix=time.time() + 600)
        m.tick(self.ctx)                                    # (the runner is not busy yet)
        self.assertEqual(self.control_file()["jobs"], 4)

    def test_a_cancel_asked_while_the_governor_measures_is_kept(self):
        m.prepare(self.ctx, {"mode": "precompile", "jobs": 6})
        start = m._session(self.ctx)["started"]
        self.runner.stage = "pipelines"
        self.live_warm(started_unix=start + 1)
        m.tick(self.ctx)

        def measure(ctx):
            m.control(ctx, "cancel")                        # the page's cancel lands while the governor measures
            return dict(GovernorTest.PLENTY, commit_free_mb=3600)

        m._st(self.ctx).measure = measure
        m.tick(self.ctx)
        self.assertEqual(self.control_file(), {"v": 1, "request": "cancel", "jobs": 6})
        self.assertTrue(m._st(self.ctx).cancelling)
        self.assertEqual(m._st(self.ctx).view["state"], "cancelling")

    def test_a_prepares_process_count_never_reaches_the_next_play_start(self):
        self._cancelled_prepare()
        m.tick(self.ctx)
        self._play_start()
        m.tick(self.ctx)
        self.assertIsNone(m._st(self.ctx).user_jobs)
        self.runner.stage = "pipelines"
        self.live_warm(started_unix=time.time())
        m.tick(self.ctx)
        m._st(self.ctx).measure = lambda ctx: dict(GovernorTest.PLENTY, commit_free_mb=3600)
        m.tick(self.ctx)                                    # memory runs short: one process
        self.assertEqual(self.control_file(), {"v": 1, "request": "run", "jobs": 1})
        governor = m._st(self.ctx).governor
        m._st(self.ctx).measure = lambda ctx: dict(GovernorTest.PLENTY)
        later = time.time()
        for _step in range(60):                             # memory back: the start's own count, not the old 4
            later += 10
            self.put("warm", None, pid=os.getpid(), started_unix=later - 100, updated_unix=later)
            m.tick(self.ctx, now=later)
            if governor.commit_cap is None:
                break
        self.assertIsNone(governor.commit_cap)
        self.assertEqual(self.control_file(), {"v": 1, "request": "run"})

    def test_a_session_whose_warm_finished_meanwhile_is_done(self):
        started = time.time() - 600
        m._write_session(self.ctx, {"mode": "precompile", "started": started, "ended": None, "ended_how": None})
        self.put("warm", None, state="done-budget", started_unix=started + 5, updated_unix=started + 300)
        m.tick(self.ctx)
        self.assertEqual(m._session(self.ctx)["ended_how"], "done-budget")

    def test_a_preparation_started_elsewhere_opens_a_session(self):
        self.runner.kind, self.runner.stage = "prepare", "shaders"
        self.runner.command = self.runner.command + ["-Precompile", "full"]
        m.tick(self.ctx)
        session = m._session(self.ctx)
        self.assertEqual((session["mode"], session["ended"]), ("full", None))
        self.assertEqual(session["from"], "runner")

    def test_start_and_stop(self):
        m.start(self.ctx)
        self.assertIsNotNone(m._st(self.ctx).thread)
        m.stop(self.ctx)
        self.assertIsNone(m._st(self.ctx).thread)


# ---------------------------------------------------------------- the run comparison

class RunsTest(Base):
    def test_runs_keep_the_comparison_columns_and_sc8_fields(self):
        status = fixture("run-status")
        old = {"id": "r1", "kind": "play", "when": 1796000000, "profile_name": "RTX 3060", "console": "series-s",
               "describe": {"console": "series-s", "ray_tracing": False, "profile_name": "RTX 3060",
                            "fullscreen": True},
               "scene": {"fps_average": 25.0}, "pipelines": {"queued": 3, "made": 1093, "loaded": 823,
                                                             "waited_ms": 9000}}
        new = {"id": "r2", "kind": "play", "when": 1796001000, "profile_name": "RTX 3060", "console": "series-s",
               "describe": {"console": "series-s", "ray_tracing": False}, "scene": status["scene"],
               "pipelines": status["pipelines"], "phases": status["phases"],
               "memory_lows": {"commit_left_mb": 8000, "card_used_mb_most": 10240, "private_mb_most": 1},
               "prepared": {"mode": "precompile", "ready": 465, "needed": 508, "plan_at": 1796000200,
                            "driver": "610.88"}}
        self.runner.entries = [old, new]
        answer = m.runs(self.ctx, {})
        self.assertEqual(answer["count"], 2)
        first, second = answer["runs"]
        self.assertEqual((first["id"], second["id"]), ("r2", "r1"))
        self.assertEqual(first["pipelines"], status["pipelines"])
        self.assertEqual(first["pipelines"]["compiled"], 96)
        self.assertEqual(first["pipelines"]["library"]["state"], "loaded")
        self.assertEqual(first["scene"]["fps_1_percent_low"], 20.0)
        self.assertEqual(first["phases"], {"first_frame": 9000, "scene": 120000})
        self.assertEqual(first["memory_lows"], {"commit_left_mb": 8000, "card_used_mb_most": 10240})
        self.assertEqual(first["prepared"]["ready"], 465)
        self.assertNotIn("fullscreen", second["describe"])
        self.assertNotIn("compiled", second["pipelines"])
        self.assertEqual(m.runs(self.ctx, {"limit": "1"})["runs"][0]["id"], "r2")
        self.ctx.modules.pop("runner")
        self.assertEqual(m.runs(self.ctx, {})["runs"], [])

    def test_the_status_fixture_reads_as_the_core_reads_a_status(self):
        path = write(os.path.join(self.tmp, "run-status.json"), fixture("run-status"))
        status = self.ctx.core.read_status(path)
        self.assertIsInstance(status, dict)
        for key in ("from_parts", "compiled", "compiled_ms", "compiled_slow", "dropped_not_made", "library",
                    "session", "places_check", "queued", "made", "loaded", "waited_ms"):
            self.assertIn(key, status["pipelines"], key)


class FixtureTest(unittest.TestCase):
    """The hand-written fixtures hold together (the runtime packages match their shapes)."""

    def test_the_plan_adds_up(self):
        plan = fixture("plan")
        rows = list(plan["by_kind"].items()) + list(plan["families"].items()) + [("derived", plan["derived"])]
        for name, row in rows:
            self.assertEqual(row["needed"], sum(row[k] for k in ("ready", "todo", "refused", "crashed", "unlisted",
                                                                 "no_translation")), name)
        sums = m.plan_sums(plan)
        self.assertEqual(sums["ready"], plan["held"]["library_names"] + plan["held"]["part_names"])

    def test_the_translation_adds_up(self):
        s = fixture("shaders")
        self.assertEqual(s["unique"], s["hits"] + s["translated"] + s["failed"])
        for key in ("found", "hits", "translated", "failed"):
            self.assertEqual(sum(stage[key] for stage in s["by_stage"].values()),
                             s["unique"] if key == "found" else s[key], key)
        self.assertEqual(set(s["by_stage"]), set(m.STAGES))
        self.assertEqual(sum(s["failed_by_reason"].values()), s["failed"])

    def test_the_check_adds_up(self):
        for name, group in fixture("check")["groups"].items():
            self.assertEqual(group["files"], group["ok"] + group["damaged"] + group["outdated"], name)

    def test_the_build_names_its_plan(self):
        warm = fixture("warm")
        plan = m.plan_sums(fixture("plan"))
        self.assertEqual((warm["plan"]["needed"], warm["plan"]["ready"], warm["todo"]),
                         (plan["needed"], plan["ready"], plan["todo"]))
        self.assertIn(warm["state"], m.WARM_ACTIVE + m.WARM_ENDED)
        self.assertIn(warm["left_basis"], ("warm-times", "session-median", "none"))

    def test_the_files_are_text_with_newlines_only(self):
        for name in ("shaders", "plan", "warm", "check", "run-status"):
            with open(os.path.join(FIXTURES, name + ".json"), "rb") as f:
                data = f.read()
            self.assertNotIn(b"\r", data, name)
            data.decode("utf-8")


if __name__ == "__main__":
    unittest.main()
